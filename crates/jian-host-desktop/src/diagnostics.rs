//! Rate-limited, payload-safe desktop diagnostic consumption.

use jian_core::action::diagnostics::{
    classify_load_warning, ActionDiagnostic, DiagnosticSeverity, MAX_DIAGNOSTIC_CONTEXT_BYTES,
};
use jian_core::Runtime;
use std::collections::HashMap;

const DEFAULT_RATE_WINDOW_MS: u64 = 1_000;
const MAX_TRACKED_LINES: usize = 256;

#[derive(Default)]
struct LineState {
    last_emitted_ms: u64,
    suppressed: u32,
}

/// Per-host consumer that drains runtime action diagnostics, load warnings, and
/// layout errors, printing neutral codes without raw authored payloads.
#[derive(Default)]
pub struct DesktopDiagnostics {
    seen: HashMap<String, LineState>,
    rate_window_ms: u64,
}

impl DesktopDiagnostics {
    pub fn new() -> Self {
        Self {
            seen: HashMap::new(),
            rate_window_ms: DEFAULT_RATE_WINDOW_MS,
        }
    }

    pub fn with_rate_window_ms(mut self, window_ms: u64) -> Self {
        self.rate_window_ms = window_ms;
        self
    }

    pub fn drain(&mut self, runtime: &mut Runtime, now_ms: u64) -> Vec<String> {
        let mut lines = Vec::new();
        for diagnostic in runtime.take_action_diagnostics() {
            let line = format_action_diagnostic(&diagnostic);
            self.emit(line, now_ms, &mut lines);
        }
        for warning in runtime.take_load_warnings() {
            let (code, reason) = classify_load_warning(&warning);
            let line = format!("jian: desktop warning code={code}: {reason}");
            self.emit(line, now_ms, &mut lines);
        }
        for _error in runtime.take_layout_errors() {
            let line = "jian: desktop error code=layout_error: layout failed".to_owned();
            self.emit(line, now_ms, &mut lines);
        }
        self.prune(now_ms);
        lines
    }

    fn emit(&mut self, line: String, now_ms: u64, out: &mut Vec<String>) {
        if let Some(state) = self.seen.get_mut(&line) {
            if now_ms.saturating_sub(state.last_emitted_ms) < self.rate_window_ms {
                state.suppressed = state.suppressed.saturating_add(1);
                return;
            }
            let mut rendered = line.clone();
            if state.suppressed > 0 {
                rendered.push_str(&format!(" (suppressed {} repeated)", state.suppressed));
            }
            state.last_emitted_ms = now_ms;
            state.suppressed = 0;
            out.push(rendered);
            return;
        }
        if self.seen.len() >= MAX_TRACKED_LINES {
            self.seen.clear();
        }
        self.seen.insert(
            line.clone(),
            LineState {
                last_emitted_ms: now_ms,
                suppressed: 0,
            },
        );
        out.push(line);
    }

    fn prune(&mut self, now_ms: u64) {
        if self.seen.len() < MAX_TRACKED_LINES {
            return;
        }
        let window = self.rate_window_ms;
        self.seen
            .retain(|_, state| now_ms.saturating_sub(state.last_emitted_ms) < window);
    }
}

fn append_context(line: &mut String, value: &str) {
    let start = line.len();
    let mut cutoff = start;
    for ch in value.chars() {
        line.extend(ch.escape_debug());
        let bytes = line.len() - start;
        if bytes > MAX_DIAGNOSTIC_CONTEXT_BYTES {
            // Leave space for the marker without splitting UTF-8 or an escape.
            line.truncate(cutoff);
            line.push_str("...");
            break;
        }
        if bytes <= MAX_DIAGNOSTIC_CONTEXT_BYTES - 3 {
            cutoff = line.len();
        }
    }
}

fn format_action_diagnostic(diagnostic: &ActionDiagnostic) -> String {
    let severity = match diagnostic.severity {
        DiagnosticSeverity::Error => "error",
        DiagnosticSeverity::Warning => "warning",
    };
    let mut line = format!("jian: desktop action {severity} code={}", diagnostic.code);
    if let Some(action) = diagnostic.action {
        line.push_str(&format!(" action={action}"));
    }
    if let Some(node_id) = diagnostic.node_id.as_deref() {
        line.push_str(" node=");
        append_context(&mut line, node_id);
    }
    if let Some(handler) = diagnostic.handler.as_deref() {
        line.push_str(" handler=");
        append_context(&mut line, handler);
    }
    line.push_str(&format!(": {}", diagnostic.reason));
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handler_is_bounded_after_escaping_without_partial_sequences() {
        let diagnostic =
            ActionDiagnostic::warning("test", None, None, Some("\x1b".repeat(128)), "reason");
        let line = format_action_diagnostic(&diagnostic);
        let (_, handler) = line.split_once(" handler=").unwrap();
        let handler = handler.strip_suffix(": reason").unwrap();
        assert_eq!(handler, format!("{}...", r"\u{1b}".repeat(20)));
        assert!(handler.len() <= MAX_DIAGNOSTIC_CONTEXT_BYTES);
    }
}
