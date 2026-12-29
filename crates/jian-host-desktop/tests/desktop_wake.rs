//! Desktop wake coalescing bridge.

use jian_host_desktop::wake::WakeCoalescer;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[test]
fn repeated_wakes_coalesce_until_taken() {
    let notified = Arc::new(AtomicUsize::new(0));
    let counter = notified.clone();
    let coalescer = WakeCoalescer::new(move || {
        counter.fetch_add(1, Ordering::AcqRel);
    });
    let notifier = coalescer.notifier();
    for _ in 0..10 {
        notifier.notify();
    }
    assert_eq!(notified.load(Ordering::Acquire), 1);
    assert!(coalescer.take(), "one pending wake was recorded");
    assert!(!coalescer.take(), "taking twice does not duplicate work");
    notifier.notify();
    assert_eq!(notified.load(Ordering::Acquire), 2);
}

#[test]
fn wake_after_drop_of_owner_does_not_panic() {
    let notified = Arc::new(AtomicUsize::new(0));
    let counter = notified.clone();
    let notifier = {
        let coalescer = WakeCoalescer::new(move || {
            counter.fetch_add(1, Ordering::AcqRel);
        });
        coalescer.notifier()
    };
    notifier.notify();
    assert_eq!(notified.load(Ordering::Acquire), 1);
}
