//! Desktop open_url validation and intent outcomes.

use jian_core::action::cancel::CancellationToken;
use jian_core::action::capability::DummyCapabilityGate;
use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::{
    validate_open_url, NullClipboard, NullFeedback, NullNetworkClient, NullRouter,
    NullStorageBackend, OpenUrlOutcome, PlatformService, ServiceError,
};
use jian_core::action::{default_registry, execute_list_async, ActionContext, ExecOutcome};
use jian_core::expression::ExpressionCache;
use jian_core::signal::scheduler::Scheduler;
use jian_core::state::StateGraph;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

struct RecordingPlatform {
    outcome: RefCell<OpenUrlOutcome>,
    calls: RefCell<Vec<String>>,
}

impl PlatformService for RecordingPlatform {
    fn open_url(&self, url: &str) -> Result<(), ServiceError> {
        self.calls.borrow_mut().push(url.to_owned());
        match *self.outcome.borrow() {
            OpenUrlOutcome::Accepted | OpenUrlOutcome::Cancelled | OpenUrlOutcome::Rejected => {
                Ok(())
            }
            OpenUrlOutcome::Failed | OpenUrlOutcome::Unavailable => {
                Err(ServiceError("system failure".into()))
            }
        }
    }
    fn request_open_url(&self, _ctx: &EffectRequestContext, url: &str) -> OpenUrlOutcome {
        self.calls.borrow_mut().push(url.to_owned());
        *self.outcome.borrow()
    }
}

fn ctx_with(
    platform: Rc<RecordingPlatform>,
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
        clipboard: Rc::new(NullClipboard),
        platform,
        capabilities: Rc::new(DummyCapabilityGate),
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

fn run(ctx: &ActionContext, list: serde_json::Value) -> ExecOutcome {
    let reg = default_registry();
    let registry = reg.borrow();
    futures::executor::block_on(execute_list_async(&registry, &list, ctx))
}

#[test]
fn u02_validation_rejects_unsafe_or_malformed_urls() {
    for bad in [
        "",
        "example.com",
        "/local/path",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,hi",
        "mailto:user@example.com",
        "ftp://example.com/file",
        "http://",
        "https:///path",
        "http://user:password@example.com/",
        "http://example.com:99999/",
        "http://exa mple.com/",
        "http://example.com/%ZZ",
        "http://example.com/bad\\path",
    ] {
        assert!(validate_open_url(bad).is_err(), "must reject {bad:?}");
    }
    for good in [
        "https://example.test/open?x=1&y=2#frag",
        "http://127.0.0.1:8080/hello%20world",
        "https://例子.测试/路径?q=值&a=b",
        "https://example.test/a%2Fb?next=https%3A%2F%2Fx.test%2F",
    ] {
        assert!(validate_open_url(good).is_ok(), "must accept {good:?}");
    }
}

#[test]
fn u01_valid_url_opens_exactly_once_and_preserves_reserved_non_ascii_parameters() {
    let platform = Rc::new(RecordingPlatform {
        outcome: RefCell::new(OpenUrlOutcome::Accepted),
        calls: RefCell::new(Vec::new()),
    });
    let (_state, ctx) = ctx_with(platform.clone(), Some(7));
    let url = "https://example.test/a%2Fb?next=https%3A%2F%2Fx.test%2F&q=值#f";
    let out = run(&ctx, json!([{"open_url": {"url": format!("'{url}'")}}]));
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert_eq!(platform.calls.borrow().as_slice(), [url.to_owned()]);
}

#[test]
fn u02_rejected_url_never_calls_opener_and_blocks_success_claim() {
    let platform = Rc::new(RecordingPlatform {
        outcome: RefCell::new(OpenUrlOutcome::Accepted),
        calls: RefCell::new(Vec::new()),
    });
    let (_state, ctx) = ctx_with(platform.clone(), Some(1));
    let out = run(
        &ctx,
        json!([
            {"open_url": {"url": "'file:///tmp/local.html'"}},
            {"set": {"$app.continued": "true"}}
        ]),
    );
    assert!(out.result.is_err());
    assert!(platform.calls.borrow().is_empty());
}

#[test]
fn u03_system_failure_is_distinct_and_stops_success_chain() {
    let platform = Rc::new(RecordingPlatform {
        outcome: RefCell::new(OpenUrlOutcome::Failed),
        calls: RefCell::new(Vec::new()),
    });
    let (state, ctx) = ctx_with(platform.clone(), Some(1));
    let out = run(
        &ctx,
        json!([
            {"open_url": {"url": "'https://example.test/'"}},
            {"set": {"$app.continued": "true"}}
        ]),
    );
    assert!(out.result.is_err());
    assert_eq!(platform.calls.borrow().len(), 1);
    assert!(state.app_get("continued").is_none());
}

#[test]
fn host_rejection_cancel_and_unavailable_stop_success_chain() {
    for (outcome, expected) in [
        (OpenUrlOutcome::Rejected, "host rejected"),
        (OpenUrlOutcome::Cancelled, "aborted"),
        (OpenUrlOutcome::Unavailable, "unavailable"),
    ] {
        let platform = Rc::new(RecordingPlatform {
            outcome: RefCell::new(outcome),
            calls: RefCell::new(Vec::new()),
        });
        let (state, ctx) = ctx_with(platform.clone(), Some(1));
        let out = run(
            &ctx,
            json!([
                {"open_url": {"url": "'https://example.test/'"}},
                {"set": {"$app.opened": "true"}}
            ]),
        );
        assert!(out.result.is_err(), "{outcome:?}: {:?}", out.result);
        assert!(
            out.result
                .as_ref()
                .err()
                .is_some_and(|error| error.to_string().contains(expected)),
            "{outcome:?}: {:?}",
            out.result
        );
        assert!(
            state.app_get("opened").is_none(),
            "{outcome:?} must not execute the success marker"
        );
        assert_eq!(platform.calls.borrow().len(), 1);
    }
}

#[test]
fn embedded_preview_effect_sink_rejection_keeps_warning_ok_semantics() {
    use jian_core::action::services::effect_sink::{EffectOutcome, EffectRequest, EffectSink};

    struct RejectingSink;
    impl EffectSink for RejectingSink {
        fn request(&self, _ctx: &EffectRequestContext, _request: &EffectRequest) -> EffectOutcome {
            EffectOutcome::Rejected("preview policy".into())
        }
    }

    let platform = Rc::new(RecordingPlatform {
        outcome: RefCell::new(OpenUrlOutcome::Accepted),
        calls: RefCell::new(Vec::new()),
    });
    let (state, mut ctx) = ctx_with(platform.clone(), None);
    ctx.effect_sink = Rc::new(RejectingSink);
    let out = run(
        &ctx,
        json!([
            {"open_url": {"url": "'https://example.test/'"}},
            {"set": {"$app.continued": "true"}}
        ]),
    );
    assert!(out.result.is_ok(), "{:?}", out.result);
    assert!(out
        .warnings
        .iter()
        .any(|warning| warning.message.contains("open_url: host rejected")));
    assert_eq!(
        state.app_get("continued").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert!(platform.calls.borrow().is_empty());
}
