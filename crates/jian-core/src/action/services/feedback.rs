use async_trait::async_trait;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FeedbackLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmOutcome {
    Confirmed,
    Cancelled,
    Unavailable,
}

pub trait FeedbackSink {
    fn toast(&self, message: &str, level: FeedbackLevel, duration_ms: u32);
    fn alert(&self, title: &str, message: &str);

    fn is_placeholder(&self) -> bool {
        false
    }
}

#[async_trait(?Send)]
pub trait AsyncFeedback {
    /// Present a Confirm dialog and return the user's choice (true=confirm).
    async fn confirm(&self, title: &str, message: &str) -> bool;

    /// Host-aware confirm path that distinguishes a real cancel from a host
    /// that has no feedback service installed. Existing embedded hosts keep
    /// working through the default mapping.
    async fn confirm_with_status(&self, title: &str, message: &str) -> ConfirmOutcome {
        if self.confirm(title, message).await {
            ConfirmOutcome::Confirmed
        } else {
            ConfirmOutcome::Cancelled
        }
    }

    fn is_placeholder(&self) -> bool {
        false
    }
}
