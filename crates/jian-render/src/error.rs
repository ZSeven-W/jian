//! Structured error types for `jian-render`.

use jian_gpu::GpuError;
use thiserror::Error;

/// Errors returned by scene compilation, tessellation, shader safety validation,
/// image decoding, and GPU execution in `jian-render`.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("GPU error: {0}")]
    Gpu(#[from] GpuError),

    #[error("invalid SVG or vector path: {0}")]
    InvalidPath(String),

    #[error("path tessellation failed: {0}")]
    Tessellation(String),

    #[error("image decode failed: {0}")]
    ImageDecode(String),

    #[error("custom shader compilation failed: {0}")]
    ShaderCompile(String),

    #[error("custom shader rejected by static safety guard: {0}")]
    ShaderGuardViolation(String),

    #[error("3D geometry exceeds device buffer limits")]
    GeometryTooLarge,

    #[error("atlas texture capacity exhausted")]
    AtlasFull,

    #[error("unbalanced render stack: {0}")]
    UnbalancedStack(&'static str),
}
