//! Structured error types for `jian-text`.

use thiserror::Error;

/// Result alias for `jian-text` operations.
pub type TextResult<T> = Result<T, TextError>;

/// Errors produced by typography, font registration, shaping, and rasterization.
#[derive(Debug, Error)]
pub enum TextError {
    /// Raw font bytes could not be parsed as a valid TrueType/OpenType font.
    #[error("invalid font data: {0}")]
    InvalidFontData(String),

    /// A parsed font face contained no usable family name.
    #[error("font face has no family name")]
    MissingFontFamily,

    /// A requested font family could not be resolved.
    #[error("font family not found: {family}")]
    FontNotFound { family: String },

    /// A glyph could not be found or loaded for rasterization.
    #[error("glyph {glyph_id} could not be loaded from font")]
    GlyphNotFound { glyph_id: u16 },

    /// Rasterization failed to produce a bitmap for a glyph.
    #[error("glyph rasterization failed: {0}")]
    RasterizationFailed(String),

    /// Filesystem error while scanning or reading font files.
    #[error("failed to read font path '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    /// An internal synchronization lock was poisoned.
    #[error("internal lock poisoned: {0}")]
    LockPoisoned(&'static str),

    /// Caller supplied a non-finite or out-of-range typography parameter.
    #[error("invalid typography parameter: {0}")]
    InvalidParameter(String),
}
