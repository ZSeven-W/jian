//! `jian check PATH [--json]`.
//!
//! Exit codes:
//! - `0` — parse succeeded with no warnings or errors.
//! - `1` — one or more warnings only.
//! - `2` — parse or semantic error.

use crate::diagnostic_render::{
    push_diagnostic, render_projection_warning, render_warnings, Severity, Span, Style,
};
use crate::CheckArgs;
use anyhow::Result;
use jian_core::validation::{validate_document, ValidationDiagnostic, ValidationSeverity};
use jian_ops_schema::error::LoadWarning;
use jian_ops_schema::screen_projection::ProjectionWarning;
use std::fs;
use std::process::ExitCode;

pub fn run(args: CheckArgs) -> Result<ExitCode> {
    let src = match fs::read_to_string(&args.path) {
        Ok(src) => src,
        Err(error) => {
            let message = format!("read {}: {error}", args.path.display());
            if args.json {
                print_structured_failure("io_error", &message)?;
                return Ok(ExitCode::from(2));
            }
            return Err(anyhow::Error::new(error).context(format!("read {}", args.path.display())));
        }
    };
    let loaded = match jian_ops_schema::load_str(&src) {
        Ok(loaded) => loaded,
        Err(error) => {
            if args.json {
                print_structured_failure("parse_error", &format!("{error:#}"))?;
                return Ok(ExitCode::from(2));
            }
            return Err(anyhow::Error::new(error).context(format!("parse {}", args.path.display())));
        }
    };

    let mut semantic = top_level_semantic_check(&loaded.value);
    semantic.extend(validate_document(&loaded.value));
    let (_, projection_warnings) =
        jian_ops_schema::screen_projection::project_screens(&loaded.value);

    if args.json {
        print_json(&semantic, &loaded.warnings, &projection_warnings);
    } else {
        print_human(
            &src,
            &args.path.display().to_string(),
            &semantic,
            &loaded.warnings,
            &projection_warnings,
            args.quiet,
        );
    }

    let has_error = semantic
        .iter()
        .any(|diagnostic| diagnostic.severity == ValidationSeverity::Error);
    if has_error {
        return Ok(ExitCode::from(2));
    }
    let has_warning =
        !semantic.is_empty() || !loaded.warnings.is_empty() || !projection_warnings.is_empty();
    Ok(if has_warning {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn print_structured_failure(kind: &str, message: &str) -> std::io::Result<()> {
    use std::io::Write;
    let line = serde_json::json!({
        "severity": "error",
        "kind": kind,
        "detail": { "message": message },
    });
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{line}")
}

fn top_level_semantic_check(
    doc: &jian_ops_schema::document::PenDocument,
) -> Vec<ValidationDiagnostic> {
    if doc.app.is_some() && doc.id.as_deref().filter(|s| !s.is_empty()).is_none() {
        return vec![ValidationDiagnostic {
            severity: ValidationSeverity::Error,
            code: "missing_document_id",
            message: "document has `app` but no non-empty top-level `id`; one is required"
                .to_owned(),
            path: String::new(),
            node_id: None,
            action: None,
            field: None,
        }];
    }
    Vec::new()
}

fn semantic_message(diagnostic: &ValidationDiagnostic) -> String {
    let mut message = format!("{} [{}]", diagnostic.message, diagnostic.code);
    if !diagnostic.path.is_empty() {
        message.push_str(&format!(" at {}", diagnostic.path));
    }
    if let Some(node_id) = diagnostic.node_id.as_deref() {
        message.push_str(&format!(" (node {node_id})"));
    }
    if let Some(action) = diagnostic.action.as_deref() {
        message.push_str(&format!(" (action {action})"));
    }
    message
}

fn print_human(
    source: &str,
    path: &str,
    semantic: &[ValidationDiagnostic],
    warnings: &[LoadWarning],
    projection_warnings: &[ProjectionWarning],
    quiet: bool,
) {
    if !semantic.is_empty() {
        let mut buf = String::new();
        for diagnostic in semantic {
            let severity = match diagnostic.severity {
                ValidationSeverity::Error => Severity::Error,
                ValidationSeverity::Warning => Severity::Warning,
            };
            push_diagnostic(
                &mut buf,
                source,
                path,
                severity,
                &semantic_message(diagnostic),
                Some(Span::NONE),
                Style::auto_stderr(),
            );
        }
        eprint!("{buf}");
    }
    if semantic.is_empty() && warnings.is_empty() && projection_warnings.is_empty() {
        if !quiet {
            println!("jian check: {} — OK, no diagnostics", path);
        }
        return;
    }
    if warnings.is_empty() && projection_warnings.is_empty() {
        return;
    }
    // Warnings and errors are always printed; `--quiet` only silences
    // the success-line noise floor so scripts using `check` as a
    // gating step still see the actionable output on a non-zero exit.
    let total = warnings.len() + projection_warnings.len();
    println!(
        "jian check: {} — {} diagnostic{}",
        path,
        total,
        if total == 1 { "" } else { "s" }
    );
    let mut buf = String::new();
    render_warnings(&mut buf, source, path, warnings, Style::auto());
    for warning in projection_warnings {
        let (severity, message) = render_projection_warning(warning);
        push_diagnostic(
            &mut buf,
            source,
            path,
            severity,
            &message,
            Some(Span::NONE),
            Style::auto(),
        );
    }
    print!("{}", buf);
}

fn print_json(
    semantic: &[ValidationDiagnostic],
    warnings: &[LoadWarning],
    projection_warnings: &[ProjectionWarning],
) {
    for diagnostic in semantic {
        let severity = match diagnostic.severity {
            ValidationSeverity::Error => "error",
            ValidationSeverity::Warning => "warning",
        };
        let mut detail = serde_json::Map::new();
        detail.insert("code".into(), serde_json::json!(diagnostic.code));
        detail.insert("path".into(), serde_json::json!(diagnostic.path));
        detail.insert("message".into(), serde_json::json!(diagnostic.message));
        if let Some(node_id) = diagnostic.node_id.as_deref() {
            detail.insert("node_id".into(), serde_json::json!(node_id));
        }
        if let Some(action) = diagnostic.action.as_deref() {
            detail.insert("action".into(), serde_json::json!(action));
        }
        if let Some(field) = diagnostic.field.as_deref() {
            detail.insert("field".into(), serde_json::json!(field));
        }
        let line = serde_json::json!({
            "severity": severity,
            "kind": "semantic",
            "detail": serde_json::Value::Object(detail),
        });
        println!("{line}");
    }
    for w in warnings {
        let (kind, detail) = warning_tuple(w);
        let line = serde_json::json!({
            "severity": "warning",
            "kind": kind,
            "detail": detail,
        });
        println!("{line}");
    }
    for warning in projection_warnings {
        let (kind, detail) = projection_warning_tuple(warning);
        let line = serde_json::json!({
            "severity": "warning",
            "kind": kind,
            "detail": detail,
        });
        println!("{line}");
    }
}

fn warning_tuple(w: &LoadWarning) -> (&'static str, serde_json::Value) {
    match w {
        LoadWarning::UnknownField { path, field } => (
            "unknown_field",
            serde_json::json!({ "path": path, "field": field }),
        ),
        LoadWarning::FutureFormatVersion {
            found,
            supported_max,
        } => (
            "future_format_version",
            serde_json::json!({ "found": found, "supported_max": supported_max }),
        ),
        LoadWarning::ResponsiveBelowMinor { declared } => (
            "responsive_below_minor",
            serde_json::json!({ "declared": declared, "required": "1.2" }),
        ),
        LoadWarning::LogicModulesSkipped { reason } => (
            "logic_modules_skipped",
            serde_json::json!({ "reason": reason }),
        ),
        LoadWarning::InvalidExpression { path, expr, reason } => (
            "invalid_expression",
            serde_json::json!({ "path": path, "expr": expr, "reason": reason }),
        ),
        LoadWarning::LegacyRolePromoted {
            path,
            from_role,
            to,
        } => (
            "legacy_role_promoted",
            serde_json::json!({ "path": path, "from_role": from_role, "to": to }),
        ),
        LoadWarning::ViewportWrite { path } => (
            "viewport_write",
            serde_json::json!({ "path": path, "message": "$viewport is read-only" }),
        ),
    }
}

fn projection_warning_tuple(warning: &ProjectionWarning) -> (&'static str, serde_json::Value) {
    match warning {
        ProjectionWarning::MarkerIgnored { node_id, reason } => (
            "marker_ignored",
            serde_json::json!({ "nodeId": node_id, "reason": reason }),
        ),
        ProjectionWarning::DuplicatePath { path, node_id } => (
            "duplicate_path",
            serde_json::json!({ "path": path, "nodeId": node_id }),
        ),
        ProjectionWarning::NoEntryScreen { fallback_node_id } => (
            "no_entry_screen",
            serde_json::json!({ "fallbackNodeId": fallback_node_id }),
        ),
        ProjectionWarning::AuthoredRoutesIgnored => (
            "authored_routes_ignored",
            serde_json::json!({ "message": warning.to_string() }),
        ),
        ProjectionWarning::InvalidRangeStripped { node_id } => (
            "invalid_range_stripped",
            serde_json::json!({ "nodeId": node_id }),
        ),
        ProjectionWarning::DuplicateDefault { path, node_id } => (
            "duplicate_default",
            serde_json::json!({ "path": path, "nodeId": node_id }),
        ),
        ProjectionWarning::PromotedDefault { path, page_id } => (
            "promoted_default",
            serde_json::json!({ "path": path, "pageId": page_id }),
        ),
        ProjectionWarning::InteriorOverlap {
            path,
            first,
            second,
        } => (
            "interior_overlap",
            serde_json::json!({ "path": path, "first": first, "second": second }),
        ),
        ProjectionWarning::BreakpointWithoutScreen { node_id } => (
            "breakpoint_without_screen",
            serde_json::json!({ "nodeId": node_id }),
        ),
        ProjectionWarning::PageIdRekeyed { from, to } => (
            "page_id_rekeyed",
            serde_json::json!({ "from": from, "to": to }),
        ),
    }
}
