//! Monotonic tombstoning handle registry, strictly non-blocking Engine -> UI
//! outbound callback queue, and the [`MobileEngineCoordinator`] used to enforce
//! the mobile acyclic wait contract (Spike S4).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::engine_thread::{Dispatch, EngineThread};
use crate::error::PlatformError;
use crate::event::{PhysicalSize, SurfaceMetrics};

/// Reserved handle returned on creation failure; errors stored under this id
/// report the last creation failure.
pub const HANDLE_FAILURE: i64 = 0;

struct Slot<T> {
    payload: Option<T>,
    error: String,
}

struct RegistryState<T> {
    next_id: i64,
    slots: HashMap<i64, Slot<T>>,
    create_error: String,
}

/// Monotonic, non-reused, tombstoning handle registry.
///
/// Destroyed handles remain tombstoned so post-teardown `last_error(handle)`
/// still answers without risking ABA handle reuse.
pub struct HandleRegistry<T> {
    state: Mutex<RegistryState<T>>,
}

impl<T> Default for HandleRegistry<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> HandleRegistry<T> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(RegistryState {
                next_id: 1,
                slots: HashMap::new(),
                create_error: String::new(),
            }),
        }
    }

    fn locked(&self) -> MutexGuard<'_, RegistryState<T>> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Allocate a monotonic handle (`>= 1`) for `payload`.
    pub fn insert(&self, payload: T) -> i64 {
        let mut state = self.locked();
        let id = state.next_id;
        state.next_id += 1;
        state.slots.insert(
            id,
            Slot {
                payload: Some(payload),
                error: String::new(),
            },
        );
        id
    }

    /// Borrow a live payload by handle; returns `None` for unknown or
    /// tombstoned handles.
    pub fn with<R>(&self, handle: i64, f: impl FnOnce(&T) -> R) -> Option<R> {
        let state = self.locked();
        let payload = state.slots.get(&handle)?.payload.as_ref()?;
        Some(f(payload))
    }

    /// Mutably borrow a live payload by handle.
    pub fn with_mut<R>(&self, handle: i64, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut state = self.locked();
        let payload = state.slots.get_mut(&handle)?.payload.as_mut()?;
        Some(f(payload))
    }

    /// Remove and return a live payload for teardown while leaving its
    /// tombstone and error text intact.
    pub fn take(&self, handle: i64) -> Option<T> {
        let mut state = self.locked();
        state.slots.get_mut(&handle)?.payload.take()
    }

    /// Record an error string associated with `handle`.
    pub fn set_error(&self, handle: i64, message: impl Into<String>) {
        let mut state = self.locked();
        if let Some(slot) = state.slots.get_mut(&handle) {
            slot.error = message.into();
        }
    }

    /// Record the last creation failure (queried via [`HANDLE_FAILURE`]).
    pub fn set_create_error(&self, message: impl Into<String>) {
        self.locked().create_error = message.into();
    }

    /// Query the last error for `handle` (tombstoned slots retain their error).
    pub fn last_error(&self, handle: i64) -> String {
        if handle == HANDLE_FAILURE {
            return self.locked().create_error.clone();
        }
        self.locked()
            .slots
            .get(&handle)
            .map(|slot| slot.error.clone())
            .unwrap_or_default()
    }

    /// Number of live (non-tombstoned) handles currently registered.
    pub fn live_count(&self) -> usize {
        self.locked()
            .slots
            .values()
            .filter(|slot| slot.payload.is_some())
            .count()
    }

    /// Number of tombstoned handles retained for post-mortem error queries.
    pub fn tombstone_count(&self) -> usize {
        self.locked()
            .slots
            .values()
            .filter(|slot| slot.payload.is_none())
            .count()
    }
}

/// Strictly non-blocking outbound notifications from the engine thread to the
/// host UI loop (`Handler.post` on Android, `napi_threadsafe_function` on OHOS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostNotification {
    /// Request a new frame on the UI vsync loop.
    NeedsRedraw {
        handle: i64,
        has_next_wake: bool,
        next_wake_ms: u64,
    },
    /// IME focus or text state changed on the engine thread.
    ImeStateChanged { handle: i64, focused: bool },
    /// Asynchronous accessibility announcement or tree update.
    A11yAsyncEvent { handle: i64, node_id: u64 },
    /// Non-fatal runtime error reported asynchronously to the UI shell.
    RuntimeError { handle: i64, message: String },
}

/// Bounded, non-blocking Engine -> UI outbound callback queue.
///
/// [`Self::emit_async`] never blocks waiting on the UI thread, guaranteeing the
/// UI -> Engine acyclic wait invariant even when the UI thread is blocked in
/// `detach_surface()` while holding UI-side locks.
pub struct OutboundCallbackQueue<E> {
    capacity: usize,
    items: Mutex<VecDeque<E>>,
    enqueued_total: AtomicU64,
    dropped_total: AtomicU64,
    wake_hook: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl<E> OutboundCallbackQueue<E> {
    /// Create a new bounded async callback queue with an optional non-blocking
    /// wake hook (e.g. `Handler.post` / `napi_threadsafe_function` trigger).
    pub fn new(capacity: usize, wake_hook: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            capacity: capacity.max(1),
            items: Mutex::new(VecDeque::new()),
            enqueued_total: AtomicU64::new(0),
            dropped_total: AtomicU64::new(0),
            wake_hook,
        }
    }

    /// Enqueue an outbound notification without blocking on the UI thread.
    pub fn emit_async(&self, event: E) -> Result<(), PlatformError> {
        {
            let mut items = self.items.lock().unwrap_or_else(|p| p.into_inner());
            if items.len() >= self.capacity {
                self.dropped_total.fetch_add(1, Ordering::Relaxed);
                return Err(PlatformError::CallbackQueueFull {
                    capacity: self.capacity,
                });
            }
            items.push_back(event);
        }
        self.enqueued_total.fetch_add(1, Ordering::Relaxed);
        if let Some(wake) = &self.wake_hook {
            wake();
        }
        Ok(())
    }

    /// Drain all pending notifications on the UI thread.
    pub fn drain_on_ui(&self) -> Vec<E> {
        let mut items = self.items.lock().unwrap_or_else(|p| p.into_inner());
        items.drain(..).collect()
    }

    pub fn pending_len(&self) -> usize {
        self.items.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    pub fn enqueued_total(&self) -> u64 {
        self.enqueued_total.load(Ordering::Relaxed)
    }

    pub fn dropped_total(&self) -> u64 {
        self.dropped_total.load(Ordering::Relaxed)
    }
}

struct ManagedEngine {
    thread: EngineThread,
    surface_attached: Arc<AtomicBool>,
    surface_generation: Arc<AtomicU64>,
}

/// Reusable mobile coordinator tying together [`HandleRegistry`],
/// [`EngineThread`], and [`OutboundCallbackQueue`] with surface leak tracking.
pub struct MobileEngineCoordinator {
    registry: HandleRegistry<Arc<ManagedEngine>>,
    callbacks: Arc<OutboundCallbackQueue<HostNotification>>,
    live_surfaces: Arc<AtomicUsize>,
}

impl MobileEngineCoordinator {
    /// Create a coordinator with a bounded async outbound callback queue.
    pub fn new(callback_capacity: usize, wake_hook: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self {
            registry: HandleRegistry::new(),
            callbacks: Arc::new(OutboundCallbackQueue::new(callback_capacity, wake_hook)),
            live_surfaces: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Access the outbound async callback queue (drained on the UI thread).
    pub fn callbacks(&self) -> &Arc<OutboundCallbackQueue<HostNotification>> {
        &self.callbacks
    }

    /// Number of currently live engine handles.
    pub fn live_handles(&self) -> usize {
        self.registry.live_count()
    }

    /// Number of tombstoned engine handles.
    pub fn tombstoned_handles(&self) -> usize {
        self.registry.tombstone_count()
    }

    /// Number of currently attached GPU surfaces across all engines.
    pub fn live_surfaces(&self) -> usize {
        self.live_surfaces.load(Ordering::SeqCst)
    }

    /// Spawn a new engine instance on its own dedicated thread and register its
    /// monotonic handle.
    pub fn create_engine(&self, thread_name: &str) -> Result<i64, PlatformError> {
        let thread = EngineThread::spawn(thread_name)?;
        let managed = Arc::new(ManagedEngine {
            thread,
            surface_attached: Arc::new(AtomicBool::new(false)),
            surface_generation: Arc::new(AtomicU64::new(0)),
        });
        Ok(self.registry.insert(managed))
    }

    /// Synchronously attach (or re-attach) a surface on the engine thread.
    pub fn attach_surface(
        &self,
        handle: i64,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<u64, PlatformError> {
        let _metrics = SurfaceMetrics::new(physical_size, dpr)?;
        let engine = self
            .registry
            .with(handle, Arc::clone)
            .ok_or(PlatformError::UnknownHandle(handle))?;
        let attached = Arc::clone(&engine.surface_attached);
        let gen = Arc::clone(&engine.surface_generation);
        let live_surfaces = Arc::clone(&self.live_surfaces);
        let callbacks = Arc::clone(&self.callbacks);

        match engine.thread.call(move || {
            let was_attached = attached.swap(true, Ordering::SeqCst);
            if !was_attached {
                live_surfaces.fetch_add(1, Ordering::SeqCst);
            }
            let generation = gen.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = callbacks.emit_async(HostNotification::NeedsRedraw {
                handle,
                has_next_wake: false,
                next_wake_ms: 0,
            });
            generation
        }) {
            Dispatch::Done(generation) => Ok(generation),
            Dispatch::Closing => Err(PlatformError::EngineThreadClosing),
        }
    }

    /// Synchronously detach the active surface on the engine thread before
    /// returning to the UI thread (`surfaceDestroyed` / `OnSurfaceDestroyed`).
    pub fn detach_surface(&self, handle: i64) -> Result<(), PlatformError> {
        let engine = self
            .registry
            .with(handle, Arc::clone)
            .ok_or(PlatformError::UnknownHandle(handle))?;
        let attached = Arc::clone(&engine.surface_attached);
        let live_surfaces = Arc::clone(&self.live_surfaces);
        let callbacks = Arc::clone(&self.callbacks);

        match engine.thread.call(move || {
            if attached.swap(false, Ordering::SeqCst) {
                live_surfaces.fetch_sub(1, Ordering::SeqCst);
            }
            let _ = callbacks.emit_async(HostNotification::ImeStateChanged {
                handle,
                focused: false,
            });
        }) {
            Dispatch::Done(()) => Ok(()),
            Dispatch::Closing => Err(PlatformError::EngineThreadClosing),
        }
    }

    /// Emit an async notification from the engine thread (simulating IME,
    /// redraw, or accessibility traffic during live surface churn).
    pub fn emit_from_engine(
        &self,
        handle: i64,
        notification: HostNotification,
    ) -> Result<(), PlatformError> {
        let engine = self
            .registry
            .with(handle, Arc::clone)
            .ok_or(PlatformError::UnknownHandle(handle))?;
        let callbacks = Arc::clone(&self.callbacks);
        match engine.thread.post(move || {
            let _ = callbacks.emit_async(notification);
        }) {
            Dispatch::Done(()) => Ok(()),
            Dispatch::Closing => Err(PlatformError::EngineThreadClosing),
        }
    }

    /// Tombstone the handle, release any attached surface strictly on the
    /// engine thread, and join the engine thread.
    pub fn destroy_engine(&self, handle: i64) -> Result<(), PlatformError> {
        let engine = self
            .registry
            .take(handle)
            .ok_or(PlatformError::UnknownHandle(handle))?;
        let attached = Arc::clone(&engine.surface_attached);
        let live_surfaces = Arc::clone(&self.live_surfaces);
        engine.thread.close(move || {
            if attached.swap(false, Ordering::SeqCst) {
                live_surfaces.fetch_sub(1, Ordering::SeqCst);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn spike_s4_50x_concurrent_attach_detach_and_async_callbacks_zero_deadlock_zero_leaks() {
        let wake_count = Arc::new(AtomicU64::new(0));
        let wake_counter = Arc::clone(&wake_count);
        let coordinator = Arc::new(MobileEngineCoordinator::new(
            4096,
            Some(Arc::new(move || {
                wake_counter.fetch_add(1, Ordering::Relaxed);
            })),
        ));

        let handle = coordinator.create_engine("spike-s4-engine").unwrap();
        assert_eq!(coordinator.live_handles(), 1);

        // Simulated UI-side lock held during synchronous attach/detach barriers
        // (mirroring Android SurfaceHolder / ArkUI main-thread lock).
        let ui_lock = Arc::new(Mutex::new(0_u64));
        let stop_emitters = Arc::new(AtomicBool::new(false));
        let stop_consumer = Arc::new(AtomicBool::new(false));

        // Concurrent producer threads continuously posting engine jobs that
        // emit outbound async callbacks (redraw, IME, A11y).
        let mut emitters = Vec::new();
        for worker in 0..2 {
            let coord = Arc::clone(&coordinator);
            let stop = Arc::clone(&stop_emitters);
            emitters.push(thread::spawn(move || {
                let mut seq = 0_u64;
                while !stop.load(Ordering::Relaxed) {
                    let notif = if (seq + worker).is_multiple_of(2) {
                        HostNotification::A11yAsyncEvent {
                            handle,
                            node_id: seq,
                        }
                    } else {
                        HostNotification::ImeStateChanged {
                            handle,
                            focused: seq.is_multiple_of(3),
                        }
                    };
                    let _ = coord.emit_from_engine(handle, notif);
                    seq += 1;
                    if seq.is_multiple_of(8) {
                        thread::sleep(Duration::from_micros(50));
                    }
                }
            }));
        }

        // Concurrent UI callback consumer draining the async queue while
        // acquiring the UI lock (if the engine thread ever waited on the UI
        // lock, this would deadlock immediately during detach_surface).
        let consumer_coord = Arc::clone(&coordinator);
        let consumer_ui_lock = Arc::clone(&ui_lock);
        let consumer_stop = Arc::clone(&stop_consumer);
        let drained_count = Arc::new(AtomicU64::new(0));
        let drained_ref = Arc::clone(&drained_count);
        let consumer = thread::spawn(move || {
            while !consumer_stop.load(Ordering::Relaxed) {
                let batch = consumer_coord.callbacks().drain_on_ui();
                if !batch.is_empty() {
                    let mut guard = consumer_ui_lock.lock().unwrap();
                    *guard += batch.len() as u64;
                    drained_ref.fetch_add(batch.len() as u64, Ordering::Relaxed);
                }
                thread::sleep(Duration::from_micros(50));
            }
            let tail = consumer_coord.callbacks().drain_on_ui();
            drained_ref.fetch_add(tail.len() as u64, Ordering::Relaxed);
        });

        let start = Instant::now();
        let timeout = Duration::from_secs(30);
        for cycle in 0..50_u32 {
            assert!(
                start.elapsed() < timeout,
                "Spike S4 timed out on cycle {cycle} (possible deadlock)"
            );
            let ui_guard = ui_lock.lock().unwrap();
            let gen = coordinator
                .attach_surface(
                    handle,
                    PhysicalSize::new(1080 + (cycle % 4) * 10, 2340),
                    3.0,
                )
                .unwrap();
            assert_eq!(gen, (cycle + 1) as u64);
            assert_eq!(coordinator.live_surfaces(), 1);
            // Release UI lock between attach and detach to maximize lock
            // interleaving with the consumer thread.
            drop(ui_guard);

            let _ui_guard2 = ui_lock.lock().unwrap();
            coordinator.detach_surface(handle).unwrap();
            assert_eq!(coordinator.live_surfaces(), 0);
        }

        stop_emitters.store(true, Ordering::Relaxed);
        for emitter in emitters {
            emitter.join().unwrap();
        }

        // Destroy engine while callbacks are still being drained.
        coordinator.destroy_engine(handle).unwrap();
        stop_consumer.store(true, Ordering::Relaxed);
        consumer.join().unwrap();

        assert_eq!(coordinator.live_surfaces(), 0, "surface leaked");
        assert_eq!(coordinator.live_handles(), 0, "handle leaked");
        assert_eq!(coordinator.tombstoned_handles(), 1);
        // Post-teardown calls on tombstoned handle fail cleanly.
        assert_eq!(
            coordinator.detach_surface(handle),
            Err(PlatformError::UnknownHandle(handle))
        );
        // At least 100 surface-driven callbacks (50 attach + 50 detach) fired.
        assert!(coordinator.callbacks().enqueued_total() >= 100);
        assert!(wake_count.load(Ordering::Relaxed) >= 100);
        assert!(drained_count.load(Ordering::Relaxed) >= 100);
    }

    #[test]
    fn registry_tombstones_preserve_errors_and_prevent_handle_reuse() {
        let reg = HandleRegistry::new();
        reg.set_create_error("missing storage root");
        assert_eq!(reg.last_error(HANDLE_FAILURE), "missing storage root");

        let h1 = reg.insert(100_u32);
        let h2 = reg.insert(200_u32);
        assert!(h1 >= 1 && h2 > h1);
        reg.set_error(h1, "surface lost");
        assert_eq!(reg.take(h1), Some(100));
        assert_eq!(reg.with(h1, |v| *v), None);
        assert_eq!(reg.last_error(h1), "surface lost");
        assert_eq!(reg.live_count(), 1);
        assert_eq!(reg.tombstone_count(), 1);

        let h3 = reg.insert(300_u32);
        assert!(h3 > h2);
    }
}
