//! End-to-end `.op` DSL smoke test:
//! `jian check` -> `jian pack` -> `jian unpack` -> `jian_core::Runtime` ->
//! `jian_ui::OpDslView` -> headless `wgpu` pixel readback, signal-to-notify
//! reactivity, hot-reload state preservation, and `accesskit` semantics projection.

use std::fs;
use std::path::PathBuf;

use assert_cmd::Command;
use jian_core::Runtime;
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::TestAppContext;
use predicates::prelude::*;
use tempfile::TempDir;

const E2E_OP_V1: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "e2e-wgpu-demo",
  "app": {
    "name": "E2E WGPU Demo",
    "version": "1.0.0",
    "id": "dev.jian.e2e.wgpu",
    "entry": "/"
  },
  "state": {
    "clicks": { "type": "number", "default": 0 }
  },
  "children": [
    {
      "type": "frame",
      "id": "root-frame",
      "width": 240,
      "height": 140,
      "fill": [{ "type": "solid", "color": "#141a28" }],
      "children": [
        {
          "type": "rectangle",
          "id": "cta-button",
          "x": 24,
          "y": 24,
          "width": 120,
          "height": 56,
          "cornerRadius": 8,
          "fill": [{ "type": "solid", "color": "#e04832" }],
          "events": {
            "onTap": [{ "set": { "$app.clicks": "$app.clicks + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Run Action"
          }
        },
        {
          "type": "text",
          "id": "status-label",
          "x": 24,
          "y": 96,
          "content": "Clicks: 0",
          "bindings": { "content": "'Clicks: ' + $app.clicks" },
          "fill": [{ "type": "solid", "color": "#ffffff" }],
          "semantics": {
            "role": "heading",
            "label": "Action Status"
          }
        }
      ]
    }
  ]
}"##;

const E2E_OP_V2_RELOAD: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "e2e-wgpu-demo",
  "app": {
    "name": "E2E WGPU Demo",
    "version": "1.0.0",
    "id": "dev.jian.e2e.wgpu",
    "entry": "/"
  },
  "state": {
    "clicks": { "type": "number", "default": 0 }
  },
  "children": [
    {
      "type": "frame",
      "id": "root-frame",
      "width": 240,
      "height": 140,
      "fill": [{ "type": "solid", "color": "#141a28" }],
      "children": [
        {
          "type": "rectangle",
          "id": "cta-button",
          "x": 24,
          "y": 24,
          "width": 120,
          "height": 56,
          "cornerRadius": 8,
          "fill": [{ "type": "solid", "color": "#22b86c" }],
          "events": {
            "onTap": [{ "set": { "$app.clicks": "$app.clicks + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Run Action V2"
          }
        }
      ]
    }
  ]
}"##;

fn jian_cmd() -> Command {
    let mut cmd = Command::cargo_bin("jian").expect("jian binary exists");
    cmd.env("JIAN_DISABLE_SINGLETON", "1");
    cmd
}

fn find_unpacked_op(dir: &std::path::Path) -> PathBuf {
    for entry in fs::read_dir(dir).expect("read extracted dir").flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("op") {
            return path;
        }
    }
    panic!("no .op file found in unpacked directory {}", dir.display());
}

#[test]
fn op_dsl_check_pack_unpack_runtime_op_dsl_view_and_headless_wgpu() {
    let dir = TempDir::new().expect("temp dir");
    let src_path = dir.path().join("demo.op");
    let pack_path = dir.path().join("demo.op.pack");
    let unpack_dir = dir.path().join("unpacked");
    fs::write(&src_path, E2E_OP_V1).expect("write demo.op");

    // 1. Validate `.op` via `jian check`.
    jian_cmd()
        .args(["check", src_path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("OK, no diagnostics"));

    // 2. Round-trip bundle via `jian pack` and `jian unpack`.
    jian_cmd()
        .args([
            "pack",
            src_path.to_str().unwrap(),
            pack_path.to_str().unwrap(),
        ])
        .assert()
        .success();

    jian_cmd()
        .args([
            "unpack",
            pack_path.to_str().unwrap(),
            unpack_dir.to_str().unwrap(),
        ])
        .assert()
        .success();

    let unpacked_op_path = find_unpacked_op(&unpack_dir);
    let unpacked_src = fs::read_to_string(&unpacked_op_path).expect("read unpacked .op");

    // 3. Load unpacked `.op` directly into `jian_core::Runtime` and mount in `jian_ui::OpDslView`.
    let mut runtime = Runtime::new();
    runtime
        .load_str(&unpacked_src)
        .expect("Runtime loads unpacked .op");

    let mut cx = TestAppContext::new(240.0, 140.0);
    let op_view = cx.new_entity(|_| OpDslView::from_runtime(runtime));
    cx.mount_root_view(&op_view);

    // 4. Render via headless `wgpu` (zero Skia) and verify coral button pixels + a11y tree.
    let (snap1, frame1) = cx
        .render_wgpu_rgba8(Color::rgb_u8(0, 0, 0))
        .expect("headless wgpu render succeeds");
    let btn1 = frame1.pixel(84, 52);
    assert!(
        btn1[0] > 190 && btn1[1] < 110 && btn1[2] < 90,
        "expected coral CTA button at (84, 52), got {btn1:?}"
    );
    assert!(
        snap1
            .a11y_tree
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Run Action")),
        "expected projected `.op` Button semantics in TreeUpdate"
    );

    // 5. Click CTA button -> `.op` Signal `$app.clicks` increments & bridges one-way to `cx.notify()`.
    let gen_before = cx.read_entity(&op_view, |v| v.notify_generation());
    assert!(cx.click(84.0, 52.0));
    let gen_after = cx.read_entity(&op_view, |v| v.notify_generation());
    assert!(gen_after > gen_before);
    assert_eq!(
        cx.read_entity(&op_view, |v| {
            v.runtime()
                .state
                .app_snapshot()
                .get("clicks")
                .and_then(|val| val.as_f64())
        }),
        Some(1.0)
    );

    // 6. Hot-reload updated `.op` -> `$app.clicks` survives & emerald button paints on `wgpu`.
    cx.update_entity(&op_view, |v, vcx| {
        v.hot_reload_str(E2E_OP_V2_RELOAD, vcx)
            .expect("hot reload succeeds");
    });
    assert_eq!(
        cx.read_entity(&op_view, |v| {
            v.runtime()
                .state
                .app_snapshot()
                .get("clicks")
                .and_then(|val| val.as_f64())
        }),
        Some(1.0)
    );
    let (snap2, frame2) = cx
        .render_wgpu_rgba8(Color::rgb_u8(0, 0, 0))
        .expect("post-reload headless wgpu render succeeds");
    let btn2 = frame2.pixel(84, 52);
    assert!(
        btn2[1] > 150 && btn2[0] < 80,
        "expected emerald CTA button after hot reload, got {btn2:?}"
    );
    assert!(
        snap2
            .a11y_tree
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Run Action V2")),
        "expected updated V2 semantics label after hot reload"
    );
}

#[cfg(any(feature = "player", feature = "wgpu-backend"))]
#[test]
fn jian_player_ui_shell_renders_op_dsl_view_dispatches_tap_and_exports_png() {
    let dir = TempDir::new().expect("temp dir");
    let src_path = dir.path().join("demo.op");
    let png_path = dir.path().join("ui_shell_frame.png");
    fs::write(&src_path, E2E_OP_V1).expect("write demo.op");

    let output = jian_cmd()
        .args([
            "player",
            src_path.to_str().unwrap(),
            "--ui-shell",
            "--size",
            "240x140",
            "--ui-shell-tap",
            "84,52",
            "--ui-shell-out",
            png_path.to_str().unwrap(),
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let summary: serde_json::Value =
        serde_json::from_slice(&output).expect("valid JSON summary from --ui-shell");
    assert_eq!(summary["ui_shell"], "jian-ui");
    assert_eq!(summary["width"], 240);
    assert_eq!(summary["height"], 140);
    assert_eq!(summary["taps_dispatched"], 1);
    assert_eq!(summary["app_state"]["clicks"], 1.0);
    assert!(summary["op_notify_generation"].as_u64().unwrap_or(0) >= 1);
    assert!(summary["a11y_nodes"].as_u64().unwrap_or(0) >= 2);
    assert!(summary["non_blank_pixels"].as_u64().unwrap_or(0) > 100);

    let png_bytes = fs::read(&png_path).expect("read exported ui-shell PNG");
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
}
