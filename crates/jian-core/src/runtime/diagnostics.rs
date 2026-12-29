use super::{ReportedActionOutcome, Runtime};
use crate::action::diagnostics::{classify_warning, push_bounded, ActionDiagnostic};

/// Upper bound for raw action outcomes retained for explicit subscribers.
pub const MAX_PENDING_ACTION_OUTCOMES: usize = 256;

impl Runtime {
    /// Drain structured, payload-safe action diagnostics for host display.
    pub fn take_action_diagnostics(&mut self) -> Vec<ActionDiagnostic> {
        std::mem::take(&mut *self.action_diagnostics.borrow_mut())
    }

    pub(crate) fn push_action_diagnostic(&self, diagnostic: ActionDiagnostic) {
        push_bounded(&self.action_diagnostics, diagnostic);
    }

    pub fn load_warnings(&self) -> &[String] {
        &self.load_warnings
    }

    pub fn take_load_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.load_warnings)
    }

    pub fn take_action_outcomes(&mut self) -> Vec<ReportedActionOutcome> {
        std::mem::take(&mut self.action_outcomes)
    }

    pub fn take_layout_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.layout_errors)
    }

    /// Enable structured, payload-safe action diagnostics and legacy raw
    /// outcome collection (kept for existing host consumers such as FFI).
    pub fn enable_action_reporting(&mut self) {
        self.action_reporting_enabled = true;
        self.action_outcome_subscription_enabled = true;
    }

    /// Enable only structured sanitized diagnostics for hosts such as the
    /// desktop CLI that do not consume raw action outcome payloads.
    pub fn enable_structured_action_diagnostics(&mut self) {
        self.action_reporting_enabled = true;
    }

    /// Subscribe to bounded raw action outcomes for external consumers that
    /// explicitly drain them (for example the engine FFI callback bridge).
    pub fn subscribe_action_outcomes(&mut self) {
        self.action_outcome_subscription_enabled = true;
    }

    pub(crate) fn push_action_outcome(&mut self, outcome: ReportedActionOutcome) {
        if self.action_outcomes.len() >= MAX_PENDING_ACTION_OUTCOMES {
            self.action_outcomes.remove(0);
        }
        self.action_outcomes.push(outcome);
    }

    pub fn push_load_warning(&mut self, warning: impl Into<String>) {
        self.load_warnings.push(warning.into());
    }

    pub fn push_layout_error(&mut self, error: impl Into<String>) {
        self.layout_errors.push(error.into());
    }

    pub(super) fn collect_task_outcomes(&mut self) -> bool {
        let outcomes = self.task_queue.poll_all(self.now_ms);
        let completed = !outcomes.is_empty();
        if self.action_reporting_enabled {
            for completed in &outcomes {
                for warning in &completed.outcome.warnings {
                    // Policy rejections are recorded by the observer with the
                    // exact registered action name; skip the text duplicate.
                    if warning.message.starts_with("policy rejected action") {
                        continue;
                    }
                    let (code, reason) = classify_warning(&warning.message);
                    self.push_action_diagnostic(ActionDiagnostic::warning(
                        code,
                        crate::action::diagnostics::warning_action_name(&warning.message),
                        None,
                        completed.source.clone(),
                        reason,
                    ));
                }
            }
        }
        if self.action_outcome_subscription_enabled {
            for completed in outcomes {
                if completed.outcome.result.is_err() || !completed.outcome.warnings.is_empty() {
                    self.push_action_outcome(ReportedActionOutcome {
                        outcome: completed.outcome,
                        source: completed.source,
                    });
                }
            }
        }
        completed
    }
}
