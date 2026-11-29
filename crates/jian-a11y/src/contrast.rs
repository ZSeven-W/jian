//! WCAG 2.1 luminance/contrast checking (AAA 7:1 / AA 4.5:1) and high-contrast
//! 2px focus-ring token helpers (spec §4.7).

use crate::preferences::A11yPreferences;

/// WCAG 2.1 AA minimum contrast ratio for normal text.
pub const WCAG_AA_NORMAL_RATIO: f64 = 4.5;
/// WCAG 2.1 AA minimum contrast ratio for large text / UI components.
pub const WCAG_AA_LARGE_RATIO: f64 = 3.0;
/// WCAG 2.1 AAA minimum contrast ratio for normal text and high-contrast mode.
pub const WCAG_AAA_NORMAL_RATIO: f64 = 7.0;
/// Standard focus-ring stroke width in logical pixels.
pub const DEFAULT_FOCUS_RING_PX: f32 = 1.5;
/// High-contrast focus-ring stroke width in logical pixels (spec §4.7).
pub const HIGH_CONTRAST_FOCUS_RING_PX: f32 = 2.0;

/// sRGB 8-bit color used for contrast and focus-ring calculations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };

    /// Construct from 8-bit sRGB channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Construct from a packed `0xRRGGBB` integer.
    pub const fn from_hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as u8,
            g: ((rgb >> 8) & 0xFF) as u8,
            b: (rgb & 0xFF) as u8,
        }
    }

    /// Compute WCAG 2.1 relative luminance (`0.0` black .. `1.0` white).
    pub fn relative_luminance(self) -> f64 {
        let r = linearize_channel(self.r);
        let g = linearize_channel(self.g);
        let b = linearize_channel(self.b);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
}

fn linearize_channel(channel: u8) -> f64 {
    let s = f64::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Compute the WCAG 2.1 contrast ratio between `fg` and `bg` (`1.0..=21.0`).
pub fn contrast_ratio(fg: RgbColor, bg: RgbColor) -> f64 {
    let l1 = fg.relative_luminance();
    let l2 = bg.relative_luminance();
    let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Returns `true` when `(fg, bg)` meets WCAG AA (`>= 4.5:1`).
pub fn meets_wcag_aa(fg: RgbColor, bg: RgbColor) -> bool {
    contrast_ratio(fg, bg) >= WCAG_AA_NORMAL_RATIO
}

/// Returns `true` when `(fg, bg)` meets WCAG AAA (`>= 7.0:1`).
pub fn meets_wcag_aaa(fg: RgbColor, bg: RgbColor) -> bool {
    contrast_ratio(fg, bg) >= WCAG_AAA_NORMAL_RATIO
}

/// Returns `true` when `(fg, bg)` satisfies the active [`A11yPreferences`]
/// target (`>= 7.0:1` in high-contrast mode, `>= 4.5:1` otherwise).
pub fn meets_preferences_contrast(fg: RgbColor, bg: RgbColor, prefs: &A11yPreferences) -> bool {
    contrast_ratio(fg, bg) >= f64::from(prefs.min_contrast_ratio())
}

/// Pick either black or white — whichever yields higher contrast against `bg`.
pub fn best_high_contrast_foreground(bg: RgbColor) -> RgbColor {
    if contrast_ratio(RgbColor::BLACK, bg) >= contrast_ratio(RgbColor::WHITE, bg) {
        RgbColor::BLACK
    } else {
        RgbColor::WHITE
    }
}

/// Resolved focus-ring styling tokens for `jian-ui` / `jian-kit` components.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusRingTokens {
    /// Focus-ring stroke width in logical pixels (`2.0px` in high-contrast).
    pub width_px: f32,
    /// Outset gap between element bounds and focus ring in logical pixels.
    pub offset_px: f32,
    /// Primary ring color guaranteed to meet the active contrast floor against
    /// the surrounding surface background.
    pub color: RgbColor,
    /// Optional contrasting outer halo color in high-contrast mode so the ring
    /// stays visible over arbitrary imagery or gradients.
    pub halo_color: Option<RgbColor>,
}

impl FocusRingTokens {
    /// Resolve focus-ring tokens for `(prefs, accent, surface_bg)`.
    ///
    /// In high-contrast mode (`prefs.prefers_high_contrast == true`), enforces
    /// `2.0px` stroke width, WCAG AAA `>= 7.0:1` ring color contrast against
    /// `surface_bg`, and a contrasting outer halo.
    pub fn resolve(prefs: &A11yPreferences, accent: RgbColor, surface_bg: RgbColor) -> Self {
        let min_ratio = f64::from(prefs.min_contrast_ratio());
        let color = if contrast_ratio(accent, surface_bg) >= min_ratio {
            accent
        } else {
            best_high_contrast_foreground(surface_bg)
        };
        if prefs.prefers_high_contrast {
            let halo = best_high_contrast_foreground(color);
            Self {
                width_px: HIGH_CONTRAST_FOCUS_RING_PX,
                offset_px: 2.0,
                color,
                halo_color: Some(halo),
            }
        } else {
            Self {
                width_px: DEFAULT_FOCUS_RING_PX,
                offset_px: 1.0,
                color,
                halo_color: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_wcag_contrast_ratios_and_aaa_thresholds() {
        let bw = contrast_ratio(RgbColor::BLACK, RgbColor::WHITE);
        assert!((bw - 21.0).abs() < 0.01);
        assert!(meets_wcag_aaa(RgbColor::BLACK, RgbColor::WHITE));

        let mid_gray = RgbColor::new(118, 118, 118);
        assert!(meets_wcag_aa(mid_gray, RgbColor::WHITE));
        assert!(!meets_wcag_aaa(mid_gray, RgbColor::WHITE));

        let dark_surface = RgbColor::from_hex(0x18181B);
        let low_contrast_accent = RgbColor::from_hex(0x3B82F6);
        let hc_prefs = A11yPreferences::new(false, true, 1.0).unwrap();
        let tokens = FocusRingTokens::resolve(&hc_prefs, low_contrast_accent, dark_surface);
        assert_eq!(tokens.width_px, 2.0);
        assert!(meets_wcag_aaa(tokens.color, dark_surface));
        assert!(tokens.halo_color.is_some());

        let default_prefs = A11yPreferences::default();
        let default_tokens =
            FocusRingTokens::resolve(&default_prefs, low_contrast_accent, dark_surface);
        assert_eq!(default_tokens.width_px, 1.5);
        assert!(meets_wcag_aa(default_tokens.color, dark_surface));
        assert!(default_tokens.halo_color.is_none());
    }
}
