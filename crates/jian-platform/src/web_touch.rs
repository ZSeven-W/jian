//! Web mobile touch, stylus, gesture, `VisualViewport`, density switching, and
//! `16px` IME proxy contracts.
//!
//! All state-machine logic is pure Rust and 100% testable on the host. When
//! compiled for `target_arch = "wasm32"` with the `web-dom` feature enabled,
//! thin DOM helpers bind these contracts directly to browser elements.

use std::collections::BTreeMap;

use crate::event::{Density, PointerEventData, PointerKind, PointerPhase, SizeClass};
pub use crate::web_aria::{
    AriaLive, AriaRole, SpatialAriaMirror, SpatialAriaNode, SpatialAriaPatch,
};

/// Minimum font size in CSS px for the hidden `<textarea>` IME proxy.
/// iOS Safari zooms the viewport whenever a focused input has `font-size < 16px`.
pub const IME_PROXY_MIN_FONT_SIZE_PX: f32 = 16.0;

/// Long-press threshold in milliseconds before triggering a context menu.
pub const LONG_PRESS_DURATION_MS: f64 = 450.0;

/// Minimum hit target extent in `Density::Touch`.
pub const TOUCH_MIN_HIT_TARGET_PX: f32 = 44.0;

/// Canvas control-point touch radius in `Density::Touch`.
pub const TOUCH_CANVAS_HANDLE_RADIUS_PX: f32 = 22.0;

/// Mandatory CSS rules injected onto the Web `<canvas>` to prevent browser
/// scroll/zoom/callout interception during pointer gestures.
pub const CANVAS_TOUCH_CSS: &str = "touch-action:none;user-select:none;\
-webkit-user-select:none;-webkit-touch-callout:none;overscroll-behavior:none;";

/// Configuration tuning for [`WebPointerStateMachine`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WebPointerConfig {
    /// Duration a stationary single touch must be held for context menu (ms).
    pub long_press_ms: f64,
    /// Maximum pointer drift in CSS px before cancelling long-press.
    pub long_press_slop_px: f32,
    /// Grace window (ms) after a `Pen` pointer lifts during which stray palm
    /// `Touch` contacts remain rejected.
    pub pen_palm_grace_ms: f64,
}

impl Default for WebPointerConfig {
    fn default() -> Self {
        Self {
            long_press_ms: LONG_PRESS_DURATION_MS,
            long_press_slop_px: 10.0,
            pen_palm_grace_ms: 150.0,
        }
    }
}

/// Disposition of an incoming pointer sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerAction {
    /// Sample accepted and routed into gesture outputs.
    Accepted,
    /// Touch sample rejected because an active pen (or grace window) owns input.
    RejectedPalm,
}

/// High-level gesture / input outputs synthesized by [`WebPointerStateMachine`].
#[derive(Clone, Debug, PartialEq)]
pub enum WebGestureOutput {
    /// Single-pointer event forwarded to canvas / UI hit-testing.
    Pointer(PointerEventData),
    /// Two-finger pinch + pan delta centered at `(center_x, center_y)`.
    PinchPan {
        center_x: f32,
        center_y: f32,
        scale_delta: f32,
        pan_dx: f32,
        pan_dy: f32,
    },
    /// 450ms stationary touch hold triggered a context menu (shell may also
    /// trigger haptic micro-vibration).
    LongPressContextMenu { x: f32, y: f32, pointer_id: u64 },
    /// Gesture stream interrupted (`pointercancel`, `lostpointercapture`,
    /// `visibilitychange`, `blur`, or pen takeover).
    CancelActiveGesture,
}

#[derive(Clone, Copy, Debug)]
struct ActivePointer {
    kind: PointerKind,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug)]
struct LongPressCandidate {
    pointer_id: u64,
    start_x: f32,
    start_y: f32,
    start_ms: f64,
    fired: bool,
}

#[derive(Clone, Copy, Debug)]
struct PinchSnapshot {
    center_x: f32,
    center_y: f32,
    distance: f32,
}

/// Multi-pointer W3C `PointerEvent` state machine supporting palm rejection,
/// 450ms long-press, 2-finger pinch+pan midpoint math, and robust cancel
/// recovery.
#[derive(Clone, Debug)]
pub struct WebPointerStateMachine {
    config: WebPointerConfig,
    active: BTreeMap<u64, ActivePointer>,
    pen_active_ids: BTreeMap<u64, f64>,
    last_pen_end_ms: Option<f64>,
    long_press: Option<LongPressCandidate>,
    pinch: Option<PinchSnapshot>,
    last_pointer_kind: PointerKind,
}

impl Default for WebPointerStateMachine {
    fn default() -> Self {
        Self::new(WebPointerConfig::default())
    }
}

impl WebPointerStateMachine {
    pub fn new(config: WebPointerConfig) -> Self {
        Self {
            config,
            active: BTreeMap::new(),
            pen_active_ids: BTreeMap::new(),
            last_pen_end_ms: None,
            long_press: None,
            pinch: None,
            last_pointer_kind: PointerKind::Mouse,
        }
    }

    /// Most recent accepted pointer kind (used to drive [`resolve_density`]).
    pub fn last_pointer_kind(&self) -> PointerKind {
        self.last_pointer_kind
    }

    /// Number of currently pressed active pointers.
    pub fn active_pointer_count(&self) -> usize {
        self.active.len()
    }

    /// Whether palm rejection is currently suppressing touch input at `now_ms`.
    pub fn is_palm_rejection_active(&self, now_ms: f64) -> bool {
        if !self.pen_active_ids.is_empty() {
            return true;
        }
        self.last_pen_end_ms
            .is_some_and(|end| now_ms >= end && (now_ms - end) <= self.config.pen_palm_grace_ms)
    }

    /// Ingest a `PointerEventData` sample (including coalesced 120Hz pen
    /// samples) and return its disposition plus synthesized gesture outputs.
    pub fn on_pointer(
        &mut self,
        event: PointerEventData,
    ) -> (PointerAction, Vec<WebGestureOutput>) {
        let mut out = Vec::new();

        // Track active pen state (including hover) to reject palm touches.
        if event.kind == PointerKind::Pen {
            match event.phase {
                PointerPhase::Down | PointerPhase::Move | PointerPhase::Hover => {
                    self.pen_active_ids
                        .insert(event.pointer_id, event.timestamp_ms);
                    // Cancel any stray touch gestures already in flight.
                    if self.drop_all_touches() {
                        out.push(WebGestureOutput::CancelActiveGesture);
                    }
                }
                PointerPhase::Up | PointerPhase::Cancel => {
                    self.pen_active_ids.remove(&event.pointer_id);
                    self.last_pen_end_ms = Some(event.timestamp_ms);
                }
            }
        }

        // Palm rejection: drop touch samples while pen is active or in grace.
        if event.kind == PointerKind::Touch && self.is_palm_rejection_active(event.timestamp_ms) {
            self.active.remove(&event.pointer_id);
            if self
                .long_press
                .is_some_and(|c| c.pointer_id == event.pointer_id)
            {
                self.long_press = None;
            }
            return (PointerAction::RejectedPalm, out);
        }

        self.last_pointer_kind = event.kind;

        match event.phase {
            PointerPhase::Hover => {
                out.push(WebGestureOutput::Pointer(event));
            }
            PointerPhase::Down => {
                self.active.insert(
                    event.pointer_id,
                    ActivePointer {
                        kind: event.kind,
                        x: event.x,
                        y: event.y,
                    },
                );
                let touch_count = self.touch_count();
                if event.kind == PointerKind::Touch && touch_count == 1 {
                    self.long_press = Some(LongPressCandidate {
                        pointer_id: event.pointer_id,
                        start_x: event.x,
                        start_y: event.y,
                        start_ms: event.timestamp_ms,
                        fired: false,
                    });
                    self.pinch = None;
                    out.push(WebGestureOutput::Pointer(event));
                } else if event.kind == PointerKind::Touch && touch_count == 2 {
                    // Transition cleanly from single-finger drag/long-press to
                    // 2-finger pinch+pan.
                    self.long_press = None;
                    self.pinch = self.compute_pinch_snapshot();
                    out.push(WebGestureOutput::CancelActiveGesture);
                } else if event.kind == PointerKind::Touch && touch_count > 2 {
                    self.long_press = None;
                    self.pinch = None;
                } else {
                    self.long_press = None;
                    out.push(WebGestureOutput::Pointer(event));
                }
            }
            PointerPhase::Move => {
                if let Some(slot) = self.active.get_mut(&event.pointer_id) {
                    slot.x = event.x;
                    slot.y = event.y;
                }
                if self.touch_count() == 2 && event.kind == PointerKind::Touch {
                    if let (Some(prev), Some(next)) = (self.pinch, self.compute_pinch_snapshot()) {
                        let scale_delta = if prev.distance > 1e-3 && next.distance > 1e-3 {
                            next.distance / prev.distance
                        } else {
                            1.0
                        };
                        let pan_dx = next.center_x - prev.center_x;
                        let pan_dy = next.center_y - prev.center_y;
                        self.pinch = Some(next);
                        out.push(WebGestureOutput::PinchPan {
                            center_x: next.center_x,
                            center_y: next.center_y,
                            scale_delta,
                            pan_dx,
                            pan_dy,
                        });
                    } else {
                        self.pinch = self.compute_pinch_snapshot();
                    }
                } else {
                    if let Some(cand) = self.long_press {
                        if cand.pointer_id == event.pointer_id {
                            let dx = event.x - cand.start_x;
                            let dy = event.y - cand.start_y;
                            if dx.hypot(dy) > self.config.long_press_slop_px {
                                self.long_press = None;
                            }
                        }
                    }
                    out.push(WebGestureOutput::Pointer(event));
                }
            }
            PointerPhase::Up | PointerPhase::Cancel => {
                let was_pinching = self.pinch.is_some();
                self.active.remove(&event.pointer_id);
                if self
                    .long_press
                    .is_some_and(|cand| cand.pointer_id == event.pointer_id)
                {
                    self.long_press = None;
                }
                if self.touch_count() < 2 {
                    self.pinch = None;
                }
                if event.phase == PointerPhase::Cancel {
                    out.push(WebGestureOutput::CancelActiveGesture);
                } else if !was_pinching {
                    out.push(WebGestureOutput::Pointer(event));
                }
            }
        }

        (PointerAction::Accepted, out)
    }

    /// Poll time-based gestures (450ms long-press context menu).
    pub fn poll_timers(&mut self, now_ms: f64) -> Vec<WebGestureOutput> {
        let mut out = Vec::new();
        if let Some(cand) = self.long_press.as_mut() {
            if !cand.fired && (now_ms - cand.start_ms) >= self.config.long_press_ms {
                cand.fired = true;
                out.push(WebGestureOutput::LongPressContextMenu {
                    x: cand.start_x,
                    y: cand.start_y,
                    pointer_id: cand.pointer_id,
                });
            }
        }
        out
    }

    /// Reset all active pointers and gestures on `lostpointercapture`,
    /// `visibilitychange`, or window `blur`.
    pub fn cancel_all(&mut self) -> Vec<WebGestureOutput> {
        let had_any = !self.active.is_empty() || self.long_press.is_some() || self.pinch.is_some();
        self.active.clear();
        self.pen_active_ids.clear();
        self.long_press = None;
        self.pinch = None;
        if had_any {
            vec![WebGestureOutput::CancelActiveGesture]
        } else {
            Vec::new()
        }
    }

    fn touch_count(&self) -> usize {
        self.active
            .values()
            .filter(|p| p.kind == PointerKind::Touch)
            .count()
    }

    fn drop_all_touches(&mut self) -> bool {
        let before = self.active.len();
        self.active.retain(|_, p| p.kind != PointerKind::Touch);
        let removed = self.active.len() != before;
        if removed {
            self.long_press = None;
            self.pinch = None;
        }
        removed
    }

    fn compute_pinch_snapshot(&self) -> Option<PinchSnapshot> {
        let mut touches = self
            .active
            .values()
            .filter(|p| p.kind == PointerKind::Touch);
        let a = touches.next()?;
        let b = touches.next()?;
        if touches.next().is_some() {
            return None;
        }
        let center_x = 0.5 * (a.x + b.x);
        let center_y = 0.5 * (a.y + b.y);
        let distance = (b.x - a.x).hypot(b.y - a.y);
        Some(PinchSnapshot {
            center_x,
            center_y,
            distance,
        })
    }
}

/// Compute the soft-keyboard occlusion height from `window.visualViewport`:
/// `keyboard_inset = max(0, innerHeight - vv.height - vv.offsetTop)`.
pub fn compute_visual_viewport_keyboard_inset(
    inner_height: f32,
    viewport_height: f32,
    offset_top: f32,
) -> f32 {
    if !inner_height.is_finite() || !viewport_height.is_finite() || !offset_top.is_finite() {
        return 0.0;
    }
    (inner_height - viewport_height - offset_top).max(0.0)
}

/// Dynamically select [`Density::Touch`] vs [`Density::Regular`] based on
/// viewport [`SizeClass`], most recent [`PointerKind`], and CSS
/// `(pointer: coarse)` media query.
pub const fn resolve_density(
    size_class: SizeClass,
    last_pointer: PointerKind,
    coarse_pointer_media: bool,
) -> Density {
    match last_pointer {
        PointerKind::Touch => Density::Touch,
        PointerKind::Pen => match size_class {
            SizeClass::Compact => Density::Touch,
            SizeClass::Medium | SizeClass::Expanded => Density::Regular,
        },
        PointerKind::Mouse => match size_class {
            SizeClass::Compact if coarse_pointer_media => Density::Touch,
            _ => Density::Regular,
        },
    }
}

/// Decision returned by [`WebImeProxyContract::plan_focus`] to guarantee iOS
/// Safari only calls `.focus()` inside a synchronous `pointerup`/`touchend`
/// user-activation stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImeFocusDecision {
    /// Call `textarea.focus()` immediately (we are inside a sync gesture stack).
    FocusNow,
    /// Defer `textarea.focus()` until the next synchronous `pointerup`/`touchend`.
    DeferUntilSyncUserGesture,
    /// Blur the hidden `<textarea>`.
    Blur,
    /// Focus state already matches.
    Noop,
}

/// Contract governing the Web hidden `<textarea>` IME proxy (`font-size: 16px`
/// + synchronous `pointerup`/`touchend` focus gate).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WebImeProxyContract {
    font_size_px: f32,
    want_focus: bool,
    dom_focused: bool,
    pending_focus: bool,
}

impl Default for WebImeProxyContract {
    fn default() -> Self {
        Self::new()
    }
}

impl WebImeProxyContract {
    pub const fn new() -> Self {
        Self {
            font_size_px: IME_PROXY_MIN_FONT_SIZE_PX,
            want_focus: false,
            dom_focused: false,
            pending_focus: false,
        }
    }

    /// Configured font size (always `>= 16.0` px to prevent iOS Safari zoom).
    pub const fn font_size_px(&self) -> f32 {
        self.font_size_px
    }

    /// Update desired font size, clamped to [`IME_PROXY_MIN_FONT_SIZE_PX`].
    pub fn set_font_size_px(&mut self, px: f32) {
        self.font_size_px = if px.is_finite() {
            px.max(IME_PROXY_MIN_FONT_SIZE_PX)
        } else {
            IME_PROXY_MIN_FONT_SIZE_PX
        };
    }

    /// Generate the inline CSS style for the hidden `<textarea>` anchored at
    /// `(left, top)` CSS px.
    pub fn textarea_style(&self, left: f32, top: f32) -> String {
        format!(
            "position:fixed;left:{}px;top:{}px;width:1px;height:1px;\
             font-size:{:.0}px;line-height:1;opacity:0;border:0;padding:0;margin:0;\
             pointer-events:none;resize:none;z-index:-1;",
            left.round() as i32,
            top.round() as i32,
            self.font_size_px.max(IME_PROXY_MIN_FONT_SIZE_PX),
        )
    }

    /// Decide whether to focus, defer, or blur the `<textarea>`.
    ///
    /// `in_sync_user_gesture` MUST be `true` only inside a native DOM
    /// `pointerup` / `touchend` callback stack.
    pub fn plan_focus(
        &mut self,
        want_focus: bool,
        dom_focused: bool,
        in_sync_user_gesture: bool,
    ) -> ImeFocusDecision {
        self.want_focus = want_focus;
        self.dom_focused = dom_focused;
        if !want_focus {
            self.pending_focus = false;
            return if dom_focused {
                ImeFocusDecision::Blur
            } else {
                ImeFocusDecision::Noop
            };
        }
        if dom_focused {
            self.pending_focus = false;
            return ImeFocusDecision::Noop;
        }
        if in_sync_user_gesture {
            self.pending_focus = false;
            ImeFocusDecision::FocusNow
        } else {
            self.pending_focus = true;
            ImeFocusDecision::DeferUntilSyncUserGesture
        }
    }

    /// Called synchronously inside a DOM `pointerup` / `touchend` listener to
    /// flush any deferred soft-keyboard activation.
    pub fn on_sync_pointer_up(&mut self, dom_focused: bool) -> ImeFocusDecision {
        if self.pending_focus || (self.want_focus && !dom_focused) {
            self.pending_focus = false;
            self.dom_focused = true;
            ImeFocusDecision::FocusNow
        } else {
            ImeFocusDecision::Noop
        }
    }
}

/// Optional `wasm32` DOM helpers applying the Web touch, `VisualViewport`, and
/// `16px` IME proxy contracts directly to browser nodes.
#[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
pub mod dom {
    use super::*;

    /// Apply [`CANVAS_TOUCH_CSS`] onto `canvas`.
    pub fn configure_canvas_touch(canvas: &web_sys::HtmlCanvasElement) {
        let _ = canvas.set_attribute("style", CANVAS_TOUCH_CSS);
    }

    /// Read the current keyboard occlusion inset from `window.visualViewport`
    /// if supported by the browser.
    pub fn read_visual_viewport_keyboard_inset(window: &web_sys::Window) -> f32 {
        let inner_height = window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let Some(vv) = window.visual_viewport() else {
            return 0.0;
        };
        let height = vv.height() as f32;
        let offset_top = vv.offset_top() as f32;
        compute_visual_viewport_keyboard_inset(inner_height, height, offset_top)
    }

    /// Apply the `16px` IME proxy style onto a hidden `<textarea>` and execute
    /// `decision`.
    pub fn apply_ime_proxy(
        textarea: &web_sys::HtmlTextAreaElement,
        contract: &WebImeProxyContract,
        caret_left: f32,
        caret_top: f32,
        decision: ImeFocusDecision,
    ) {
        let _ = textarea.set_attribute("style", &contract.textarea_style(caret_left, caret_top));
        match decision {
            ImeFocusDecision::FocusNow => {
                let _ = textarea.focus();
            }
            ImeFocusDecision::Blur => {
                let _ = textarea.blur();
            }
            ImeFocusDecision::DeferUntilSyncUserGesture | ImeFocusDecision::Noop => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u64, phase: PointerPhase, x: f32, y: f32, t: f64) -> PointerEventData {
        PointerEventData::new(id, PointerKind::Touch, phase, x, y, 0.5, None, t)
    }

    fn pen(id: u64, phase: PointerPhase, x: f32, y: f32, t: f64) -> PointerEventData {
        PointerEventData::new(
            id,
            PointerKind::Pen,
            phase,
            x,
            y,
            0.75,
            Some((15.0, -10.0)),
            t,
        )
    }

    #[test]
    fn palm_rejection_suppresses_touch_while_pen_active_and_during_grace() {
        let mut sm = WebPointerStateMachine::default();

        // Pen arrives (hover or down).
        let (action, _) = sm.on_pointer(pen(1, PointerPhase::Down, 100.0, 100.0, 10.0));
        assert_eq!(action, PointerAction::Accepted);

        // Palm touch while pen is down -> rejected.
        let (action, out) = sm.on_pointer(touch(2, PointerPhase::Down, 200.0, 220.0, 20.0));
        assert_eq!(action, PointerAction::RejectedPalm);
        assert!(out.is_empty());

        // Pen lifts at t = 100ms; touch at t = 180ms is within 150ms grace -> rejected.
        sm.on_pointer(pen(1, PointerPhase::Up, 110.0, 105.0, 100.0));
        let (action, _) = sm.on_pointer(touch(3, PointerPhase::Down, 200.0, 220.0, 180.0));
        assert_eq!(action, PointerAction::RejectedPalm);

        // Touch at t = 300ms (after grace) -> accepted.
        let (action, _) = sm.on_pointer(touch(4, PointerPhase::Down, 200.0, 220.0, 300.0));
        assert_eq!(action, PointerAction::Accepted);
    }

    #[test]
    fn long_press_triggers_at_450ms_and_cancels_on_move_past_slop() {
        let mut sm = WebPointerStateMachine::default();
        sm.on_pointer(touch(1, PointerPhase::Down, 50.0, 60.0, 100.0));

        assert!(sm.poll_timers(549.0).is_empty());
        assert_eq!(
            sm.poll_timers(550.0),
            vec![WebGestureOutput::LongPressContextMenu {
                x: 50.0,
                y: 60.0,
                pointer_id: 1,
            }]
        );
        // Fires only once per touch press.
        assert!(sm.poll_timers(700.0).is_empty());

        sm.on_pointer(touch(1, PointerPhase::Up, 50.0, 60.0, 710.0));

        // Second press moves 20px (> 10px slop) before 450ms -> no long-press.
        sm.on_pointer(touch(2, PointerPhase::Down, 50.0, 60.0, 800.0));
        sm.on_pointer(touch(2, PointerPhase::Move, 70.0, 60.0, 900.0));
        assert!(sm.poll_timers(1400.0).is_empty());
    }

    #[test]
    fn two_finger_pinch_and_pan_midpoint_math() {
        let mut sm = WebPointerStateMachine::default();
        sm.on_pointer(touch(1, PointerPhase::Down, 100.0, 100.0, 0.0));
        // Second finger joins at (200, 100): initial midpoint=(150, 100), dist=100.
        let (_, join_out) = sm.on_pointer(touch(2, PointerPhase::Down, 200.0, 100.0, 10.0));
        assert_eq!(join_out, vec![WebGestureOutput::CancelActiveGesture]);

        // Finger 2 moves to (300, 100): midpoint=(200, 100), dist=200 -> scale 2.0, pan_dx +50.
        let (_, move_out) = sm.on_pointer(touch(2, PointerPhase::Move, 300.0, 100.0, 20.0));
        assert_eq!(move_out.len(), 1);
        match move_out[0] {
            WebGestureOutput::PinchPan {
                center_x,
                center_y,
                scale_delta,
                pan_dx,
                pan_dy,
            } => {
                assert!((center_x - 200.0).abs() < 1e-4);
                assert!((center_y - 100.0).abs() < 1e-4);
                assert!((scale_delta - 2.0).abs() < 1e-4);
                assert!((pan_dx - 50.0).abs() < 1e-4);
                assert!(pan_dy.abs() < 1e-4);
            }
            ref other => panic!("expected PinchPan, got {other:?}"),
        }
    }

    #[test]
    fn visual_viewport_keyboard_inset_and_density_switching() {
        // innerHeight 844, vv.height 500, vv.offsetTop 20 => 324px keyboard.
        assert_eq!(
            compute_visual_viewport_keyboard_inset(844.0, 500.0, 20.0),
            324.0
        );
        // Overscroll / negative clamped to 0.
        assert_eq!(
            compute_visual_viewport_keyboard_inset(844.0, 860.0, 0.0),
            0.0
        );
        assert_eq!(
            compute_visual_viewport_keyboard_inset(f32::NAN, 500.0, 0.0),
            0.0
        );

        assert_eq!(
            resolve_density(SizeClass::Expanded, PointerKind::Touch, false),
            Density::Touch
        );
        assert_eq!(
            resolve_density(SizeClass::Expanded, PointerKind::Mouse, false),
            Density::Regular
        );
        assert_eq!(
            resolve_density(SizeClass::Compact, PointerKind::Mouse, true),
            Density::Touch
        );
        assert_eq!(Density::Touch.min_hit_target_px(), TOUCH_MIN_HIT_TARGET_PX);
        assert_eq!(
            Density::Touch.canvas_handle_radius_px(),
            TOUCH_CANVAS_HANDLE_RADIUS_PX
        );
    }

    #[test]
    fn ime_proxy_enforces_16px_and_sync_pointerup_focus() {
        let mut contract = WebImeProxyContract::new();
        contract.set_font_size_px(10.0);
        assert_eq!(contract.font_size_px(), 16.0);
        let style = contract.textarea_style(120.4, 240.6);
        assert!(style.contains("font-size:16px;"));
        assert!(style.contains("left:120px;top:241px;"));

        // Outside a synchronous user gesture, focus must be deferred for iOS.
        assert_eq!(
            contract.plan_focus(true, false, false),
            ImeFocusDecision::DeferUntilSyncUserGesture
        );
        // Inside pointerup/touchend, deferred focus executes immediately.
        assert_eq!(
            contract.on_sync_pointer_up(false),
            ImeFocusDecision::FocusNow
        );
        assert_eq!(
            contract.plan_focus(false, true, false),
            ImeFocusDecision::Blur
        );
    }
}
