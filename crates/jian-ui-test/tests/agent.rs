#![cfg(all(feature = "tools", not(target_arch = "wasm32")))]
use jian_ui::{prelude::*, TestAppContext};
use jian_ui_test::tools::{
    agent::{Action, Operation},
    protocol,
    session::Session,
};
use serde_json::{json, Value};

fn editor() -> Session {
    Session::new(
        "editor",
        None,
        &Default::default(),
        Default::default(),
        &[],
        "private-initial-name",
    )
    .unwrap()
}
fn click(revision: u64, intent: &str) -> Action {
    Action {
        revision,
        intent: intent.into(),
        op: Operation::Click,
        text: None,
        preview: false,
    }
}

#[test]
fn intent_actions_are_checked_previewable_and_incremental() {
    let mut s = editor();
    let first = s.agent_context(None).unwrap();
    assert_eq!(first["revision"], 1);
    assert!(!first.to_string().contains("private-initial-name"));
    assert_eq!(first["intents"]["layer.undo"]["unavailable"], "disabled");
    assert!(s.agent_act(click(1, "layer.undo")).is_err());
    let mut preview = click(1, "tool.move");
    preview.preview = true;
    assert_eq!(s.agent_act(preview).unwrap()["preview"], true);
    assert_eq!(s.agent_context(Some(1)).unwrap()["changed"], json!({}));
    let receipt = s.agent_act(click(1, "tool.move")).unwrap();
    assert_eq!(receipt["revision"], 2);
    assert_eq!(receipt["changed"]["current-tool"]["value"], "move");
    assert!(receipt.to_string().len() < first.to_string().len());
    assert_eq!(
        s.agent_context(Some(1)).unwrap()["changed"],
        receipt["changed"]
    );
    assert!(s.agent_act(click(1, "tool.select")).is_err());
    s.agent_act(click(2, "layer.name")).unwrap();
    let insert = Action {
        revision: 3,
        intent: "layer.name".into(),
        op: Operation::Commit,
        text: Some("测试输入".into()),
        preview: false,
    };
    let changes = s.agent_act(insert).unwrap();
    assert_eq!(changes["changed"]["layer.name"]["value_changed"], true);
    assert!(!changes.to_string().contains("测试输入"));
    assert!(!s
        .agent_context(None)
        .unwrap()
        .to_string()
        .contains("测试输入"));
    assert!(s.agent_context(Some(1)).unwrap()["intents"].is_object());
    // External edits also invalidate the token, even with no geometry change.
    assert!(s.cx.text_input("追加"));
    assert!(s
        .agent_act(click(4, "layer.rename"))
        .unwrap_err()
        .contains("stale"));
    let fresh = s.agent_context(None).unwrap();
    assert_eq!(fresh["intents"]["layer.undo"]["unavailable"], "disabled");
    s.agent_act(click(fresh["revision"].as_u64().unwrap(), "layer.rename"))
        .unwrap();
    let tree = s.cx.inspect().unwrap();
    assert!(tree.controls.iter().any(|c| c.id == "shape"
        && c.value
            .as_deref()
            .is_some_and(|v| v.ends_with("测试输入追加"))));
}

#[test]
fn modal_blocks_background_and_private_confirmation_is_not_exposed() {
    let mut s = editor();
    s.agent_context(None).unwrap();
    let receipt = s.agent_act(click(1, "layer.review_delete")).unwrap();
    assert_eq!(receipt["changed"]["layer.rename"]["unavailable"], "blocked");
    s.bind_agent(
        "confirm",
        AgentHint::Action("override", "Must not override private"),
    );
    let dialog = s.agent_context(None).unwrap();
    assert!(dialog["intents"].get("override").is_none());
    let rev = dialog["revision"].as_u64().unwrap();
    for intent in ["layer.rename", "override", "confirm", "layer.confirm"] {
        assert!(s.agent_act(click(rev, intent)).is_err());
    }
    let closed = s.agent_act(click(rev, "layer.cancel_delete")).unwrap();
    assert_eq!(closed["removed"], json!(["layer.cancel_delete"]));
}

#[test]
fn ambiguous_names_fail_closed() {
    struct Duplicate;
    impl Render for Duplicate {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let intent = AgentHint::Action("dup", "ambiguous");
            v_flex()
                .child(div().id("a").size(30.).agent(intent))
                .child(div().id("b").size(30.).agent(intent))
        }
    }
    let mut cx = TestAppContext::new(120., 120.);
    let root = cx.new_entity(|_| Duplicate);
    cx.mount_root_view(&root);
    let mut s = Session::from_context(cx);
    assert!(s.agent_context(None).unwrap_err().contains("duplicate"));
}

#[test]
fn embedded_actions_need_an_explicit_author_binding() {
    let src = r#"{"version":"1.2","formatVersion":"1.2","id":"app","app":{"id":"fixture","name":"Demo","version":"1","capabilities":[]},"state":{"n":{"type":"number","default":0}},"children":[{"type":"rectangle","id":"go","x":10,"y":10,"width":120,"height":46,"semantics":{"role":"button","label":"Go"},"events":{"onTap":[{"set":{"$app.n":"$app.n + 1"}}]}}]}"#;
    let mut s = Session::new(
        "gallery",
        Some(src),
        &Default::default(),
        Default::default(),
        &[],
        "",
    )
    .unwrap();
    assert_eq!(s.agent_context(None).unwrap()["intents"], json!({}));
    s.bind_agent("go", AgentHint::Action("counter.add", "Increment counter"));
    let ctx = s.agent_context(None).unwrap();
    s.agent_act(click(ctx["revision"].as_u64().unwrap(), "counter.add"))
        .unwrap();
    let plan =
        jian_ui_test::Scenario::parse(r#"{"steps":[{"op":"expect_state","key":"n","value":1}]}"#)
            .unwrap();
    assert!(plan.run(&mut s.cx).ok);
}

#[test]
fn restricted_stdio_rejects_coordinate_automation_and_unrecognized_fields() {
    let mut s = editor();
    let mut input = String::new();
    for (id,(method,params)) in [
        ("initialize",json!({})),("tools/list",json!({})),
        ("tools/call",json!({"name":"ui_context","arguments":{}})),
        ("tools/call",json!({"name":"ui_act","arguments":{"revision":1,"intent":"tool.move","op":"click","x":35}})),
        ("tools/call",json!({"name":"ui_act","arguments":{"revision":1,"intent":"tool.move","op":"click"}})),
        ("tools/call",json!({"name":"ui_run","arguments":{"steps":[{"op":"click","id":"delete"}]}})),
        ("tools/call",json!({"name":"ui_screenshot","arguments":{}})),
        ("tools/call",json!({"name":"ui_inspect","arguments":{}})),
        ("tools/call",json!({"name":"ui_act","arguments":{"revision":2,"intent":"layer.name","op":"commit","text":"unfocused-secret"}})),
    ].into_iter().enumerate(){
        input+=&format!("{}\n",json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
    }
    let mut out = vec![];
    protocol::serve_agent(&mut s, input.as_bytes(), &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(!text.contains("private-initial-name") && !text.contains("unfocused-secret"));
    let res = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["result"].clone())
        .collect::<Vec<_>>();
    assert_eq!(res[1]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(res[2]["structuredContent"]["revision"], 1);
    assert_eq!(res[4]["structuredContent"]["applied"], "tool.move");
    for i in [3, 5, 6, 7, 8] {
        assert_eq!(res[i]["isError"], true);
    }
}

#[test]
fn live_host_commands_use_the_displayed_frame_and_require_opt_in() {
    use jian_ui::{AgentError, AgentOperation, WgpuWindowHost};
    use jian_ui_test::tools::editor::Editor;
    let mut host = WgpuWindowHost::new_scene_only(1180, 820, 1.);
    let root = host.new_entity(|cx| Editor::new(cx, Default::default(), "no-echo"));
    host.mount_root_view(&root);
    host.render_scene().unwrap();
    assert_eq!(host.agent_frame().unwrap_err(), AgentError::Stale);
    host.enable_agent_intents(true);
    host.render_scene().unwrap();
    let snapshot = host.agent_frame().unwrap();
    assert!(!format!("{snapshot:?}").contains("no-echo"));
    let rev = snapshot.revision;
    assert!(!snapshot.controls["layer.undo"].can_click);
    assert_eq!(
        host.apply_agent_intent(rev, "layer.name", AgentOperation::Commit("reject")),
        Err(AgentError::Unavailable)
    );
    host.apply_agent_intent(rev, "layer.name", AgentOperation::Click)
        .unwrap();
    assert_eq!(
        host.apply_agent_intent(rev, "layer.name", AgentOperation::Click),
        Err(AgentError::Stale)
    );
    host.render_scene().unwrap();
    let rev = host.agent_frame().unwrap().revision;
    host.apply_agent_intent(rev, "layer.name", AgentOperation::Commit("测试"))
        .unwrap();
    host.render_scene().unwrap();
    let rev = host.agent_frame().unwrap().revision;
    host.apply_agent_intent(rev, "layer.review_delete", AgentOperation::Click)
        .unwrap();
    host.render_scene().unwrap();
    let modal = host.agent_frame().unwrap();
    assert!(!modal.controls["layer.rename"].can_click);
    assert!(modal.controls["layer.cancel_delete"].can_click);
    assert!(!modal.controls.contains_key("confirm"));
    assert_eq!(
        host.apply_agent_intent(modal.revision, "layer.rename", AgentOperation::Click),
        Err(AgentError::Unavailable)
    );
    host.enable_agent_intents(false);
    assert!(host.agent_frame().is_err());
}
