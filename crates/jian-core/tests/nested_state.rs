//! Nested object/array writes and loading compensation.

use async_trait::async_trait;
use jian_core::action::cancel::CancellationToken;
use jian_core::action::capability::DummyCapabilityGate;
use jian_core::action::services::{
    ClipboardService, HttpRequest, HttpResponse, NetworkClient, NullFeedback, NullNetworkClient,
    NullRouter, NullStorageBackend, ServiceError,
};
use jian_core::action::{default_registry, execute_list_async, ActionContext, ExecOutcome};
use jian_core::expression::ExpressionCache;
use jian_core::logic::LogicProvider;
use jian_core::signal::scheduler::Scheduler;
use jian_core::state::{StateGraph, StatePath};
use jian_core::value::RuntimeValue;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

fn ctx_for(page: Option<&str>, node: Option<&str>) -> (Rc<StateGraph>, ActionContext) {
    let sched = Rc::new(Scheduler::new());
    let state = Rc::new(StateGraph::new(sched.clone()));
    let ctx = ActionContext {
        state: state.clone(),
        scheduler: sched,
        clock: None,
        document_generation: 0,
        event: None,
        locals: RefCell::new(BTreeMap::new()),
        page_id: page.map(str::to_owned),
        node_id: node.map(str::to_owned),
        handler: None,
        network: Rc::new(NullNetworkClient),
        ws_sessions: Rc::new(RefCell::new(std::collections::HashMap::new())),
        storage: Rc::new(NullStorageBackend),
        router: Rc::new(NullRouter),
        feedback: Rc::new(NullFeedback),
        async_fb: Rc::new(NullFeedback),
        clipboard: Rc::new(jian_core::action::services::NullClipboard),
        platform: Rc::new(jian_core::action::services::NullPlatform),
        capabilities: Rc::new(DummyCapabilityGate),
        policy: None,
        effect_sink: Rc::new(jian_core::action::services::effect_sink::NullEffectSink),
        ui_mutation_sink: Rc::new(jian_core::action::services::NullUiMutationSink),
        animation_sink: Rc::new(jian_core::action::services::NullAnimationSink),
        observer: Rc::new(jian_core::action::services::NullActionObserver),
        activation: None,
        logic: Rc::new(jian_core::logic::NullLogicProvider),
        expr_cache: Rc::new(ExpressionCache::new()),
        cancel: CancellationToken::new(),
        warnings: RefCell::new(Vec::new()),
    };
    (state, ctx)
}

fn run(ctx: &ActionContext, list: Value) -> ExecOutcome {
    let reg = default_registry();
    let registry = reg.borrow();
    futures::executor::block_on(execute_list_async(&registry, &list, ctx))
}

#[test]
fn n01_nested_object_and_array_updates_only_touch_target() {
    let (state, ctx) = ctx_for(None, None);
    state.app_set(
        "profile",
        json!({"name": "Jian", "age": 3, "quote-key": "old", "中文": "旧"}),
    );
    state.app_set(
        "items",
        json!([{"title": "one", "done": false}, {"title": "two"}]),
    );
    state.app_set("map", json!({"0": "before", "123": "num"}));
    let profile_signal = state.app_signal("profile").unwrap();
    let items_signal = state.app_signal("items").unwrap();
    let profile_version = profile_signal.version();
    let items_version = items_signal.version();

    assert!(run(
        &ctx,
        json!([{"set": {
            "$app.profile.name": "'简'",
            "$app.profile[\"quote-key\"]": "'new'",
            "$app.map[\"0\"]": "'zero'",
            "$app.map.123": "'num2'",
            "$app.items[0].title": "'uno'"
        }}])
    )
    .result
    .is_ok());

    assert_eq!(
        state.app_get("profile").unwrap().0,
        json!({
            "name": "简", "age": 3, "quote-key": "new", "中文": "旧"
        })
    );
    assert_eq!(
        state.app_get("items").unwrap().0,
        json!([{"title": "uno", "done": false}, {"title": "two"}])
    );
    assert_eq!(
        state.app_get("map").unwrap().0,
        json!({"0": "zero", "123": "num2"})
    );
    assert!(
        profile_signal.version() > profile_version,
        "root signal updated"
    );
    assert!(items_signal.version() > items_version, "array root updated");
    assert_eq!(
        state
            .resolve(
                &StatePath::parse("$app.items[0].title").unwrap(),
                None,
                None
            )
            .unwrap()
            .as_str(),
        Some("uno")
    );
    assert_eq!(
        state
            .resolve(
                &StatePath::parse("$state.profile.name").unwrap(),
                None,
                None
            )
            .unwrap()
            .as_str(),
        Some("简")
    );
}

#[test]
fn n02_final_missing_key_allowed_but_missing_intermediate_rejected() {
    let (state, ctx) = ctx_for(None, None);
    state.app_set("profile", json!({"name": "A"}));
    let out = run(&ctx, json!([{"set": {"$app.profile.nickname": "'B'"}}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(
        state.app_get("profile").unwrap().0,
        json!({"name": "A", "nickname": "B"})
    );

    let before = state.app_get("profile").unwrap().0;
    let out = run(&ctx, json!([{"set": {"$app.profile.missing.deep": "'x'"}}]));
    assert!(out.result.is_err());
    assert_eq!(state.app_get("profile").unwrap().0, before);
    assert!(state.app_get("absent").is_none());
    let out = run(&ctx, json!([{"set": {"$app.absent.child": "'x'"}}]));
    assert!(out.result.is_err());
    assert_eq!(state.app_get("absent").map(|v| v.0), None);
}

#[test]
fn n03_invalid_paths_fail_without_mutation_or_panic() {
    for raw in [
        "$app.items[-1].ok",
        "$app.items[999999999999999999999999999].ok",
        "$app.items[].ok",
        "$app.profile.",
        "$app..name",
        "$app.items[0",
    ] {
        assert!(
            StatePath::parse(raw).is_err(),
            "invalid path must be rejected: {raw}"
        );
    }

    let (state, ctx) = ctx_for(None, None);
    state.app_set("items", json!([{"ok": false}]));
    state.app_set("profile", json!({"name": "Jian"}));
    state.app_set("flag", json!(true));
    let before_items = state.app_get("items").unwrap().0;
    let before_profile = state.app_get("profile").unwrap().0;
    for action in [
        json!({"set": {"$app.items[5].ok": "true"}}),
        json!({"set": {"$app.items.title": "'x'"}}),
        json!({"set": {"$app.profile.name.sub": "'x'"}}),
        json!({"set": {"$app.flag.child": "'x'"}}),
    ] {
        let out = run(&ctx, json!([action]));
        assert!(out.result.is_err(), "expected error for {action}");
    }
    assert_eq!(state.app_get("items").unwrap().0, before_items);
    assert_eq!(
        state.app_get("profile").unwrap().0,
        before_profile,
        "failed multi-pair action leaves successful earlier pair only"
    );

    let (_state, no_ctx) = ctx_for(None, None);
    assert!(run(&no_ctx, json!([{"set": {"$page.x": "1"}}]))
        .result
        .is_err());
    assert!(run(&no_ctx, json!([{"set": {"$self.x": "1"}}]))
        .result
        .is_err());
    assert!(run(&no_ctx, json!([{"set": {"$route.path": "'/x'"}}]))
        .result
        .is_err());
    assert!(run(&no_ctx, json!([{"set": {"$storage.x": "1"}}]))
        .result
        .is_err());
    assert!(run(&no_ctx, json!([{"set": {"$viewport.width.sub": "1"}}]))
        .result
        .is_err());
}

#[test]
fn n03_multi_pair_preserves_earlier_commit_before_failure() {
    let (state, ctx) = ctx_for(None, None);
    state.app_set("profile", json!({"name": "old"}));
    state.app_set("items", json!([{"ok": false}]));
    let out = run(
        &ctx,
        json!([{"set": {
            "$app.profile.name": "'new'",
            "$app.items[5].ok": "true"
        }}]),
    );
    assert!(out.result.is_err());
    assert_eq!(state.app_get("profile").unwrap().0["name"], json!("new"));
    assert_eq!(state.app_get("items").unwrap().0, json!([{"ok": false}]));
}

#[test]
fn n04_nested_toggle_and_delete_keep_containers() {
    let (state, ctx) = ctx_for(None, None);
    state.app_set("items", json!([{"ok": false, "title": "keep"}]));
    let out = run(&ctx, json!([{"toggle": "$app.items[0].ok"}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(state.app_get("items").unwrap().0[0]["ok"], json!(true));

    let out = run(&ctx, json!([{"toggle": "$app.items[0].ok"}]));
    assert!(out.result.is_ok());
    assert_eq!(state.app_get("items").unwrap().0[0]["ok"], json!(false));

    let out = run(&ctx, json!([{"toggle": "$app.items[0].title"}]));
    assert!(out.result.is_err());
    let out = run(&ctx, json!([{"toggle": "$app.items[5].ok"}]));
    assert!(out.result.is_err());
    let out = run(&ctx, json!([{"toggle": "$app.items[-1].ok"}]));
    assert!(out.result.is_err());

    let out = run(&ctx, json!([{"delete": "$app.items[0].title"}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(
        state.app_get("items").unwrap().0,
        json!([{"ok": false, "title": null}])
    );

    state.app_set("flags", json!({"a": true}));
    assert!(run(&ctx, json!([{"delete": "$app.flags.a"}]))
        .result
        .is_ok());
    assert_eq!(state.app_get("flags").unwrap().0, json!({"a": null}));
}

#[test]
fn n05_fetch_paste_and_call_write_nested_targets() {
    struct JsonNetwork;
    #[async_trait(?Send)]
    impl NetworkClient for JsonNetwork {
        async fn request(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: json!({"value": 7}),
            })
        }
    }
    struct TextClipboard;
    #[async_trait(?Send)]
    impl ClipboardService for TextClipboard {
        async fn read_text(&self) -> Result<String, ServiceError> {
            Ok("粘贴".into())
        }
        async fn write_text(&self, _: &str) -> Result<(), ServiceError> {
            Ok(())
        }
    }
    struct ValueLogic;
    impl LogicProvider for ValueLogic {
        fn id(&self) -> &str {
            "test"
        }
        fn exports(&self) -> &[jian_core::logic::FunctionSignature] {
            &[]
        }
        fn call(&self, _: &str, _: &[RuntimeValue]) -> Result<RuntimeValue, String> {
            Ok(RuntimeValue(json!({"computed": 9})))
        }
    }

    let (state, mut ctx) = ctx_for(None, None);
    state.app_set("flags", json!({"loading": false, "other": "keep"}));
    state.app_set("data", json!({"value": 1, "other": "stay"}));
    ctx.network = Rc::new(JsonNetwork);
    ctx.clipboard = Rc::new(TextClipboard);
    ctx.logic = Rc::new(ValueLogic);

    let list = json!([
        {"fetch": {
            "url": "'https://example.invalid/data'",
            "loading": "$app.flags.loading",
            "into": "$app.data.value"
        }},
        {"paste": {"into": "$app.data.pasted"}},
        {"call": {"module": "'m'", "function": "'f'", "into": "$app.data.result"}}
    ]);
    let out = run(&ctx, list);
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(
        state.app_get("flags").unwrap().0,
        json!({"loading": false, "other": "keep"})
    );
    assert_eq!(
        state.app_get("data").unwrap().0,
        json!({"value": {"value": 7}, "other": "stay", "pasted": "粘贴", "result": {"computed": 9}})
    );
}

#[test]
fn n05_failed_fetch_clears_nested_loading_and_preserves_siblings() {
    struct FailingNetwork;
    #[async_trait(?Send)]
    impl NetworkClient for FailingNetwork {
        async fn request(&self, _request: HttpRequest) -> Result<HttpResponse, String> {
            Err("offline".into())
        }
    }
    let (state, mut ctx) = ctx_for(None, None);
    state.app_set("flags", json!({"loading": false, "other": "keep"}));
    ctx.network = Rc::new(FailingNetwork);
    let out = run(
        &ctx,
        json!([{"fetch": {
            "url": "'https://example.invalid'",
            "loading": "$app.flags.loading",
            "into": "$app.data.value"
        }}]),
    );
    assert!(out.result.is_err());
    assert_eq!(
        state.app_get("flags").unwrap().0,
        json!({"loading": false, "other": "keep"})
    );
    assert!(state.app_get("data").is_none());
}

#[test]
fn n06_state_alias_diff_is_locked() {
    let (state, ctx) = ctx_for(Some("home"), Some("node"));
    state.app_set("value", json!("app"));
    state.page_set("home", "value", json!("page"));
    state.self_set("home", "node", "value", json!("self"));

    // Action paths treat $state as the app scope alias.
    assert!(run(&ctx, json!([{"set": {"$state.value": "'written'"}}]))
        .result
        .is_ok());
    assert_eq!(state.app_get("value").unwrap().0, json!("written"));
    assert_eq!(state.page_get("home", "value").unwrap().0, json!("page"));
    assert_eq!(
        state.self_get("home", "node", "value").unwrap().0,
        json!("self")
    );

    // Expression lookup keeps its historical self -> page -> app fallback.
    state.app_set("expr", json!("app"));
    state.page_set("home", "expr", json!("page"));
    state.self_set("home", "node", "expr", json!("self"));
    let chunk = ExpressionCache::new()
        .get_or_compile("$state.expr")
        .unwrap();
    let expr = jian_core::expression::Expression {
        source: "$state.expr".into(),
        chunk,
    };
    let (value, _) = expr.eval(&state, Some("home"), Some("node"));
    assert_eq!(value.as_str(), Some("self"));
}
