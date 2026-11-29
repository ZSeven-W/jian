//! Spike S1 HarmonyOS NEXT (`aarch64-unknown-linux-ohos`) pure-Rust `wgpu` +
//! `libace_ndk.z.so` link-validation cdylib entry point.
//!
//! Exporting concrete `extern "C"` probes ensures `lld` retains and links the
//! full `wgpu` (Vulkan + EGL/GLES3), `naga`, `raw-window-handle`, and OHOS NDK
//! `libace_ndk.z.so` symbol graphs rather than dead-stripping them.

use std::ffi::c_void;

use jian_platform::{
    BufferTextInputClient, MobileEngineCoordinator, OhosA11yProviderStub, OhosGpuBackendPolicy,
    OhosSurfaceBridge, PhysicalSize, TextInputClient,
};

/// Probe `OhosSurfaceBridge` + `wgpu` surface creation (`VK_OHOS_surface` with
/// EGL/GLES3 fallback) and drop the surface cleanly.
///
/// Returns `0` on success, `1` on Vulkan/GLES3 surface creation error, or `-1`
/// on invalid arguments.
///
/// # Safety
///
/// `native_window` must be a valid `OHNativeWindow*` live for the duration of
/// this call.
#[no_mangle]
pub unsafe extern "C" fn jian_spike_s1_probe_wgpu_surface(
    native_window: *mut c_void,
    width: u32,
    height: u32,
    dpr: f32,
) -> i32 {
    // SAFETY: caller guarantees `native_window` is a live `OHNativeWindow*`.
    let Ok(bridge) = (unsafe {
        OhosSurfaceBridge::from_native_window(native_window, PhysicalSize::new(width, height), dpr)
    }) else {
        return -1;
    };
    // SAFETY: the returned `OhosWgpuSurface` is dropped before returning.
    match unsafe { bridge.create_wgpu_surface(OhosGpuBackendPolicy::VulkanWithGles3Fallback) } {
        Ok(surface) => {
            let backend_code = match surface.backend {
                jian_platform::OhosGpuBackend::Vulkan => 0,
                jian_platform::OhosGpuBackend::Gles3 => 2,
            };
            drop(surface);
            backend_code
        }
        Err(_) => 1,
    }
}

/// Probe OHOS NDK accessibility provider registration (`libace_ndk.z.so`) on
/// OpenHarmony targets; returns `-2` on non-OHOS hosts.
///
/// # Safety
///
/// `component` must be a valid `OH_NativeXComponent*` pointer on OHOS.
#[no_mangle]
pub unsafe extern "C" fn jian_spike_s1_probe_a11y_provider(
    component: *mut jian_platform::ohos::OhNativeXComponent,
) -> i32 {
    #[cfg(all(target_os = "linux", target_env = "ohos"))]
    {
        let mut stub = OhosA11yProviderStub::new();
        // SAFETY: caller guarantees `component` is a live `OH_NativeXComponent*`.
        match unsafe { stub.register_on_xcomponent(component) } {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
    #[cfg(not(all(target_os = "linux", target_env = "ohos")))]
    {
        let _ = (component, OhosA11yProviderStub::new());
        -2
    }
}

/// Smoke probe exercising [`MobileEngineCoordinator`] and
/// [`BufferTextInputClient`] to ensure core runtime symbols link cleanly.
#[no_mangle]
pub extern "C" fn jian_spike_s1_probe_runtime() -> i32 {
    let Ok(coord) = std::panic::catch_unwind(|| MobileEngineCoordinator::new(64, None)) else {
        return -1;
    };
    let mut ime = BufferTextInputClient::focused_with_text("你好");
    if ime.replace_text_in_range(None, "鸿蒙").is_err() {
        return -2;
    }
    if coord.live_handles() == 0 && ime.text() == "你好鸿蒙" {
        0
    } else {
        -3
    }
}
