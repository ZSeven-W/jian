//! Deadlock-free single-engine-thread runner.
//!
//! ## Acyclic wait contract (anti-deadlock invariant)
//!
//! On Android and HarmonyOS NEXT, a dedicated engine thread owns the GPU
//! surface and engine state:
//! - The **UI thread** MAY synchronously block on [`EngineThread::call`] (for
//!   example in `surfaceDestroyed` / `OnSurfaceDestroyed` to guarantee
//!   `detach_surface()` completes before returning to the OS).
//! - The **engine thread** MUST NEVER synchronously wait on the UI thread or
//!   acquire a UI-thread-held lock. Every Engine -> UI notification (redraw
//!   requests, IME state changes, accessibility events, errors) goes strictly
//!   through the non-blocking [`crate::OutboundCallbackQueue`], which notifies
//!   the UI event loop asynchronously (`Handler.post` / `napi_threadsafe_function`).
//!
//! Because waiting is strictly unidirectional (`UI -> Engine`), a deadlock
//! cycle is structurally impossible.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle, ThreadId};

use crate::error::PlatformError;

pub use crate::registry::{
    HandleRegistry, HostNotification, MobileEngineCoordinator, OutboundCallbackQueue,
    HANDLE_FAILURE,
};

/// Shell-side dispatch-rejected status for unknown or closed handles.
pub const STATUS_CLOSING: i32 = -1;

/// Result of dispatching a job onto an [`EngineThread`].
#[derive(Debug, PartialEq, Eq)]
pub enum Dispatch<R> {
    /// Job executed and produced `R`.
    Done(R),
    /// Queue is closing or closed; the job did not run.
    Closing,
}

impl<R> Dispatch<R> {
    pub const fn is_closing(&self) -> bool {
        matches!(self, Self::Closing)
    }
}

/// Drops a caught panic payload without allowing a nested panic to unwind.
pub fn drop_guarded(payload: Box<dyn Any + Send + 'static>) {
    if let Err(poison) = catch_unwind(AssertUnwindSafe(move || drop(payload))) {
        std::mem::forget(poison);
    }
}

fn run_guarded(f: impl FnOnce()) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(f)) {
        drop_guarded(payload);
    }
}

fn join_guarded(handle: JoinHandle<()>) {
    if let Err(payload) = handle.join() {
        drop_guarded(payload);
    }
}

struct Job {
    run: Box<dyn FnOnce() + Send + 'static>,
    cleanup: Option<Box<dyn FnOnce() + Send + 'static>>,
}

enum Message {
    Job(Job),
    Close(Job),
}

struct QueueState {
    messages: VecDeque<Message>,
    deferred_close: Option<Job>,
    closing: bool,
}

struct Shared {
    queue: Mutex<QueueState>,
    ready: Condvar,
}

struct JoinSync {
    finished: Mutex<bool>,
    done: Condvar,
}

impl JoinSync {
    fn mark_finished(&self) {
        *self
            .finished
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = true;
        self.done.notify_all();
    }

    fn wait_finished(&self) {
        let mut finished = self
            .finished
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        while !*finished {
            finished = self
                .done
                .wait(finished)
                .unwrap_or_else(|poison| poison.into_inner());
        }
    }
}

enum CallOutcome<R> {
    Ran(R),
    Drained,
    Panicked(Box<dyn Any + Send + 'static>),
}

/// Single dedicated engine thread with panic containment, drained shutdown,
/// and callback-origin deferred teardown.
pub struct EngineThread {
    shared: Arc<Shared>,
    thread_id: ThreadId,
    handle: Mutex<Option<JoinHandle<()>>>,
    join_sync: Arc<JoinSync>,
}

impl EngineThread {
    /// Spawn a dedicated engine thread named `name`.
    pub fn spawn(name: &str) -> Result<Self, PlatformError> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(QueueState {
                messages: VecDeque::new(),
                deferred_close: None,
                closing: false,
            }),
            ready: Condvar::new(),
        });
        let join_sync = Arc::new(JoinSync {
            finished: Mutex::new(false),
            done: Condvar::new(),
        });
        let loop_shared = Arc::clone(&shared);
        let loop_sync = Arc::clone(&join_sync);
        let (id_tx, id_rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ = id_tx.send(thread::current().id());
                run_loop(loop_shared);
                loop_sync.mark_finished();
            })
            .map_err(|err| PlatformError::ThreadSpawnFailed(err.to_string()))?;
        let thread_id = id_rx
            .recv()
            .map_err(|err| PlatformError::ThreadSpawnFailed(err.to_string()))?;

        Ok(Self {
            shared,
            thread_id,
            handle: Mutex::new(Some(handle)),
            join_sync,
        })
    }

    /// Returns `true` when called on this engine thread.
    pub fn is_engine_thread(&self) -> bool {
        thread::current().id() == self.thread_id
    }

    /// Non-blocking fire-and-forget dispatch onto the engine thread.
    pub fn post(&self, job: impl FnOnce() + Send + 'static) -> Dispatch<()> {
        self.post_with_cleanup(job, None::<fn()>)
    }

    /// Non-blocking dispatch with an engine-thread cleanup hook executed if the
    /// queue closes before `job` runs.
    pub fn post_with_cleanup(
        &self,
        job: impl FnOnce() + Send + 'static,
        cleanup: Option<impl FnOnce() + Send + 'static>,
    ) -> Dispatch<()> {
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if queue.closing {
            return Dispatch::Closing;
        }
        queue.messages.push_back(Message::Job(Job {
            run: Box::new(job),
            cleanup: cleanup.map(|f| Box::new(f) as Box<dyn FnOnce() + Send>),
        }));
        drop(queue);
        self.shared.ready.notify_one();
        Dispatch::Done(())
    }

    /// Synchronous post-and-wait barrier (UI -> Engine direction only).
    ///
    /// Runs inline when already invoked on the engine thread. Any panic inside
    /// `job` is contained so the engine thread stays alive and re-raised on the
    /// calling thread.
    pub fn call<R: Send + 'static>(&self, job: impl FnOnce() -> R + Send + 'static) -> Dispatch<R> {
        if self.is_engine_thread() {
            return Dispatch::Done(job());
        }
        let result: Arc<(Mutex<Option<CallOutcome<R>>>, Condvar)> =
            Arc::new((Mutex::new(None), Condvar::new()));
        let job_result = Arc::clone(&result);
        let cleanup_result = Arc::clone(&result);
        let posted = self.post_with_cleanup(
            move || {
                let outcome = catch_unwind(AssertUnwindSafe(job));
                let (lock, signal) = &*job_result;
                *lock.lock().unwrap_or_else(|p| p.into_inner()) = Some(match outcome {
                    Ok(value) => CallOutcome::Ran(value),
                    Err(payload) => CallOutcome::Panicked(payload),
                });
                signal.notify_one();
            },
            Some(move || {
                let (lock, signal) = &*cleanup_result;
                let mut slot = lock.lock().unwrap_or_else(|p| p.into_inner());
                if slot.is_none() {
                    *slot = Some(CallOutcome::Drained);
                }
                signal.notify_one();
            }),
        );
        if posted.is_closing() {
            return Dispatch::Closing;
        }
        let (lock, signal) = &*result;
        let mut slot = lock.lock().unwrap_or_else(|p| p.into_inner());
        while slot.is_none() {
            slot = signal.wait(slot).unwrap_or_else(|p| p.into_inner());
        }
        match slot.take().expect("completed call slot") {
            CallOutcome::Ran(value) => Dispatch::Done(value),
            CallOutcome::Drained => Dispatch::Closing,
            CallOutcome::Panicked(payload) => std::panic::resume_unwind(payload),
        }
    }

    /// Schedule teardown from inside the engine thread itself so the active
    /// job finishes before draining and running `final_job`.
    pub fn close_deferred(&self, final_job: impl FnOnce() + Send + 'static) -> Dispatch<()> {
        if !self.is_engine_thread() {
            return Dispatch::Closing;
        }
        let mut queue = self
            .shared
            .queue
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if queue.closing {
            return Dispatch::Closing;
        }
        queue.closing = true;
        queue.deferred_close = Some(Job {
            run: Box::new(final_job),
            cleanup: None,
        });
        Dispatch::Done(())
    }

    /// Synchronously close the engine thread, draining pending jobs via their
    /// cleanups and executing `final_job` strictly last on the engine thread.
    pub fn close(&self, final_job: impl FnOnce() + Send + 'static) {
        let queued = {
            let mut queue = self
                .shared
                .queue
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if queue.closing {
                false
            } else {
                queue.closing = true;
                queue.messages.push_back(Message::Close(Job {
                    run: Box::new(final_job),
                    cleanup: None,
                }));
                true
            }
        };
        if queued {
            self.shared.ready.notify_one();
        }
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if self.is_engine_thread() {
            if let Some(handle) = handle {
                let _ = thread::Builder::new()
                    .name("jian-engine-reaper".to_owned())
                    .spawn(move || join_guarded(handle));
            }
        } else if let Some(handle) = handle {
            join_guarded(handle);
        } else {
            self.join_sync.wait_finished();
        }
    }
}

impl Drop for EngineThread {
    fn drop(&mut self) {
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if let Some(handle) = handle {
            {
                let mut queue = self
                    .shared
                    .queue
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                queue.closing = true;
                queue.messages.push_back(Message::Close(Job {
                    run: Box::new(|| {}),
                    cleanup: None,
                }));
            }
            self.shared.ready.notify_one();
            if thread::current().id() != self.thread_id {
                join_guarded(handle);
            } else {
                let _ = thread::Builder::new()
                    .name("jian-engine-reaper".to_owned())
                    .spawn(move || join_guarded(handle));
            }
        }
    }
}

fn run_job(job: Job) {
    let Job { run, cleanup } = job;
    run_guarded(run);
    run_guarded(move || drop(cleanup));
}

fn drain_job(job: Job) {
    let Job { run, cleanup } = job;
    if let Some(cleanup) = cleanup {
        run_guarded(cleanup);
    }
    run_guarded(move || drop(run));
}

fn drain_then_take_deferred(shared: &Arc<Shared>) -> Option<Job> {
    let mut queue = shared.queue.lock().unwrap_or_else(|p| p.into_inner());
    let final_job = queue.deferred_close.take()?;
    let drained: Vec<Message> = queue.messages.drain(..).collect();
    drop(queue);
    for msg in drained {
        match msg {
            Message::Job(job) => drain_job(job),
            Message::Close(extra) => run_guarded(extra.run),
        }
    }
    Some(final_job)
}

fn run_loop(shared: Arc<Shared>) {
    loop {
        let (message, closing) = {
            let mut queue = shared.queue.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                if let Some(message) = queue.messages.pop_front() {
                    break (message, queue.closing);
                }
                queue = shared.ready.wait(queue).unwrap_or_else(|p| p.into_inner());
            }
        };
        match message {
            Message::Job(job) if closing => {
                drain_job(job);
                if let Some(final_job) = drain_then_take_deferred(&shared) {
                    run_guarded(final_job.run);
                    return;
                }
            }
            Message::Job(job) => {
                run_job(job);
                if let Some(final_job) = drain_then_take_deferred(&shared) {
                    run_guarded(final_job.run);
                    return;
                }
            }
            Message::Close(final_job) => {
                loop {
                    let drained = shared
                        .queue
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .messages
                        .pop_front();
                    match drained {
                        Some(Message::Job(job)) => drain_job(job),
                        Some(Message::Close(extra)) => run_guarded(extra.run),
                        None => break,
                    }
                }
                run_guarded(final_job.run);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_runs_on_engine_thread_and_survives_panics() {
        let engine = EngineThread::spawn("jian-platform-test").unwrap();
        let caller_id = thread::current().id();
        let ran_on = match engine.call(|| thread::current().id()) {
            Dispatch::Done(id) => id,
            Dispatch::Closing => panic!("unexpected closing"),
        };
        assert_ne!(ran_on, caller_id);

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            let _ = engine.call(|| -> u32 { panic!("boom") });
        }));
        assert!(panicked.is_err());
        assert_eq!(engine.call(|| 42_u32), Dispatch::Done(42));
        engine.close(|| {});
    }
}
