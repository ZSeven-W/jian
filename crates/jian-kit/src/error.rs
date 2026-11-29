//! Structured error types for `jian-kit`.

use thiserror::Error;

/// Unified error enum for `jian-kit` component parsers and operations.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum KitError {
    /// Failed to parse a hexadecimal color string (expected `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA`).
    #[error("invalid hex color `{input}`: {reason}")]
    InvalidHexColor { input: String, reason: &'static str },

    /// Failed to parse a numeric input string inside [`crate::ScrubInput`].
    #[error("invalid numeric input `{input}`")]
    InvalidNumber { input: String },

    /// Referenced an unknown dock group or panel identifier.
    #[error("unknown dock target `{id}`")]
    UnknownDockTarget { id: String },

    /// Referenced an out-of-range item or tab index.
    #[error("index {index} out of bounds (len={len})")]
    IndexOutOfBounds { index: usize, len: usize },
}

/// Convenience result alias for `jian-kit`.
pub type KitResult<T> = Result<T, KitError>;
