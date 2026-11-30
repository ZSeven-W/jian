//! Unified platform abstraction (`jian-platform`) for mobile (iOS, Android,
//! HarmonyOS NEXT) and Web hosts, plus Spike S1 (OHOS `wgpu` surface bridge)
//! and Spike S4 (deadlock-free mobile engine thread, bidirectional UTF-16 IME,
//! Web touch/pen gestures, and spatial ARIA mirror).
//!
//! Desktop hosts continue to use `casement` (`winit 0.30.13`) without
//! disruption, while mobile and Web hosts implement [`PlatformHost`] directly.

pub mod engine_thread;
pub mod error;
pub mod event;
pub mod host;
pub mod ohos;
pub mod ohos_a11y;
pub mod registry;
pub mod text_input;
pub mod web_aria;
pub mod web_touch;
pub mod winit_compat;

pub use engine_thread::{
    Dispatch, EngineThread, HandleRegistry, HostNotification, MobileEngineCoordinator,
    OutboundCallbackQueue, HANDLE_FAILURE, STATUS_CLOSING,
};
pub use error::{PlatformError, TextInputError};
pub use event::{
    A11yPreferences, Density, KeyboardInset, LifecycleState, LogicalSize, Modifiers, MouseButton,
    PhysicalSize, PlatformEvent, PointerEventData, PointerKind, PointerPhase, SafeAreaInsets,
    SizeClass, SurfaceMetrics,
};
pub use host::{HeadlessPlatformHost, PlatformCapabilities, PlatformHost};
pub use jian_a11y;
pub use ohos::{
    ArkUiAccessibilityActionType, ArkUiAccessibilityErrorCode, ArkUiAccessibilityEventType,
    ArkUiAccessibilityFocusMoveDirection, ArkUiAccessibilityFocusType,
    ArkUiAccessibilityProviderCallbacks, ArkUiAccessibilitySearchMode, OhosA11yProviderStub,
    OhosGpuBackend, OhosGpuBackendPolicy, OhosSurfaceBridge,
};
pub use ohos_a11y::OhosA11yBridge;
pub use text_input::{
    byte_to_utf16_offset, normalize_utf16_offset, normalize_utf16_range, utf16_len,
    utf16_to_byte_offset, BufferTextInputClient, ImeControlOp, InputKind, InputRect, ReturnKeyHint,
    SelectionRange, SurroundingTextWindow, TextInputClient,
};
pub use web_aria::{AriaLive, AriaRole, SpatialAriaMirror, SpatialAriaNode, SpatialAriaPatch};
pub use web_touch::{
    compute_visual_viewport_keyboard_inset, resolve_density, ImeFocusDecision, PointerAction,
    WebGestureOutput, WebImeProxyContract, WebPointerConfig, WebPointerStateMachine,
    CANVAS_TOUCH_CSS, IME_PROXY_MIN_FONT_SIZE_PX, LONG_PRESS_DURATION_MS,
    TOUCH_CANVAS_HANDLE_RADIUS_PX, TOUCH_MIN_HIT_TARGET_PX,
};
pub use winit_compat::{
    Winit30ElementState, Winit30Force, Winit30MouseButton, Winit30PointerEvent, Winit30TouchPhase,
    Winit31PointerEventLike, Winit31PointerPhase, Winit31PointerSource, Winit31Tilt,
    Winit31UnifiedPointer, WinitPointerNormalizer, WINIT_MOUSE_POINTER_ID,
};
