//! Forward-compatibility pointer adapter bridging both `winit 0.30` split
//! mouse/touch events and `winit 0.31` unified pointer events into
//! [`PlatformEvent::Pointer`].
//!
//! Kept free of a direct `winit` dependency so `jian-platform` stays clean on
//! `wasm32`, iOS, Android, and HarmonyOS while desktop `casement` can swap
//! directly onto `winit 0.31` unified pointer traits with zero runtime churn.

use crate::event::{
    Modifiers, MouseButton, PlatformEvent, PointerEventData, PointerKind, PointerPhase,
};

/// Reserved pointer identifier for the desktop mouse cursor (touches offset by `+1`).
pub const WINIT_MOUSE_POINTER_ID: u64 = 0;

/// Mirror of `winit 0.30`'s `ElementState`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Winit30ElementState {
    Pressed,
    Released,
}

/// Mirror of `winit 0.30`'s `MouseButton`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Winit30MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
}

impl Winit30MouseButton {
    pub const fn to_mouse_button(self) -> Option<MouseButton> {
        match self {
            Self::Left => Some(MouseButton::Left),
            Self::Right => Some(MouseButton::Right),
            Self::Middle => Some(MouseButton::Middle),
            Self::Back => Some(MouseButton::Back),
            Self::Forward => Some(MouseButton::Forward),
            Self::Other(_) => None,
        }
    }
}

/// Mirror of `winit 0.30`'s `TouchPhase`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Winit30TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// Mirror of `winit 0.30`'s `Force` telemetry on touch contacts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Winit30Force {
    Calibrated {
        force: f64,
        max_possible_force: f64,
        altitude_angle: Option<f64>,
    },
    Normalized(f64),
}

impl Winit30Force {
    pub fn normalized_pressure(self) -> f32 {
        match self {
            Self::Calibrated {
                force,
                max_possible_force,
                ..
            } if max_possible_force.is_finite()
                && max_possible_force > 0.0
                && force.is_finite() =>
            {
                (force / max_possible_force).clamp(0.0, 1.0) as f32
            }
            Self::Normalized(p) if p.is_finite() => p.clamp(0.0, 1.0) as f32,
            _ => 1.0,
        }
    }
}

/// Split pointer-related events from `winit 0.30` (`WindowEvent`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Winit30PointerEvent {
    CursorMoved {
        physical_x: f64,
        physical_y: f64,
        timestamp_ms: f64,
    },
    CursorLeft {
        timestamp_ms: f64,
    },
    MouseInput {
        state: Winit30ElementState,
        button: Winit30MouseButton,
        timestamp_ms: f64,
    },
    Touch {
        id: u64,
        phase: Winit30TouchPhase,
        physical_x: f64,
        physical_y: f64,
        force: Option<Winit30Force>,
        timestamp_ms: f64,
    },
    ModifiersChanged(Modifiers),
}

/// Unified pointer device source matching `winit 0.31`'s `PointerSource`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Winit31PointerSource {
    Mouse,
    Touch { finger_id: u64 },
    TabletTool { tool_id: u64, is_eraser: bool },
    Unknown,
}

/// Unified pointer phase matching `winit 0.31`'s `PointerEntered`/`Moved`/`Button`/`Left`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Winit31PointerPhase {
    Entered,
    Moved,
    ButtonDown,
    ButtonUp,
    Left,
    Cancelled,
}

/// Stylus tilt telemetry in degrees (`-90.0..=90.0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Winit31Tilt {
    pub tilt_x_deg: f32,
    pub tilt_y_deg: f32,
}

/// Trait implemented by concrete `winit 0.31` unified pointer events so
/// `casement` plugs directly into [`WinitPointerNormalizer::translate_winit31`].
pub trait Winit31PointerEventLike {
    fn source(&self) -> Winit31PointerSource;
    fn phase(&self) -> Winit31PointerPhase;
    fn physical_position(&self) -> (f64, f64);
    fn pressure(&self) -> Option<f32>;
    fn tilt(&self) -> Option<Winit31Tilt>;
    fn button(&self) -> Option<MouseButton>;
    fn is_primary(&self) -> bool;
    fn timestamp_ms(&self) -> f64;
}

/// Concrete DTO mirroring a `winit 0.31` unified pointer event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Winit31UnifiedPointer {
    pub source: Winit31PointerSource,
    pub phase: Winit31PointerPhase,
    pub physical_x: f64,
    pub physical_y: f64,
    pub pressure: Option<f32>,
    pub tilt: Option<Winit31Tilt>,
    pub button: Option<MouseButton>,
    pub is_primary: bool,
    pub timestamp_ms: f64,
}

impl Winit31PointerEventLike for Winit31UnifiedPointer {
    fn source(&self) -> Winit31PointerSource {
        self.source
    }
    fn phase(&self) -> Winit31PointerPhase {
        self.phase
    }
    fn physical_position(&self) -> (f64, f64) {
        (self.physical_x, self.physical_y)
    }
    fn pressure(&self) -> Option<f32> {
        self.pressure
    }
    fn tilt(&self) -> Option<Winit31Tilt> {
        self.tilt
    }
    fn button(&self) -> Option<MouseButton> {
        self.button
    }
    fn is_primary(&self) -> bool {
        self.is_primary
    }
    fn timestamp_ms(&self) -> f64 {
        self.timestamp_ms
    }
}

/// Stateful pointer normalizer translating both `winit 0.30` split mouse/touch
/// streams and `winit 0.31` unified pointer events into [`PlatformEvent::Pointer`].
#[derive(Clone, Debug)]
pub struct WinitPointerNormalizer {
    dpr: f32,
    cursor_logical: (f32, f32),
    active_mouse_buttons: u8,
    modifiers: Modifiers,
    primary_touch_id: Option<u64>,
}

impl Default for WinitPointerNormalizer {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl WinitPointerNormalizer {
    pub fn new(dpr: f32) -> Self {
        Self {
            dpr: if dpr.is_finite() && dpr > 0.0 {
                dpr
            } else {
                1.0
            },
            cursor_logical: (0.0, 0.0),
            active_mouse_buttons: 0,
            modifiers: Modifiers::default(),
            primary_touch_id: None,
        }
    }

    pub fn set_dpr(&mut self, dpr: f32) {
        if dpr.is_finite() && dpr > 0.0 {
            self.dpr = dpr;
        }
    }

    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    pub fn dpr(&self) -> f32 {
        self.dpr
    }

    /// Translate one `winit 0.30` split pointer event into [`PlatformEvent::Pointer`].
    pub fn translate_winit30(&mut self, event: Winit30PointerEvent) -> Option<PlatformEvent> {
        match event {
            Winit30PointerEvent::ModifiersChanged(mods) => {
                self.modifiers = mods;
                None
            }
            Winit30PointerEvent::CursorMoved {
                physical_x,
                physical_y,
                timestamp_ms,
            } => {
                self.cursor_logical = self.to_logical(physical_x, physical_y);
                let down = self.active_mouse_buttons != 0;
                let phase = if down {
                    PointerPhase::Move
                } else {
                    PointerPhase::Hover
                };
                Some(self.mouse_event(phase, if down { 1.0 } else { 0.0 }, None, timestamp_ms))
            }
            Winit30PointerEvent::CursorLeft { timestamp_ms } => {
                Some(self.mouse_event(PointerPhase::Hover, 0.0, None, timestamp_ms))
            }
            Winit30PointerEvent::MouseInput {
                state,
                button,
                timestamp_ms,
            } => {
                let btn = button.to_mouse_button()?;
                let bit = button_bit(btn);
                let (phase, p) = match state {
                    Winit30ElementState::Pressed => {
                        self.active_mouse_buttons |= bit;
                        (PointerPhase::Down, 1.0)
                    }
                    Winit30ElementState::Released => {
                        self.active_mouse_buttons &= !bit;
                        (PointerPhase::Up, 0.0)
                    }
                };
                Some(self.mouse_event(phase, p, Some(btn), timestamp_ms))
            }
            Winit30PointerEvent::Touch {
                id,
                phase,
                physical_x,
                physical_y,
                force,
                timestamp_ms,
            } => {
                let (x, y) = self.to_logical(physical_x, physical_y);
                let pid = id.saturating_add(1);
                let mapped = match phase {
                    Winit30TouchPhase::Started => {
                        self.primary_touch_id.get_or_insert(pid);
                        PointerPhase::Down
                    }
                    Winit30TouchPhase::Moved => PointerPhase::Move,
                    Winit30TouchPhase::Ended => PointerPhase::Up,
                    Winit30TouchPhase::Cancelled => PointerPhase::Cancel,
                };
                let is_primary = self.primary_touch_id == Some(pid);
                let ended = matches!(mapped, PointerPhase::Up | PointerPhase::Cancel);
                if ended && is_primary {
                    self.primary_touch_id = None;
                }
                let p = if ended {
                    0.0
                } else {
                    force.map(Winit30Force::normalized_pressure).unwrap_or(1.0)
                };
                let mut ev = PointerEventData::new(
                    pid,
                    PointerKind::Touch,
                    mapped,
                    x,
                    y,
                    p,
                    None,
                    timestamp_ms,
                );
                ev.modifiers = self.modifiers;
                ev.is_primary = is_primary;
                Some(PlatformEvent::Pointer(ev))
            }
        }
    }

    /// Translate any `winit 0.31` unified pointer event into [`PlatformEvent::Pointer`].
    pub fn translate_winit31<E: Winit31PointerEventLike>(
        &mut self,
        event: &E,
    ) -> Option<PlatformEvent> {
        let (pid, kind) = match event.source() {
            Winit31PointerSource::Mouse | Winit31PointerSource::Unknown => {
                (WINIT_MOUSE_POINTER_ID, PointerKind::Mouse)
            }
            Winit31PointerSource::Touch { finger_id } => {
                (finger_id.saturating_add(1), PointerKind::Touch)
            }
            Winit31PointerSource::TabletTool { tool_id, .. } => {
                (tool_id.saturating_add(1), PointerKind::Pen)
            }
        };
        let (px, py) = event.physical_position();
        let (x, y) = self.to_logical(px, py);
        if kind == PointerKind::Mouse {
            self.cursor_logical = (x, y);
        }
        let btn = event.button();
        let idle_mouse = kind == PointerKind::Mouse && self.active_mouse_buttons == 0;
        let (phase, p) = match event.phase() {
            Winit31PointerPhase::Entered | Winit31PointerPhase::Left => (PointerPhase::Hover, 0.0),
            Winit31PointerPhase::Moved => {
                let p = event
                    .pressure()
                    .unwrap_or(if idle_mouse { 0.0 } else { 1.0 });
                let hover = (idle_mouse || kind == PointerKind::Pen) && p == 0.0;
                (
                    if hover {
                        PointerPhase::Hover
                    } else {
                        PointerPhase::Move
                    },
                    p,
                )
            }
            Winit31PointerPhase::ButtonDown => {
                if kind == PointerKind::Mouse {
                    if let Some(b) = btn {
                        self.active_mouse_buttons |= button_bit(b);
                    }
                }
                (PointerPhase::Down, event.pressure().unwrap_or(1.0))
            }
            Winit31PointerPhase::ButtonUp => {
                if kind == PointerKind::Mouse {
                    if let Some(b) = btn {
                        self.active_mouse_buttons &= !button_bit(b);
                    }
                }
                (PointerPhase::Up, 0.0)
            }
            Winit31PointerPhase::Cancelled => {
                if kind == PointerKind::Mouse {
                    self.active_mouse_buttons = 0;
                }
                (PointerPhase::Cancel, 0.0)
            }
        };
        let tilt = event.tilt().map(|t| (t.tilt_x_deg, t.tilt_y_deg));
        let mut ev = PointerEventData::new(pid, kind, phase, x, y, p, tilt, event.timestamp_ms());
        ev.button = btn;
        ev.modifiers = self.modifiers;
        ev.is_primary = event.is_primary();
        Some(PlatformEvent::Pointer(ev))
    }

    fn mouse_event(
        &self,
        phase: PointerPhase,
        p: f32,
        btn: Option<MouseButton>,
        ts: f64,
    ) -> PlatformEvent {
        let (x, y) = self.cursor_logical;
        let mut ev = PointerEventData::new(
            WINIT_MOUSE_POINTER_ID,
            PointerKind::Mouse,
            phase,
            x,
            y,
            p,
            None,
            ts,
        );
        ev.button = btn;
        ev.modifiers = self.modifiers;
        PlatformEvent::Pointer(ev)
    }

    fn to_logical(&self, px: f64, py: f64) -> (f32, f32) {
        ((px as f32) / self.dpr, (py as f32) / self.dpr)
    }
}

const fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
    }
}
