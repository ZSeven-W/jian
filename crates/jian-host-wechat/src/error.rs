//! Structured error types for [`crate::WeChatRuntimeHost`].

use thiserror::Error;

/// Errors returned by the WeChat Mini Program WASM host runtime.
#[derive(Debug, Error)]
pub enum WeChatHostError {
    /// Handle does not reference an active [`crate::WeChatRuntimeHost`] instance.
    #[error("invalid runtime handle {0}")]
    InvalidHandle(u32),
    /// Input buffer was not valid UTF-8.
    #[error("invalid UTF-8 payload: {0}")]
    InvalidUtf8(#[from] std::str::Utf8Error),
    /// `.op` document parsing or runtime initialization failed.
    #[error("document error: {0}")]
    Core(#[from] jian_core::error::CoreError),
    /// JSON serialization/deserialization failed.
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    /// Pointer event phase discriminant was outside `0..=4`.
    #[error("invalid pointer phase code {0}")]
    InvalidPointerPhase(u32),
    /// Null or misaligned raw FFI pointer.
    #[error("null FFI buffer pointer with non-zero length {0}")]
    NullPointer(usize),
}
