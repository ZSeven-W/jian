//! Pure-WASM DOM-free Jian runtime host for **WeChat Mini Program**
//! (`<canvas type="2d">` + `WXWebAssembly`).
//!
//! Exposes a clean Rust API ([`WeChatRuntimeHost`]) plus raw C-ABI WASM exports
//! (`jian_wx_*`) requiring **zero** `wasm-bindgen`, **zero** `web-sys`,
//! **zero** `wgpu`, and **zero** browser DOM APIs.

pub mod error;
pub mod ffi;
pub mod host;
pub mod measure;
pub mod protocol;
pub mod services;

pub use error::WeChatHostError;
pub use host::WeChatRuntimeHost;
pub use measure::{MeasureTextFn, WeChatMeasureBackend};
pub use protocol::{
    CornerRadii, GradientStopWire, PathStep, RgbaColor, StrokeStyle, WeChatDrawCmd,
    WeChatFramePayload, WeChatHostRequest, WeChatImeOverlay, WeChatTextSpan, WeChatViewport,
};
pub use services::WeChatServiceBridge;
