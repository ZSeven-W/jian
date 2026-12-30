//! Desktop host effect sink for focus/blur/dismiss_keyboard requests.
//!
//! EffectSink remains first in the core action priority chain. This adapter
//! accepts the platform-neutral focus effects and queues them for the host's
//! main thread; all other effect classes return `Unsupported` so their
//! existing desktop fallbacks (feedback overlay, platform services, clipboard)
//! keep running unchanged.

use jian_core::action::context::EffectRequestContext;
use jian_core::action::services::effect_sink::{EffectOutcome, EffectRequest, EffectSink};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

pub type DesktopEffectQueue = Rc<RefCell<VecDeque<EffectRequest>>>;

#[derive(Clone)]
pub struct DesktopEffectSink {
    pending: DesktopEffectQueue,
}

impl DesktopEffectSink {
    pub fn new() -> (Self, DesktopEffectQueue) {
        let pending = Rc::new(RefCell::new(VecDeque::new()));
        (
            Self {
                pending: pending.clone(),
            },
            pending,
        )
    }
}

impl EffectSink for DesktopEffectSink {
    fn request(&self, _ctx: &EffectRequestContext, request: &EffectRequest) -> EffectOutcome {
        match request {
            EffectRequest::FocusNode { .. }
            | EffectRequest::BlurFocus
            | EffectRequest::DismissKeyboard => {
                self.pending.borrow_mut().push_back(request.clone());
                EffectOutcome::Accepted
            }
            _ => EffectOutcome::Unsupported,
        }
    }
}
