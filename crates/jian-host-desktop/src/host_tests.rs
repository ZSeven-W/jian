//! Unit tests for `DesktopHost` builders, file reload, menus, and MCP surface sync.

use crate::host::{quit_aware_menu_handler, DesktopHost, HostConfig, MenuOutcome};
use jian_core::geometry::size;
use jian_core::Runtime;

#[test]
fn host_constructs_with_defaults() {
    let rt = Runtime::new();
    let host = DesktopHost::new(rt, "Test");
    assert_eq!(host.title(), "Test");
    assert_eq!(host.initial_size().width, 800.0);
}

#[test]
fn host_accepts_custom_config() {
    let rt = Runtime::new();
    let cfg = HostConfig {
        title: "Custom".into(),
        initial_size: size(320.0, 200.0),
        menu: None,
        icon: None,
        fullscreen: false,
        dpi_override: None,
        debug_overlay: false,
    };
    let host = DesktopHost::with_config(rt, cfg);
    assert_eq!(host.title(), "Custom");
    assert_eq!(host.initial_size().width, 320.0);
    assert_eq!(host.initial_size().height, 200.0);
}

#[test]
fn open_file_swaps_document_and_preserves_state() {
    use std::io::Write;
    let dir = tempfile::tempdir().expect("tmp dir");
    let path_a = dir.path().join("a.op");
    let path_b = dir.path().join("b.op");
    let body_a = r##"{
      "formatVersion":"1.0","version":"1.0.0","id":"a",
      "app":{"name":"a","version":"1","id":"a"},
      "state":{"count":{"type":"int","default":0}},
      "children":[]
    }"##;
    let body_b = r##"{
      "formatVersion":"1.0","version":"1.0.0","id":"b",
      "app":{"name":"b","version":"1","id":"b"},
      "state":{"count":{"type":"int","default":0}},
      "children":[]
    }"##;
    std::fs::File::create(&path_a)
        .unwrap()
        .write_all(body_a.as_bytes())
        .unwrap();
    std::fs::File::create(&path_b)
        .unwrap()
        .write_all(body_b.as_bytes())
        .unwrap();

    let schema_a = jian_ops_schema::load_str(body_a).unwrap().value;
    let mut runtime = Runtime::new_from_document(schema_a).unwrap();
    runtime.build_layout((640.0, 480.0)).unwrap();
    runtime.set_viewport_size((640.0, 480.0));
    runtime.state.app_set("count", serde_json::json!(7));

    let mut host = DesktopHost::new(runtime, "Test");
    let opened = host.open_file(&path_b).expect("open_file b");
    assert_eq!(opened, path_b);
    let new_id = host
        .runtime
        .document
        .as_ref()
        .and_then(|d| d.schema.id.as_ref())
        .map(|s| s.as_str());
    assert_eq!(new_id, Some("b"));
    let count = host.runtime.state.app_get("count").and_then(|v| v.as_i64());
    assert_eq!(count, Some(7));
}

#[test]
fn open_file_returns_error_for_missing_path() {
    let runtime = Runtime::new();
    let mut host = DesktopHost::new(runtime, "Test");
    let err = host
        .open_file("/no/such/file.op")
        .expect_err("missing path must error");
    assert!(err.contains("read") || err.contains("No such file"));
}

#[test]
fn quit_aware_handler_short_circuits_app_quit() {
    let mut runtime = Runtime::new();
    let mut handler = quit_aware_menu_handler(|_id, _rt| MenuOutcome::Handled);
    assert_eq!(handler("app.quit", &mut runtime), MenuOutcome::Quit);
    assert_eq!(handler("file.save", &mut runtime), MenuOutcome::Handled);
}

#[test]
fn quit_aware_handler_forwards_unknown_ids_to_user_closure() {
    let mut runtime = Runtime::new();
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let log_inner = log.clone();
    let mut handler = quit_aware_menu_handler(move |id, _rt| {
        log_inner.borrow_mut().push(id.to_owned());
        MenuOutcome::Unknown
    });
    assert_eq!(handler("file.open", &mut runtime), MenuOutcome::Unknown);
    assert_eq!(handler("edit.undo", &mut runtime), MenuOutcome::Unknown);
    assert_eq!(handler("app.quit", &mut runtime), MenuOutcome::Quit);
    let entries = log.borrow().clone();
    assert_eq!(entries, vec!["file.open", "edit.undo"]);
}

#[test]
fn with_shutdown_hook_stores_callback() {
    let rt = Runtime::new();
    let host = DesktopHost::new(rt, "ShutdownTest").with_shutdown_hook(Box::new(|_rt| {}));
    assert!(host.shutdown_hook.is_some());
}

#[test]
fn fullscreen_builder_toggles_config_field() {
    let rt = Runtime::new();
    let host = DesktopHost::new(rt, "FS").fullscreen(true);
    assert!(host.config.fullscreen);

    let rt = Runtime::new();
    let off = DesktopHost::new(rt, "FS").fullscreen(false);
    assert!(!off.config.fullscreen);
}

#[test]
fn with_default_menu_attaches_standard_skeleton() {
    let rt = Runtime::new();
    let host = DesktopHost::new(rt, "MenuApp").with_default_menu();
    let spec = host.config.menu.expect("default menu attached");
    match spec.items.first() {
        Some(crate::menus::MenuItem::Submenu { label, .. }) => {
            assert_eq!(label, "MenuApp");
        }
        other => panic!("expected app submenu first, got {other:?}"),
    }
}

#[cfg(feature = "mcp")]
#[test]
fn with_mcp_builds_action_surface_when_runtime_has_document() {
    let schema: jian_ops_schema::document::PenDocument = serde_json::from_str(
        r#"{
          "version":"0.8.0",
          "pages":[{ "id":"home","name":"Home","children":[
            { "type":"frame","id":"plus", "semantics":{ "aiName":"plus" },
              "events":{ "onTap": [] }
            }
          ]}],
          "children":[]
        }"#,
    )
    .expect("fixture parses");
    let rt = Runtime::new_from_document(schema).expect("runtime");
    let (_bridge, drain) = jian_action_surface::mcp::Bridge::new();
    let host = DesktopHost::new(rt, "Mcp").with_mcp(drain, [9u8; 16]);
    assert!(host.mcp_drain.is_some(), "drain stored");
    assert!(host.mcp_surface.is_some(), "surface derived from doc");
    assert!(host.mcp_audit.is_some(), "audit log attached");
    assert_eq!(host.mcp_salt, [9u8; 16], "salt held for reload re-derive");
}

#[cfg(feature = "mcp")]
#[test]
fn variant_commit_refreshes_live_mcp_action_surface() {
    let schema: jian_ops_schema::document::PenDocument = serde_json::from_str(
        r#"{"version":"1.2","responsive":true,"children":[
          {"type":"frame","id":"desktop","screen":"/","children":[
            {"type":"frame","id":"desktop-action","semantics":{"aiName":"desktop"},"events":{"onTap":[{"set":{"$app.hit":"desktop"}}]}}]},
          {"type":"frame","id":"mobile","screen":"/","breakpoint":{"maxWidth":480},"children":[
            {"type":"frame","id":"mobile-action","semantics":{"aiName":"mobile"},"events":{"onTap":[{"set":{"$app.hit":"mobile"}}]}}]}
        ]}"#,
    )
    .unwrap();
    let runtime = Runtime::new_from_document(schema).unwrap();
    let (_bridge, drain) = jian_action_surface::mcp::Bridge::new();
    let mut host = DesktopHost::new(runtime, "Mcp").with_mcp(drain, [7u8; 16]);
    let desktop = host
        .mcp_surface
        .as_ref()
        .unwrap()
        .list(jian_action_surface::ListOptions {
            page_scope: jian_action_surface::PageScope::All,
            ..Default::default()
        });
    assert!(desktop
        .actions
        .iter()
        .any(|action| action.name.contains("desktop")));
    assert!(!desktop
        .actions
        .iter()
        .any(|action| action.name.contains("mobile")));

    host.runtime.switch_variant("mobile@0-480").unwrap();
    host.refresh_mcp_surface_if_needed();

    let mobile = host
        .mcp_surface
        .as_ref()
        .unwrap()
        .list(jian_action_surface::ListOptions {
            page_scope: jian_action_surface::PageScope::All,
            ..Default::default()
        });
    assert!(mobile
        .actions
        .iter()
        .any(|action| action.name.contains("mobile")));
    assert!(!mobile
        .actions
        .iter()
        .any(|action| action.name.contains("desktop")));
}

#[cfg(feature = "mcp")]
#[test]
fn with_mcp_without_document_defers_surface_until_reload() {
    let rt = Runtime::new();
    let (_bridge, drain) = jian_action_surface::mcp::Bridge::new();
    let host = DesktopHost::new(rt, "Mcp").with_mcp(drain, [0u8; 16]);
    assert!(host.mcp_drain.is_some());
    assert!(
        host.mcp_surface.is_none(),
        "no doc loaded → surface deferred to first reload"
    );
    assert!(
        host.mcp_audit.is_some(),
        "audit log still attached up-front"
    );
}
