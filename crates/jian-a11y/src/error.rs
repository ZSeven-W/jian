//! Structured error types for `jian-a11y`.

use thiserror::Error;

/// Result alias for `jian-a11y` operations.
pub type A11yResult<T> = Result<T, A11yError>;

/// Errors produced by accessibility tree projection and platform bridges.
#[derive(Debug, Error)]
pub enum A11yError {
    /// Runtime has no loaded document available to project.
    #[error("runtime has no loaded document")]
    NoDocument,

    /// An incoming action targeted a node id not present in the current tree.
    #[error("unknown accessibility node id: {0}")]
    UnknownNodeId(u64),

    /// Caller supplied an out-of-range or non-finite text scale factor.
    #[error("invalid text_scale_factor: {0} (expected finite value in 0.5..=4.0)")]
    InvalidTextScale(f32),

    /// Requested platform adapter is not compiled or unavailable on this host.
    #[error("accessibility adapter unavailable: {0}")]
    AdapterUnavailable(&'static str),

    /// Platform bridge rejected or failed to process a tree update or event.
    #[error("platform accessibility bridge error: {0}")]
    BridgeError(String),

    /// Assistive technology requested an action not supported by the target node.
    #[error("unsupported accessibility action: {0}")]
    UnsupportedAction(String),
}
