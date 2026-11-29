//! Structured error types for `jian-platform`.

use thiserror::Error;

/// Top-level error returned by platform host, surface, threading, and OHOS NDK
/// operations.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum PlatformError {
    /// Failed to attach a native or web rendering surface.
    #[error("failed to attach surface: {0}")]
    SurfaceAttachFailed(String),

    /// Operation required an attached rendering surface, but none is active.
    #[error("no rendering surface is currently attached")]
    SurfaceNotAttached,

    /// Native window pointer was null.
    #[error("native window pointer must not be null")]
    NullNativeWindow,

    /// Surface physical pixel dimensions were zero or invalid.
    #[error("invalid physical surface size: {width}x{height}")]
    InvalidPhysicalSize { width: u32, height: u32 },

    /// Device pixel ratio was non-finite or non-positive.
    #[error("invalid device pixel ratio: {0}")]
    InvalidDpr(f32),

    /// Engine thread could not be spawned.
    #[error("failed to spawn engine thread: {0}")]
    ThreadSpawnFailed(String),

    /// Engine thread is closing or already closed.
    #[error("engine thread is closing")]
    EngineThreadClosing,

    /// Engine handle is unknown or already tombstoned.
    #[error("engine handle {0} is unknown or closed")]
    UnknownHandle(i64),

    /// Outbound async callback queue reached its hard capacity.
    #[error("outbound callback queue is full (capacity {capacity})")]
    CallbackQueueFull { capacity: usize },

    /// Underlying bidirectional text input operation failed.
    #[error(transparent)]
    TextInput(#[from] TextInputError),

    /// `wgpu` surface creation failed across all configured backends.
    #[error("wgpu surface creation failed: {0}")]
    WgpuSurfaceCreation(String),

    /// No compatible `wgpu` adapter could be obtained for the surface.
    #[error("no compatible wgpu adapter available: {0}")]
    WgpuAdapterUnavailable(String),

    /// OpenHarmony NDK C call returned a non-zero error status.
    #[error("OHOS NDK call `{op}` failed with status {code}")]
    OhosNdk { op: &'static str, code: i32 },
}

/// Errors produced by bidirectional UTF-16 [`crate::TextInputClient`] methods.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TextInputError {
    /// No editable text field currently holds input focus.
    #[error("no editable text field is focused")]
    NoFocusedField,

    /// Requested UTF-16 range could not be satisfied.
    #[error("invalid UTF-16 range {start}..{end}")]
    InvalidUtf16Range { start: u32, end: u32 },

    /// Nested edit batch depth exceeded the safety cap (64).
    #[error("text edit batch depth exceeds maximum ({0})")]
    BatchDepthExceeded(u8),

    /// `end_edit_batch` was called without a matching `begin_edit_batch`.
    #[error("text edit batch end has no matching begin")]
    BatchUnderflow,

    /// Shaped text geometry is currently unavailable (for example, while
    /// suspended).
    #[error("text geometry is unavailable")]
    GeometryUnavailable,
}
