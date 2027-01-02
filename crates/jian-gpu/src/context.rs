//! `GpuContext` — shared `wgpu` instance, adapter, device, queue, and
//! `device_epoch` tracking for `DeviceLost` recovery.
//!
//! One `GpuContext` can drive multiple [`crate::SurfaceSlot`]s (multi-window /
//! popup windows) as well as headless [`crate::OffscreenTarget`]s.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::adapter_select::{new_instance, select_adapter, DisplayHandleBox};
use crate::backend::{AdapterCapabilities, GpuConfig, GpuContextOptions, PlatformKind};
use crate::device_hooks::{install_error_hooks, DeviceLossHooks, DeviceLostNotifier};
use crate::error::GpuError;
use crate::format::{select_sample_count, supports_rgba16f_filtering};
use crate::surface::{PhysicalSize, SurfaceSlot};

/// Shared pure-Rust GPU context backed by `wgpu`.
pub struct GpuContext {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    capabilities: AdapterCapabilities,
    options: GpuContextOptions,
    /// Window display the instance is bound to; `recover` rebuilds against it
    /// so a GL context can still present after a device loss.
    display: Option<DisplayHandleBox>,
    device_epoch: Arc<AtomicU64>,
    device_lost: Arc<AtomicBool>,
    last_error: Arc<Mutex<Option<String>>>,
    lost_notifier: Arc<Mutex<Option<DeviceLostNotifier>>>,
}

impl GpuContext {
    /// Synchronously initialize a headless `GpuContext` on native platforms.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_headless(config: impl Into<GpuContextOptions>) -> Result<Self, GpuError> {
        pollster::block_on(Self::new_headless_async(config))
    }

    /// Asynchronously initialize a headless `GpuContext` (works on native and `wasm32`).
    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    pub async fn new_headless_async(
        config: impl Into<GpuContextOptions>,
    ) -> Result<Self, GpuError> {
        let options = config.into();
        let (instance, adapter, device, queue, capabilities) =
            create_device_stack(&options, None).await?;
        Ok(Self::from_parts(
            instance,
            adapter,
            device,
            queue,
            capabilities,
            options,
        ))
    }

    /// Synchronously initialize an on-screen `GpuContext` and its
    /// [`SurfaceSlot`] on native platforms. Prefer this over
    /// [`Self::new_headless`] + [`SurfaceSlot::attach_surface`] for windows:
    /// the adapter is chosen against the real surface and display (see
    /// [`Self::new_with_raw_surface_async`]).
    ///
    /// # Safety
    /// Same contract as [`Self::new_with_raw_surface_async`].
    #[cfg(not(target_arch = "wasm32"))]
    pub unsafe fn new_with_raw_surface(
        config: impl Into<GpuContextOptions>,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(Self, SurfaceSlot), GpuError> {
        pollster::block_on(unsafe {
            Self::new_with_raw_surface_async(
                config,
                raw_window_handle,
                raw_display_handle,
                physical_size,
                dpr,
            )
        })
    }

    /// Asynchronously initialize a `GpuContext` together with a configured
    /// [`SurfaceSlot`] bound to raw window/display handles.
    ///
    /// On native targets the instance is bound to the window's display (so the
    /// GL backend can present to X11 / Wayland windows) and the adapter must
    /// support the surface. On Linux the adapter follows the GPU that owns the
    /// screen rather than the most powerful one; see
    /// `adapter_select::screen_matched_index`.
    ///
    /// On `wasm32`, this avoids poisoning the `<canvas>` context: it first
    /// probes `Backends::BROWSER_WEBGPU` with `compatible_surface: None`
    /// (leaving the `<canvas>` untouched) and only calls `create_surface_unsafe`
    /// once a WebGPU adapter and device succeed. If WebGPU is unavailable, it
    /// creates a fresh `Backends::GL` instance, creates the WebGL2 surface once
    /// on the untouched `<canvas>`, and passes `compatible_surface: Some(&surface)`
    /// to `request_adapter` (retrying `force_fallback_adapter: true` on the same
    /// surface if allowed).
    ///
    /// # Safety
    /// The caller must ensure `raw_window_handle` remains valid until the
    /// returned [`SurfaceSlot`] is detached or dropped, and that the display
    /// behind `raw_display_handle` outlives the returned `GpuContext`.
    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    pub async unsafe fn new_with_raw_surface_async(
        config: impl Into<GpuContextOptions>,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(Self, SurfaceSlot), GpuError> {
        let options = config.into();
        let config = &options.config;
        #[cfg(target_arch = "wasm32")]
        {
            let allowed_backends = config
                .backends
                .unwrap_or_else(|| PlatformKind::current().preferred_backends());
            let fallback_flags: &[bool] = if config.force_fallback_adapter {
                &[true]
            } else if config.allow_software_fallback {
                &[false, true]
            } else {
                &[false]
            };

            // 1. Probe WebGPU without touching the `<canvas>` so a failing
            //    `navigator.gpu.requestAdapter()` never poisons `getContext("webgl2")`.
            if allowed_backends.contains(wgpu::Backends::BROWSER_WEBGPU) {
                let webgpu_instance =
                    new_instance(wgpu::Backends::BROWSER_WEBGPU, None, &options.dx12_compiler);

                for &force_fallback in fallback_flags {
                    let Ok(adapter) = webgpu_instance
                        .request_adapter(&wgpu::RequestAdapterOptions {
                            power_preference: config.power_preference,
                            compatible_surface: None,
                            force_fallback_adapter: force_fallback,
                        })
                        .await
                    else {
                        continue;
                    };

                    if let Ok((device, queue, capabilities)) =
                        request_device_and_caps(&adapter, config).await
                    {
                        let surface = unsafe {
                            create_raw_surface(
                                &webgpu_instance,
                                raw_window_handle,
                                raw_display_handle,
                            )
                        }?;
                        let ctx = Self::from_parts(
                            webgpu_instance,
                            adapter,
                            device,
                            queue,
                            capabilities,
                            options,
                        );
                        let slot = SurfaceSlot::from_surface(&ctx, surface, physical_size, dpr)?;
                        return Ok((ctx, slot));
                    }
                }
            }

            // 2. Fallback to WebGL2 on the untouched `<canvas>`: `wgpu` GL
            //    requires `compatible_surface: Some(&surface)` during adapter lookup.
            if allowed_backends.contains(wgpu::Backends::GL) || config.backends.is_none() {
                let gl_instance = new_instance(wgpu::Backends::GL, None, &options.dx12_compiler);
                let surface = unsafe {
                    create_raw_surface(&gl_instance, raw_window_handle, raw_display_handle)
                }?;

                for &force_fallback in fallback_flags {
                    let Ok(adapter) = gl_instance
                        .request_adapter(&wgpu::RequestAdapterOptions {
                            power_preference: config.power_preference,
                            compatible_surface: Some(&surface),
                            force_fallback_adapter: force_fallback,
                        })
                        .await
                    else {
                        continue;
                    };

                    let (device, queue, capabilities) =
                        request_device_and_caps(&adapter, config).await?;
                    let ctx = Self::from_parts(
                        gl_instance,
                        adapter,
                        device,
                        queue,
                        capabilities,
                        options,
                    );
                    let slot = SurfaceSlot::from_surface(&ctx, surface, physical_size, dpr)?;
                    return Ok((ctx, slot));
                }
            }

            Err(GpuError::NoAdapter {
                backends: format!("{allowed_backends:?}"),
            })
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let plan = config.device_plan(true);
            let mut last_backends = String::new();
            let mut last_surface_err: Option<GpuError> = None;
            let mut last_device_err: Option<GpuError> = None;
            let mut tried_adapter = false;
            // SAFETY: forwarded from this function's contract.
            let display = unsafe { DisplayHandleBox::new(raw_display_handle) };

            for &(backends, force_fallback) in &plan.attempts {
                last_backends = format!("{backends:?} (fallback={force_fallback})");
                let instance = new_instance(backends, Some(display), &options.dx12_compiler);

                let surface = match unsafe {
                    create_raw_surface(&instance, raw_window_handle, raw_display_handle)
                } {
                    Ok(surface) => surface,
                    Err(err) => {
                        last_surface_err = Some(err);
                        continue;
                    }
                };

                tried_adapter = true;
                let Some(adapter) = select_adapter(
                    &instance,
                    backends,
                    Some(&surface),
                    config.power_preference,
                    force_fallback,
                    true,
                )
                .await
                else {
                    continue;
                };

                if !plan.accepts(force_fallback, adapter.get_info().device_type) {
                    continue;
                }
                let (device, queue, capabilities) =
                    match request_device_and_caps(&adapter, config).await {
                        Ok(parts) => parts,
                        Err(err) => {
                            last_device_err = Some(err);
                            continue;
                        }
                    };
                let mut ctx = Self::from_parts(
                    instance,
                    adapter,
                    device,
                    queue,
                    capabilities,
                    options.clone(),
                );
                ctx.display = Some(display);
                let slot = match SurfaceSlot::from_surface(&ctx, surface, physical_size, dpr) {
                    Err(err) if plan.ordered => {
                        last_device_err = Some(err);
                        continue;
                    }
                    result => result?,
                };
                return Ok((ctx, slot));
            }

            if !tried_adapter {
                return Err(last_surface_err.unwrap_or(GpuError::NoAdapter {
                    backends: last_backends,
                }));
            }

            // Report why the device failed rather than a generic "no adapter".
            Err(last_device_err.unwrap_or(GpuError::NoAdapter {
                backends: last_backends,
            }))
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    fn from_parts(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        capabilities: AdapterCapabilities,
        options: GpuContextOptions,
    ) -> Self {
        let device_epoch = Arc::new(AtomicU64::new(1));
        let device_lost = Arc::new(AtomicBool::new(false));
        let last_error = Arc::new(Mutex::new(None));
        let lost_notifier = Arc::new(Mutex::new(None));

        install_error_hooks(
            &device,
            &DeviceLossHooks {
                device_epoch: &device_epoch,
                device_lost: &device_lost,
                last_error: &last_error,
                notifier: &lost_notifier,
            },
            1,
        );

        Self {
            instance,
            adapter,
            device: Arc::new(device),
            queue: Arc::new(queue),
            capabilities,
            options,
            display: None,
            device_epoch,
            device_lost,
            last_error,
            lost_notifier,
        }
    }

    /// Underlying `wgpu::Instance` (used to attach window surfaces).
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    /// Underlying `wgpu::Adapter`.
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// Underlying `wgpu::Device`.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Arc handle to the `wgpu::Device`.
    pub fn device_arc(&self) -> Arc<wgpu::Device> {
        Arc::clone(&self.device)
    }

    /// Underlying `wgpu::Queue`.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Arc handle to the `wgpu::Queue`.
    pub fn queue_arc(&self) -> Arc<wgpu::Queue> {
        Arc::clone(&self.queue)
    }

    /// Adapter capabilities and limits summary.
    pub fn capabilities(&self) -> &AdapterCapabilities {
        &self.capabilities
    }

    /// Monotonically increasing epoch incremented on every [`Self::recover`].
    ///
    /// Caches (`TransientTexturePool`, `PanTileCache`, glyph/gradient atlases,
    /// path mesh caches, pipeline caches) compare against this value and drop
    /// stale GPU handles automatically when a device loss recovery occurs.
    pub fn device_epoch(&self) -> u64 {
        self.device_epoch.load(Ordering::Acquire)
    }

    /// Whether a `DeviceLost` or uncaptured GPU error has been reported since
    /// creation or the last [`Self::recover`].
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    /// Register a callback run as soon as the device is lost (or reports an
    /// internal / out-of-memory error), on whatever thread the backend reports
    /// it. Hosts use it to schedule a frame so recovery starts immediately
    /// instead of waiting for unrelated input. Survives [`Self::recover`].
    pub fn set_device_lost_notifier(&self, notifier: DeviceLostNotifier) {
        if let Ok(mut slot) = self.lost_notifier.lock() {
            *slot = Some(notifier);
        }
    }

    /// Last uncaptured GPU error or device-lost reason, if any.
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|guard| guard.clone())
    }

    /// Explicitly mark the current device as lost (for example, on Web
    /// `webglcontextlost` or `SurfaceError::Lost` after repeated failures).
    pub fn mark_device_lost(&self, reason: impl Into<String>) {
        let msg = reason.into();
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = Some(msg);
        }
        self.device_lost.store(true, Ordering::Release);
    }

    /// Recreate the `wgpu` device and queue after a `DeviceLost` event,
    /// bumping `device_epoch` and clearing the lost flag.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn recover(&mut self) -> Result<u64, GpuError> {
        pollster::block_on(self.recover_async())
    }

    /// Async device recovery after `DeviceLost`.
    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    pub async fn recover_async(&mut self) -> Result<u64, GpuError> {
        let (instance, adapter, device, queue, capabilities) =
            create_device_stack(&self.options, self.display).await?;

        // Bump the epoch before the old device is dropped: its lost callback
        // may still fire (reason `Destroyed`) and must not flag the new device.
        let new_epoch = self.device_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.device_lost.store(false, Ordering::Release);
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = None;
        }
        install_error_hooks(
            &device,
            &DeviceLossHooks {
                device_epoch: &self.device_epoch,
                device_lost: &self.device_lost,
                last_error: &self.last_error,
                notifier: &self.lost_notifier,
            },
            new_epoch,
        );

        self.instance = instance;
        self.adapter = adapter;
        self.device = Arc::new(device);
        self.queue = Arc::new(queue);
        self.capabilities = capabilities;
        Ok(new_epoch)
    }
}

unsafe fn create_raw_surface(
    instance: &wgpu::Instance,
    raw_window_handle: RawWindowHandle,
    raw_display_handle: RawDisplayHandle,
) -> Result<wgpu::Surface<'static>, GpuError> {
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(raw_display_handle),
        raw_window_handle,
    };
    unsafe { instance.create_surface_unsafe(target) }
        .map_err(|e| GpuError::CreateSurface(e.to_string()))
}

async fn request_device_and_caps(
    adapter: &wgpu::Adapter,
    config: &GpuConfig,
) -> Result<(wgpu::Device, wgpu::Queue, AdapterCapabilities), GpuError> {
    let adapter_limits = adapter.limits();
    let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter_limits.clone());
    let info = adapter.get_info();
    let memory_hints = if info.backend == wgpu::Backend::Dx12 {
        // Start DX12 sub-allocation heaps at 32 MiB device / 16 MiB host
        // (growing up to 256 / 128 MiB) so small apps and permanent sampler-
        // index buffers avoid pinning 64-128 MiB host blocks while keeping
        // large 3D scenes free of mid-flight heap churn.
        wgpu::MemoryHints::Manual {
            suballocated_device_memory_block_size: (32 * 1024 * 1024)..(256 * 1024 * 1024),
        }
    } else {
        wgpu::MemoryHints::Performance
    };

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some(&config.label),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            memory_hints,
            ..Default::default()
        })
        .await
        .map_err(|e| GpuError::RequestDevice(e.to_string()))?;

    let msaa_sample_count = select_sample_count(
        adapter,
        wgpu::TextureFormat::Rgba8Unorm,
        config.desired_msaa_samples,
    );
    let rgba16f_filterable = supports_rgba16f_filtering(adapter);
    let supports_storage = adapter_limits.max_storage_buffers_per_shader_stage > 0;

    let capabilities = AdapterCapabilities {
        name: info.name,
        backend: info.backend,
        device_type: info.device_type,
        platform: PlatformKind::current(),
        msaa_sample_count,
        supports_rgba16f_filtering: rgba16f_filterable,
        supports_storage_buffers_in_fragment: supports_storage,
        max_texture_dimension_2d: adapter_limits.max_texture_dimension_2d,
    };

    Ok((device, queue, capabilities))
}

async fn create_device_stack(
    options: &GpuContextOptions,
    display: Option<DisplayHandleBox>,
) -> Result<
    (
        wgpu::Instance,
        wgpu::Adapter,
        wgpu::Device,
        wgpu::Queue,
        AdapterCapabilities,
    ),
    GpuError,
> {
    let config = &options.config;
    let plan = config.device_plan(display.is_some());
    let mut last_backends = String::new();
    let mut last_device_err: Option<GpuError> = None;

    for &(backends, force_fallback) in &plan.attempts {
        last_backends = format!("{backends:?} (fallback={force_fallback})");
        let instance = new_instance(backends, display, &options.dx12_compiler);

        let Some(adapter) = select_adapter(
            &instance,
            backends,
            None,
            config.power_preference,
            force_fallback,
            display.is_some(),
        )
        .await
        else {
            continue;
        };

        if !plan.accepts(force_fallback, adapter.get_info().device_type) {
            continue;
        }
        match request_device_and_caps(&adapter, config).await {
            Ok((device, queue, capabilities)) => {
                return Ok((instance, adapter, device, queue, capabilities));
            }
            // Keep going: a later attempt (another backend, or the software
            // fallback) may still open a device.
            Err(err) => last_device_err = Some(err),
        }
    }

    Err(last_device_err.unwrap_or(GpuError::NoAdapter {
        backends: last_backends,
    }))
}
