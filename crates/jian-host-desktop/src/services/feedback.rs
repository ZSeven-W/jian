//! Desktop feedback: non-blocking in-window toast/alert overlay plus
//! in-window confirm. Gated behind the `feedback` feature.

use crate::confirm_overlay::{desktop_now_ms, ConfirmOverlay};
use async_trait::async_trait;
use jian_core::action::services::feedback::{
    AsyncFeedback, ConfirmOutcome, FeedbackLevel, FeedbackSink,
};

/// Desktop `FeedbackSink + AsyncFeedback`. Toast and alert render in-window
/// (never blocking the action dispatch path); confirm never opens a native
/// dialog and is resolved by Enter/Escape/click or host cancellation.
#[derive(Clone)]
pub struct DesktopFeedback {
    overlay: ConfirmOverlay,
}

impl DesktopFeedback {
    pub fn new() -> Self {
        Self {
            overlay: ConfirmOverlay::default(),
        }
    }

    pub fn with_overlay(overlay: ConfirmOverlay) -> Self {
        Self { overlay }
    }

    pub fn overlay(&self) -> ConfirmOverlay {
        self.overlay.clone()
    }
}

impl Default for DesktopFeedback {
    fn default() -> Self {
        Self::new()
    }
}

impl FeedbackSink for DesktopFeedback {
    fn toast(&self, message: &str, level: FeedbackLevel, duration_ms: u32) {
        self.overlay
            .show_toast_at(message, level, duration_ms, desktop_now_ms());
    }

    fn alert(&self, title: &str, message: &str) {
        self.overlay.show_alert(title, message);
    }
}

#[async_trait(?Send)]
impl AsyncFeedback for DesktopFeedback {
    async fn confirm(&self, title: &str, message: &str) -> bool {
        let (future, _dismiss) = self.overlay.present(title, message);
        future.await
    }

    async fn confirm_with_status(&self, title: &str, message: &str) -> ConfirmOutcome {
        let (future, _dismiss) = self.overlay.present(title, message);
        if future.await {
            ConfirmOutcome::Confirmed
        } else {
            ConfirmOutcome::Cancelled
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_core::render::DrawOp;
    use jian_core::scene::Color;

    #[test]
    fn toast_renders_the_accent_for_each_feedback_level() {
        let feedback = DesktopFeedback::new();
        for (level, expected) in [
            (FeedbackLevel::Success, Color::rgb(0x22, 0xc5, 0x5e)),
            (FeedbackLevel::Info, Color::rgb(0x3b, 0x82, 0xf6)),
            (FeedbackLevel::Warning, Color::rgb(0xf5, 0x9e, 0x0b)),
            (FeedbackLevel::Error, Color::rgb(0xef, 0x44, 0x44)),
        ] {
            feedback.toast("message", level, 1500);
            let ops = feedback.overlay().toast_ops_at(800.0, 600.0, 0);
            assert!(ops.iter().any(|op| matches!(
                op,
                DrawOp::Rect { paint, .. } if paint.fill == Some(expected)
            )));
        }
    }

    #[test]
    fn toast_is_non_blocking_and_alert_is_overlay_only() {
        let overlay = ConfirmOverlay::default();
        let feedback = DesktopFeedback::with_overlay(overlay.clone());
        feedback.toast("saved", FeedbackLevel::Success, 1500);
        assert!(!overlay.toast_ops(800.0, 600.0).is_empty());
        feedback.alert("Heads up", "Read me");
        assert!(overlay.is_alert_active());
        assert!(overlay.handle_key("Escape"));
        assert!(!overlay.is_alert_active());
    }
}
