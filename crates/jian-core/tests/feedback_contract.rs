//! Unavailable feedback is not treated as an active user cancel.

use async_trait::async_trait;
use jian_core::action::cancel::CancellationToken;
use jian_core::action::capability::DummyCapabilityGate;
use jian_core::action::services::{
    NullClipboard, NullFeedback, NullNetworkClient, NullRouter, NullStorageBackend,
};
use jian_core::action::{default_registry, execute_list_async, ActionContext, ExecOutcome};
use jian_core::expression::ExpressionCache;
use jian_core::signal::scheduler::Scheduler;
use jian_core::state::StateGraph;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

fn ctx() -> (Rc<StateGraph>, ActionContext) {
    let sched = Rc::new(Scheduler::new());
    let state = Rc::new(StateGraph::new(sched.clone()));
    let ctx = ActionContext {
        state: state.clone(),
        scheduler: sched,
        clock: None,
        document_generation: 0,
        event: None,
        locals: RefCell::new(BTreeMap::new()),
        page_id: None,
        node_id: None,
        handler: None,
        network: Rc::new(NullNetworkClient),
        ws_sessions: Rc::new(RefCell::new(std::collections::HashMap::new())),
        storage: Rc::new(NullStorageBackend),
        router: Rc::new(NullRouter),
        feedback: Rc::new(NullFeedback),
        async_fb: Rc::new(NullFeedback),
        clipboard: Rc::new(NullClipboard),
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

fn run(ctx: &ActionContext, list: serde_json::Value) -> ExecOutcome {
    let reg = default_registry();
    let registry = reg.borrow();
    futures::executor::block_on(execute_list_async(&registry, &list, ctx))
}

#[test]
fn null_feedback_confirm_is_unavailable_not_user_cancel() {
    let (state, ctx) = ctx();
    state.app_set("confirmed", json!(0));
    state.app_set("cancelled", json!(0));
    let out = run(
        &ctx,
        json!([{"confirm": {
            "title": "'T'",
            "message": "'M'",
            "on_confirm": [{"set": {"$app.confirmed": "1"}}],
            "on_cancel": [{"set": {"$app.cancelled": "1"}}]
        }}]),
    );
    assert!(matches!(
        out.result,
        Err(jian_core::action::ActionError::Custom(_))
    ));
    assert_eq!(state.app_get("confirmed").unwrap().0, json!(0));
    assert_eq!(
        state.app_get("cancelled").unwrap().0,
        json!(0),
        "unavailable feedback must not run on_cancel"
    );
}

struct CustomFeedback;
#[async_trait(?Send)]
impl jian_core::action::services::AsyncFeedback for CustomFeedback {
    async fn confirm(&self, _: &str, _: &str) -> bool {
        false
    }
    async fn confirm_with_status(
        &self,
        _: &str,
        _: &str,
    ) -> jian_core::action::services::ConfirmOutcome {
        jian_core::action::services::ConfirmOutcome::Cancelled
    }
}

#[test]
fn embedded_custom_cancel_still_runs_on_cancel_once() {
    let (state, mut ctx) = ctx();
    ctx.async_fb = Rc::new(CustomFeedback);
    state.app_set("cancelled", json!(0));
    let out = run(
        &ctx,
        json!([{"confirm": {
            "title": "'T'", "message": "'M'",
            "on_cancel": [{"set": {"$app.cancelled": "$app.cancelled + 1"}}]
        }}]),
    );
    assert!(out.result.is_ok());
    assert_eq!(state.app_get("cancelled").unwrap().0, json!(1));
}
