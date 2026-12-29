//! Desktop diagnostic collection, rate limiting, and redaction.

use async_trait::async_trait;
use jian_core::action::services::{ServiceError, StorageBackend};
use jian_core::geometry::point;
use jian_core::gesture::PointerPhase;
use jian_core::Runtime;
use jian_host_desktop::diagnostics::DesktopDiagnostics;
use serde_json::Value;
use std::rc::Rc;

const SENSITIVE: &str = "DESKTOP_SECRET_MARKER_a41c";

struct FailingStorage;

#[async_trait(?Send)]
impl StorageBackend for FailingStorage {
    async fn get(&self, _: &str) -> Result<Option<Value>, ServiceError> {
        Err(ServiceError(format!("io {SENSITIVE}")))
    }
    async fn set(&self, _: &str, _: Value) -> Result<(), ServiceError> {
        Err(ServiceError(format!("io {SENSITIVE}")))
    }
    async fn delete(&self, _: &str) -> Result<(), ServiceError> {
        Err(ServiceError(format!("io {SENSITIVE}")))
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        Err(ServiceError(format!("io {SENSITIVE}")))
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Err(ServiceError(format!("io {SENSITIVE}")))
    }
}

fn runtime() -> Runtime {
    let src = r#"{
      "version":"1.2","formatVersion":"1.2","id":"desktop.diag",
      "app":{"id":"desktop.diag","name":"Diag","version":"1.0","capabilities":["storage"]},
      "children":[
        {"type":"rectangle","id":"save","x":0,"y":0,"width":100,"height":40,
         "events":{"onTap":[{"storage_set":{"answer":"42"}}]}}
      ]
    }"#;
    let schema: jian_ops_schema::document::PenDocument = serde_json::from_str(src).unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.enable_action_reporting();
    rt.storage = Rc::new(FailingStorage);
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    rt
}

fn tap(rt: &mut Runtime) {
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        rt.dispatch_pointer(jian_core::gesture::PointerEvent::simple(
            2,
            phase,
            point(10.0, 10.0),
        ));
    }
    rt.pump(50);
}

#[test]
fn drains_action_failures_without_leaking_payload_or_consuming_outcomes() {
    let mut rt = runtime();
    tap(&mut rt);
    let mut state = DesktopDiagnostics::new();
    let lines = state.drain(&mut rt, 1000);
    assert!(!lines.is_empty(), "failure must be emitted");
    let joined = lines.join("\n");
    assert!(joined.contains("code=io_failure"), "{joined}");
    assert!(joined.contains("action=storage_set"), "{joined}");
    assert!(joined.contains("node=save"), "{joined}");
    assert!(!joined.contains(SENSITIVE), "{joined}");
    assert_eq!(
        rt.take_action_outcomes().len(),
        1,
        "external outcome consumers keep ownership"
    );
    assert!(
        state.drain(&mut rt, 1010).is_empty(),
        "drained exactly once"
    );
}

#[test]
fn repeated_failure_is_rate_limited_and_recovers_after_window() {
    let mut rt = runtime();
    let mut state = DesktopDiagnostics::new();
    tap(&mut rt);
    let first = state.drain(&mut rt, 1000);
    assert_eq!(first.len(), 1, "{first:?}");
    tap(&mut rt);
    assert!(state.drain(&mut rt, 1100).is_empty());
    tap(&mut rt);
    tap(&mut rt);
    assert!(state.drain(&mut rt, 1500).is_empty());
    tap(&mut rt);
    let later = state.drain(&mut rt, 2100);
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(later[0].contains("suppressed"), "{later:?}");
}

#[test]
fn load_warnings_and_layout_errors_are_consumed_and_redacted() {
    let mut rt = runtime();
    rt.push_load_warning(format!(
        "image `https://example.test/?q={SENSITIVE}`: failed"
    ));
    rt.push_layout_error(format!("layout {SENSITIVE}"));
    let mut state = DesktopDiagnostics::new();
    let lines = state.drain(&mut rt, 1000);
    let joined = lines.join("\n");
    assert!(joined.contains("image_load_failed"), "{joined}");
    assert!(joined.contains("layout_error"), "{joined}");
    assert!(!joined.contains(SENSITIVE), "{joined}");
    assert!(rt.take_load_warnings().is_empty());
    assert!(rt.take_layout_errors().is_empty());
}
