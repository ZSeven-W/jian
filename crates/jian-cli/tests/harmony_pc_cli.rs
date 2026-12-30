//! CLI project generation can be tested on every host without the vendor SDK.
use assert_cmd::Command;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::tempdir;

fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/harmony-pc")
}
fn pack(host: &Path, out: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_jian"));
    cmd.arg("pack")
        .arg(project().join("examples/counter.op"))
        .arg(out)
        .args(["--target", "harmony-pc", "--harmony-host"])
        .arg(host);
    cmd
}

fn copy_templates(source: &Path, dest: &Path) {
    fs::create_dir_all(dest).unwrap();
    for item in fs::read_dir(source).unwrap() {
        let path = item.unwrap().path();
        let file = path.file_name().unwrap();
        if matches!(
            file.to_str(),
            Some("build" | "oh_modules" | ".hvigor" | ".idea" | "libs" | "local.properties")
        ) {
            continue;
        }
        if path.is_dir() {
            copy_templates(&path, &dest.join(file));
        } else if path.is_file() {
            fs::copy(&path, dest.join(file)).unwrap();
        }
    }
}

#[test]
fn native_export_keeps_document_but_excludes_host_signing_and_build_cache() {
    let dir = tempdir().unwrap();
    let template = dir.path().join("template");
    copy_templates(&project(), &template);
    let out = dir.path().join("pc-app");
    let libs = template.join("entry/libs/arm64-v8a");
    fs::create_dir_all(&libs).unwrap();
    fs::create_dir_all(template.join("AppScope/resources/base/media")).unwrap();
    fs::write(
        template.join("AppScope/resources/base/media/jian.png"),
        b"fixture",
    )
    .unwrap();
    // Only the ELF class, machine and object type participate in this portable
    // unit test. The separate HAP validator checks real symbols and linkage.
    let mut header = [0; 20];
    header[..6].copy_from_slice(b"\x7fELF\x02\x01");
    header[16..].copy_from_slice(&[3, 0, 183, 0]);
    fs::write(libs.join("libjian_pc.so"), header).unwrap();
    fs::write(libs.join("libjian_host_ohos.so"), b"invalid").unwrap();
    pack(&template, &out).assert().failure();
    assert!(!out.exists());
    fs::write(libs.join("libjian_host_ohos.so"), header).unwrap();
    fs::write(template.join("local.properties"), b"private").unwrap();
    fs::write(template.join("build-profile.json5"),
        br#"{"app":{"signingConfigs":[{"private":"test"}],"products":[{"name":"default","signingConfig":"secret"}]}}"#).unwrap();
    pack(&template, &out)
        .args(["--appid", "../invalid"])
        .assert()
        .failure();
    pack(&template, &out)
        .args(["--appid", "dev.jian.sample"])
        .assert()
        .success();
    assert!(fs::read_to_string(out.join("AppScope/app.json5"))
        .unwrap()
        .contains("dev.jian.sample"));
    assert_eq!(
        fs::read(out.join("entry/src/main/resources/rawfile/main.op")).unwrap(),
        fs::read(project().join("examples/counter.op")).unwrap()
    );
    assert!(
        fs::read_to_string(out.join("entry/src/main/ets/pages/Launch.ets"))
            .unwrap()
            .contains("true")
    );
    for file in [
        "desktop/JianDesktop.ets",
        "desktop/QuickBar.ets",
        "desktop/Actions.ets",
        "desktop/JianTrayAbility.ets",
        "pages/TrayPanel.ets",
        "pages/JianWebView.ets",
    ] {
        assert!(
            out.join("entry/src/main/ets").join(file).is_file(),
            "{file}"
        );
    }
    let index = fs::read_to_string(out.join("entry/src/main/ets/pages/Index.ets")).unwrap();
    assert!(index.contains("ContentSlot(") && !index.contains("XComponent"));
    let manifest = fs::read_to_string(out.join("entry/src/main/module.json5")).unwrap();
    assert!(manifest.contains("statusBarView") && !manifest.contains("ohos.permission.INTERNET"));
    assert!(!out.join("local.properties").exists());
    let config = fs::read_to_string(out.join("build-profile.json5")).unwrap();
    assert!(!config.contains("private") && !config.contains("secret"));
    pack(&template, &out).assert().failure();
}
