//! Host-owned trusted interaction grants for sensitive desktop effects.
//!
//! A grant is issued only at meaningful native input points (mouse press,
//! non-repeat key press, touch start), is bound to the current document
//! generation, expires after a short TTL, allows only declared effect
//! classes, and is consumed by the first sensitive operation that uses it.
//! Replays, delayed chains, reloads, focus loss, and missing activation are
//! rejected without falling back to another adapter.

use jian_core::action::context::EffectRequestContext;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use winit::event::{ElementState, TouchPhase, WindowEvent};

pub const DEFAULT_TRUSTED_INPUT_TTL_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustedInputKind {
    MousePress,
    KeyPress,
    TouchStart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustedEffect {
    Clipboard,
    OpenUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedEffects(u8);

impl TrustedEffects {
    pub const NONE: Self = Self(0);
    pub const CLIPBOARD: Self = Self(1);
    pub const OPEN_URL: Self = Self(2);
    pub const ALL: Self = Self(Self::CLIPBOARD.0 | Self::OPEN_URL.0);

    pub fn contains(self, effect: TrustedEffect) -> bool {
        let bit = match effect {
            TrustedEffect::Clipboard => Self::CLIPBOARD.0,
            TrustedEffect::OpenUrl => Self::OPEN_URL.0,
        };
        self.0 & bit != 0
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustedInputRejection {
    NoActivation,
    ReplayOrSuperseded,
    Expired,
    WrongDocument,
    EffectNotAllowed,
}

impl fmt::Display for TrustedInputRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrustedInputRejection::NoActivation => {
                write!(formatter, "interactive user input required")
            }
            TrustedInputRejection::ReplayOrSuperseded => {
                write!(
                    formatter,
                    "interaction grant was already used or superseded"
                )
            }
            TrustedInputRejection::Expired => write!(formatter, "interaction grant expired"),
            TrustedInputRejection::WrongDocument => {
                write!(formatter, "interaction grant belongs to another document")
            }
            TrustedInputRejection::EffectNotAllowed => {
                write!(formatter, "effect is not allowed by this interaction grant")
            }
        }
    }
}

struct Grant {
    id: u64,
    issued_at_ms: u64,
    document_generation: u64,
    effects: TrustedEffects,
}

struct ManagerState {
    next_id: u64,
    active: Option<Grant>,
    ttl_ms: u64,
}

#[derive(Clone)]
pub struct TrustedInputManager(Rc<RefCell<ManagerState>>);

impl Default for TrustedInputManager {
    fn default() -> Self {
        Self::new(DEFAULT_TRUSTED_INPUT_TTL_MS)
    }
}

impl TrustedInputManager {
    pub fn new(ttl_ms: u64) -> Self {
        Self(Rc::new(RefCell::new(ManagerState {
            next_id: 0,
            active: None,
            ttl_ms,
        })))
    }

    pub fn issue(&self, effects: TrustedEffects, document_generation: u64, now_ms: u64) -> u64 {
        let mut state = self.0.borrow_mut();
        state.next_id = state.next_id.wrapping_add(1).max(1);
        let id = state.next_id;
        state.active = Some(Grant {
            id,
            issued_at_ms: now_ms,
            document_generation,
            effects,
        });
        id
    }

    /// Issue a fresh single-use grant for a meaningful native input point.
    pub fn issue_for_input(
        &self,
        _kind: TrustedInputKind,
        document_generation: u64,
        now_ms: u64,
    ) -> u64 {
        self.issue(TrustedEffects::ALL, document_generation, now_ms)
    }

    pub fn verify_and_consume(
        &self,
        effect: TrustedEffect,
        ctx: &EffectRequestContext,
    ) -> Result<(), TrustedInputRejection> {
        let mut state = self.0.borrow_mut();
        let Some(activation) = ctx.activation else {
            return Err(TrustedInputRejection::NoActivation);
        };
        let Some(grant) = state.active.as_ref() else {
            return Err(TrustedInputRejection::ReplayOrSuperseded);
        };
        if grant.id != activation {
            return Err(TrustedInputRejection::ReplayOrSuperseded);
        }
        let wrong_document = grant.document_generation != ctx.document_generation;
        let expired = ctx.at_ms < grant.issued_at_ms
            || ctx.at_ms.saturating_sub(grant.issued_at_ms) >= state.ttl_ms;
        let allowed = grant.effects.contains(effect);
        if wrong_document {
            state.active = None;
            return Err(TrustedInputRejection::WrongDocument);
        }
        if expired {
            state.active = None;
            return Err(TrustedInputRejection::Expired);
        }
        if !allowed {
            return Err(TrustedInputRejection::EffectNotAllowed);
        }
        state.active = None;
        Ok(())
    }

    pub fn invalidate_all(&self) {
        self.0.borrow_mut().active = None;
    }

    pub fn has_active(&self) -> bool {
        self.0.borrow().active.is_some()
    }
}

pub fn classify_mouse_press(pressed: bool) -> Option<TrustedInputKind> {
    pressed.then_some(TrustedInputKind::MousePress)
}

pub fn classify_key_press(
    state: ElementState,
    repeat: bool,
    is_synthetic: bool,
) -> Option<TrustedInputKind> {
    (state == ElementState::Pressed && !repeat && !is_synthetic)
        .then_some(TrustedInputKind::KeyPress)
}

pub fn classify_touch_phase(phase: TouchPhase) -> Option<TrustedInputKind> {
    matches!(phase, TouchPhase::Started).then_some(TrustedInputKind::TouchStart)
}

/// Only meaningful native input points can certify sensitive effects.
/// Releases, key repeats, synthetic/non-input events, and touch move/end
/// phases never issue a grant.
pub fn trusted_input_kind(event: &WindowEvent) -> Option<TrustedInputKind> {
    match event {
        WindowEvent::MouseInput { state, .. } => {
            classify_mouse_press(*state == ElementState::Pressed)
        }
        WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } => classify_key_press(event.state, event.repeat, *is_synthetic),
        WindowEvent::Touch(touch) => classify_touch_phase(touch.phase),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::{DeviceId, MouseButton};

    fn ctx(activation: Option<u64>, generation: u64, at_ms: u64) -> EffectRequestContext {
        EffectRequestContext {
            activation,
            document_generation: generation,
            at_ms,
            ..EffectRequestContext::default()
        }
    }

    #[test]
    fn only_meaningful_input_points_issue_grants() {
        let press = WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Left,
        };
        let release = WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Left,
        };
        assert_eq!(
            trusted_input_kind(&press),
            Some(TrustedInputKind::MousePress)
        );
        assert_eq!(trusted_input_kind(&release), None);
        assert_eq!(
            classify_key_press(ElementState::Pressed, false, false),
            Some(TrustedInputKind::KeyPress)
        );
        assert_eq!(classify_key_press(ElementState::Pressed, true, false), None);
        assert_eq!(
            classify_key_press(ElementState::Pressed, false, true),
            None,
            "synthetic key presses must not certify user intent"
        );
        assert_eq!(
            classify_key_press(ElementState::Released, false, false),
            None
        );
        assert_eq!(
            classify_touch_phase(TouchPhase::Started),
            Some(TrustedInputKind::TouchStart)
        );
        assert_eq!(classify_touch_phase(TouchPhase::Moved), None);
        assert_eq!(classify_touch_phase(TouchPhase::Ended), None);
        assert_eq!(classify_touch_phase(TouchPhase::Cancelled), None);
        assert_eq!(
            trusted_input_kind(&WindowEvent::CursorMoved {
                device_id: DeviceId::dummy(),
                position: winit::dpi::PhysicalPosition::new(1.0, 2.0),
            }),
            None
        );
    }

    #[test]
    fn grant_is_fresh_document_bound_single_use_and_effect_scoped() {
        let manager = TrustedInputManager::new(5_000);
        let id = manager.issue_for_input(TrustedInputKind::MousePress, 7, 1_000);
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::OpenUrl, &ctx(Some(id), 8, 1_001)),
            Err(TrustedInputRejection::WrongDocument)
        );
        assert!(!manager.has_active(), "wrong document consumes stale grant");

        let id = manager.issue_for_input(TrustedInputKind::MousePress, 7, 1_000);
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::Clipboard, &ctx(Some(id), 7, 1_001)),
            Ok(())
        );
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::Clipboard, &ctx(Some(id), 7, 1_002)),
            Err(TrustedInputRejection::ReplayOrSuperseded)
        );

        let id = manager.issue_for_input(TrustedInputKind::KeyPress, 7, 2_000);
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::OpenUrl, &ctx(Some(id), 7, 2_000 + 5_000)),
            Err(TrustedInputRejection::Expired)
        );
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::OpenUrl, &ctx(None, 7, 2_000)),
            Err(TrustedInputRejection::NoActivation)
        );

        let id = manager.issue(TrustedEffects::CLIPBOARD, 7, 3_000);
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::OpenUrl, &ctx(Some(id), 7, 3_001)),
            Err(TrustedInputRejection::EffectNotAllowed)
        );
        assert_eq!(
            manager.verify_and_consume(TrustedEffect::Clipboard, &ctx(Some(id), 7, 3_002)),
            Ok(())
        );
    }
}
