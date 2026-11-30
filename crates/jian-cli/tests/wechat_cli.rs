//! CLI integration tests for `jian new --template wechat` and `jian pack --target wechat`.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

#[allow(deprecated)]
fn jian() -> Command {
    Command::cargo_bin("jian").expect("jian binary built")
}

#[test]
fn new_wechat_template_passes_check_and_packs_to_miniprogram() {
    let dir = TempDir::new().unwrap();
    let app_dir = dir.path().join("wx-hello");
    jian()
        .args(["new", "wx-hello", "--template", "wechat", "--path"])
        .arg(&app_dir)
        .assert()
        .success();

    let op_path = app_dir.join("app.op");
    assert!(op_path.is_file());

    jian().arg("check").arg(&op_path).assert().success();

    let wasm_br = dir.path().join("jian_host_wechat.wasm.br");
    fs::write(&wasm_br, b"fake-small-brotli-wasm").unwrap();

    let wx_out = dir.path().join("wx-dist");
    jian()
        .args(["pack"])
        .arg(&op_path)
        .arg(&wx_out)
        .args(["--target", "wechat", "--wasm"])
        .arg(&wasm_br)
        .args(["--appid", "wx1234567890abcdef"])
        .assert()
        .success();

    let proj: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(wx_out.join("project.config.json")).unwrap())
            .unwrap();
    assert_eq!(proj["appid"], "wx1234567890abcdef");
    assert_eq!(proj["compileType"], "miniprogram");

    assert!(wx_out.join("app.json").is_file());
    assert!(wx_out.join("lib/utf8.js").is_file());
    assert!(wx_out.join("lib/canvas2d.js").is_file());
    assert!(wx_out.join("lib/wx-services.js").is_file());
    assert!(wx_out.join("lib/jian-wechat.js").is_file());
    assert!(wx_out.join("components/jian-view/index.wxml").is_file());
    assert!(wx_out.join("components/jian-view/index.js").is_file());
    assert!(wx_out.join("pages/index/app.op.js").is_file());
    assert!(wx_out.join("wasm/jian_host_wechat.wasm.br").is_file());

    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(wx_out.join("jian-wechat.manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["format"], "jian-wechat");
    assert_eq!(manifest["wasmPath"], "/wasm/jian_host_wechat.wasm.br");
    assert_eq!(manifest["wasmBytes"], 22);
}

#[test]
fn pack_wechat_rejects_oversized_wasm_br() {
    let dir = TempDir::new().unwrap();
    let app_dir = dir.path().join("wx-big");
    jian()
        .args(["new", "wx-big", "--template", "wechat", "--path"])
        .arg(&app_dir)
        .assert()
        .success();

    let oversized = dir.path().join("too_big.wasm.br");
    fs::write(&oversized, vec![0u8; 614_401]).unwrap();

    jian()
        .args(["pack"])
        .arg(app_dir.join("app.op"))
        .arg(dir.path().join("wx-out"))
        .args(["--target", "wechat", "--wasm"])
        .arg(&oversized)
        .assert()
        .failure()
        .stderr(predicate::str::contains("600 KiB"));
}
