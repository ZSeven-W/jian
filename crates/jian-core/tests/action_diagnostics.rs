//! Structured, sanitized action diagnostics for desktop hosts.

use async_trait::async_trait;
use jian_core::action::services::{ServiceError, StorageBackend};
use jian_core::action::{ActionDiagnostic, DiagnosticSeverity, PreviewActionPolicy};
use jian_core::geometry::point;
use jian_core::gesture::PointerPhase;
use jian_core::Runtime;
use serde_json::Value;
use std::rc::Rc;

const SENSITIVE: &str = "SENSITIVE_MARKER_7f3a91";

struct FailingStorage {
    message: String,
}

#[async_trait(?Send)]
impl StorageBackend for FailingStorage {
    async fn get(&self, _: &str) -> Result<Option<Value>, ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn set(&self, _: &str, _: Value) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn delete(&self, _: &str) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
}

fn doc(action: &str, capabilities: &str) -> String {
    format!(
        r#"{{
          "version":"1.2","formatVersion":"1.2","id":"diag.demo",
          "app":{{"id":"diag.demo","name":"Diag","version":"1.0","capabilities":{capabilities}}},
          "children":[
            {{"type":"rectangle","id":"save","x":0,"y":0,"width":100,"height":40,
              "events":{{"onTap":[{action}]}}}}
          ]
        }}"#
    )
}

fn runtime_for(src: &str) -> Runtime {
    runtime_for_with(src, Runtime::enable_action_reporting)
}

fn runtime_for_with(src: &str, enable: impl FnOnce(&mut Runtime)) -> Runtime {
    let schema: jian_ops_schema::document::PenDocument = serde_json::from_str(src).unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    enable(&mut rt);
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    rt
}

fn tap_save(rt: &mut Runtime) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
            1,
            phase,
            point(10.0, 10.0),
        ));
    }
    rt.pump(100);
}

#[test]
fn service_failure_and_unauthorized_are_distinct_and_sanitized() {
    let action = r#"{"storage_set":{"answer":"42"}}"#;

    let mut failed = runtime_for(&doc(action, r#"["storage"]"#));
    failed.storage = Rc::new(FailingStorage {
        message: format!("backend failure {SENSITIVE}"),
    });
    tap_save(&mut failed);
    let diagnostics: Vec<ActionDiagnostic> = failed.take_action_diagnostics();
    let failure = diagnostics
        .iter()
        .find(|d| d.severity == DiagnosticSeverity::Error)
        .expect("service failure must be reported");
    assert_eq!(failure.code, "io_failure");
    assert_eq!(failure.action, Some("storage_set"));
    assert_eq!(failure.node_id.as_deref(), Some("save"));
    assert_eq!(failure.handler.as_deref(), Some("onTap"));
    assert!(!failure.reason.contains(SENSITIVE));
    assert!(!format!("{failure:?}").contains(SENSITIVE));

    let mut denied = runtime_for(&doc(action, r#"[]"#));
    tap_save(&mut denied);
    let denied_diags = denied.take_action_diagnostics();
    let denied_diag = denied_diags
        .iter()
        .find(|d| d.severity == DiagnosticSeverity::Error)
        .expect("unauthorized action must be reported");
    assert_eq!(denied_diag.code, "capability_denied");
    assert_ne!(denied_diag.code, failure.code);
    assert_eq!(denied_diag.action, Some("storage_set"));
    assert_eq!(denied_diag.node_id.as_deref(), Some("save"));
}

#[test]
fn policy_rejection_is_structured_and_siblings_still_run() {
    let action = r#"{"notify":{"title":"'blocked'"}}"#;
    let src = doc(action, r#"["notifications"]"#);
    let mut rt = runtime_for(&src);
    let policy: Rc<dyn jian_core::action::policy::ActionPolicy> =
        Rc::new(PreviewActionPolicy::policy());
    rt.set_policy(Some(policy));
    tap_save(&mut rt);
    let diagnostics = rt.take_action_diagnostics();
    let rejected = diagnostics
        .iter()
        .find(|d| d.code == "policy_rejected")
        .expect("policy rejection must be structured");
    assert_eq!(rejected.severity, DiagnosticSeverity::Warning);
    assert_eq!(rejected.action, Some("notify"));
    assert_eq!(rejected.node_id.as_deref(), Some("save"));
}

#[test]
fn platform_warning_does_not_echo_action_body() {
    let action = format!(r#"{{"share":{{"text":"{SENSITIVE}"}}}}"#);
    let src = doc(&action, r#"["network"]"#);
    let mut rt = runtime_for(&src);
    tap_save(&mut rt);
    let diagnostics = rt.take_action_diagnostics();
    let warning = diagnostics
        .iter()
        .find(|d| d.severity == DiagnosticSeverity::Warning)
        .expect("unsupported platform stub must remain visible");
    assert_eq!(warning.code, "unsupported");
    assert_eq!(warning.action, Some("share"));
    assert!(!format!("{warning:?}").contains(SENSITIVE));
    // The raw warning path must also be sanitized for external consumers.
    let outcomes = rt.take_action_outcomes();
    assert!(!outcomes.is_empty());
    assert!(outcomes
        .iter()
        .flat_map(|o| o.outcome.warnings.iter())
        .all(|w| !w.message.contains(SENSITIVE)));
}

#[test]
fn structured_only_reporting_never_retains_raw_outcomes_after_long_failure_streak() {
    let action = r#"{"storage_set":{"answer":"42"}}"#;
    let mut rt = runtime_for_with(&doc(action, r#"["storage"]"#), |rt| {
        rt.enable_structured_action_diagnostics();
    });
    rt.storage = Rc::new(FailingStorage {
        message: format!("backend failure {SENSITIVE}"),
    });
    for _ in 0..400 {
        tap_save(&mut rt);
        let diagnostics = rt.take_action_diagnostics();
        assert!(!diagnostics.is_empty(), "failure stays visible");
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !format!("{diagnostic:?}").contains(SENSITIVE)),
            "structured diagnostics must not leak backend payloads"
        );
        assert!(
            rt.take_action_outcomes().is_empty(),
            "structured-only hosts must not accumulate raw outcomes"
        );
    }
    assert!(
        rt.take_action_outcomes().is_empty(),
        "raw outcomes remain empty after the failure streak"
    );
}

#[test]
fn subscribed_raw_outcomes_are_bounded_and_drainable() {
    let action = r#"{"storage_set":{"answer":"42"}}"#;
    let mut rt = runtime_for_with(&doc(action, r#"["storage"]"#), |rt| {
        rt.enable_structured_action_diagnostics();
        rt.subscribe_action_outcomes();
    });
    rt.storage = Rc::new(FailingStorage {
        message: format!("backend failure {SENSITIVE}"),
    });
    for _ in 0..400 {
        tap_save(&mut rt);
        assert!(!rt.take_action_diagnostics().is_empty());
    }
    let outcomes = rt.take_action_outcomes();
    assert_eq!(
        outcomes.len(),
        jian_core::runtime::MAX_PENDING_ACTION_OUTCOMES,
        "explicit subscribers retain a bounded window"
    );
    assert!(rt.take_action_outcomes().is_empty(), "drain is exact");
}

#[test]
fn reporting_modes_survive_reload_and_keep_existing_consumers_intact() {
    let action = r#"{"storage_set":{"answer":"42"}}"#;
    let src = doc(action, r#"["storage"]"#);
    let mut rt = runtime_for(&src);
    rt.storage = Rc::new(FailingStorage {
        message: format!("backend failure {SENSITIVE}"),
    });
    tap_save(&mut rt);
    let diagnostics = rt.take_action_diagnostics();
    let first = diagnostics
        .iter()
        .find(|d| d.severity == DiagnosticSeverity::Error)
        .expect("structured failure is reported");
    assert!(!format!("{first:?}").contains(SENSITIVE));
    assert_eq!(
        rt.take_action_outcomes().len(),
        1,
        "legacy reporting keeps raw outcomes for existing hosts"
    );

    rt.load_str_and_relayout(&src).expect("reload succeeds");
    tap_save(&mut rt);
    assert!(!rt.take_action_diagnostics().is_empty());
    assert_eq!(
        rt.take_action_outcomes().len(),
        1,
        "reporting configuration survives a document reload"
    );
}

#[test]
fn successful_action_is_quiet_and_outcomes_stay_available() {
    let action = r#"{"set":{"$app.saved":"true"}}"#;
    let mut rt = runtime_for(&doc(action, r#"[]"#));
    tap_save(&mut rt);
    assert!(rt.take_action_diagnostics().is_empty());
    assert!(rt.take_action_outcomes().is_empty());
    assert_eq!(
        rt.state.app_get("saved").and_then(|v| v.as_bool()),
        Some(true)
    );
}
