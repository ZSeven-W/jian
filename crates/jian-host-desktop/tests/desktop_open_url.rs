//! Desktop open_url service intent and system opener behavior.

use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::{OpenUrlOutcome, PlatformService};
use jian_host_desktop::services::DesktopOpenUrl;
use jian_host_desktop::trusted_input::{TrustedInputKind, TrustedInputManager};
use std::cell::RefCell;
use std::rc::Rc;

fn ctx(activation: Option<u64>, generation: u64, at_ms: u64) -> EffectRequestContext {
    EffectRequestContext {
        activation,
        document_generation: generation,
        at_ms,
        ..EffectRequestContext::default()
    }
}

#[test]
fn desktop_requires_fresh_single_use_grant_and_opens_once() {
    let calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let log = calls.clone();
    let trusted = TrustedInputManager::new(5_000);
    let service = DesktopOpenUrl::with_trusted_input(
        move |url| {
            log.borrow_mut().push(url.to_owned());
            Ok(())
        },
        trusted.clone(),
    );
    let url = "https://example.test/a%2Fb?next=https%3A%2F%2Fx.test%2F&q=值#f";

    // No activation.
    assert_eq!(
        service.request_open_url(&ctx(None, 3, 100), url),
        OpenUrlOutcome::Rejected
    );
    assert!(calls.borrow().is_empty());

    // Delayed use after TTL is rejected and consumes nothing.
    let expired_id = trusted.issue_for_input(TrustedInputKind::MousePress, 3, 100);
    assert_eq!(
        service.request_open_url(&ctx(Some(expired_id), 3, 5_101), url),
        OpenUrlOutcome::Rejected
    );
    assert!(calls.borrow().is_empty());

    // Fresh grant opens exactly once.
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 3, 200);
    assert_eq!(
        service.request_open_url(&ctx(Some(id), 3, 201), url),
        OpenUrlOutcome::Accepted
    );
    assert_eq!(calls.borrow().as_slice(), [url.to_owned()]);
    // Replay of the same activation is rejected.
    assert_eq!(
        service.request_open_url(&ctx(Some(id), 3, 202), url),
        OpenUrlOutcome::Rejected
    );
    assert_eq!(calls.borrow().len(), 1);

    // Grant bound to another document generation is rejected.
    let wrong_generation = trusted.issue_for_input(TrustedInputKind::MousePress, 3, 300);
    assert_eq!(
        service.request_open_url(&ctx(Some(wrong_generation), 4, 301), url),
        OpenUrlOutcome::Rejected
    );
    assert_eq!(calls.borrow().len(), 1);

    // Focus loss / explicit invalidation rejects an unused grant.
    let invalidated = trusted.issue_for_input(TrustedInputKind::MousePress, 3, 350);
    trusted.invalidate_all();
    assert_eq!(
        service.request_open_url(&ctx(Some(invalidated), 3, 351), url),
        OpenUrlOutcome::Rejected
    );
    assert_eq!(calls.borrow().len(), 1);

    // A second interaction is required for the second open.
    let second = trusted.issue_for_input(TrustedInputKind::KeyPress, 3, 400);
    assert_eq!(
        service.request_open_url(&ctx(Some(second), 3, 401), url),
        OpenUrlOutcome::Accepted
    );
    assert_eq!(calls.borrow().len(), 2);
}

#[test]
fn desktop_rejects_invalid_urls_without_calling_opener_or_consuming_grant() {
    let calls = Rc::new(RefCell::new(0usize));
    let counter = calls.clone();
    let trusted = TrustedInputManager::default();
    let service = DesktopOpenUrl::with_trusted_input(
        move |_| {
            *counter.borrow_mut() += 1;
            Ok(())
        },
        trusted.clone(),
    );
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 10);
    let request_ctx = ctx(Some(id), 1, 11);
    for bad in [
        "file:///tmp/x",
        "javascript:alert(1)",
        "https://u:p@x.test/",
    ] {
        let outcome = service.request_open_url(&request_ctx, bad);
        assert!(
            matches!(outcome, OpenUrlOutcome::Rejected | OpenUrlOutcome::Failed),
            "{bad}: {outcome:?}"
        );
    }
    assert_eq!(*calls.borrow(), 0);
    assert_eq!(
        service.request_open_url(&request_ctx, "https://example.test/"),
        OpenUrlOutcome::Accepted
    );
    assert_eq!(*calls.borrow(), 1);
}

#[test]
fn desktop_system_failure_is_distinguished_and_consumes_grant() {
    let calls = Rc::new(RefCell::new(0usize));
    let counter = calls.clone();
    let trusted = TrustedInputManager::default();
    let service = DesktopOpenUrl::with_trusted_input(
        move |_| {
            *counter.borrow_mut() += 1;
            Err(jian_core::action::services::ServiceError("failed".into()))
        },
        trusted.clone(),
    );
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 20);
    let request_ctx = ctx(Some(id), 1, 21);
    assert_eq!(
        service.request_open_url(&request_ctx, "https://example.test/"),
        OpenUrlOutcome::Failed
    );
    assert_eq!(*calls.borrow(), 1);
    assert_eq!(
        service.request_open_url(&request_ctx, "https://example.test/"),
        OpenUrlOutcome::Rejected
    );
    assert_eq!(*calls.borrow(), 1);
}
