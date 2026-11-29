//! Structured error types for `jian-ui`.

use thiserror::Error;

/// Unified error enum for the `jian-ui` framework and [`crate::OpDslView`].
#[derive(Debug, Error)]
pub enum UiError {
    /// Attempted to access an entity whose handle has already been dropped or removed.
    #[error("entity {id} ({type_name}) is no longer alive")]
    EntityNotFound { id: u64, type_name: &'static str },

    /// Attempted to read or update an entity while it is already leased mutably on the stack.
    #[error(
        "reentrant borrow of Entity<{type_name}> (id={id}); use cx.defer(...) for follow-up mutations"
    )]
    ReentrantEntityBorrow { id: u64, type_name: &'static str },

    /// Entity slot existed, but held a different Rust type than requested.
    #[error("entity {id} type mismatch: expected `{expected}`, found `{actual}`")]
    EntityTypeMismatch {
        id: u64,
        expected: &'static str,
        actual: &'static str,
    },

    /// Taffy layout engine returned an error while computing or querying a node.
    #[error("taffy layout error: {0}")]
    Layout(String),

    /// Failed to parse a declarative keystroke descriptor (e.g. `"cmd-s"`).
    #[error("invalid keystroke syntax `{input}`: {reason}")]
    InvalidKeystroke { input: String, reason: &'static str },

    /// Error raised by `jian-core` inside [`crate::OpDslView`].
    #[error("op dsl runtime error: {0}")]
    OpDsl(#[from] jian_core::error::CoreError),

    /// Error raised by the offscreen GPU renderer (native/headless tests & export).
    #[error("gpu render error: {0}")]
    Render(#[from] jian_render::OffscreenRenderError),

    /// No root view was mounted when a frame render was requested.
    #[error("window has no mounted root view")]
    NoRootView,
}

/// Convenience result alias for `jian-ui`.
pub type UiResult<T> = Result<T, UiError>;
