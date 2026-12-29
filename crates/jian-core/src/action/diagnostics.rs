//! Structured, payload-safe action diagnostics for host reporting.

use super::context::ActionContext;
use super::error::ActionError;
use super::services::ActionObserver;
use super::ActionResult;
use std::cell::RefCell;
use std::rc::Rc;

/// Maximum number of undrained structured action diagnostics retained.
pub const MAX_PENDING_ACTION_DIAGNOSTICS: usize = 256;

/// Maximum UTF-8 bytes retained per document-controlled context field.
pub const MAX_DIAGNOSTIC_CONTEXT_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

/// Host-facing description of an action failure or warning. It intentionally
/// carries only a stable code and a fixed short reason: authored payloads,
/// keys, URLs, clipboard content, and service error strings never enter it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionDiagnostic {
    pub severity: DiagnosticSeverity,
    pub code: &'static str,
    pub action: Option<&'static str>,
    pub node_id: Option<String>,
    pub handler: Option<String>,
    pub reason: &'static str,
}

impl ActionDiagnostic {
    pub fn error(
        code: &'static str,
        action: Option<&'static str>,
        node_id: Option<String>,
        handler: Option<String>,
        reason: &'static str,
    ) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            code,
            action,
            node_id,
            handler,
            reason,
        }
    }

    pub fn warning(
        code: &'static str,
        action: Option<&'static str>,
        node_id: Option<String>,
        handler: Option<String>,
        reason: &'static str,
    ) -> Self {
        Self {
            severity: DiagnosticSeverity::Warning,
            code,
            action,
            node_id,
            handler,
            reason,
        }
    }
}

/// Map an action error to a stable code and a short, non-sensitive reason.
/// The error's string payload is deliberately never returned.
pub fn classify_action_error(
    error: &ActionError,
) -> (&'static str, &'static str, Option<&'static str>) {
    match error {
        ActionError::UnknownAction(_) => ("unknown_action", "action is not installed", None),
        ActionError::UnknownAnimatableProperty { .. }
        | ActionError::MissingField { .. }
        | ActionError::FieldType { .. }
        | ActionError::Expression(_) => ("invalid_action", "invalid action or expression", None),
        ActionError::CapabilityDenied { action, .. } => (
            "capability_denied",
            "capability not declared or granted",
            Some(*action),
        ),
        ActionError::PolicyRejected { .. } => {
            ("policy_rejected", "rejected by action policy", None)
        }
        ActionError::Aborted => ("cancelled", "action was cancelled", None),
        ActionError::Network(_) => ("network_failure", "network request failed", None),
        ActionError::Storage(_) => ("io_failure", "storage operation failed", None),
        ActionError::Logic(_) => ("service_unavailable", "logic provider unavailable", None),
        ActionError::Custom(message) => classify_custom_error(message),
    }
}

fn classify_custom_error(message: &str) -> (&'static str, &'static str, Option<&'static str>) {
    let storage_operation = message.starts_with("storage_set:")
        || message.starts_with("storage_clear:")
        || message.starts_with("storage_wipe:");
    if storage_operation && message.contains("storage_unconfirmed") {
        (
            "storage_unconfirmed",
            "storage write reached disk but durability is unconfirmed",
            None,
        )
    } else if storage_operation {
        ("io_failure", "storage operation failed", None)
    } else if message.starts_with("copy:") || message.starts_with("paste:") {
        (
            "service_unavailable",
            "clipboard unavailable or failed",
            None,
        )
    } else if message.starts_with("ws_") {
        ("network_failure", "network operation failed", None)
    } else if message.starts_with("Action must be")
        || message.starts_with("ActionList must be")
        || message.starts_with("set.")
        || message.starts_with("toggle:")
        || message.starts_with("delete:")
        || message.starts_with("fetch.")
        || message.starts_with("call.")
    {
        ("invalid_action", "invalid action or expression", None)
    } else {
        ("action_failed", "action failed", None)
    }
}

/// Warnings only carry authored text; map them to fixed safe codes/reasons
/// without exposing the raw message.
pub fn classify_warning(message: &str) -> (&'static str, &'static str) {
    if message.starts_with("policy rejected action") {
        ("policy_rejected", "rejected by action policy")
    } else if message.contains(": no adapter installed") {
        ("unsupported", "capability not supported on this host")
    } else if message.contains(": host rejected effect") || message.starts_with("host rejected") {
        ("host_rejected", "rejected by host")
    } else if message.starts_with("capability denied") {
        ("capability_denied", "capability not declared or granted")
    } else if message.starts_with("image ") {
        ("image_load_failed", "image failed to load")
    } else if message.starts_with("storage hydration denied") {
        ("storage_unavailable", "storage unavailable")
    } else if message.starts_with("storage read failed") {
        ("storage_unavailable", "storage read failed")
    } else if message.starts_with("storage unconfirmed") {
        ("storage_unconfirmed", "storage durability is unconfirmed")
    } else if message.starts_with("open_url: host rejected") {
        ("host_rejected", "rejected by host")
    } else if message.starts_with("open_url: cancelled") {
        ("cancelled", "opening cancelled")
    } else if message.starts_with("open_url: unavailable") {
        ("service_unavailable", "opening unavailable")
    } else if message.starts_with("open_url: system open failed") {
        ("open_url_failed", "system open failed")
    } else if message.starts_with("open_url: invalid url") {
        ("invalid_url", "URL rejected")
    } else {
        ("runtime_warning", "action reported a runtime warning")
    }
}

/// Extract a registered action name from our own warning formats only.
/// Returns a static registry name, never an authored string.
pub fn warning_action_name(message: &str) -> Option<&'static str> {
    const ACTIONS: &[&str] = &[
        "vibrate",
        "share",
        "haptic",
        "notify",
        "focus",
        "blur",
        "dismiss_keyboard",
        "toast",
        "alert",
        "confirm",
        "open_url",
        "copy",
        "paste",
        "storage_set",
        "storage_clear",
        "storage_wipe",
        "fetch",
        "ws_connect",
        "ws_send",
        "ws_close",
        "call",
        "set",
        "toggle",
        "delete",
        "reset",
        "if",
        "delay",
        "parallel",
        "race",
        "for_each",
        "push",
        "replace",
        "pop",
        "show",
        "hide",
        "toggle_visibility",
        "scroll_to",
        "animate",
        "play_motion",
        "abort",
    ];
    for suffix in [": no adapter installed", ": host rejected effect"] {
        if let Some(name) = message.strip_suffix(suffix) {
            return ACTIONS.iter().copied().find(|candidate| *candidate == name);
        }
    }
    None
}

pub fn classify_load_warning(message: &str) -> (&'static str, &'static str) {
    if message.starts_with("image ") {
        ("image_load_failed", "image failed to load")
    } else if message.starts_with("storage hydration denied") {
        ("storage_unavailable", "storage unavailable")
    } else {
        ("load_warning", "document reported a warning")
    }
}

pub fn error_diagnostic_from_context(
    error: &ActionError,
    node_id: Option<String>,
    handler: Option<String>,
) -> ActionDiagnostic {
    let (code, reason, action) = classify_action_error(error);
    ActionDiagnostic::error(code, action, node_id, handler, reason)
}

pub(crate) fn push_bounded(
    entries: &Rc<RefCell<Vec<ActionDiagnostic>>>,
    mut diagnostic: ActionDiagnostic,
) {
    for value in [&mut diagnostic.node_id, &mut diagnostic.handler]
        .into_iter()
        .flatten()
    {
        if value.len() > MAX_DIAGNOSTIC_CONTEXT_BYTES {
            let mut end = MAX_DIAGNOSTIC_CONTEXT_BYTES - 3;
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            // Replace the allocation so the queue cannot retain the full input.
            *value = format!("{}...", &value[..end]);
        }
    }
    let mut entries = entries.borrow_mut();
    if entries.len() >= MAX_PENDING_ACTION_DIAGNOSTICS {
        entries.remove(0);
    }
    entries.push(diagnostic);
}

/// Observer wrapper that forwards to the host-installed observer and records
/// structured diagnostics only when desktop reporting is enabled.
pub(crate) struct ReportingObserver {
    inner: Rc<dyn ActionObserver>,
    entries: Rc<RefCell<Vec<ActionDiagnostic>>>,
}

impl ReportingObserver {
    pub(crate) fn new(
        inner: Rc<dyn ActionObserver>,
        entries: Rc<RefCell<Vec<ActionDiagnostic>>>,
    ) -> Self {
        Self { inner, entries }
    }
}

impl ActionObserver for ReportingObserver {
    fn action_started(&self, action: &'static str, context: &ActionContext) -> u64 {
        self.inner.action_started(action, context)
    }

    fn action_finished(
        &self,
        token: u64,
        action: &'static str,
        context: &ActionContext,
        result: &ActionResult,
    ) {
        self.inner.action_finished(token, action, context, result);
        if let Err(error) = result {
            let (code, reason, static_action) = classify_action_error(error);
            push_bounded(
                &self.entries,
                ActionDiagnostic::error(
                    code,
                    static_action.or(Some(action)),
                    context.node_id.clone(),
                    context.handler.clone(),
                    reason,
                ),
            );
        }
    }

    fn policy_rejected(&self, action: &'static str, context: &ActionContext) {
        self.inner.policy_rejected(action, context);
        push_bounded(
            &self.entries,
            ActionDiagnostic::warning(
                "policy_rejected",
                Some(action),
                context.node_id.clone(),
                context.handler.clone(),
                "rejected by action policy",
            ),
        );
    }
}
