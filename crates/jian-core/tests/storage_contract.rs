//! Core storage contract, mirror consistency, and hydration cache.

use async_trait::async_trait;
use jian_core::action::services::{ServiceError, StorageBackend};
use jian_core::action::{default_registry, execute_list_async};
use jian_core::expression::Expression;
use jian_core::Runtime;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

const MARKER: &str = "STORAGE_SECRET_MARKER_c93e";

#[derive(Default)]
struct MapStorage {
    map: RefCell<BTreeMap<String, Value>>,
    get_calls: Cell<usize>,
    set_calls: Cell<usize>,
    delete_calls: Cell<usize>,
    clear_calls: Cell<usize>,
    fail_set_key: RefCell<Option<String>>,
    fail_clear: Cell<bool>,
    fail_get: RefCell<Option<String>>,
    unconfirmed_set_key: RefCell<Option<String>>,
    unconfirmed_delete_key: RefCell<Option<String>>,
    unconfirmed_clear: Cell<bool>,
}

#[async_trait(?Send)]
impl StorageBackend for MapStorage {
    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError> {
        self.get_calls.set(self.get_calls.get() + 1);
        if self.fail_get.borrow().as_deref() == Some(key) {
            return Err(ServiceError(format!("backend failure {MARKER}")));
        }
        Ok(self.map.borrow().get(key).cloned())
    }
    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError> {
        self.set_calls.set(self.set_calls.get() + 1);
        if self.fail_set_key.borrow().as_deref() == Some(key) {
            return Err(ServiceError(format!("set failure {MARKER}")));
        }
        let unconfirmed = self.unconfirmed_set_key.borrow().as_deref() == Some(key);
        self.map.borrow_mut().insert(key.to_owned(), value);
        if unconfirmed {
            return Err(ServiceError(format!(
                "storage_unconfirmed: replaced {MARKER}"
            )));
        }
        Ok(())
    }
    async fn delete(&self, key: &str) -> Result<(), ServiceError> {
        self.delete_calls.set(self.delete_calls.get() + 1);
        let unconfirmed = self.unconfirmed_delete_key.borrow().as_deref() == Some(key);
        self.map.borrow_mut().remove(key);
        if unconfirmed {
            return Err(ServiceError(format!(
                "storage_unconfirmed: deleted {MARKER}"
            )));
        }
        Ok(())
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        self.clear_calls.set(self.clear_calls.get() + 1);
        if self.fail_clear.get() {
            return Err(ServiceError(format!("clear failure {MARKER}")));
        }
        let unconfirmed = self.unconfirmed_clear.get();
        self.map.borrow_mut().clear();
        if unconfirmed {
            return Err(ServiceError(format!(
                "storage_unconfirmed: cleared {MARKER}"
            )));
        }
        Ok(())
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Ok(self.map.borrow().keys().cloned().collect())
    }
}

struct SlowSlot {
    ready: Option<Result<Option<Value>, ServiceError>>,
    waker: Option<Waker>,
}

struct SlowGetFuture {
    slot: Rc<RefCell<SlowSlot>>,
}

impl Future for SlowGetFuture {
    type Output = Result<Option<Value>, ServiceError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.slot.borrow_mut();
        if let Some(result) = slot.ready.take() {
            Poll::Ready(result)
        } else {
            slot.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Default)]
struct SlowGetStorage {
    map: RefCell<BTreeMap<String, Value>>,
    slots: RefCell<VecDeque<(String, Rc<RefCell<SlowSlot>>)>>,
}

impl SlowGetStorage {
    fn slot(&self, index: usize) -> Rc<RefCell<SlowSlot>> {
        self.slots.borrow()[index].1.clone()
    }
    fn complete(&self, index: usize, value: Option<Value>) {
        let slot = self.slot(index);
        let waker = {
            let mut slot = slot.borrow_mut();
            slot.ready = Some(Ok(value));
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[async_trait(?Send)]
impl StorageBackend for SlowGetStorage {
    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError> {
        let slot = Rc::new(RefCell::new(SlowSlot {
            ready: None,
            waker: None,
        }));
        self.slots
            .borrow_mut()
            .push_back((key.to_owned(), slot.clone()));
        SlowGetFuture { slot }.await
    }
    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError> {
        self.map.borrow_mut().insert(key.to_owned(), value);
        Ok(())
    }
    async fn delete(&self, key: &str) -> Result<(), ServiceError> {
        self.map.borrow_mut().remove(key);
        Ok(())
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        self.map.borrow_mut().clear();
        Ok(())
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Ok(self.map.borrow().keys().cloned().collect())
    }
}

fn document(responsive: bool, capabilities: &str) -> String {
    format!(
        r#"{{
          "version":"1.2","formatVersion":"1.2","id":"store.demo","responsive":{responsive},
          "app":{{"id":"store.demo","name":"Store","version":"1.0","capabilities":{capabilities}}},
          "state":{{"saved":{{"type":"bool","default":false}},"err":{{"type":"int","default":0}}}},
          "children":[
            {{"type":"rectangle","id":"save","x":0,"y":0,"width":100,"height":40,
              "events":{{"onTap":[]}}}}
          ]
        }}"#
    )
}

fn runtime(responsive: bool, capabilities: &str) -> Runtime {
    let schema: jian_ops_schema::document::PenDocument =
        serde_json::from_str(&document(responsive, capabilities)).unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    rt
}

fn run_action(rt: &Runtime, list: Value) -> jian_core::action::ExecOutcome {
    let reg = default_registry();
    let registry = reg.borrow();
    let ctx = rt.make_action_ctx();
    futures::executor::block_on(execute_list_async(&registry, &list, &ctx))
}

fn eval(rt: &Runtime, source: &str) -> Value {
    Expression::compile(source)
        .unwrap()
        .eval(&rt.state, None, None)
        .0
         .0
}

#[test]
fn null_backend_rejects_all_operations_and_blocks_success_chain() {
    use jian_core::action::services::{NullStorageBackend, StorageBackend};
    let backend = NullStorageBackend;
    assert!(futures::executor::block_on(backend.get("k")).is_err());
    assert!(futures::executor::block_on(backend.set("k", json!(1))).is_err());
    assert!(futures::executor::block_on(backend.delete("k")).is_err());
    assert!(futures::executor::block_on(backend.clear()).is_err());
    assert!(futures::executor::block_on(backend.keys()).is_err());
    let error = futures::executor::block_on(backend.get("k")).unwrap_err();
    assert!(error.to_string().contains("storage_unavailable"), "{error}");

    let rt = runtime(true, r#"["storage"]"#);
    let outcome = run_action(
        &rt,
        json!([
            {"storage_set": {"answer": "42"}},
            {"set": {"$app.saved": "true"}}
        ]),
    );
    assert!(outcome.result.is_err());
    assert_eq!(
        rt.state.app_get("saved").and_then(|v| v.as_bool()),
        Some(false),
        "failed storage operation must block the success chain"
    );
    assert!(rt.state.storage_snapshot().is_empty());
}

#[test]
fn hydration_mirrors_null_missing_and_consistent_snapshots() {
    let backend = Rc::new(MapStorage::default());
    backend
        .map
        .borrow_mut()
        .insert("answer".into(), Value::Null);
    backend
        .map
        .borrow_mut()
        .insert("theme".into(), json!("dark"));
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();

    assert!(eval(&rt, "$storage.answer").is_null());
    assert!(eval(&rt, "$storage.missing").is_null());
    rt.pump(1);
    assert_eq!(backend.get_calls.get(), 2);
    let state_snapshot = rt.state.storage_snapshot();
    assert!(state_snapshot.contains_key("answer"), "null is present");
    assert_eq!(state_snapshot.get("answer"), Some(&Value::Null));
    assert!(!state_snapshot.contains_key("missing"));
    assert_eq!(
        rt.state.storage_cache.snapshot(),
        Value::Object(state_snapshot.clone().into_iter().collect())
    );
    assert!(rt.state.storage_cache.is_missing("missing"));

    // Known missing keys do not hit the disk again.
    assert!(eval(&rt, "$storage.missing").is_null());
    rt.pump(2);
    assert_eq!(backend.get_calls.get(), 2);

    // Hydrated values and bare $storage agree too.
    assert!(eval(&rt, "$storage.theme").is_null());
    rt.pump(3);
    assert_eq!(eval(&rt, "$storage.theme"), json!("dark"));
    assert_eq!(
        eval(&rt, "$storage"),
        json!({"answer": null, "theme": "dark"})
    );
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([
            ("answer".to_owned(), Value::Null),
            ("theme".to_owned(), json!("dark"))
        ])
    );
}

#[test]
fn actions_keep_backend_state_and_cache_in_sync() {
    let backend = Rc::new(MapStorage::default());
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();

    let out = run_action(
        &rt,
        json!([{"storage_set": {"answer": "42", "nil": "null"}}]),
    );
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(backend.map.borrow().get("answer"), Some(&json!(42)));
    assert_eq!(backend.map.borrow().get("nil"), Some(&Value::Null));
    assert_eq!(eval(&rt, "$storage.answer"), json!(42));
    assert_eq!(eval(&rt, "$storage.nil"), Value::Null);
    let expected = BTreeMap::from([
        ("answer".to_owned(), json!(42)),
        ("nil".to_owned(), Value::Null),
    ]);
    assert_eq!(rt.state.storage_snapshot(), expected);
    assert_eq!(
        rt.state.storage_cache.snapshot(),
        json!({"answer": 42, "nil": null})
    );

    let out = run_action(&rt, json!([{"storage_clear": {"key": "answer"}}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert!(backend.map.borrow().get("answer").is_none());
    assert!(eval(&rt, "$storage.answer").is_null());
    assert_eq!(rt.state.storage_snapshot().len(), 1);
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"nil": null}));
    assert!(rt.state.storage_cache.is_missing("answer"));
    let calls = backend.delete_calls.get();
    assert!(
        run_action(&rt, json!([{"storage_clear": {"key": "answer"}}]))
            .result
            .is_ok()
    );
    assert_eq!(
        backend.delete_calls.get(),
        calls + 1,
        "delete is idempotent"
    );

    let out = run_action(&rt, json!([{"storage_wipe": {}}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert!(backend.map.borrow().is_empty());
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
    assert!(eval(&rt, "$storage").is_object());
    assert_eq!(eval(&rt, "$storage.answer"), Value::Null);
}

#[test]
fn sequential_set_failure_preserves_prior_and_skips_later() {
    let backend = Rc::new(MapStorage::default());
    *backend.fail_set_key.borrow_mut() = Some("b".into());
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();
    let out = run_action(
        &rt,
        json!([
            {"storage_set": {"a": "1", "b": "2", "c": "3"}},
            {"set": {"$app.saved": "true"}}
        ]),
    );
    assert!(out.result.is_err());
    assert_eq!(backend.map.borrow().get("a"), Some(&json!(1)));
    assert!(backend.map.borrow().get("b").is_none());
    assert!(backend.map.borrow().get("c").is_none());
    assert_eq!(backend.set_calls.get(), 2);
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([("a".to_owned(), json!(1))])
    );
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"a": 1}));
    assert_eq!(
        rt.state.app_get("saved").and_then(|v| v.as_bool()),
        Some(false)
    );
}

#[test]
fn wipe_failure_preserves_state_and_runs_on_error_once() {
    let backend = Rc::new(MapStorage::default());
    backend.map.borrow_mut().insert("keep".into(), json!(7));
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();
    assert!(run_action(&rt, json!([{"storage_set": {"added": "1"}}]))
        .result
        .is_ok());
    backend.fail_clear.set(true);

    let out = run_action(
        &rt,
        json!([{"storage_wipe": {"on_error": [
            {"set": {"$app.err": "$app.err + 1"}}
        ]}}]),
    );
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(rt.state.app_get("err").and_then(|v| v.as_i64()), Some(1));
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([("added".to_owned(), json!(1))])
    );
    assert_eq!(backend.map.borrow().len(), 2);
    assert!(
        !out.warnings.is_empty(),
        "handled wipe failure must stay visible"
    );

    let out = run_action(&rt, json!([{"storage_wipe": {}}]));
    assert!(out.result.is_err());
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([("added".to_owned(), json!(1))])
    );
    assert_eq!(backend.map.borrow().len(), 2);
}

#[test]
fn normal_document_full_mirror_is_opt_in_and_consistent_when_enabled() {
    let backend = Rc::new(MapStorage::default());
    let mut rt = runtime(false, r#"["storage"]"#);
    rt.storage = backend.clone();

    let out = run_action(&rt, json!([{"storage_set": {"answer": "42"}}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(backend.map.borrow().get("answer"), Some(&json!(42)));
    assert!(
        rt.state.storage_snapshot().is_empty(),
        "legacy non-responsive hosts keep the old no-mirror behavior by default"
    );
    assert!(eval(&rt, "$storage.answer").is_null());

    rt.set_full_storage_mirror(true);
    let out = run_action(
        &rt,
        json!([{"storage_set": {"answer": "42", "obj": "null"}}]),
    );
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(eval(&rt, "$storage.answer"), json!(42));
    assert_eq!(rt.state.storage_snapshot().len(), 2);
    assert_eq!(
        rt.state.storage_cache.snapshot(),
        json!({"answer": 42, "obj": null})
    );
    assert!(
        run_action(&rt, json!([{"storage_clear": {"key": "answer"}}]))
            .result
            .is_ok()
    );
    assert!(eval(&rt, "$storage.answer").is_null());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"obj": null}));
    assert!(run_action(&rt, json!([{"storage_wipe": {}}]))
        .result
        .is_ok());
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
}

#[test]
fn permission_denial_blocks_io_and_revocation_clears_mirror_until_regranted() {
    let backend = Rc::new(MapStorage::default());
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();
    assert!(run_action(&rt, json!([{"storage_set": {"answer": "42"}}]))
        .result
        .is_ok());
    assert!(run_action(&rt, json!([{"storage_wipe": {}}]))
        .result
        .is_ok());
    assert!(run_action(&rt, json!([{"storage_set": {"answer": "42"}}]))
        .result
        .is_ok());

    // Reload without the storage capability revokes the mirror.
    let revoked: jian_ops_schema::document::PenDocument =
        serde_json::from_str(&document(true, "[]")).unwrap();
    rt.replace_document(revoked).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
    let get_before = backend.get_calls.get();
    let set_before = backend.set_calls.get();
    let delete_before = backend.delete_calls.get();
    let clear_before = backend.clear_calls.get();

    assert!(run_action(&rt, json!([{"storage_set": {"answer": "99"}}]))
        .result
        .is_err());
    assert!(
        run_action(&rt, json!([{"storage_clear": {"key": "answer"}}]))
            .result
            .is_err()
    );
    assert!(run_action(&rt, json!([{"storage_wipe": {}}]))
        .result
        .is_err());
    assert!(eval(&rt, "$storage.answer").is_null());
    rt.pump(10);
    assert_eq!(backend.get_calls.get(), get_before);
    assert_eq!(backend.set_calls.get(), set_before);
    assert_eq!(backend.delete_calls.get(), delete_before);
    assert_eq!(backend.clear_calls.get(), clear_before);

    // Regrant + reload restores reading from the real backend.
    let regranted: jian_ops_schema::document::PenDocument =
        serde_json::from_str(&document(true, r#"["storage"]"#)).unwrap();
    rt.replace_document(regranted).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    assert!(eval(&rt, "$storage.answer").is_null());
    rt.pump(20);
    assert_eq!(backend.get_calls.get(), get_before + 1);
    assert_eq!(eval(&rt, "$storage.answer"), json!(42));
}

#[test]
fn slow_reads_cannot_resurrect_after_delete_clear_or_recreate() {
    let backend = Rc::new(SlowGetStorage::default());
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();

    // Clear while a read is in flight.
    assert!(eval(&rt, "$storage.k").is_null());
    rt.pump(1);
    assert!(run_action(&rt, json!([{"storage_clear": {"key": "k"}}]))
        .result
        .is_ok());
    backend.complete(0, Some(json!("stale")));
    rt.pump(2);
    assert!(eval(&rt, "$storage.k").is_null());
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));

    // Wipe while a read is in flight.
    assert!(eval(&rt, "$storage.j").is_null());
    rt.pump(3);
    assert!(run_action(&rt, json!([{"storage_wipe": {}}]))
        .result
        .is_ok());
    backend.complete(1, Some(json!("stale-j")));
    rt.pump(4);
    assert!(eval(&rt, "$storage.j").is_null());
    assert!(rt.state.storage_snapshot().is_empty());

    // Recreate with a new value while the old read is still in flight.
    assert!(eval(&rt, "$storage.m").is_null());
    rt.pump(5);
    assert!(run_action(&rt, json!([{"storage_set": {"m": "'fresh'"}}]))
        .result
        .is_ok());
    backend.complete(2, Some(json!("stale-m")));
    rt.pump(6);
    assert_eq!(eval(&rt, "$storage.m"), json!("fresh"));
    assert_eq!(rt.state.storage_snapshot().get("m"), Some(&json!("fresh")));
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"m": "fresh"}));
}

#[test]
fn failed_read_is_reported_once_redacted_and_recovers_on_retry() {
    let backend = Rc::new(MapStorage::default());
    *backend.fail_get.borrow_mut() = Some("bad".into());
    let mut rt = runtime(true, r#"["storage"]"#);
    rt.storage = backend.clone();

    assert!(eval(&rt, "$storage.bad").is_null());
    rt.pump(1);
    assert_eq!(backend.get_calls.get(), 1);
    assert!(rt.state.storage_cache.is_failed("bad"));
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
    let warnings = rt.take_load_warnings();
    assert_eq!(
        warnings
            .iter()
            .filter(|w| w.contains("storage read failed"))
            .count(),
        1,
        "{warnings:?}"
    );
    assert!(warnings.iter().all(|w| !w.contains(MARKER)), "{warnings:?}");

    // Failed keys are not retried once per frame.
    assert!(eval(&rt, "$storage.bad").is_null());
    rt.pump(2);
    rt.pump(3);
    assert_eq!(backend.get_calls.get(), 1);
    assert!(rt.take_load_warnings().is_empty());

    // Explicit retry clears the failed state and reads again.
    *backend.fail_get.borrow_mut() = None;
    backend.map.borrow_mut().insert("bad".into(), json!("ok"));
    rt.state.retry_storage_key("bad");
    assert!(eval(&rt, "$storage.bad").is_null());
    rt.pump(4);
    assert_eq!(backend.get_calls.get(), 2);
    assert_eq!(eval(&rt, "$storage.bad"), json!("ok"));
    assert_eq!(rt.state.storage_snapshot().get("bad"), Some(&json!("ok")));
}

#[test]
fn unconfirmed_set_reconciles_state_cache_bindings_and_reports_sanitized_code() {
    let backend = Rc::new(MapStorage::default());
    *backend.unconfirmed_set_key.borrow_mut() = Some("theme".into());
    let mut rt = runtime(true, r#"["storage"]"#);
    let storage: Rc<dyn StorageBackend> = backend.clone();
    rt.storage = storage;
    let outcome = run_action(&rt, json!([{"storage_set": {"theme": "'dark'"}}]));
    let error = outcome.result.unwrap_err().to_string();
    assert!(error.contains("storage_unconfirmed"), "{error}");
    assert_eq!(
        rt.state.storage_snapshot().get("theme"),
        Some(&json!("dark")),
        "committed disk state must be mirrored after unconfirmed durability"
    );
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"theme": "dark"}));
    assert_eq!(eval(&rt, "$storage.theme"), json!("dark"));
    assert_eq!(eval(&rt, "$storage"), json!({"theme": "dark"}));
    assert_eq!(
        backend.map.borrow().get("theme"),
        Some(&json!("dark")),
        "the backend already committed the value before reporting unconfirmed"
    );

    let diagnostic = jian_core::action::diagnostics::error_diagnostic_from_context(
        &jian_core::action::ActionError::Custom(format!(
            "storage_set: storage_unconfirmed: {MARKER}"
        )),
        None,
        None,
    );
    assert_eq!(diagnostic.code, "storage_unconfirmed");
    assert!(!diagnostic.reason.contains(MARKER));
    assert!(!format!("{diagnostic:?}").contains(MARKER));
}

#[test]
fn unconfirmed_delete_and_wipe_reconcile_without_reporting_rollback() {
    let backend = Rc::new(MapStorage::default());
    {
        let mut map = backend.map.borrow_mut();
        map.insert("theme".into(), json!("dark"));
        map.insert("other".into(), json!(1));
    }
    *backend.unconfirmed_delete_key.borrow_mut() = Some("theme".into());
    let mut rt = runtime(true, r#"["storage"]"#);
    let storage: Rc<dyn StorageBackend> = backend.clone();
    rt.storage = storage;
    rt.state.replace_storage(&BTreeMap::from([
        ("theme".to_owned(), json!("dark")),
        ("other".to_owned(), json!(1)),
    ]));

    let outcome = run_action(&rt, json!([{"storage_clear": {"key": "theme"}}]));
    let error = outcome.result.unwrap_err().to_string();
    assert!(error.contains("storage_unconfirmed"), "{error}");
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([("other".to_owned(), json!(1))])
    );
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"other": 1}));
    assert_eq!(eval(&rt, "$storage.theme"), Value::Null);
    assert_eq!(eval(&rt, "$storage.other"), json!(1));

    backend.unconfirmed_clear.set(true);
    let outcome = run_action(&rt, json!([{"storage_wipe": {}}]));
    let error = outcome.result.unwrap_err().to_string();
    assert!(error.contains("storage_unconfirmed"), "{error}");
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
    assert_eq!(eval(&rt, "$storage"), json!({}));

    let backend2 = Rc::new(MapStorage::default());
    backend2.map.borrow_mut().insert("gone".into(), json!(1));
    backend2.unconfirmed_clear.set(true);
    let mut rt2 = runtime(true, r#"["storage"]"#);
    let storage2: Rc<dyn StorageBackend> = backend2.clone();
    rt2.storage = storage2;
    rt2.state
        .replace_storage(&BTreeMap::from([("gone".to_owned(), json!(1))]));
    let outcome = run_action(
        &rt2,
        json!([{"storage_wipe": {"on_error": [{"set": {"$app.saved": "true"}}]}}]),
    );
    assert!(outcome.result.is_ok(), "on_error handles the failure");
    assert_eq!(
        rt2.state.app_get("saved").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert!(rt2.state.storage_snapshot().is_empty());
    assert!(outcome
        .warnings
        .iter()
        .any(|warning| warning.message.contains("backend clear failed")));
}

#[test]
fn request_storage_resync_reads_backend_into_mirror_and_cache() {
    let backend = Rc::new(MapStorage::default());
    backend.map.borrow_mut().insert("fresh".into(), json!(7));
    let mut rt = runtime(true, r#"["storage"]"#);
    let storage: Rc<dyn StorageBackend> = backend.clone();
    rt.storage = storage;
    rt.request_storage_resync();
    rt.pump(1);
    rt.pump(2);
    assert_eq!(rt.state.storage_snapshot().get("fresh"), Some(&json!(7)));
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"fresh": 7}));
    assert_eq!(eval(&rt, "$storage.fresh"), json!(7));

    let backend2 = Rc::new(MapStorage::default());
    backend2.map.borrow_mut().insert("cached".into(), json!(9));
    let mut plain = runtime(false, r#"["storage"]"#);
    let storage2: Rc<dyn StorageBackend> = backend2.clone();
    plain.storage = storage2;
    plain.request_storage_resync();
    plain.pump(1);
    plain.pump(2);
    assert!(plain.state.storage_snapshot().is_empty());
    assert_eq!(plain.state.storage_cache.snapshot(), json!({"cached": 9}));
    assert!(
        eval(&plain, "$storage.cached").is_null(),
        "non-mirror hosts keep cache-only resync semantics"
    );
}

#[test]
fn snapshot_replacement_removes_stale_keys_and_read_registers_dependency() {
    let rt = runtime(true, r#"["storage"]"#);
    {
        let _guard = jian_core::signal::tracker::TrackerGuard::push(77);
        assert!(eval(&rt, "$storage.missing").is_null());
    }
    assert!(
        rt.state.storage_cache.scope_version.subscriber_count() >= 1,
        "missing-key read must register a dependency so first-frame null refreshes"
    );
    let version = rt.state.storage_cache.scope_version.version();
    rt.state.storage_set("a", json!(1));
    rt.state.storage_set("b", json!(2));
    assert!(rt.state.storage_cache.scope_version.version() > version);

    rt.state
        .replace_storage(&BTreeMap::from([("a".to_owned(), json!(10))]));
    assert_eq!(
        rt.state.storage_snapshot(),
        BTreeMap::from([("a".to_owned(), json!(10))])
    );
    assert_eq!(rt.state.storage_cache.snapshot(), json!({"a": 10}));
    assert!(eval(&rt, "$storage.b").is_null());
    assert!(rt.state.storage_cache.is_missing("b"));

    rt.state.replace_storage(&BTreeMap::new());
    assert!(rt.state.storage_snapshot().is_empty());
    assert_eq!(rt.state.storage_cache.snapshot(), json!({}));
}
