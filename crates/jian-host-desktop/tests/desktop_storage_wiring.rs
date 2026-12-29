//! Desktop storage wiring across runtime setup, reload, revoke, regrant.

use futures::executor::block_on;
use jian_core::capability::Capability;
use jian_core::expression::Expression;
use jian_core::Runtime;
use jian_host_desktop::services::{StorageError, StorageMode};
use jian_host_desktop::trust::HostTrustPolicy;
use jian_host_desktop::DesktopHost;
use jian_host_desktop::DesktopStorageSession;
use jian_ops_schema::document::PenDocument;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::rc::Rc;

fn document(responsive: bool, capabilities: &str, app_id: &str, state: Value) -> PenDocument {
    serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id": app_id,
        "responsive": responsive,
        "app":{"id": app_id,"name":"Storage","version":"1","capabilities":json!(caps(capabilities))},
        "state": state,
        "children":[{"type":"rectangle","id":"btn","width":100,"height":40,"events":{"onTap":[]}}]
    }))
    .unwrap()
}

fn caps(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        vec![]
    } else {
        raw.split(',').map(str::to_owned).collect()
    }
}

fn source_file(root: &Path, name: &str) -> std::path::PathBuf {
    let path = root.join(name);
    if !path.exists() {
        fs::write(&path, "{}").unwrap();
    }
    path
}

fn run_set(runtime: &Runtime, list: Value) {
    let reg = jian_core::action::default_registry();
    let registry = reg.borrow();
    let ctx = runtime.make_action_ctx();
    let out = block_on(jian_core::action::execute_list_async(
        &registry, &list, &ctx,
    ));
    assert!(out.result.is_ok(), "{:?}", out.result);
}

fn stored_host(root: &Path) -> DesktopHost {
    let src = source_file(root, "first.op");
    let schema = document(true, "storage", "first", json!({}));
    fs::write(&src, serde_json::to_vec(&schema).unwrap()).unwrap();
    let rt = Runtime::new_from_document_with_viewport(schema, (320., 240.)).unwrap();
    let mut host = DesktopHost::new(rt, "settings");
    host.set_trust_policy(Rc::new(HostTrustPolicy::trusted_local_source([
        Capability::Storage,
    ])));
    let (session, snapshot) =
        DesktopStorageSession::open(StorageMode::Dev, src, "first", Some(root.to_owned())).unwrap();
    host.install_desktop_storage(session, &snapshot);
    run_set(&host.runtime, json!([{"storage_set":{"answer":"42"}}]));
    host
}

#[test]
fn changing_source_cannot_reuse_an_open_partition() {
    let root = tempfile::tempdir().unwrap();
    let mut host = stored_host(root.path());
    let other = root.path().join("other.op");
    for id in ["second", "first"] {
        let schema = document(true, "storage", id, json!({}));
        fs::write(&other, serde_json::to_vec(&schema).unwrap()).unwrap();
        assert!(host.open_file(&other).is_err());
        assert_eq!(host.runtime.state.storage_snapshot()["answer"], json!(42));
        assert_eq!(
            host.runtime
                .document
                .as_ref()
                .unwrap()
                .schema
                .app
                .as_ref()
                .unwrap()
                .id,
            "first"
        );
    }
    host.open_file(root.path().join("first.op")).unwrap();
    assert!(host.desktop_storage_active());
}

#[test]
fn revocation_without_reload_releases_lock_and_invalidates_cached_reads() {
    let root = tempfile::tempdir().unwrap();
    let mut host = stored_host(root.path());
    let policy = host.trust_policy().unwrap();
    host.runtime.request_storage_resync();
    host.runtime.pump(1);
    policy.revoke(Capability::Storage);
    host.runtime.pump(2);
    assert!(!host.desktop_storage_active());
    assert!(host.runtime.state.storage_snapshot().is_empty());
    assert_eq!(host.runtime.state.storage_cache.snapshot(), json!({}));
    let value = Expression::compile("$storage.answer")
        .unwrap()
        .eval(&host.runtime.state, None, None)
        .0;
    assert!(value.is_null());
    let (mut session, snapshot) = DesktopStorageSession::open(
        StorageMode::Dev,
        root.path().join("first.op"),
        "first",
        Some(root.path().to_owned()),
    )
    .unwrap();
    assert_eq!(snapshot.entries["answer"], json!(42));
    session.close_backend();
    policy.authorize([Capability::Storage]);
    host.reload_document(document(true, "storage", "first", json!({})))
        .unwrap();
    assert_eq!(host.runtime.state.storage_snapshot()["answer"], json!(42));
}

#[test]
fn reload_snapshot_does_not_erase_a_later_commit() {
    let root = tempfile::tempdir().unwrap();
    let mut host = stored_host(root.path());
    host.reload_document(document(true, "storage", "first", json!({})))
        .unwrap();
    host.runtime.pump(1);
    let worker = host
        .storage_session
        .as_ref()
        .unwrap()
        .backend
        .clone()
        .unwrap();
    // Ensure the first resync request completed before the later write.
    block_on(worker.read_snapshot()).unwrap();
    run_set(&host.runtime, json!([{"storage_set":{"late":"99"}}]));
    for now in 2..32 {
        host.runtime.pump(now);
        block_on(worker.read_snapshot()).unwrap();
        if host.runtime.debug_action_task_count() == 0 {
            break;
        }
    }
    assert_eq!(host.runtime.debug_action_task_count(), 0);
    let expected = block_on(worker.read_snapshot()).unwrap().entries;
    assert_eq!(expected["late"], json!(99));
    assert_eq!(host.runtime.state.storage_snapshot(), expected);
    assert_eq!(host.runtime.state.storage_cache.snapshot(), json!(expected));
}

#[test]
fn initial_seed_is_visible_before_first_layout_and_persists_across_sessions() {
    let temp = tempfile::tempdir().unwrap();
    let src = source_file(temp.path(), "app.op");
    let doc = document(
        true,
        "storage",
        "app.seed",
        json!({"profile":{"type":{"object":{"name":"string"}},"default":{"name":"Jian"}}}),
    );
    let (session, snapshot) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.seed",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    let rt = Runtime::new_from_document(doc).unwrap();
    let mut host = DesktopHost::new(rt, "Storage");
    host.install_desktop_storage(session, &snapshot);
    run_set(
        &host.runtime,
        json!([{"storage_set": {"profile": "$app.profile"}}]),
    );
    // Nested write to a seeded object works and is committed to disk.
    run_set(
        &host.runtime,
        json!([{"storage_set": {"answer": "42", "nil": "null"}}]),
    );
    let saved_profile = block_on(host.runtime.storage.get("profile")).unwrap();
    assert!(saved_profile.is_some());
    assert_eq!(
        Expression::compile("$storage.answer")
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0,
        json!(42)
    );
    assert_eq!(
        Expression::compile("$storage")
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0,
        json!({"profile": {"name": "Jian"}, "answer": 42, "nil": null})
    );
    drop(host);

    let (session2, snapshot2) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.seed",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    assert_eq!(snapshot2.entries.get("answer"), Some(&json!(42)));
    assert_eq!(snapshot2.entries.get("nil"), Some(&Value::Null));
    let doc2 = document(
        false,
        "storage",
        "app.seed",
        json!({"profile":{"type":{"object":{"name":"string"}},"default":{"name":"Jian"}}}),
    );
    let rt2 = Runtime::new_from_document(doc2).unwrap();
    let mut host2 = DesktopHost::new(rt2, "Storage");
    host2.install_desktop_storage(session2, &snapshot2);
    // First-frame expression evaluation sees saved values before any layout.
    assert_eq!(
        Expression::compile("$storage.answer")
            .unwrap()
            .eval(&host2.runtime.state, None, None)
            .0
             .0,
        json!(42)
    );
    assert_eq!(
        Expression::compile("$storage")
            .unwrap()
            .eval(&host2.runtime.state, None, None)
            .0
             .0,
        json!({"profile": {"name": "Jian"}, "answer": 42, "nil": null})
    );
    assert_eq!(
        host2.runtime.state.storage_snapshot().get("answer"),
        Some(&json!(42))
    );
}

#[test]
fn reload_reuses_backend_rejects_id_switch_revokes_and_regrants() {
    let temp = tempfile::tempdir().unwrap();
    let src = source_file(temp.path(), "app.op");
    let doc = document(true, "storage", "app.reload", json!({}));
    let (session, snapshot) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.reload",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    let rt = Runtime::new_from_document(doc.clone()).unwrap();
    let mut host = DesktopHost::new(rt, "Storage");
    host.install_desktop_storage(session, &snapshot);
    run_set(&host.runtime, json!([{"storage_set": {"answer": "42"}}]));

    // Same id reload reuses the backend and keeps the partition lock.
    host.reload_document(doc.clone()).unwrap();
    assert!(host.desktop_storage_active());
    assert!(matches!(
        DesktopStorageSession::open(
            StorageMode::Player,
            &src,
            "app.reload",
            Some(temp.path().to_path_buf())
        ),
        Err(StorageError::Busy)
    ));
    assert_eq!(
        Expression::compile("$storage.answer")
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0,
        json!(42)
    );

    // Switching app.id hot is rejected and leaves the old service intact.
    let other = document(true, "storage", "app.other", json!({}));
    let error = host.reload_document(other).unwrap_err();
    assert!(error.contains("restart"), "{error}");
    assert_eq!(
        host.runtime
            .document
            .as_ref()
            .and_then(|document| document.schema.app.as_ref())
            .map(|app| app.id.as_str()),
        Some("app.reload")
    );

    // Revoking the capability clears the mirror/cache and releases the lock.
    let revoked = document(true, "", "app.reload", json!({}));
    host.reload_document(revoked).unwrap();
    assert!(!host.desktop_storage_active());
    assert!(host.runtime.state.storage_snapshot().is_empty());
    assert_eq!(host.runtime.state.storage_cache.snapshot(), json!({}));
    let (external, external_snapshot) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.reload",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    assert_eq!(external_snapshot.entries.get("answer"), Some(&json!(42)));
    drop(external);

    // Regrant reloads from disk before the caller rebuilds layout.
    host.reload_document(doc).unwrap();
    assert!(host.desktop_storage_active());
    assert_eq!(
        Expression::compile("$storage.answer")
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0,
        json!(42)
    );
    host.reload_document(document(true, "storage", "app.reload", json!({})))
        .unwrap();
    assert!(host.desktop_storage_active());
}

#[test]
fn failed_reload_keeps_document_overlay_data_service_and_lock() {
    let temp = tempfile::tempdir().unwrap();
    let src = source_file(temp.path(), "app.op");
    let doc = document(true, "storage", "app.reload", json!({}));
    let (session, snapshot) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.reload",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    let rt = Runtime::new_from_document(doc.clone()).unwrap();
    let mut host = DesktopHost::new(rt, "Storage");
    host.install_desktop_storage(session, &snapshot);
    run_set(&host.runtime, json!([{"storage_set": {"answer": "42"}}]));
    let (pending, _) = host.confirm_overlay.present("Delete?", "Sure?");
    assert!(host.confirm_overlay.is_active());

    let error = host
        .reload_document(document(true, "storage", "app.other", json!({})))
        .unwrap_err();
    assert!(error.contains("restart"), "{error}");
    assert!(
        host.confirm_overlay.is_active(),
        "failed reload must keep the pending confirmation"
    );
    assert_eq!(
        host.runtime
            .document
            .as_ref()
            .and_then(|document| document.schema.app.as_ref())
            .map(|app| app.id.as_str()),
        Some("app.reload")
    );
    assert_eq!(
        host.runtime.state.storage_snapshot().get("answer"),
        Some(&json!(42))
    );
    assert!(host.desktop_storage_active());
    assert!(matches!(
        DesktopStorageSession::open(
            StorageMode::Player,
            &src,
            "app.reload",
            Some(temp.path().to_path_buf())
        ),
        Err(StorageError::Busy)
    ));
    run_set(&host.runtime, json!([{"storage_set": {"answer": "43"}}]));
    assert_eq!(
        host.runtime.state.storage_snapshot().get("answer"),
        Some(&json!(43)),
        "storage service stays usable after failed reload"
    );
    drop(pending);
    assert!(!host.confirm_overlay.is_active());
}

#[test]
fn reload_queues_async_boundary_resync_for_latest_committed_snapshot() {
    use jian_core::action::services::StorageBackend;
    let temp = tempfile::tempdir().unwrap();
    let src = source_file(temp.path(), "app.op");
    let doc = document(true, "storage", "app.resync", json!({}));
    let (session, snapshot) = DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "app.resync",
        Some(temp.path().to_path_buf()),
    )
    .unwrap();
    let backend = session.backend.as_ref().unwrap().clone();
    let rt = Runtime::new_from_document(doc.clone()).unwrap();
    let mut host = DesktopHost::new(rt, "Storage");
    host.install_desktop_storage(session, &snapshot);
    run_set(&host.runtime, json!([{"storage_set": {"answer": "1"}}]));
    block_on(backend.set("answer", json!(2))).unwrap();
    assert_eq!(
        host.runtime.state.storage_snapshot().get("answer"),
        Some(&json!(1))
    );
    host.reload_document(doc).unwrap();
    assert_eq!(
        host.runtime.state.storage_snapshot().get("answer"),
        Some(&json!(1)),
        "reload returns without blocking on worker snapshot I/O"
    );
    let started = std::time::Instant::now();
    loop {
        host.runtime.pump(1);
        if host.runtime.state.storage_snapshot().get("answer") == Some(&json!(2)) {
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "FIFO boundary resync did not deliver latest committed snapshot"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        Expression::compile("$storage.answer")
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0,
        json!(2)
    );
}

#[test]
fn missing_app_id_is_rejected_without_creating_a_partition() {
    let temp = tempfile::tempdir().unwrap();
    let src = source_file(temp.path(), "app.op");
    let error = match DesktopStorageSession::open(
        StorageMode::Player,
        &src,
        "  ",
        Some(temp.path().to_path_buf()),
    ) {
        Ok(_) => panic!("blank app id must be rejected"),
        Err(error) => error,
    };
    assert_eq!(error.code(), "storage_invalid_scope");
    assert!(!temp.path().join("Jian").exists());
}
