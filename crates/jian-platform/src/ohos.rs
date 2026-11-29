//! HarmonyOS NEXT (OpenHarmony / OHOS) surface bridge, `wgpu` Vulkan/GLES3
//! creation helper, and NDK Accessibility Provider callback stubs.
//!
//! All contract logic and handle conversions compile and unit-test on desktop
//! hosts; the raw `libace_ndk.z.so` FFI declarations are target-gated to
//! `#[cfg(all(target_os = "linux", target_env = "ohos"))]`.
//!
//! ## Spike S1 `wgpu 29.0.4` Backend Findings
//!
//! - **EGL/GLES3 (`wgpu::Backends::GL`)**: `wgpu-hal 29.0.4` natively handles
//!   `RawWindowHandle::OhosNdk` and `cfg!(target_env = "ohos")` inside
//!   `wgpu_hal::gles::egl` (using `EGL_BACK_BUFFER`), so GLES3 surface creation
//!   works out-of-the-box on upstream `wgpu 29`.
//! - **Vulkan (`VK_OHOS_surface`)**: The OpenHarmony NDK sysroot ships
//!   `vulkan/vulkan_ohos.h` (`VK_OHOS_surface` / `vkCreateSurfaceOHOS`) and
//!   `libvulkan.so`, but upstream `wgpu-hal 29.0.4`'s Vulkan `create_surface`
//!   match arm does not yet wire `RawWindowHandle::OhosNdk`. With
//!   [`OhosGpuBackendPolicy::VulkanWithGles3Fallback`], Vulkan attempts cleanly
//!   fall back to EGL/GLES3 until a `VK_OHOS_surface` patch lands in `wgpu-hal`
//!   (via `create_surface_from_vk_surface_khr`).

/// Vulkan extension name shipped in OpenHarmony's `<vulkan/vulkan_ohos.h>`.
pub const VK_OHOS_SURFACE_EXTENSION_NAME: &str = "VK_OHOS_surface";

use std::ffi::{c_char, c_void};
use std::ptr::NonNull;

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, OhosDisplayHandle,
    OhosNdkWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
};

use crate::error::PlatformError;
use crate::event::{PhysicalSize, SurfaceMetrics};

/// GPU backend choices supported on HarmonyOS NEXT.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum OhosGpuBackend {
    /// Primary hardware path using `VK_OHOS_surface`.
    Vulkan,
    /// Fallback hardware path using EGL + OpenGL ES 3.
    Gles3,
}

impl OhosGpuBackend {
    /// Convert to the corresponding `wgpu::Backends` bitmask.
    pub const fn to_wgpu_backends(self) -> wgpu::Backends {
        match self {
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Gles3 => wgpu::Backends::GL,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vulkan => "vulkan",
            Self::Gles3 => "gles3",
        }
    }
}

/// Backend selection policy for OHOS `wgpu` surface creation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum OhosGpuBackendPolicy {
    /// Prefer Vulkan (`VK_OHOS_surface`), falling back to EGL/GLES3 on failure.
    #[default]
    VulkanWithGles3Fallback,
    /// Require Vulkan (`VK_OHOS_surface`) only.
    VulkanOnly,
    /// Require EGL/GLES3 only.
    Gles3Only,
}

impl OhosGpuBackendPolicy {
    /// Ordered list of GPU backends to attempt.
    pub fn ordered_backends(self) -> Vec<OhosGpuBackend> {
        match self {
            Self::VulkanWithGles3Fallback => vec![OhosGpuBackend::Vulkan, OhosGpuBackend::Gles3],
            Self::VulkanOnly => vec![OhosGpuBackend::Vulkan],
            Self::Gles3Only => vec![OhosGpuBackend::Gles3],
        }
    }
}

/// Owned `wgpu` instance and surface created from an [`OhosSurfaceBridge`].
pub struct OhosWgpuSurface {
    pub instance: wgpu::Instance,
    pub surface: wgpu::Surface<'static>,
    pub backend: OhosGpuBackend,
    pub metrics: SurfaceMetrics,
}

impl OhosWgpuSurface {
    /// Select a non-linear sRGB byte format (`Bgra8Unorm` or `Rgba8Unorm`)
    /// matching the Jian Premultiplied sRGB Gamma-space blending invariant
    /// (never `*UnormSrgb`).
    pub fn select_premul_srgb_format(&self, adapter: &wgpu::Adapter) -> wgpu::TextureFormat {
        let caps = self.surface.get_capabilities(adapter);
        for candidate in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8Unorm,
        ] {
            if caps.formats.contains(&candidate) {
                return candidate;
            }
        }
        caps.formats
            .iter()
            .copied()
            .find(|fmt| !fmt.is_srgb())
            .unwrap_or(wgpu::TextureFormat::Rgba8Unorm)
    }
}

/// Safe Rust bridge wrapping an OpenHarmony `OHNativeWindow*` and exposing
/// `raw-window-handle` `0.6` (`OhosNdkWindowHandle` + `OhosDisplayHandle`).
#[derive(Clone, Copy, Debug)]
pub struct OhosSurfaceBridge {
    native_window: NonNull<c_void>,
    metrics: SurfaceMetrics,
}

impl OhosSurfaceBridge {
    /// Wrap a raw `OHNativeWindow*` handed to `OH_NativeXComponent`'s
    /// `OnSurfaceCreated` / `OnSurfaceChanged` callback.
    ///
    /// # Safety
    ///
    /// `native_window` must be a valid `OHNativeWindow*` that remains alive
    /// until `detach_surface()` / `OnSurfaceDestroyed` finishes tearing down
    /// any GPU surface created from this bridge.
    pub unsafe fn from_native_window(
        native_window: *mut c_void,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<Self, PlatformError> {
        let Some(native_window) = NonNull::new(native_window) else {
            return Err(PlatformError::NullNativeWindow);
        };
        let metrics = SurfaceMetrics::new(physical_size, dpr)?;
        Ok(Self {
            native_window,
            metrics,
        })
    }

    /// Validated physical pixel size and DPR.
    pub const fn metrics(&self) -> SurfaceMetrics {
        self.metrics
    }

    /// Underlying non-null `OHNativeWindow*` pointer.
    pub const fn native_window_ptr(&self) -> NonNull<c_void> {
        self.native_window
    }

    /// Build a `raw_window_handle::RawWindowHandle::OhosNdk` handle.
    pub fn raw_window_handle(&self) -> RawWindowHandle {
        RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(self.native_window))
    }

    /// Build a `raw_window_handle::RawDisplayHandle::Ohos` handle.
    pub fn raw_display_handle(&self) -> RawDisplayHandle {
        RawDisplayHandle::Ohos(OhosDisplayHandle::new())
    }

    /// Create a stateful HarmonyOS `ArkUI_AccessibilityProvider` bridge bound
    /// to this surface's validated metrics.
    pub fn create_a11y_bridge(&self) -> crate::ohos_a11y::OhosA11yBridge {
        crate::ohos_a11y::OhosA11yBridge::from_surface_bridge(self)
    }

    /// Attempt to create a `wgpu::Instance` and `wgpu::Surface<'static>` for
    /// this `OHNativeWindow*` using `policy` (default: Vulkan `VK_OHOS_surface`
    /// primary with EGL/GLES3 fallback).
    ///
    /// # Safety
    ///
    /// The caller MUST ensure the returned [`OhosWgpuSurface`] is dropped
    /// before OpenHarmony destroys the underlying `OHNativeWindow*` in
    /// `OnSurfaceDestroyed`.
    pub unsafe fn create_wgpu_surface(
        &self,
        policy: OhosGpuBackendPolicy,
    ) -> Result<OhosWgpuSurface, PlatformError> {
        let mut errors = Vec::new();
        for backend in policy.ordered_backends() {
            let desc = wgpu::InstanceDescriptor {
                backends: backend.to_wgpu_backends(),
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            };
            let instance = wgpu::Instance::new(desc);
            let target = wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(self.raw_display_handle()),
                raw_window_handle: self.raw_window_handle(),
            };
            // SAFETY: caller upholds that `OHNativeWindow*` outlives the surface.
            match unsafe { instance.create_surface_unsafe(target) } {
                Ok(surface) => {
                    return Ok(OhosWgpuSurface {
                        instance,
                        surface,
                        backend,
                        metrics: self.metrics,
                    });
                }
                Err(err) => {
                    errors.push(format!("{}: {err}", backend.as_str()));
                }
            }
        }
        Err(PlatformError::WgpuSurfaceCreation(errors.join("; ")))
    }
}

impl HasWindowHandle for OhosSurfaceBridge {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: `self.native_window` is non-null and valid for `&self`.
        Ok(unsafe { WindowHandle::borrow_raw(self.raw_window_handle()) })
    }
}

impl HasDisplayHandle for OhosSurfaceBridge {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: `OhosDisplayHandle` carries no pointers and is always valid.
        Ok(unsafe { DisplayHandle::borrow_raw(self.raw_display_handle()) })
    }
}

// ---------------------------------------------------------------------------
// OpenHarmony NDK Accessibility Provider FFI & Stubs
// Transcribed from `<arkui/native_interface_accessibility.h>` and
// `<ace/xcomponent/native_interface_xcomponent.h>` (API 13+).
// ---------------------------------------------------------------------------

/// Opaque `OH_NativeXComponent` handle.
#[repr(C)]
pub struct OhNativeXComponent {
    _private: [u8; 0],
}

/// Opaque `ArkUI_AccessibilityProvider` handle.
#[repr(C)]
pub struct ArkUiAccessibilityProvider {
    _private: [u8; 0],
}

/// Opaque `ArkUI_AccessibilityElementInfo` handle.
#[repr(C)]
pub struct ArkUiAccessibilityElementInfo {
    _private: [u8; 0],
}

/// Opaque `ArkUI_AccessibilityElementInfoList` handle.
#[repr(C)]
pub struct ArkUiAccessibilityElementInfoList {
    _private: [u8; 0],
}

/// Opaque `ArkUI_AccessibilityEventInfo` handle.
#[repr(C)]
pub struct ArkUiAccessibilityEventInfo {
    _private: [u8; 0],
}

/// Opaque `ArkUI_AccessibilityActionArguments` handle.
#[repr(C)]
pub struct ArkUiAccessibilityActionArguments {
    _private: [u8; 0],
}

/// `ArkUI_AcessbilityErrorCode` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilityErrorCode {
    Successful = 0,
    Failed = -1,
    BadParameter = -2,
    OutOfMemory = -3,
}

/// `ArkUI_AccessibilitySearchMode` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilitySearchMode {
    PrefetchCurrent = 0,
    PrefetchPredecessors = 1 << 0,
    PrefetchSiblings = 1 << 1,
    PrefetchChildren = 1 << 2,
    PrefetchRecursiveChildren = 1 << 3,
}

/// `ArkUI_AccessibilityFocusType` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilityFocusType {
    Invalid = -1,
    Input = 1 << 0,
    Accessibility = 1 << 1,
}

/// `ArkUI_AccessibilityFocusMoveDirection` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilityFocusMoveDirection {
    Invalid = 0,
    Up = 0x0000_0001,
    Down = 0x0000_0002,
    Left = 0x0000_0004,
    Right = 0x0000_0008,
    Forward = 0x0000_0010,
    Backward = 0x0000_0020,
}

/// `ArkUI_Accessibility_ActionType` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilityActionType {
    Invalid = 0,
    Click = 0x0000_0010,
    LongClick = 0x0000_0020,
    GainAccessibilityFocus = 0x0000_0040,
    ClearAccessibilityFocus = 0x0000_0080,
    ScrollForward = 0x0000_0100,
    ScrollBackward = 0x0000_0200,
    Copy = 0x0000_0400,
    Paste = 0x0000_0800,
    Cut = 0x0000_1000,
    SelectText = 0x0000_2000,
    SetText = 0x0000_4000,
    SetCursorPosition = 0x0010_0000,
}

/// `ArkUI_AccessibilityEventType` from `<arkui/native_interface_accessibility.h>`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArkUiAccessibilityEventType {
    Invalid = 0,
    Clicked = 0x0000_0001,
    LongClicked = 0x0000_0002,
    Selected = 0x0000_0004,
    TextUpdate = 0x0000_0010,
    PageStateUpdate = 0x0000_0020,
    PageContentUpdate = 0x0000_0800,
    Scrolled = 0x0000_1000,
    AccessibilityFocused = 0x0000_8000,
    AccessibilityFocusCleared = 0x0001_0000,
    RequestAccessibilityFocus = 0x0200_0000,
    AnnounceForAccessibility = 0x1000_0000,
    FocusNodeUpdate = 0x1000_0001,
}

/// `ArkUI_AccessibilityProviderCallbacks` C callback table registered via
/// `OH_ArkUI_AccessibilityProviderRegisterCallback`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ArkUiAccessibilityProviderCallbacks {
    pub find_accessibility_node_infos_by_id: Option<
        unsafe extern "C" fn(
            element_id: i64,
            mode: i32,
            request_id: i32,
            element_list: *mut ArkUiAccessibilityElementInfoList,
        ) -> i32,
    >,
    pub find_accessibility_node_infos_by_text: Option<
        unsafe extern "C" fn(
            element_id: i64,
            text: *const c_char,
            request_id: i32,
            element_list: *mut ArkUiAccessibilityElementInfoList,
        ) -> i32,
    >,
    pub find_focused_accessibility_node: Option<
        unsafe extern "C" fn(
            element_id: i64,
            focus_type: i32,
            request_id: i32,
            element_info: *mut ArkUiAccessibilityElementInfo,
        ) -> i32,
    >,
    pub find_next_focus_accessibility_node: Option<
        unsafe extern "C" fn(
            element_id: i64,
            direction: i32,
            request_id: i32,
            element_info: *mut ArkUiAccessibilityElementInfo,
        ) -> i32,
    >,
    pub execute_accessibility_action: Option<
        unsafe extern "C" fn(
            element_id: i64,
            action: i32,
            action_arguments: *mut ArkUiAccessibilityActionArguments,
            request_id: i32,
        ) -> i32,
    >,
    pub clear_focused_focus_accessibility_node: Option<unsafe extern "C" fn() -> i32>,
    pub get_accessibility_node_cursor_position:
        Option<unsafe extern "C" fn(element_id: i64, request_id: i32, index: *mut i32) -> i32>,
}

#[cfg(all(target_os = "linux", target_env = "ohos"))]
#[link(name = "ace_ndk.z")]
extern "C" {
    /// Query the `ArkUI_AccessibilityProvider` bound to an `OH_NativeXComponent`.
    pub fn OH_NativeXComponent_GetNativeAccessibilityProvider(
        component: *mut OhNativeXComponent,
        handle: *mut *mut ArkUiAccessibilityProvider,
    ) -> i32;

    /// Register the accessibility query/action callback table with ArkUI.
    pub fn OH_ArkUI_AccessibilityProviderRegisterCallback(
        provider: *mut ArkUiAccessibilityProvider,
        callbacks: *mut ArkUiAccessibilityProviderCallbacks,
    ) -> i32;

    /// Send an asynchronous accessibility notification event to ArkUI.
    pub fn OH_ArkUI_SendAccessibilityAsyncEvent(
        provider: *mut ArkUiAccessibilityProvider,
        event_info: *mut ArkUiAccessibilityEventInfo,
        callback: Option<extern "C" fn(error_code: i32)>,
    );
}

unsafe extern "C" fn stub_find_by_id(
    _element_id: i64,
    _mode: i32,
    _request_id: i32,
    element_list: *mut ArkUiAccessibilityElementInfoList,
) -> i32 {
    if element_list.is_null() {
        ArkUiAccessibilityErrorCode::BadParameter as i32
    } else {
        ArkUiAccessibilityErrorCode::Successful as i32
    }
}

unsafe extern "C" fn stub_find_by_text(
    _element_id: i64,
    text: *const c_char,
    _request_id: i32,
    element_list: *mut ArkUiAccessibilityElementInfoList,
) -> i32 {
    if text.is_null() || element_list.is_null() {
        ArkUiAccessibilityErrorCode::BadParameter as i32
    } else {
        ArkUiAccessibilityErrorCode::Successful as i32
    }
}

unsafe extern "C" fn stub_find_focused(
    _element_id: i64,
    _focus_type: i32,
    _request_id: i32,
    element_info: *mut ArkUiAccessibilityElementInfo,
) -> i32 {
    if element_info.is_null() {
        ArkUiAccessibilityErrorCode::BadParameter as i32
    } else {
        ArkUiAccessibilityErrorCode::Successful as i32
    }
}

unsafe extern "C" fn stub_find_next_focus(
    _element_id: i64,
    _direction: i32,
    _request_id: i32,
    element_info: *mut ArkUiAccessibilityElementInfo,
) -> i32 {
    if element_info.is_null() {
        ArkUiAccessibilityErrorCode::BadParameter as i32
    } else {
        ArkUiAccessibilityErrorCode::Successful as i32
    }
}

unsafe extern "C" fn stub_execute_action(
    _element_id: i64,
    action: i32,
    _action_arguments: *mut ArkUiAccessibilityActionArguments,
    _request_id: i32,
) -> i32 {
    if action == ArkUiAccessibilityActionType::Invalid as i32 {
        ArkUiAccessibilityErrorCode::BadParameter as i32
    } else {
        ArkUiAccessibilityErrorCode::Successful as i32
    }
}

unsafe extern "C" fn stub_clear_focused() -> i32 {
    ArkUiAccessibilityErrorCode::Successful as i32
}

unsafe extern "C" fn stub_get_cursor_position(
    _element_id: i64,
    _request_id: i32,
    index: *mut i32,
) -> i32 {
    if index.is_null() {
        return ArkUiAccessibilityErrorCode::BadParameter as i32;
    }
    // SAFETY: caller passed a writable non-null cursor index pointer.
    unsafe {
        *index = 0;
    }
    ArkUiAccessibilityErrorCode::Successful as i32
}

/// Host-testable stub and OHOS NDK registration helper for
/// `ArkUI_AccessibilityProvider`.
#[derive(Clone, Copy)]
pub struct OhosA11yProviderStub {
    callbacks: ArkUiAccessibilityProviderCallbacks,
}

impl Default for OhosA11yProviderStub {
    fn default() -> Self {
        Self::new()
    }
}

impl OhosA11yProviderStub {
    /// Create a stub pre-populated with panic-safe `extern "C"` NDK callbacks.
    pub const fn new() -> Self {
        Self {
            callbacks: ArkUiAccessibilityProviderCallbacks {
                find_accessibility_node_infos_by_id: Some(stub_find_by_id),
                find_accessibility_node_infos_by_text: Some(stub_find_by_text),
                find_focused_accessibility_node: Some(stub_find_focused),
                find_next_focus_accessibility_node: Some(stub_find_next_focus),
                execute_accessibility_action: Some(stub_execute_action),
                clear_focused_focus_accessibility_node: Some(stub_clear_focused),
                get_accessibility_node_cursor_position: Some(stub_get_cursor_position),
            },
        }
    }

    /// Borrow the `#[repr(C)]` callback table.
    pub const fn callbacks(&self) -> &ArkUiAccessibilityProviderCallbacks {
        &self.callbacks
    }

    /// Query `OH_NativeXComponent_GetNativeAccessibilityProvider` and register
    /// the stub callback table on OpenHarmony.
    ///
    /// # Safety
    ///
    /// `component` must be a valid live `OH_NativeXComponent*` pointer.
    #[cfg(all(target_os = "linux", target_env = "ohos"))]
    pub unsafe fn register_on_xcomponent(
        &mut self,
        component: *mut OhNativeXComponent,
    ) -> Result<*mut ArkUiAccessibilityProvider, PlatformError> {
        if component.is_null() {
            return Err(PlatformError::NullNativeWindow);
        }
        let mut provider: *mut ArkUiAccessibilityProvider = std::ptr::null_mut();
        // SAFETY: `component` is validated non-null and live per caller contract.
        let status =
            unsafe { OH_NativeXComponent_GetNativeAccessibilityProvider(component, &mut provider) };
        if status != 0 || provider.is_null() {
            return Err(PlatformError::OhosNdk {
                op: "OH_NativeXComponent_GetNativeAccessibilityProvider",
                code: status,
            });
        }
        // SAFETY: `provider` was returned by ArkUI and `self.callbacks` is a valid C struct.
        let reg_status = unsafe {
            OH_ArkUI_AccessibilityProviderRegisterCallback(provider, &mut self.callbacks)
        };
        if reg_status != ArkUiAccessibilityErrorCode::Successful as i32 {
            return Err(PlatformError::OhosNdk {
                op: "OH_ArkUI_AccessibilityProviderRegisterCallback",
                code: reg_status,
            });
        }
        Ok(provider)
    }

    /// Emit an async accessibility event through `OH_ArkUI_SendAccessibilityAsyncEvent`.
    ///
    /// # Safety
    ///
    /// `provider` and `event_info` must be valid live ArkUI NDK pointers.
    #[cfg(all(target_os = "linux", target_env = "ohos"))]
    pub unsafe fn send_async_event(
        provider: *mut ArkUiAccessibilityProvider,
        event_info: *mut ArkUiAccessibilityEventInfo,
        callback: Option<extern "C" fn(i32)>,
    ) -> Result<(), PlatformError> {
        if provider.is_null() || event_info.is_null() {
            return Err(PlatformError::OhosNdk {
                op: "OH_ArkUI_SendAccessibilityAsyncEvent",
                code: ArkUiAccessibilityErrorCode::BadParameter as i32,
            });
        }
        // SAFETY: both pointers are non-null and valid per caller contract.
        unsafe {
            OH_ArkUI_SendAccessibilityAsyncEvent(provider, event_info, callback);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_bridge_validates_inputs_and_builds_ohos_rwh_handles() {
        // SAFETY: testing null pointer rejection; pointer is never dereferenced.
        let null_err = unsafe {
            OhosSurfaceBridge::from_native_window(
                std::ptr::null_mut(),
                PhysicalSize::new(1080, 2340),
                3.0,
            )
        };
        assert_eq!(null_err.unwrap_err(), PlatformError::NullNativeWindow);

        let mut sentinel = 0xDEAD_BEEF_usize;
        let ptr = (&mut sentinel as *mut usize).cast::<c_void>();
        // SAFETY: sentinel lives for the entire test and is never dereferenced.
        let bridge = unsafe {
            OhosSurfaceBridge::from_native_window(ptr, PhysicalSize::new(1260, 2720), 3.0)
        }
        .unwrap();

        assert!(matches!(
            bridge.window_handle().unwrap().as_raw(),
            RawWindowHandle::OhosNdk(_)
        ));
        assert!(matches!(
            bridge.display_handle().unwrap().as_raw(),
            RawDisplayHandle::Ohos(_)
        ));
        assert_eq!(
            bridge.metrics().physical_size,
            PhysicalSize::new(1260, 2720)
        );
    }

    #[test]
    fn gpu_backend_policy_orders_vulkan_before_gles3() {
        assert_eq!(
            OhosGpuBackendPolicy::default().ordered_backends(),
            vec![OhosGpuBackend::Vulkan, OhosGpuBackend::Gles3]
        );
        assert_eq!(
            OhosGpuBackendPolicy::VulkanOnly.ordered_backends(),
            vec![OhosGpuBackend::Vulkan]
        );
        assert_eq!(
            OhosGpuBackendPolicy::Gles3Only.ordered_backends(),
            vec![OhosGpuBackend::Gles3]
        );
    }

    #[test]
    fn a11y_provider_stub_callbacks_validate_pointers_and_write_cursor() {
        let stub = OhosA11yProviderStub::new();
        let cb = stub.callbacks();

        let find_id = cb.find_accessibility_node_infos_by_id.unwrap();
        let exec = cb.execute_accessibility_action.unwrap();
        let cursor = cb.get_accessibility_node_cursor_position.unwrap();
        let clear = cb.clear_focused_focus_accessibility_node.unwrap();

        // SAFETY: calling stub callbacks with null and stack pointers.
        unsafe {
            assert_eq!(
                find_id(0, 0, 1, std::ptr::null_mut()),
                ArkUiAccessibilityErrorCode::BadParameter as i32
            );
            assert_eq!(
                exec(
                    0,
                    ArkUiAccessibilityActionType::Invalid as i32,
                    std::ptr::null_mut(),
                    1
                ),
                ArkUiAccessibilityErrorCode::BadParameter as i32
            );
            assert_eq!(
                exec(
                    0,
                    ArkUiAccessibilityActionType::Click as i32,
                    std::ptr::null_mut(),
                    2
                ),
                ArkUiAccessibilityErrorCode::Successful as i32
            );
            assert_eq!(clear(), ArkUiAccessibilityErrorCode::Successful as i32);

            let mut idx = -1_i32;
            assert_eq!(
                cursor(0, 3, &mut idx),
                ArkUiAccessibilityErrorCode::Successful as i32
            );
            assert_eq!(idx, 0);
            assert_eq!(
                cursor(0, 4, std::ptr::null_mut()),
                ArkUiAccessibilityErrorCode::BadParameter as i32
            );
        }
    }
}
