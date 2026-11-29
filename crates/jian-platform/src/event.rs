//! Unified platform event, pointer, inset, density, and accessibility
//! preference types shared across mobile, OHOS, Web, and future `jian-ui`.

use serde::{Deserialize, Serialize};

use crate::error::PlatformError;

/// Hardware source kind for a pointer event.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum PointerKind {
    /// Mouse or trackpad cursor.
    #[default]
    Mouse,
    /// Capacitive touch finger contact.
    Touch,
    /// Stylus or active pen (supports pressure, tilt, and palm rejection).
    Pen,
}

/// Lifecycle phase of a pointer stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum PointerPhase {
    /// Contact began or button pressed.
    Down,
    /// Active contact moved.
    Move,
    /// Contact lifted or button released.
    Up,
    /// System interrupted or cancelled the gesture.
    Cancel,
    /// Pointer moved without pressing (mouse or hovering stylus).
    Hover,
}

/// Mouse or stylus barrel button identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// Hardware keyboard modifier bitset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Modifiers {
    /// Bitmask matching the mobile/OHOS shell convention (`1 shift / 2 ctrl / 4 alt / 8 meta`).
    pub const fn to_bitmask(self) -> u32 {
        (self.shift as u32)
            | ((self.ctrl as u32) << 1)
            | ((self.alt as u32) << 2)
            | ((self.meta as u32) << 3)
    }

    /// Construct modifiers from the `1/2/4/8` mobile/OHOS bitmask.
    pub const fn from_bitmask(bits: u32) -> Self {
        Self {
            shift: (bits & 1) != 0,
            ctrl: (bits & 2) != 0,
            alt: (bits & 4) != 0,
            meta: (bits & 8) != 0,
        }
    }
}

/// Unified pointer event carrying mouse, touch, and stylus telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointerEventData {
    /// Stable pointer identifier across `Down` -> `Move` -> `Up`/`Cancel`.
    pub pointer_id: u64,
    /// Input device class (`Mouse`, `Touch`, or `Pen`).
    pub kind: PointerKind,
    /// Phase within the pointer gesture.
    pub phase: PointerPhase,
    /// Logical horizontal position from surface top-left.
    pub x: f32,
    /// Logical vertical position from surface top-left.
    pub y: f32,
    /// Normalized contact pressure in `0.0..=1.0`.
    pub pressure: f32,
    /// Optional stylus tilt `(tilt_x_deg, tilt_y_deg)` in `-90.0..=90.0`.
    pub tilt: Option<(f32, f32)>,
    /// Active mouse/stylus button when applicable.
    pub button: Option<MouseButton>,
    /// Keyboard modifiers held during this pointer event.
    pub modifiers: Modifiers,
    /// Monotonic event timestamp in milliseconds.
    pub timestamp_ms: f64,
    /// Whether this is the primary pointer in a multi-touch sequence.
    pub is_primary: bool,
}

impl PointerEventData {
    /// Construct a pointer event with clamped pressure and optional tilt.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pointer_id: u64,
        kind: PointerKind,
        phase: PointerPhase,
        x: f32,
        y: f32,
        pressure: f32,
        tilt: Option<(f32, f32)>,
        timestamp_ms: f64,
    ) -> Self {
        let pressure = if pressure.is_finite() {
            pressure.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let tilt = tilt.and_then(|(tx, ty)| {
            if tx.is_finite() && ty.is_finite() {
                Some((tx.clamp(-90.0, 90.0), ty.clamp(-90.0, 90.0)))
            } else {
                None
            }
        });
        Self {
            pointer_id,
            kind,
            phase,
            x,
            y,
            pressure,
            tilt,
            button: None,
            modifiers: Modifiers::default(),
            timestamp_ms,
            is_primary: true,
        }
    }
}

/// Safe-area insets in logical points (status bar, notch, home indicator,
/// rounded corners).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeAreaInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl SafeAreaInsets {
    /// Create non-negative sanitized safe-area insets.
    pub fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top: sanitize_non_negative(top),
            right: sanitize_non_negative(right),
            bottom: sanitize_non_negative(bottom),
            left: sanitize_non_negative(left),
        }
    }
}

/// Soft-keyboard occlusion inset in logical points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyboardInset {
    /// Height in logical points occluded from the bottom of the viewport.
    pub height: f32,
    /// Whether the soft keyboard is mid-transition.
    pub animating: bool,
}

impl KeyboardInset {
    /// Create a sanitized keyboard inset.
    pub fn new(height: f32, animating: bool) -> Self {
        Self {
            height: sanitize_non_negative(height),
            animating,
        }
    }

    /// Compute the effective bottom clearance taking the larger of the keyboard
    /// height and the bottom safe-area inset.
    pub fn effective_bottom_clearance(self, safe_area: SafeAreaInsets) -> f32 {
        self.height.max(safe_area.bottom)
    }
}

/// Surface dimensions in physical device pixels.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

/// Surface dimensions in logical points / CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogicalSize {
    pub width: f32,
    pub height: f32,
}

/// Validated surface size and scale factor pair.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceMetrics {
    pub physical_size: PhysicalSize,
    pub dpr: f32,
}

impl SurfaceMetrics {
    /// Validate physical dimensions and DPR.
    pub fn new(physical_size: PhysicalSize, dpr: f32) -> Result<Self, PlatformError> {
        if !physical_size.is_valid() {
            return Err(PlatformError::InvalidPhysicalSize {
                width: physical_size.width,
                height: physical_size.height,
            });
        }
        if !dpr.is_finite() || dpr <= 0.0 {
            return Err(PlatformError::InvalidDpr(dpr));
        }
        Ok(Self { physical_size, dpr })
    }

    /// Convert physical pixel size into logical points using `dpr`.
    pub fn logical_size(self) -> LogicalSize {
        LogicalSize {
            width: self.physical_size.width as f32 / self.dpr,
            height: self.physical_size.height as f32 / self.dpr,
        }
    }
}

/// Host accessibility preferences synchronized across all seven platforms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct A11yPreferences {
    /// Disable non-essential animations and spring transitions.
    pub prefers_reduced_motion: bool,
    /// Enable high-contrast theme tokens (WCAG AAA >= 7:1 + 2px focus ring).
    pub prefers_high_contrast: bool,
    /// Dynamic text scaling multiplier (1.0 = default, clamped to `0.5..=3.0`).
    pub text_scale_factor: f32,
}

impl Default for A11yPreferences {
    fn default() -> Self {
        Self {
            prefers_reduced_motion: false,
            prefers_high_contrast: false,
            text_scale_factor: 1.0,
        }
    }
}

impl A11yPreferences {
    /// Build preferences with a sanitized `text_scale_factor`.
    pub fn new(
        prefers_reduced_motion: bool,
        prefers_high_contrast: bool,
        text_scale_factor: f32,
    ) -> Self {
        let scale = if text_scale_factor.is_finite() {
            text_scale_factor.clamp(0.5, 3.0)
        } else {
            1.0
        };
        Self {
            prefers_reduced_motion,
            prefers_high_contrast,
            text_scale_factor: scale,
        }
    }

    /// Minimum WCAG contrast ratio required for current preference mode.
    pub const fn target_contrast_ratio(self) -> f32 {
        if self.prefers_high_contrast {
            7.0
        } else {
            4.5
        }
    }

    /// Focus ring stroke width in logical pixels.
    pub const fn focus_ring_width_px(self) -> f32 {
        if self.prefers_high_contrast {
            2.0
        } else {
            1.5
        }
    }
}

/// Responsive viewport size class derived from logical width.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum SizeClass {
    /// Phone / narrow pane (`< 600px`).
    Compact,
    /// Tablet portrait / split window (`600px..1024px`).
    Medium,
    /// Desktop / tablet landscape (`>= 1024px`).
    Expanded,
}

impl SizeClass {
    /// Classify a logical viewport width.
    pub fn from_logical_width(width: f32) -> Self {
        if width < 600.0 {
            Self::Compact
        } else if width < 1024.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }
}

/// Interaction density mode governing hit targets and canvas handle radii.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum Density {
    /// High-density desktop chrome.
    Compact,
    /// Standard desktop pointer density.
    #[default]
    Regular,
    /// Touch-optimized density (`>= 44px` hit targets, `22px` handle radius).
    Touch,
}

impl Density {
    /// Minimum interactive control hit-target extent in logical pixels.
    pub const fn min_hit_target_px(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Regular => 28.0,
            Self::Touch => 44.0,
        }
    }

    /// Canvas selection / resize handle hit radius in logical pixels.
    pub const fn canvas_handle_radius_px(self) -> f32 {
        match self {
            Self::Compact => 6.0,
            Self::Regular => 8.0,
            Self::Touch => 22.0,
        }
    }
}

/// Application foreground / background lifecycle state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum LifecycleState {
    Foreground,
    Background,
    Suspended,
}

/// Platform events delivered from a host shell into the Jian runtime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlatformEvent {
    /// Unified mouse, touch, or stylus pointer sample.
    Pointer(PointerEventData),
    /// Scroll wheel or trackpad zoom event.
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        zoom: bool,
        modifiers: Modifiers,
    },
    /// Two-finger pinch + pan gesture delta centered at `(center_x, center_y)`.
    Pinch {
        center_x: f32,
        center_y: f32,
        scale_delta: f32,
        pan_dx: f32,
        pan_dy: f32,
    },
    /// Touch long-press context menu trigger (450ms hold).
    LongPressContextMenu { x: f32, y: f32, pointer_id: u64 },
    /// GPU rendering surface attached and ready for presentation.
    SurfaceAttached {
        surface_id: u64,
        metrics: SurfaceMetrics,
    },
    /// Active GPU rendering surface resized or DPR changed.
    SurfaceResized {
        surface_id: u64,
        metrics: SurfaceMetrics,
    },
    /// Active GPU rendering surface detached (GPU surface must be dropped).
    SurfaceDetached { surface_id: u64 },
    /// Safe-area insets changed (rotation, cutout, navigation bar).
    SafeAreaChanged(SafeAreaInsets),
    /// Soft-keyboard height changed.
    KeyboardInsetChanged(KeyboardInset),
    /// System accessibility preferences changed.
    A11yPreferencesChanged(A11yPreferences),
    /// Interaction density switched (e.g. pointer mode or viewport resize).
    DensityChanged(Density),
    /// Application lifecycle state changed.
    LifecycleChanged(LifecycleState),
    /// Host requested a new animation / render frame at `timestamp_ms`.
    RedrawRequested { timestamp_ms: f64 },
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_sanitizes_pressure_and_tilt() {
        let p = PointerEventData::new(
            7,
            PointerKind::Pen,
            PointerPhase::Move,
            120.0,
            240.0,
            1.4,
            Some((-120.0, 45.0)),
            12.5,
        );
        assert_eq!(p.pressure, 1.0);
        assert_eq!(p.tilt, Some((-90.0, 45.0)));

        let bad = PointerEventData::new(
            8,
            PointerKind::Touch,
            PointerPhase::Down,
            0.0,
            0.0,
            f32::NAN,
            Some((f32::INFINITY, 0.0)),
            0.0,
        );
        assert_eq!(bad.pressure, 0.0);
        assert_eq!(bad.tilt, None);
    }

    #[test]
    fn surface_metrics_validation_and_logical_conversion() {
        assert!(matches!(
            SurfaceMetrics::new(PhysicalSize::new(0, 800), 2.0),
            Err(PlatformError::InvalidPhysicalSize {
                width: 0,
                height: 800
            })
        ));
        assert!(matches!(
            SurfaceMetrics::new(PhysicalSize::new(100, 100), 0.0),
            Err(PlatformError::InvalidDpr(_))
        ));
        let metrics = SurfaceMetrics::new(PhysicalSize::new(2560, 1600), 2.0).unwrap();
        assert_eq!(
            metrics.logical_size(),
            LogicalSize {
                width: 1280.0,
                height: 800.0
            }
        );
    }

    #[test]
    fn a11y_preferences_and_density_invariants() {
        let prefs = A11yPreferences::new(true, true, 5.0);
        assert_eq!(prefs.text_scale_factor, 3.0);
        assert_eq!(prefs.target_contrast_ratio(), 7.0);
        assert_eq!(prefs.focus_ring_width_px(), 2.0);
        assert_eq!(Density::Touch.min_hit_target_px(), 44.0);
        assert_eq!(Density::Touch.canvas_handle_radius_px(), 22.0);
    }

    #[test]
    fn modifiers_bitmask_roundtrip() {
        let mods = Modifiers {
            shift: true,
            ctrl: false,
            alt: true,
            meta: true,
        };
        assert_eq!(mods.to_bitmask(), 1 | 4 | 8);
        assert_eq!(Modifiers::from_bitmask(mods.to_bitmask()), mods);
    }

    #[test]
    fn keyboard_and_safe_area_clearance() {
        let safe = SafeAreaInsets::new(44.0, 0.0, 34.0, 0.0);
        let kb = KeyboardInset::new(312.0, false);
        assert_eq!(kb.effective_bottom_clearance(safe), 312.0);
        assert_eq!(
            KeyboardInset::new(0.0, false).effective_bottom_clearance(safe),
            34.0
        );
    }
}
