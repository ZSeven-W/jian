#![cfg(all(feature = "tools", not(target_arch = "wasm32")))]
use jian_gallery::Gallery2App;
use jian_ui::TestAppContext;
use jian_ui_test::{tools::editor::Editor, Scenario};
fn editor() -> TestAppContext {
    let mut cx = TestAppContext::new(800., 600.);
    let view = cx.new_entity(|ctx| Editor::new(ctx, Default::default(), "First"));
    cx.mount_root_view(&view);
    cx
}
#[test]
fn editor_flow() {
    let mut cx = editor();
    let r = Scenario::parse(include_str!("../scenarios/editor.json"))
        .unwrap()
        .run(&mut cx);
    assert!(r.ok, "{r:?}");
    assert_eq!(r.time_ms, 780);
}
#[test]
fn embedded_flow() {
    let mut cx = TestAppContext::new(1180., 820.);
    let view = cx.new_entity(|ctx| Gallery2App::new(ctx).unwrap());
    cx.mount_root_view(&view);
    let r = Scenario::parse(include_str!("../scenarios/embedded.json"))
        .unwrap()
        .run(&mut cx);
    assert!(r.ok, "{r:?}");
}
#[test]
fn timeout_retains_pending_work() {
    let mut cx = editor();
    let r=Scenario::parse(r#"{"steps":[{"op":"hover","id":"hint"},{"op":"wait_for","role":"tooltip","label":"Drag with Move","timeout_ms":40}]}"#).unwrap().run(&mut cx);
    assert!(!r.ok);
    assert_eq!(r.time_ms, 40);
    assert_eq!(r.pending, [(250, "editor-tooltip".to_string())]);
}

#[test]
fn clipped_gallery_content_becomes_reachable_after_scroll() {
    let mut cx = TestAppContext::new(390., 844.);
    let view = cx.new_entity(|ctx| Gallery2App::new(ctx).unwrap());
    cx.mount_root_view(&view);
    cx.click_on("density-touch").unwrap();
    let before = cx.unique_bounds("markdown-card").unwrap();
    assert!(
        before.origin.x + before.size.x <= 390. && before.origin.y > 660.,
        "{before:?}"
    );
    let r = Scenario::parse(r#"{"steps":[{"op":"scroll","id":"gallery-scroll","dy":-1800}]}"#)
        .unwrap()
        .run(&mut cx);
    assert!(r.ok, "{r:?}");
    let after = cx.unique_bounds("markdown-card").unwrap();
    assert!(
        after.origin.y < before.origin.y
            && after.origin.y < 844.
            && after.origin.y + after.size.y > 320.,
        "{after:?}"
    );
}
#[test]
fn known_fallback_repairs_only_missing_ids() {
    let mut cx = editor();
    for (id, ok) in [("previous-move", true), ("undo", false)] {
        let doc = serde_json::json!({"steps":[
            {"op":"click","id":id,"fallback":{"role":"button","label":"Move","within":"tools"}},
            {"op":"expect","role":"status","label":"Tool","value":"move"}
        ]});
        let mut plan = Scenario::parse(&doc.to_string()).unwrap();
        let result = plan.replay(&mut cx, true);
        assert_eq!(result.ok, ok, "{result:?}");
        if ok {
            assert_eq!(result.repaired, [1]);
            assert!(plan.run(&mut editor()).ok);
        }
    }
}
#[test]
fn deterministic_storage_and_network_are_isolated() {
    use futures::executor::block_on;
    use jian_core::action::services::{HttpRequest, NetworkClient, StorageBackend};
    use jian_ui_test::fixtures::Fixtures;
    use serde_json::json;
    let spec:Fixtures=serde_json::from_value(json!({"storage":{"name":"seed"},"http":[{"method":"GET","url":"https://example.invalid/users","status":200,"body":[1,2]}]})).unwrap();
    let mut rt = jian_core::Runtime::new();
    let (store, http) = spec.install(&mut rt);
    block_on(rt.storage.set("name", json!("other"))).unwrap();
    assert_eq!(block_on(store.get("name")).unwrap(), Some(json!("other")));
    let request = |url: &str| HttpRequest {
        method: "GET".to_string(),
        url: url.into(),
        headers: Default::default(),
        body: None,
        timeout_ms: None,
    };
    assert_eq!(
        block_on(rt.network.request(request("https://example.invalid/users")))
            .unwrap()
            .body,
        json!([1, 2])
    );
    assert!(block_on(http.request(request("https://unused.invalid"))).is_err());
    assert_eq!(http.calls.borrow().len(), 2);
    let (other, _) = spec.install(&mut jian_core::Runtime::new());
    assert_eq!(block_on(other.get("name")).unwrap(), Some(json!("seed")));
}

#[test]
fn mcp_keeps_one_live_session_and_supports_recording() {
    use jian_ui_test::tools::{protocol, session::Session};
    use serde_json::{json, Value};
    let mut s = Session::from_context(editor());
    let mut input = String::new();
    for (i,(method,params)) in [
        ("initialize",json!({"protocolVersion":"2025-06-18"})),
        ("tools/list",json!({})),
        ("tools/call",json!({"name":"ui_run","arguments":{"record":true,"steps":[{"op":"click","id":"move"}]}})),
        ("tools/call",json!({"name":"ui_run","arguments":{"steps":[{"op":"expect","role":"status","label":"Tool","value":"move"}]}})),
        ("tools/call",json!({"name":"ui_recording"})),
        ("tools/call",json!({"name":"ui_run","arguments":{"steps":[{"op":"click","id":"unknown"}]}}))
    ].into_iter().enumerate(){
        input+=&format!("{}\n",json!({"jsonrpc":"2.0","id":i,"method":method,"params":params}));
    }
    let mut data = Vec::new();
    protocol::serve(&mut s, input.as_bytes(), &mut data).unwrap();
    let results = String::from_utf8(data)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap()["result"].clone())
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 6);
    assert!(results[1]["tools"].as_array().unwrap().len() >= 6);
    assert_eq!(results[3]["isError"], false);
    let replay = Scenario::parse(&results[4]["structuredContent"].to_string()).unwrap();
    assert!(replay.run(&mut editor()).ok);
    assert_eq!(results[5]["isError"], true);
}
#[test]
fn compare_detects_drift_and_preserves_tolerance() {
    use image::{Rgba, RgbaImage};
    use jian_ui_test::tools::graphics::compare;
    let a = RgbaImage::new(3, 4);
    let mut b = a.clone();
    b.put_pixel(1, 2, Rgba([30, 1, 20, 0]));
    assert_eq!(compare(&a, &b, 30).unwrap().0, 0);
    let (count, diff) = compare(&a, &b, 29).unwrap();
    assert_eq!(count, 1);
    assert_eq!(diff.get_pixel(1, 2).0[0], 255);
    assert!(compare(&a, &RgbaImage::new(1, 1), 0).is_err());
}

#[test]
fn op_ime_preserves_preedit_then_commits_once() {
    use jian_ui_test::tools::session::Session;
    let doc = r#"{"version":"1.2","formatVersion":"1.2","id":"input","app":{"id":"fixture","name":"Input","version":"1","capabilities":[]},"state":{"name":{"type":"string","default":""}},"children":[{"type":"text_input","id":"name","x":10,"y":10,"width":200,"height":44,"bindings":{"bind:value":"$app.name"},"semantics":{"label":"Name"}}]}"#;
    let mut s = Session::new(
        "gallery",
        Some(doc),
        &Default::default(),
        Default::default(),
        &[],
        "",
    )
    .unwrap();
    let plan=Scenario::parse(r#"{"steps":[{"op":"click_role","role":"textInput","label":"Name"},{"op":"ime","preedit":"ni"},{"op":"expect_state","key":"name","value":""},{"op":"ime","commit":"你好"},{"op":"expect_state","key":"name","value":"你好"},{"op":"text","text":"A"},{"op":"expect_state","key":"name","value":"你好A"}]}"#).unwrap();
    let r = plan.run(&mut s.cx);
    assert!(r.ok, "{r:?}");
    assert_eq!(s.asp().unwrap()["documents"][0]["inspection"]["ok"], true);
}

#[test]
fn copy_repair_preserves_behavior_and_is_idempotent() {
    use jian_ui_test::tools::{repair, session::Session};
    let doc = serde_json::json!({"version":"1.2","formatVersion":"1.2","id":"app","state":{"count":{"type":"number","default":0}},"children":[
       {"type":"rectangle","id":"save","x":385,"y":8,"width":12,"height":24,"semantics":{"role":"button","label":"Save"},"events":{"onTap":[{"set":{"$app.count":"$app.count + 1"}}]}}
    ]});
    let fixed = repair::repair(&doc.to_string(), 390, 844).unwrap();
    assert_eq!(fixed["edits"].as_array().unwrap().len(), 1);
    let mut expected = doc;
    for name in ["x", "y", "width", "height"] {
        expected["children"][0][name] = fixed["document"]["children"][0][name].clone();
    }
    assert_eq!(fixed["document"], expected);
    let src = expected.to_string();
    assert_eq!(
        repair::repair(&src, 390, 844).unwrap()["edits"],
        serde_json::json!([])
    );
    let mut s = Session::new(
        "op",
        Some(&src),
        &Default::default(),
        Default::default(),
        &[],
        "",
    )
    .unwrap();
    let mut plan=Scenario::parse(r#"{"steps":[{"op":"resize","width":390,"height":844},{"op":"click","id":"save"},{"op":"expect_state","key":"count","value":1}]}"#).unwrap();
    assert_eq!(s.run(&mut plan, false, false).unwrap()["ok"], true);
}
#[test]
fn market_is_data_only_and_theme_roundtrips() {
    use jian_ui_test::tools::{design, market};
    let catalog = market::catalog(None).unwrap();
    assert_eq!(market::search(&catalog, "selection").len(), 2);
    assert!(market::catalog(Some(
        r#"[{"id":"evil","kind":"script","label":"ok","version":"1.0.0","category":"tools"}]"#
    ))
    .is_err());
    for theme in design::THEMES {
        for density in design::DENSITIES {
            let tokens = design::tokens(theme, density).unwrap();
            let t = design::apply(&tokens).unwrap();
            assert_eq!(t.density, design::theme(theme, density).unwrap().density);
            assert_eq!(t.accent, design::theme(theme, density).unwrap().accent);
        }
    }
    let mut bad = design::tokens("dark", "touch").unwrap();
    bad["colors"]["accent"] = serde_json::json!("invalid");
    assert!(design::apply(&bad).is_err());
}
