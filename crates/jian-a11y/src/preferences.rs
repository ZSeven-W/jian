//! Host accessibility preferences (`prefers_reduced_motion`,
//! `prefers_high_contrast`, `text_scale_factor`).

use crate::error::{A11yError, A11yResult};

/// Minimum allowed text scaling factor.
pub const MIN_TEXT_SCALE: f32 = 0.5;
/// Maximum allowed text scaling factor.
pub const MAX_TEXT_SCALE: f32 = 4.0;

/// User-level accessibility preferences observed from the host OS or browser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct A11yPreferences {
    /// Disable or shorten non-essential UI animations and transitions.
    pub prefers_reduced_motion: bool,
    /// Enable high-contrast mode (WCAG AAA >= 7:1 contrast and 2px focus rings).
    pub prefers_high_contrast: bool,
    /// Dynamic text scale multiplier (`1.0` = default, valid range `0.5..=4.0`).
    pub text_scale_factor: f32,
}

impl A11yPreferences {
    /// Create preferences with explicit validation of `text_scale_factor`.
    pub fn new(
        prefers_reduced_motion: bool,
        prefers_high_contrast: bool,
        text_scale_factor: f32,
    ) -> A11yResult<Self> {
        if !text_scale_factor.is_finite()
            || !(MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(&text_scale_factor)
        {
            return Err(A11yError::InvalidTextScale(text_scale_factor));
        }
        Ok(Self {
            prefers_reduced_motion,
            prefers_high_contrast,
            text_scale_factor,
        })
    }

    /// Update `text_scale_factor`, returning an error if non-finite or out of range.
    pub fn set_text_scale_factor(&mut self, factor: f32) -> A11yResult<()> {
        if !factor.is_finite() || !(MIN_TEXT_SCALE..=MAX_TEXT_SCALE).contains(&factor) {
            return Err(A11yError::InvalidTextScale(factor));
        }
        self.text_scale_factor = factor;
        Ok(())
    }

    /// Scale a logical font size according to `text_scale_factor`.
    pub fn effective_font_size(&self, base_px: f32) -> f32 {
        let scale = if self.text_scale_factor.is_finite() {
            self.text_scale_factor.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
        } else {
            1.0
        };
        (base_px.max(0.0)) * scale
    }

    /// Focus ring stroke width in logical pixels (`2.0px` in high-contrast mode).
    pub const fn focus_ring_width_px(&self) -> f32 {
        if self.prefers_high_contrast {
            2.0
        } else {
            1.5
        }
    }

    /// Target WCAG contrast ratio (`7.0` AAA in high contrast, `4.5` AA default).
    pub const fn min_contrast_ratio(&self) -> f32 {
        if self.prefers_high_contrast {
            7.0
        } else {
            4.5
        }
    }

    /// Returns `true` when decorative transitions and animations are permitted.
    pub const fn should_animate(&self) -> bool {
        !self.prefers_reduced_motion
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_text_scale_and_computes_high_contrast_metrics() {
        let default = A11yPreferences::default();
        assert!(default.should_animate());
        assert_eq!(default.focus_ring_width_px(), 1.5);
        assert_eq!(default.min_contrast_ratio(), 4.5);
        assert_eq!(default.effective_font_size(16.0), 16.0);

        let hc = A11yPreferences::new(true, true, 1.5).expect("valid prefs");
        assert!(!hc.should_animate());
        assert_eq!(hc.focus_ring_width_px(), 2.0);
        assert_eq!(hc.min_contrast_ratio(), 7.0);
        assert_eq!(hc.effective_font_size(16.0), 24.0);

        assert!(matches!(
            A11yPreferences::new(false, false, 0.1),
            Err(A11yError::InvalidTextScale(_))
        ));
        assert!(matches!(
            A11yPreferences::new(false, false, f32::NAN),
            Err(A11yError::InvalidTextScale(_))
        ));
    }
}
