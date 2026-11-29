//! Structured error types for `jian-gpu`.

use thiserror::Error;

/// Maximum single texture dimension allowed for offscreen export targets.
pub const MAX_OFFSCREEN_DIMENSION: u32 = 16_384;

/// Maximum total pixel count allowed for offscreen export targets (64 MPx).
pub const MAX_OFFSCREEN_PIXELS: u64 = 64_000_000;

/// Errors produced by `jian-gpu` device, surface, pool, and readback operations.
#[derive(Debug, Error)]
pub enum GpuError {
    #[error("no compatible wgpu adapter found (backends: {backends:?})")]
    NoAdapter { backends: String },

    #[error("failed to request wgpu device: {0}")]
    RequestDevice(String),

    #[error("failed to create wgpu surface: {0}")]
    CreateSurface(String),

    #[error("unsupported or forbidden texture format: {0}")]
    UnsupportedFormat(String),

    #[error("invalid target dimensions {width}x{height} (max edge {MAX_OFFSCREEN_DIMENSION}, max pixels {MAX_OFFSCREEN_PIXELS})")]
    InvalidDimensions { width: u32, height: u32 },

    #[error("surface is not attached")]
    SurfaceDetached,

    #[error("surface lost and must be reconfigured")]
    SurfaceLost,

    #[error("surface outdated and must be reconfigured")]
    SurfaceOutdated,

    #[error("surface timed out acquiring next swapchain texture")]
    SurfaceTimeout,

    #[error("surface out of GPU memory")]
    SurfaceOutOfMemory,

    #[error("surface acquisition failed: {0}")]
    SurfaceOther(String),

    #[error("GPU device lost at epoch {epoch}: {reason}")]
    DeviceLost { epoch: u64, reason: String },

    #[error("GPU pixel readback failed: {0}")]
    ReadbackFailed(String),

    #[error("invalid raw window handle: {0}")]
    InvalidWindowHandle(String),
}
