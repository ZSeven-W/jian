//! Durable application-scoped desktop storage backend.

use futures::executor::block_on;
use jian_core::action::services::StorageBackend;
use jian_host_desktop::services::storage_persistent::{
    PersistentStorage, PersistentStorageOptions, StorageError, StorageFaults, StorageLimits,
    StorageMode, StorageScope,
};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn temp_root() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn source_file(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    if !path.exists() {
        fs::write(&path, "{}").unwrap();
    }
    path
}

fn options(
    root: &Path,
    mode: StorageMode,
    source: &Path,
    app_id: &str,
    faults: StorageFaults,
    limits: StorageLimits,
) -> PersistentStorageOptions {
    PersistentStorageOptions {
        root: root.to_path_buf(),
        scope: StorageScope::new(mode, source, app_id).expect("valid scope"),
        limits,
        faults,
        queue_capacity: 16,
    }
}

fn open_default(root: &Path, source: &Path, app_id: &str) -> (Arc<PersistentStorage>, PathBuf) {
    let opts = options(
        root,
        StorageMode::Player,
        source,
        app_id,
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let (storage, _snapshot) = PersistentStorage::open(opts).expect("open storage");
    let dir = storage.partition_dir().to_path_buf();
    (storage, dir)
}

fn snapshot_bytes(dir: &Path) -> Vec<u8> {
    fs::read(dir.join("snapshot.json")).unwrap_or_default()
}

fn temp_files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp"))
        .collect()
}

#[test]
fn null_is_distinct_from_missing_and_delete_is_idempotent() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, _dir) = open_default(root.path(), &src, "app.null");
    block_on(async {
        assert_eq!(storage.get("missing").await.unwrap(), None);
        storage.set("answer", json!(null)).await.unwrap();
        assert_eq!(storage.get("answer").await.unwrap(), Some(json!(null)));
        assert_eq!(storage.keys().await.unwrap(), vec!["answer".to_owned()]);
        storage.delete("missing").await.unwrap();
        storage.delete("answer").await.unwrap();
        storage.delete("answer").await.unwrap();
        assert_eq!(storage.get("answer").await.unwrap(), None);
        assert!(storage.keys().await.unwrap().is_empty());
    });
}

#[test]
fn values_survive_reopen_with_exact_types() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, dir) = open_default(root.path(), &src, "app.values");
    block_on(async {
        storage.set("number", json!(42)).await.unwrap();
        storage.set("chinese", json!("设置")).await.unwrap();
        storage.set("emoji", json!("🙂")).await.unwrap();
        storage
            .set("object", json!({"nested": {"flag": true}}))
            .await
            .unwrap();
        storage.set("array", json!([1, "two", null])).await.unwrap();
        storage.set("null", json!(null)).await.unwrap();
    });
    drop(storage);

    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.values",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let (reopened, snapshot) = PersistentStorage::open(opts).expect("reopen");
    assert_eq!(reopened.partition_dir(), dir);
    assert_eq!(snapshot.entries.len(), 6);
    block_on(async {
        assert_eq!(reopened.get("number").await.unwrap(), Some(json!(42)));
        assert_eq!(reopened.get("chinese").await.unwrap(), Some(json!("设置")));
        assert_eq!(reopened.get("emoji").await.unwrap(), Some(json!("🙂")));
        assert_eq!(
            reopened.get("object").await.unwrap(),
            Some(json!({"nested": {"flag": true}}))
        );
        assert_eq!(
            reopened.get("array").await.unwrap(),
            Some(json!([1, "two", null]))
        );
        assert_eq!(reopened.get("null").await.unwrap(), Some(json!(null)));
    });
}

#[test]
fn delete_clear_and_reopen_do_not_resurrect_values() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, _dir) = open_default(root.path(), &src, "app.delete");
    block_on(async {
        storage.set("a", json!(1)).await.unwrap();
        storage.set("b", json!(2)).await.unwrap();
        storage.delete("a").await.unwrap();
        assert_eq!(storage.get("a").await.unwrap(), None);
        assert_eq!(storage.get("b").await.unwrap(), Some(json!(2)));
    });
    drop(storage);
    let (storage, _dir) = open_default(root.path(), &src, "app.delete");
    block_on(async {
        assert_eq!(storage.get("a").await.unwrap(), None);
        assert_eq!(storage.get("b").await.unwrap(), Some(json!(2)));
        storage.clear().await.unwrap();
        assert!(storage.keys().await.unwrap().is_empty());
    });
    drop(storage);
    let (storage, _dir) = open_default(root.path(), &src, "app.delete");
    block_on(async {
        assert_eq!(storage.get("b").await.unwrap(), None);
    });
}

#[test]
fn partitions_isolate_source_id_mode_and_rename() {
    let root = temp_root();
    let src_a = source_file(root.path(), "a.op");
    let src_b = source_file(root.path(), "b.op");
    let (a, dir_a) = open_default(root.path(), &src_a, "same.id");
    block_on(a.set("value", json!("from-a"))).unwrap();
    drop(a);

    let (b, dir_b) = open_default(root.path(), &src_b, "same.id");
    block_on(b.set("value", json!("from-b"))).unwrap();
    assert_ne!(dir_a, dir_b);
    block_on(async {
        assert_eq!(b.get("value").await.unwrap(), Some(json!("from-b")));
    });
    drop(b);

    let (other_id, dir_id) = open_default(root.path(), &src_a, "other.id");
    assert_ne!(dir_a, dir_id);
    assert_eq!(block_on(other_id.get("value")).unwrap(), None);
    drop(other_id);

    let opts = options(
        root.path(),
        StorageMode::Dev,
        &src_a,
        "same.id",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let (dev, _dev_snapshot) = PersistentStorage::open(opts).unwrap();
    let dir_dev = dev.partition_dir().to_path_buf();
    assert_ne!(dir_a, dir_dev);
    assert_eq!(block_on(dev.get("value")).unwrap(), None);
    drop(dev);

    let renamed = source_file(root.path(), "renamed.op");
    let (renamed_store, dir_renamed) = open_default(root.path(), &renamed, "same.id");
    assert_ne!(dir_a, dir_renamed);
    assert_eq!(block_on(renamed_store.get("value")).unwrap(), None);
}

#[test]
fn second_writer_gets_busy_and_lock_releases_on_close() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (first, _dir) = open_default(root.path(), &src, "app.lock");
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.lock",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let err = PersistentStorage::open(opts)
        .err()
        .expect("second open busy");
    assert_eq!(err.code(), "storage_busy");
    drop(first);
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.lock",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let (_reopened, _snapshot) = PersistentStorage::open(opts).expect("lock released on close");
}

#[test]
fn blank_app_id_is_rejected_explicitly() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let err = StorageScope::new(StorageMode::Player, &src, "   ").unwrap_err();
    assert_eq!(err.code(), "storage_invalid_scope");
    let err = StorageScope::new(StorageMode::Player, &src, "").unwrap_err();
    assert_eq!(err.code(), "storage_invalid_scope");
}

#[test]
fn limits_and_damaged_files_are_reported_without_overwriting() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let tight = StorageLimits {
        max_partition_bytes: 128,
        max_key_bytes: 16,
    };
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.limits",
        StorageFaults::default(),
        tight,
    );
    let (storage, _snapshot) = PersistentStorage::open(opts).unwrap();
    block_on(async {
        let bad_key = storage.set(&"k".repeat(17), json!(1)).await.unwrap_err();
        assert!(bad_key.to_string().contains("storage_invalid_key"));
        let too_big = storage
            .set("big", json!("x".repeat(512)))
            .await
            .unwrap_err();
        assert!(too_big.to_string().contains("storage_limit"));
        storage.set("ok", json!(1)).await.unwrap();
    });
    let dir = storage.partition_dir().to_path_buf();
    drop(storage);
    let before = snapshot_bytes(&dir);
    assert!(!before.is_empty());

    fs::write(dir.join("snapshot.json"), b"not-json").unwrap();
    let damaged = fs::read(dir.join("snapshot.json")).unwrap();
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.limits",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let err = PersistentStorage::open(opts)
        .err()
        .expect("corrupt rejected");
    assert_eq!(err.code(), "storage_corrupted");
    assert_eq!(fs::read(dir.join("snapshot.json")).unwrap(), damaged);

    fs::write(dir.join("snapshot.json"), br#"{"version":99,"entries":{}}"#).unwrap();
    let future_bytes = fs::read(dir.join("snapshot.json")).unwrap();
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.limits",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let err = PersistentStorage::open(opts)
        .err()
        .expect("future rejected");
    assert_eq!(err.code(), "storage_future_version");
    assert_eq!(fs::read(dir.join("snapshot.json")).unwrap(), future_bytes);
}

#[test]
fn injected_failures_preserve_old_snapshot_and_clean_temp_files() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, dir) = open_default(root.path(), &src, "app.faults");
    block_on(storage.set("answer", json!("old"))).unwrap();
    drop(storage);
    let original = snapshot_bytes(&dir);

    for (label, faults, expected_code) in [
        (
            "write",
            StorageFaults {
                fail_write: true,
                ..StorageFaults::default()
            },
            "storage_io",
        ),
        (
            "sync-file",
            StorageFaults {
                fail_sync_file: true,
                ..StorageFaults::default()
            },
            "storage_io",
        ),
        (
            "replace",
            StorageFaults {
                fail_replace: true,
                ..StorageFaults::default()
            },
            "storage_io",
        ),
    ] {
        let opts = options(
            root.path(),
            StorageMode::Player,
            &src,
            "app.faults",
            faults,
            StorageLimits::default(),
        );
        let (storage, _snapshot) = PersistentStorage::open(opts).unwrap();
        let error = block_on(storage.set("answer", json!(label))).unwrap_err();
        assert!(
            error.to_string().contains(expected_code),
            "{label}: {error}"
        );
        assert_eq!(snapshot_bytes(&dir), original, "{label} changed old file");
        assert!(temp_files(&dir).is_empty(), "{label} left temp files");
        assert_eq!(
            block_on(storage.get("answer")).unwrap(),
            Some(json!("old")),
            "{label} changed in-memory state"
        );
    }

    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.faults",
        StorageFaults {
            fail_sync_parent: true,
            ..StorageFaults::default()
        },
        StorageLimits::default(),
    );
    let (storage, _snapshot) = PersistentStorage::open(opts).unwrap();
    let error = block_on(storage.set("answer", json!("new"))).unwrap_err();
    assert!(error.to_string().contains("storage_unconfirmed"), "{error}");
    assert_eq!(
        block_on(storage.get("answer")).unwrap(),
        Some(json!("new")),
        "state must be recalibrated from disk after replace"
    );
    drop(storage);
    let opts = options(
        root.path(),
        StorageMode::Player,
        &src,
        "app.faults",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let (reopened, _snapshot) = PersistentStorage::open(opts).unwrap();
    assert_eq!(
        block_on(reopened.get("answer")).unwrap(),
        Some(json!("new")),
        "persisted new snapshot must not be reported as rolled back"
    );
}

fn assert_storage_io_error(root: &Path, src: &Path) {
    let opts = options(
        root,
        StorageMode::Player,
        src,
        "app.unwritable",
        StorageFaults::default(),
        StorageLimits::default(),
    );
    let err = PersistentStorage::open(opts)
        .err()
        .expect("unwritable root");
    assert_eq!(err.code(), "storage_io");
}

#[test]
fn file_at_storage_root_reports_io_error_without_silent_fallback() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let blocked = root.path().join("blocked");
    fs::write(&blocked, b"occupied").unwrap();
    assert_storage_io_error(&blocked, &src);
    assert_eq!(fs::read(blocked).unwrap(), b"occupied");
}

#[cfg(unix)]
#[test]
fn unwritable_root_reports_io_error_without_silent_fallback() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let locked = root.path().join("read-only");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
    assert_storage_io_error(&locked, &src);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn rapid_saves_and_immediate_close_keep_confirmed_data() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, dir) = open_default(root.path(), &src, "app.rapid");
    block_on(async {
        for index in 0..40 {
            storage
                .set(&format!("k{index}"), json!(index))
                .await
                .unwrap();
        }
    });
    drop(storage);
    assert!(temp_files(&dir).is_empty());
    let (reopened, snapshot) = {
        let opts = options(
            root.path(),
            StorageMode::Player,
            &src,
            "app.rapid",
            StorageFaults::default(),
            StorageLimits::default(),
        );
        PersistentStorage::open(opts).unwrap()
    };
    assert_eq!(snapshot.entries.len(), 40);
    assert_eq!(block_on(reopened.get("k39")).unwrap(), Some(json!(39)));
}

#[test]
fn storage_error_codes_are_stable() {
    assert_eq!(StorageError::Busy.code(), "storage_busy");
    assert_eq!(
        StorageError::DurabilityUnconfirmed("x".into()).code(),
        "storage_unconfirmed"
    );
    let _ = block_on(async { Ok::<(), StorageError>(()) });
}

#[test]
fn leftover_temp_from_aborted_write_is_ignored_on_reopen() {
    let root = temp_root();
    let src = source_file(root.path(), "app.op");
    let (storage, dir) = open_default(root.path(), &src, "app.abort");
    block_on(storage.set("answer", json!("complete"))).unwrap();
    drop(storage);
    // Simulate an abrupt stop mid-write: a partial temp file remains while
    // the committed snapshot is still the complete previous version.
    fs::write(dir.join("snapshot.json.tmp.9999.0"), b"{\"version\":1,").unwrap();
    let (reopened, _snapshot) = open_default(root.path(), &src, "app.abort");
    assert_eq!(
        block_on(reopened.get("answer")).unwrap(),
        Some(json!("complete"))
    );
}
