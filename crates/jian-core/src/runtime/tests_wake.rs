// Background task wake notifications.

use super::{ExecOutcome, Runtime};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;

struct Gate {
    ready: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Future for Gate {
    type Output = ExecOutcome;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.ready.load(Ordering::Acquire) {
            Poll::Ready(ExecOutcome {
                result: Ok(()),
                warnings: Vec::new(),
            })
        } else {
            *self.waker.lock().unwrap() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

fn gate() -> (Gate, Arc<AtomicBool>, Arc<Mutex<Option<Waker>>>) {
    let ready = Arc::new(AtomicBool::new(false));
    let waker = Arc::new(Mutex::new(None));
    (
        Gate {
            ready: ready.clone(),
            waker: waker.clone(),
        },
        ready,
        waker,
    )
}

fn wake_gate(ready: &AtomicBool, waker: &Mutex<Option<Waker>>) {
    ready.store(true, Ordering::Release);
    waker.lock().unwrap().take().expect("waker registered").wake();
}

fn counting_notifier() -> (Arc<AtomicUsize>, Arc<dyn Fn() + Send + Sync>) {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    (
        count,
        Arc::new(move || {
            counter.fetch_add(1, Ordering::AcqRel);
        }),
    )
}

#[test]
fn external_wake_notifies_and_refreshes_exactly_once() {
    let mut rt = Runtime::new();
    let (notifications, notifier) = counting_notifier();
    rt.set_wake_notifier(Some(notifier));

    let (future, ready, waker) = gate();
    rt.task_queue
        .spawn_future(future, rt.document_generation, Some("gate".into()));
    rt.frame_presented();
    let first = rt.pump(0);
    assert!(!first.needs_paint);
    assert_eq!(notifications.load(Ordering::Acquire), 0);

    wake_gate(&ready, &waker);
    assert!(notifications.load(Ordering::Acquire) >= 1);

    let refreshed = rt.pump(10);
    assert!(refreshed.needs_paint, "completion must refresh the frame");
    assert_eq!(rt.debug_action_task_count(), 0);
    rt.frame_presented();
    let idle = rt.pump(20);
    assert!(!idle.needs_paint, "idle pump must not keep repainting");
}

#[test]
fn concurrent_wakes_complete_every_task() {
    let mut rt = Runtime::new();
    let (notifications, notifier) = counting_notifier();
    rt.set_wake_notifier(Some(notifier));
    let (f1, ready1, waker1) = gate();
    let (f2, ready2, waker2) = gate();
    rt.task_queue
        .spawn_future(f1, rt.document_generation, Some("one".into()));
    rt.task_queue
        .spawn_future(f2, rt.document_generation, Some("two".into()));
    rt.pump(0);
    assert_eq!(rt.debug_action_task_count(), 2);

    let t1 = thread::spawn(move || wake_gate(&ready1, &waker1));
    let t2 = thread::spawn(move || wake_gate(&ready2, &waker2));
    t1.join().unwrap();
    t2.join().unwrap();
    assert!(notifications.load(Ordering::Acquire) >= 2);

    rt.pump(10);
    assert_eq!(rt.debug_action_task_count(), 0);
}

#[test]
fn late_wake_after_cancel_and_drop_is_safe() {
    let (notifications, notifier) = counting_notifier();
    let mut rt = Runtime::new();
    rt.set_wake_notifier(Some(notifier));
    let (future, ready, waker) = gate();
    rt.task_queue
        .spawn_future(future, rt.document_generation, Some("late".into()));
    rt.pump(0);
    rt.task_queue.cancel_all();
    drop(rt);
    wake_gate(&ready, &waker);
    assert!(notifications.load(Ordering::Acquire) >= 1);
}

#[test]
fn idle_runtime_never_notifies_or_spins() {
    let mut rt = Runtime::new();
    let (notifications, notifier) = counting_notifier();
    rt.set_wake_notifier(Some(notifier));
    rt.frame_presented();
    for now in 0..20 {
        let directive = rt.pump(now);
        assert!(!directive.needs_paint);
        assert_eq!(directive.next_wake_ms, None);
    }
    assert_eq!(notifications.load(Ordering::Acquire), 0);
}
