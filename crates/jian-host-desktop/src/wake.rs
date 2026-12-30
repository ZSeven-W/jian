//! Thread-safe wake coalescing for the desktop event loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct WakeState {
    pending: AtomicBool,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Cloneable notifier safe to hand to background task wakers.
#[derive(Clone)]
pub struct WakeNotifier {
    state: Arc<WakeState>,
}

impl WakeNotifier {
    pub fn notify(&self) {
        if !self.state.pending.swap(true, Ordering::AcqRel) {
            (self.state.notify)();
        }
    }
}

/// Coalesces duplicate background wakeups into a single event-loop wakeup
/// until the host consumes the pending notification with [`Self::take`].
pub struct WakeCoalescer {
    state: Arc<WakeState>,
}

impl WakeCoalescer {
    pub fn new(notify: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(WakeState {
                pending: AtomicBool::new(false),
                notify: Arc::new(notify),
            }),
        }
    }

    pub fn notifier(&self) -> WakeNotifier {
        WakeNotifier {
            state: self.state.clone(),
        }
    }

    pub fn take(&self) -> bool {
        self.state.pending.swap(false, Ordering::AcqRel)
    }

    pub fn runtime_notifier(&self) -> Arc<dyn Fn() + Send + Sync> {
        let notifier = self.notifier();
        Arc::new(move || notifier.notify())
    }
}
