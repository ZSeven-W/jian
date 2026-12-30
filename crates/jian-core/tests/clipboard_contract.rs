//! Clipboard authorization, effect-sink precedence, and nested paste.

use async_trait::async_trait;
use jian_core::action::cancel::CancellationToken;
use jian_core::action::capability::{Capability, DeclaredCapabilityGate, DummyCapabilityGate};
use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::effect_sink::{EffectOutcome, EffectRequest, EffectSink};
use jian_core::action::services::{
    ClipboardService, NullFeedback, NullNetworkClient, NullRouter, NullStorageBackend, ServiceError,
};
use jian_core::action::{default_registry, execute_list_async, ActionContext, ExecOutcome};
use jian_core::expression::ExpressionCache;
use jian_core::signal::scheduler::Scheduler;
use jian_core::state::StateGraph;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

struct FakeClipboard {
    value: RefCell<String>,
    reads: RefCell<usize>,
    writes: RefCell<usize>,
    fail_read: bool,
    fail_write: bool,
    require_activation: bool,
}

impl FakeClipboard {
    fn new(require_activation: bool) -> Self {
        Self {
            value: RefCell::new(String::new()),
            reads: RefCell::new(0),
            writes: RefCell::new(0),
            fail_read: false,
            fail_write: false,
            require_activation,
        }
    }
    fn with_text(text: &str) -> Self {
        let clip = Self::new(false);
        *clip.value.borrow_mut() = text.to_owned();
        clip
    }
}

#[async_trait(?Send)]
impl ClipboardService for FakeClipboard {
    async fn read_text(&self) -> Result<String, ServiceError> {
        *self.reads.borrow_mut() += 1;
        if self.fail_read {
            return Err(ServiceError("clipboard non-text or unavailable".into()));
        }
        Ok(self.value.borrow().clone())
    }
    async fn write_text(&self, text: &str) -> Result<(), ServiceError> {
        *self.writes.borrow_mut() += 1;
        if self.fail_write {
            return Err(ServiceError("clipboard write failed".into()));
        }
        *self.value.borrow_mut() = text.to_owned();
        Ok(())
    }
    async fn read_text_with_context(
        &self,
        ctx: &EffectRequestContext,
    ) -> Result<String, ServiceError> {
        if self.require_activation && ctx.activation.is_none() {
            return Err(ServiceError(
                "clipboard denied: user intent required".into(),
            ));
        }
        self.read_text().await
    }
    async fn write_text_with_context(
        &self,
        ctx: &EffectRequestContext,
        text: &str,
    ) -> Result<(), ServiceError> {
        if self.require_activation && ctx.activation.is_none() {
            return Err(ServiceError(
                "clipboard denied: user intent required".into(),
            ));
        }
        self.write_text(text).await
    }
}

struct RecordingEffectSink {
    outcome: EffectOutcome,
    requests: RefCell<Vec<EffectRequest>>,
}

impl EffectSink for RecordingEffectSink {
    fn request(&self, _: &EffectRequestContext, request: &EffectRequest) -> EffectOutcome {
        self.requests.borrow_mut().push(request.clone());
        match &self.outcome {
            EffectOutcome::Accepted => EffectOutcome::Accepted,
            EffectOutcome::Rejected(detail) => EffectOutcome::Rejected(detail.clone()),
            EffectOutcome::Unsupported => EffectOutcome::Unsupported,
            EffectOutcome::AcceptedWithCompletion(_) => EffectOutcome::Unsupported,
        }
    }
}

fn ctx_with(
    clipboard: Rc<FakeClipboard>,
    capabilities: Rc<dyn jian_core::action::capability::CapabilityGate>,
    activation: Option<u64>,
) -> (Rc<StateGraph>, ActionContext) {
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
        handler: Some("onTap".into()),
        network: Rc::new(NullNetworkClient),
        ws_sessions: Rc::new(RefCell::new(std::collections::HashMap::new())),
        storage: Rc::new(NullStorageBackend),
        router: Rc::new(NullRouter),
        feedback: Rc::new(NullFeedback),
        async_fb: Rc::new(NullFeedback),
        clipboard,
        platform: Rc::new(jian_core::action::services::NullPlatform),
        capabilities,
        policy: None,
        effect_sink: Rc::new(jian_core::action::services::effect_sink::NullEffectSink),
        ui_mutation_sink: Rc::new(jian_core::action::services::NullUiMutationSink),
        animation_sink: Rc::new(jian_core::action::services::NullAnimationSink),
        observer: Rc::new(jian_core::action::services::NullActionObserver),
        activation,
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
fn b01_copy_paste_unicode_and_newline_into_nested_target() {
    let clip = Rc::new(FakeClipboard::new(false));
    let (state, ctx) = ctx_with(clip.clone(), Rc::new(DummyCapabilityGate), Some(1));
    state.app_set("profile", json!({"text": "old", "keep": 1}));
    let text = "你好🙂\n第二行\tend";
    let out = run(
        &ctx,
        json!([
            {"copy": {"text": format!("'{text}'")}},
            {"paste": {"into": "$app.profile.text"}}
        ]),
    );
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(&*clip.value.borrow(), text);
    assert_eq!(*clip.writes.borrow(), 1);
    assert_eq!(*clip.reads.borrow(), 1);
    assert_eq!(
        state.app_get("profile").unwrap().0,
        json!({"text": text, "keep": 1})
    );
}

#[test]
fn b02_paste_validates_target_before_reading_system_clipboard() {
    let clip = Rc::new(FakeClipboard::with_text("secret-clipboard-value"));
    let (state, ctx) = ctx_with(clip.clone(), Rc::new(DummyCapabilityGate), Some(1));
    state.app_set("profile", json!({"text": "old"}));
    for target in [
        "$storage.x",
        "$app.profile.missing.deeper",
        "$app.items[-1].x",
        "$route.path",
    ] {
        let out = run(&ctx, json!([{"paste": {"into": target}}]));
        assert!(out.result.is_err(), "target {target} must fail");
    }
    assert_eq!(*clip.reads.borrow(), 0, "clipboard must not be read");
    assert_eq!(state.app_get("profile").unwrap().0, json!({"text": "old"}));
}

#[test]
fn b03_copy_prefers_effect_sink_and_never_falls_back_after_rejection() {
    let clip = Rc::new(FakeClipboard::new(false));
    let (state, mut ctx) = ctx_with(clip.clone(), Rc::new(DummyCapabilityGate), Some(1));
    let accepted = Rc::new(RecordingEffectSink {
        outcome: EffectOutcome::Accepted,
        requests: RefCell::new(Vec::new()),
    });
    ctx.effect_sink = accepted.clone();
    assert!(run(&ctx, json!([{"copy": "'hello'"}])).result.is_ok());
    assert_eq!(accepted.requests.borrow().len(), 1);
    assert_eq!(*clip.writes.borrow(), 0, "sink owns copy effect");

    let rejected = Rc::new(RecordingEffectSink {
        outcome: EffectOutcome::Rejected("policy refused".into()),
        requests: RefCell::new(Vec::new()),
    });
    ctx.effect_sink = rejected;
    let out = run(&ctx, json!([{"copy": "'hello'"}])).result;
    assert!(out.is_ok(), "existing embedded rejection semantics remain");
    assert_eq!(*clip.writes.borrow(), 0, "rejection must not fall back");
    assert_eq!(state.app_get("saved").map(|v| v.0), None);

    let unsupported = Rc::new(RecordingEffectSink {
        outcome: EffectOutcome::Unsupported,
        requests: RefCell::new(Vec::new()),
    });
    ctx.effect_sink = unsupported;
    assert!(run(&ctx, json!([{"copy": "'hello'"}])).result.is_ok());
    assert_eq!(*clip.writes.borrow(), 1, "Unsupported falls back once");
    assert_eq!(&*clip.value.borrow(), "hello");
}

#[test]
fn b03_failures_and_permission_denial_leave_state_unchanged() {
    let mut clip2_value = FakeClipboard::with_text("x");
    clip2_value.fail_read = true;
    let clip2 = Rc::new(clip2_value);
    let (_s2, fail_ctx) = ctx_with(
        clip2.clone(),
        Rc::new(DeclaredCapabilityGate::new([Capability::Clipboard], None)),
        Some(1),
    );
    fail_ctx.state.app_set("text", json!("before"));
    let out = run(&fail_ctx, json!([{"paste": {"into": "$app.text"}}]));
    assert!(out.result.is_err());
    assert_eq!(*clip2.reads.borrow(), 1, "called once");
    assert_eq!(fail_ctx.state.app_get("text").unwrap().0, json!("before"));

    let denied_clip = Rc::new(FakeClipboard::with_text("x"));
    let (_denied_state, denied_ctx) = ctx_with(
        denied_clip.clone(),
        Rc::new(DeclaredCapabilityGate::new([], None)),
        Some(1),
    );
    let out = run(&denied_ctx, json!([{"paste": {"into": "$app.text"}}]));
    assert!(out.result.is_err());
    assert_eq!(*denied_clip.reads.borrow(), 0);

    let untrusted_clip = Rc::new(FakeClipboard::new(true));
    let (_untrusted_state, untrusted_ctx) =
        ctx_with(untrusted_clip.clone(), Rc::new(DummyCapabilityGate), None);
    let out = run(&untrusted_ctx, json!([{"paste": {"into": "$app.text"}}]));
    assert!(out.result.is_err());
    assert_eq!(*untrusted_clip.reads.borrow(), 0);
    let out = run(&untrusted_ctx, json!([{"copy": "'x'"}]));
    assert!(out.result.is_err());
    assert_eq!(*untrusted_clip.writes.borrow(), 0);
}
