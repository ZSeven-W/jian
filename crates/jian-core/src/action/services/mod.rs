pub mod animation_sink;
pub mod clipboard;
pub mod effect_sink;
pub mod feedback;
pub mod network;
pub mod null_impls;
pub mod observer;
pub mod open_url;
pub mod platform;
pub mod router;
pub mod storage;
pub mod ui_mutation_sink;

pub use clipboard::ClipboardService;
pub use effect_sink::{
    effect_completion_pair, EffectCompleter, EffectCompletion, EffectCompletionResult,
    EffectOutcome, EffectRequest, EffectSink, NullEffectSink,
};
pub use feedback::{AsyncFeedback, ConfirmOutcome, FeedbackLevel, FeedbackSink};
pub use network::{HttpRequest, HttpResponse, NetworkClient, WebSocketSession};
pub use null_impls::{
    NullClipboard, NullFeedback, NullNetworkClient, NullRouter, NullStorageBackend,
};
pub use observer::{ActionObserver, NullActionObserver};
pub use open_url::{validate_open_url, OpenUrlError};
pub use platform::{NullPlatform, OpenUrlOutcome, PlatformService};
pub use router::{RouteState, Router};
pub use storage::StorageBackend;
pub use ui_mutation_sink::{
    NullUiMutationSink, ScrollAlignment, UiMutationOutcome, UiMutationRequest, UiMutationSink,
    UiMutationWork,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceError(pub String);

impl std::fmt::Display for ServiceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ServiceError {}
pub use animation_sink::{
    AnimationDirection, AnimationFillMode, AnimationOutcome, AnimationProperty, AnimationRequest,
    AnimationSink, Easing, NullAnimationSink,
};
