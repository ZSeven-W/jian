//! Offline check/pack never touches the user storage directory.

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn jian_cmd() -> Command {
    let mut cmd = Command::cargo_bin("jian").unwrap();
    cmd.env("JIAN_DISABLE_SINGLETON", "1");
    cmd
}

fn storage_doc() -> &'static str {
    r#"{
      "version":"1.2","formatVersion":"1.2","id":"offline.demo",
      "app":{"id":"offline.demo","name":"Offline","version":"1","capabilities":["storage"]},
      "state":{"saved":{"type":"bool","default":false}},
      "children":[{"type":"rectangle","id":"btn","width":100,"height":40,
        "events":{"onTap":[{"storage_set":{"answer":"42"}}]}}]
    }"#
}

fn has_storage_dir(root: &Path) -> bool {
    root.join("Library/Application Support/Jian/storage")
        .exists()
        || root.join(".local/share/Jian/storage").exists()
        || root.join("Jian/storage").exists()
}

#[test]
fn check_and_pack_do_not_access_user_storage_partition() {
    let home = TempDir::new().unwrap();
    let work = TempDir::new().unwrap();
    let source = work.path().join("offline.op");
    fs::write(&source, storage_doc()).unwrap();
    let pack = work.path().join("offline.op.pack");

    jian_cmd()
        .env("HOME", home.path())
        .args(["check", source.to_str().unwrap()])
        .assert()
        .success();
    jian_cmd()
        .env("HOME", home.path())
        .args(["pack", source.to_str().unwrap(), pack.to_str().unwrap()])
        .assert()
        .success();
    assert!(
        !has_storage_dir(home.path()),
        "offline tools must not create storage"
    );
}
