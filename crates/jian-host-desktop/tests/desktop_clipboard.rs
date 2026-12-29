#![cfg(feature = "clipboard")]
//! Desktop clipboard lazy initialization and trusted-intent enforcement.

use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::ClipboardService;
use jian_host_desktop::services::clipboard::{ClipboardBackend, DesktopClipboard};
use jian_host_desktop::trusted_input::{TrustedInputKind, TrustedInputManager};
use std::cell::RefCell;
use std::rc::Rc;

struct FakeBackend {
    value: Rc<RefCell<String>>,
    reads: Rc<RefCell<usize>>,
    writes: Rc<RefCell<usize>>,
    fail_read: bool,
    fail_write: bool,
}

impl ClipboardBackend for FakeBackend {
    fn read_text(&mut self) -> Result<String, String> {
        *self.reads.borrow_mut() += 1;
        if self.fail_read {
            Err("non-text".into())
        } else {
            Ok(self.value.borrow().clone())
        }
    }

    fn write_text(&mut self, text: &str) -> Result<(), String> {
        *self.writes.borrow_mut() += 1;
        if self.fail_write {
            return Err("write failed".into());
        }
        *self.value.borrow_mut() = text.to_owned();
        Ok(())
    }
}

fn context(activation: Option<u64>, generation: u64, at_ms: u64) -> EffectRequestContext {
    EffectRequestContext {
        activation,
        document_generation: generation,
        at_ms,
        ..EffectRequestContext::default()
    }
}

type FakeClipboardParts = (
    DesktopClipboard,
    TrustedInputManager,
    Rc<RefCell<String>>,
    Rc<RefCell<usize>>,
    Rc<RefCell<usize>>,
);

fn fake_clipboard(fail_read: bool, fail_write: bool) -> FakeClipboardParts {
    let value = Rc::new(RefCell::new(String::new()));
    let reads = Rc::new(RefCell::new(0));
    let writes = Rc::new(RefCell::new(0));
    let backend_value = value.clone();
    let backend_reads = reads.clone();
    let backend_writes = writes.clone();
    let trusted = TrustedInputManager::new(5_000);
    let clipboard = DesktopClipboard::with_trusted_input(
        move || {
            Ok(Box::new(FakeBackend {
                value: backend_value.clone(),
                reads: backend_reads.clone(),
                writes: backend_writes.clone(),
                fail_read,
                fail_write,
            }))
        },
        trusted.clone(),
    );
    (clipboard, trusted, value, reads, writes)
}

#[test]
fn desktop_clipboard_is_lazy_init_failure_is_diagnosable() {
    let init_calls = Rc::new(RefCell::new(0));
    let calls = init_calls.clone();
    let trusted = TrustedInputManager::default();
    let clipboard = DesktopClipboard::with_trusted_input(
        move || {
            *calls.borrow_mut() += 1;
            Err("no display".into())
        },
        trusted.clone(),
    );
    assert_eq!(*init_calls.borrow(), 0, "lazy: no init until used");
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 10);
    let err =
        futures::executor::block_on(clipboard.read_text_with_context(&context(Some(id), 1, 11)))
            .expect_err("init failure must surface");
    assert!(err.to_string().contains("clipboard unavailable"), "{err}");
    assert_eq!(*init_calls.borrow(), 1);
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 20);
    let err = futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(id), 1, 21), "x"),
    )
    .expect_err("remembered init failure must surface");
    assert!(err.to_string().contains("clipboard unavailable"), "{err}");
    assert_eq!(
        *init_calls.borrow(),
        1,
        "remembered init failure is diagnosable"
    );
}

#[test]
fn desktop_clipboard_requires_fresh_trusted_intent_and_only_calls_backend_once() {
    let (clipboard, trusted, value, reads, writes) = fake_clipboard(false, false);
    let text = "中文🙂\nline";

    assert!(futures::executor::block_on(clipboard.read_text()).is_err());
    assert!(futures::executor::block_on(clipboard.write_text("x")).is_err());
    assert!(
        futures::executor::block_on(clipboard.read_text_with_context(&context(None, 1, 10)))
            .is_err()
    );
    assert!(futures::executor::block_on(
        clipboard.write_text_with_context(&context(None, 1, 10), "x")
    )
    .is_err());

    let expired = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 100);
    assert!(futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(expired), 1, 5_100), text)
    )
    .is_err());
    let wrong_doc = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 100);
    assert!(futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(wrong_doc), 2, 101), text)
    )
    .is_err());
    assert_eq!(*reads.borrow(), 0);
    assert_eq!(*writes.borrow(), 0, "denied calls never touch the backend");

    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 200);
    futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(id), 1, 201), text),
    )
    .unwrap();
    assert_eq!(*writes.borrow(), 1);
    assert_eq!(&*value.borrow(), text);

    // Replay of the consumed grant is rejected without calling the backend.
    assert!(futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(id), 1, 202), "again")
    )
    .is_err());
    assert_eq!(*writes.borrow(), 1);

    let read_id = trusted.issue_for_input(TrustedInputKind::KeyPress, 1, 300);
    assert_eq!(
        futures::executor::block_on(clipboard.read_text_with_context(&context(
            Some(read_id),
            1,
            301
        )))
        .unwrap(),
        text
    );
    assert_eq!(*reads.borrow(), 1);

    // A second sensitive operation requires a fresh interaction.
    let second = trusted.issue_for_input(TrustedInputKind::TouchStart, 1, 400);
    assert_eq!(
        futures::executor::block_on(clipboard.read_text_with_context(&context(
            Some(second),
            1,
            401
        )))
        .unwrap(),
        text
    );
    assert_eq!(*reads.borrow(), 2);
}

#[test]
fn desktop_clipboard_non_text_and_write_failures_surface() {
    let (clipboard, trusted, _value, reads, writes) = fake_clipboard(true, false);
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 10);
    let err =
        futures::executor::block_on(clipboard.read_text_with_context(&context(Some(id), 1, 11)))
            .expect_err("non-text must fail");
    assert!(
        err.to_string().contains("clipboard operation failed"),
        "{err}"
    );
    assert_eq!(*reads.borrow(), 1);
    assert_eq!(*writes.borrow(), 0);

    let (clipboard, trusted, _value, _reads, writes) = fake_clipboard(false, true);
    let id = trusted.issue_for_input(TrustedInputKind::MousePress, 1, 20);
    let err = futures::executor::block_on(
        clipboard.write_text_with_context(&context(Some(id), 1, 21), "x"),
    )
    .expect_err("write failure must surface");
    assert!(
        err.to_string().contains("clipboard operation failed"),
        "{err}"
    );
    assert_eq!(*writes.borrow(), 1);
}
