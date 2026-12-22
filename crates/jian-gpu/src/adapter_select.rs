//! Adapter selection shared by every [`crate::GpuContext`] constructor.
//!
//! Order of precedence:
//! 1. `WGPU_ADAPTER_NAME` — the first surface-compatible adapter whose name
//!    contains the value (case-insensitive) wins.
//! 2. Linux with a window: render on the GPU that owns the screen (see
//!    [`screen_matched_index`]).
//! 3. `wgpu`'s own power-preference ranking, with `WGPU_POWER_PREF`
//!    overriding [`crate::GpuConfig::power_preference`].
//!
//! `WGPU_BACKEND` is applied earlier, in [`crate::GpuConfig::adapter_attempts`].

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, RawDisplayHandle};

#[cfg(not(target_arch = "wasm32"))]
/// PCI-style vendor id `wgpu` reports for Mesa's software / unknown drivers.
const MESA_VENDOR: u32 = 0x10005;

/// A raw display handle that can be handed to `wgpu::InstanceDescriptor`.
///
/// Without a display handle the GL backend opens a surfaceless EGL display
/// that cannot present to an X11 / Wayland window, so on Linux GL was never a
/// usable fallback for an on-screen context.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DisplayHandleBox(RawDisplayHandle);

impl DisplayHandleBox {
    #[cfg(not(target_arch = "wasm32"))]
    /// # Safety
    /// The display connection behind `raw` must outlive every
    /// `wgpu::Instance` created from this handle.
    pub(crate) unsafe fn new(raw: RawDisplayHandle) -> Self {
        Self(raw)
    }
}

// SAFETY: the handle is an opaque display-connection pointer; the constructor's
// contract makes the caller responsible for keeping it alive, and display
// connections (Xlib `Display*`, `wl_display*`, ...) are shared process-wide.
unsafe impl Send for DisplayHandleBox {}
// SAFETY: see `Send` above; the handle is never dereferenced by this crate.
unsafe impl Sync for DisplayHandleBox {}

impl HasDisplayHandle for DisplayHandleBox {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: guaranteed valid by `DisplayHandleBox::new`'s contract.
        Ok(unsafe { DisplayHandle::borrow_raw(self.0) })
    }
}

/// Instance flags for every `wgpu::Instance` Jian creates: `wgpu`'s
/// build-config defaults minus `VALIDATION_INDIRECT_CALL`.
///
/// `wgpu-core` enables indirect-call validation even in release builds and
/// compiles its validation compute pipelines inside `request_device`. When
/// the driver rejects them (seen on Intel Iris Pro Macs running macOS 12),
/// `wgpu-core` reports the failure as `DeviceError::Lost`, so device creation
/// fails with "Parent device is lost" and the app cannot start
/// (openpencil#314). Jian never issues indirect draws or dispatches, so the
/// validation guards nothing and only costs start-up time.
pub(crate) fn instance_flags() -> wgpu::InstanceFlags {
    wgpu::InstanceFlags::default() - wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL
}

/// Create a `wgpu::Instance` for `backends`, bound to `display` when given.
pub(crate) fn new_instance(
    backends: wgpu::Backends,
    display: Option<DisplayHandleBox>,
    compiler: &wgpu::Dx12Compiler,
) -> wgpu::Instance {
    wgpu::Instance::new(instance_descriptor(backends, display, compiler))
}

fn instance_descriptor(
    backends: wgpu::Backends,
    display: Option<DisplayHandleBox>,
    compiler: &wgpu::Dx12Compiler,
) -> wgpu::InstanceDescriptor {
    let mut desc = match display {
        Some(display) => wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display)),
        None => wgpu::InstanceDescriptor::new_without_display_handle(),
    };
    desc.backends = backends;
    desc.flags = instance_flags();
    if backends.contains(wgpu::Backends::DX12) {
        desc.backend_options.dx12.shader_compiler = compiler.clone();
    }
    desc
}

#[cfg(not(target_arch = "wasm32"))]
/// The fields of `wgpu::AdapterInfo` the selection rules look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AdapterProbe {
    pub backend: wgpu::Backend,
    pub vendor: u32,
    pub device_type: wgpu::DeviceType,
}

#[cfg(not(target_arch = "wasm32"))]
impl From<&wgpu::AdapterInfo> for AdapterProbe {
    fn from(info: &wgpu::AdapterInfo) -> Self {
        Self {
            backend: info.backend,
            vendor: info.vendor,
            device_type: info.device_type,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Pick the adapter on the GPU that drives the window's screen.
///
/// The GL adapter of an instance bound to the window's display is created by
/// the display server's own GL vendor (GLVND dispatches by X screen; EGL on
/// Wayland follows the compositor), so its vendor identifies the screen's
/// GPU. A hardware Vulkan adapter from that vendor is preferred; otherwise the
/// GL adapter itself is used.
///
/// Rendering on a different GPU than the one scanning out forces every frame
/// across PRIME. On hybrid laptops (iGPU-owned X screen, NVIDIA dGPU with an
/// external output via reverse PRIME) that stalled the dGPU's own output —
/// openpencil#307 — and it also kept the dGPU awake for a 2D editor.
///
/// Returns `None` when the GL adapter carries no usable vendor signal
/// (software rasterizer, unknown vendor string), leaving the decision to the
/// power-preference ranking.
pub(crate) fn screen_matched_index(adapters: &[AdapterProbe]) -> Option<usize> {
    let screen_index = adapters.iter().position(|probe| {
        probe.backend == wgpu::Backend::Gl
            && probe.device_type != wgpu::DeviceType::Cpu
            && probe.vendor != 0
            && probe.vendor != MESA_VENDOR
    })?;
    let screen = adapters[screen_index];

    let same_vendor_vulkan = |probe: &&AdapterProbe| {
        probe.backend == wgpu::Backend::Vulkan
            && probe.vendor == screen.vendor
            && probe.device_type != wgpu::DeviceType::Cpu
    };
    // Two GPUs from one vendor (e.g. AMD APU + Radeon dGPU): GL only tells
    // integrated parts apart, so honour that when it says so.
    let exact = adapters
        .iter()
        .position(|probe| same_vendor_vulkan(&probe) && probe.device_type == screen.device_type);
    let any_vendor_match = || adapters.iter().position(|probe| same_vendor_vulkan(&probe));
    let preferred = if screen.device_type == wgpu::DeviceType::IntegratedGpu {
        exact.or_else(any_vendor_match)
    } else {
        any_vendor_match()
    };
    Some(preferred.unwrap_or(screen_index))
}

#[cfg(not(target_arch = "wasm32"))]
/// Whether [`screen_matched_index`] applies on this target.
const SCREEN_MATCH_PLATFORM: bool = cfg!(all(
    target_os = "linux",
    not(target_os = "android"),
    not(target_env = "ohos")
));

/// Choose an adapter from `instance` following the module-level precedence.
///
/// `on_screen` is true when `instance` was bound to a window's display; only
/// then does the screen-ownership rule apply.
pub(crate) async fn select_adapter(
    instance: &wgpu::Instance,
    backends: wgpu::Backends,
    surface: Option<&wgpu::Surface<'_>>,
    power_preference: wgpu::PowerPreference,
    force_fallback: bool,
    on_screen: bool,
) -> Option<wgpu::Adapter> {
    #[cfg(not(target_arch = "wasm32"))]
    if !force_fallback {
        let name = std::env::var("WGPU_ADAPTER_NAME")
            .ok()
            .map(|name| name.to_lowercase())
            .filter(|name| !name.is_empty());
        let screen_match = on_screen && SCREEN_MATCH_PLATFORM;
        if name.is_some() || screen_match {
            let mut adapters = instance.enumerate_adapters(backends).await;
            if let Some(surface) = surface {
                adapters.retain(|adapter| adapter.is_surface_supported(surface));
            }
            let infos: Vec<wgpu::AdapterInfo> = adapters.iter().map(|a| a.get_info()).collect();
            let by_name = name.and_then(|name| {
                infos
                    .iter()
                    .position(|info| info.name.to_lowercase().contains(&name))
            });
            let picked = by_name.or_else(|| {
                if screen_match && wgpu::PowerPreference::from_env().is_none() {
                    let probes: Vec<AdapterProbe> = infos.iter().map(AdapterProbe::from).collect();
                    screen_matched_index(&probes)
                } else {
                    None
                }
            });
            if let Some(index) = picked {
                return Some(adapters.swap_remove(index));
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (backends, on_screen);

    instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::from_env().unwrap_or(power_preference),
            compatible_surface: surface,
            force_fallback_adapter: force_fallback,
        })
        .await
        .ok()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "adapter_select_tests.rs"]
mod tests;
