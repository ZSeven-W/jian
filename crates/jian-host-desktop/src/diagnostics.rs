//! Rate-limited, payload-safe desktop diagnostic consumption.

use jian_core::action::diagnostics::{classify_load_warning, ActionDiagnostic, DiagnosticSeverity};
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
        line.push_str(&format!(" node={node_id}"));
    }
    if let Some(handler) = diagnostic.handler.as_deref() {
        line.push_str(&format!(" handler={handler}"));
    }
    line.push_str(&format!(": {}", diagnostic.reason));
    line
}
