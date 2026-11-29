//! `Theme`, `ThemeMode`, and `Density::{Compact, Default, Touch}` tokens with
//! WCAG AAA (`>= 7:1`) high-contrast palettes and `2px` focus rings.

use jian_a11y::{
    contrast_ratio, meets_wcag_aaa, A11yPreferences, RgbColor, DEFAULT_FOCUS_RING_PX,
    HIGH_CONTRAST_FOCUS_RING_PX,
};
use jian_ui::Color;

/// Touch-first minimum hit target dimension in logical pixels (Apple HIG / Material / spec §5.1).
pub const TOUCH_MIN_HIT_TARGET_PX: f32 = 44.0;
/// Touch canvas selection handle radius in logical pixels (spec §5.1 `CanvasSurface`).
pub const TOUCH_HANDLE_RADIUS_PX: f32 = 22.0;
/// Desktop canvas selection handle radius in logical pixels.
pub const DESKTOP_HANDLE_RADIUS_PX: f32 = 8.0;

/// Adaptive density mode shared across all 25 `jian-kit` components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Density {
    /// Dense desktop IDE / property-inspector spacing (`26px` controls).
    Compact,
    /// Balanced desktop/web spacing (`34px` controls).
    #[default]
    Default,
    /// Mobile / tablet / HarmonyOS touch-ergonomic spacing (`>= 44px` hit targets).
    Touch,
}

impl Density {
    /// Standard single-line control height in logical pixels.
    pub const fn control_height(self) -> f32 {
        match self {
            Self::Compact => 26.0,
            Self::Default => 34.0,
            Self::Touch => TOUCH_MIN_HIT_TARGET_PX,
        }
    }

    /// Small control height (still `>= 44px` on [`Density::Touch`]).
    pub const fn control_height_sm(self) -> f32 {
        match self {
            Self::Compact => 22.0,
            Self::Default => 28.0,
            Self::Touch => TOUCH_MIN_HIT_TARGET_PX,
        }
    }

    /// Large control height in logical pixels.
    pub const fn control_height_lg(self) -> f32 {
        match self {
            Self::Compact => 32.0,
            Self::Default => 40.0,
            Self::Touch => 52.0,
        }
    }

    /// Minimum interactive hit target side length (`44px` on `Touch`).
    pub const fn min_hit_target(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Default => 32.0,
            Self::Touch => TOUCH_MIN_HIT_TARGET_PX,
        }
    }

    /// Horizontal inner padding for buttons and inputs.
    pub const fn padding_x(self) -> f32 {
        match self {
            Self::Compact => 8.0,
            Self::Default => 12.0,
            Self::Touch => 16.0,
        }
    }

    /// Vertical inner padding for containers and cards.
    pub const fn padding_y(self) -> f32 {
        match self {
            Self::Compact => 4.0,
            Self::Default => 8.0,
            Self::Touch => 12.0,
        }
    }

    /// Default inter-item gap.
    pub const fn gap(self) -> f32 {
        match self {
            Self::Compact => 4.0,
            Self::Default => 8.0,
            Self::Touch => 12.0,
        }
    }

    /// Base body font size.
    pub const fn font_size(self) -> f32 {
        match self {
            Self::Compact => 12.0,
            Self::Default => 14.0,
            Self::Touch => 16.0,
        }
    }

    /// Default list/tree row height (`>= 44px` on `Touch`).
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Default => 32.0,
            Self::Touch => TOUCH_MIN_HIT_TARGET_PX,
        }
    }

    /// Selection/transform handle radius on [`crate::CanvasSurface`].
    pub const fn canvas_handle_radius(self) -> f32 {
        match self {
            Self::Compact | Self::Default => DESKTOP_HANDLE_RADIUS_PX,
            Self::Touch => TOUCH_HANDLE_RADIUS_PX,
        }
    }
}

/// Visual color scheme preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    HighContrastLight,
    HighContrastDark,
}

/// Complete semantic color, radius, focus-ring, and density theme for `jian-kit`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub mode: ThemeMode,
    pub density: Density,
    pub background: Color,
    pub surface: Color,
    pub surface_elevated: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_foreground: Color,
    pub destructive: Color,
    pub destructive_foreground: Color,
    pub success: Color,
    pub warning: Color,
    pub focus_ring: Color,
    pub focus_ring_width: f32,
    pub overlay_backdrop: Color,
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark(Density::Default)
    }
}

impl Theme {
    /// Construct a theme for the requested [`ThemeMode`] and [`Density`].
    pub const fn new(mode: ThemeMode, density: Density) -> Self {
        match mode {
            ThemeMode::Light => Self::light(density),
            ThemeMode::Dark => Self::dark(density),
            ThemeMode::HighContrastLight => Self::high_contrast_light(density),
            ThemeMode::HighContrastDark => Self::high_contrast_dark(density),
        }
    }

    /// Resolve a theme honoring [`A11yPreferences`] (`prefers_high_contrast` upgrades
    /// to WCAG AAA high-contrast mode with `2px` focus rings).
    pub fn for_preferences(mode: ThemeMode, density: Density, prefs: &A11yPreferences) -> Self {
        let effective_mode = if prefs.prefers_high_contrast {
            match mode {
                ThemeMode::Light | ThemeMode::HighContrastLight => ThemeMode::HighContrastLight,
                ThemeMode::Dark | ThemeMode::HighContrastDark => ThemeMode::HighContrastDark,
            }
        } else {
            mode
        };
        Self::new(effective_mode, density)
    }

    /// Balanced dark workspace palette.
    pub const fn dark(density: Density) -> Self {
        Self {
            mode: ThemeMode::Dark,
            density,
            background: Color::rgb_u8(18, 20, 26),
            surface: Color::rgb_u8(28, 31, 40),
            surface_elevated: Color::rgb_u8(38, 42, 54),
            surface_hover: Color::rgb_u8(48, 53, 68),
            border: Color::rgb_u8(62, 68, 86),
            border_strong: Color::rgb_u8(94, 102, 126),
            text_primary: Color::rgb_u8(242, 245, 250),
            text_secondary: Color::rgb_u8(186, 194, 212),
            text_muted: Color::rgb_u8(136, 144, 164),
            accent: Color::rgb_u8(56, 128, 246),
            accent_hover: Color::rgb_u8(78, 145, 252),
            accent_foreground: Color::rgb_u8(255, 255, 255),
            destructive: Color::rgb_u8(216, 62, 62),
            destructive_foreground: Color::rgb_u8(255, 255, 255),
            success: Color::rgb_u8(38, 178, 108),
            warning: Color::rgb_u8(232, 168, 42),
            focus_ring: Color::rgb_u8(108, 172, 255),
            focus_ring_width: DEFAULT_FOCUS_RING_PX,
            overlay_backdrop: Color::rgba_u8(0, 0, 0, 0.55),
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 10.0,
        }
    }

    /// Clean light workspace palette.
    pub const fn light(density: Density) -> Self {
        Self {
            mode: ThemeMode::Light,
            density,
            background: Color::rgb_u8(248, 249, 252),
            surface: Color::rgb_u8(255, 255, 255),
            surface_elevated: Color::rgb_u8(241, 243, 248),
            surface_hover: Color::rgb_u8(230, 234, 242),
            border: Color::rgb_u8(208, 214, 226),
            border_strong: Color::rgb_u8(152, 162, 180),
            text_primary: Color::rgb_u8(20, 24, 34),
            text_secondary: Color::rgb_u8(72, 80, 98),
            text_muted: Color::rgb_u8(116, 124, 142),
            accent: Color::rgb_u8(28, 98, 224),
            accent_hover: Color::rgb_u8(20, 82, 198),
            accent_foreground: Color::rgb_u8(255, 255, 255),
            destructive: Color::rgb_u8(194, 36, 36),
            destructive_foreground: Color::rgb_u8(255, 255, 255),
            success: Color::rgb_u8(20, 134, 74),
            warning: Color::rgb_u8(180, 114, 10),
            focus_ring: Color::rgb_u8(28, 98, 224),
            focus_ring_width: DEFAULT_FOCUS_RING_PX,
            overlay_backdrop: Color::rgba_u8(15, 20, 32, 0.40),
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 10.0,
        }
    }

    /// WCAG AAA (`>= 7:1`) high-contrast dark theme with `2px` focus ring.
    pub const fn high_contrast_dark(density: Density) -> Self {
        Self {
            mode: ThemeMode::HighContrastDark,
            density,
            background: Color::rgb_u8(0, 0, 0),
            surface: Color::rgb_u8(12, 12, 16),
            surface_elevated: Color::rgb_u8(24, 24, 32),
            surface_hover: Color::rgb_u8(36, 36, 48),
            border: Color::rgb_u8(210, 218, 232),
            border_strong: Color::rgb_u8(255, 255, 255),
            text_primary: Color::rgb_u8(255, 255, 255),
            text_secondary: Color::rgb_u8(232, 238, 248),
            text_muted: Color::rgb_u8(200, 208, 224),
            accent: Color::rgb_u8(116, 198, 255),
            accent_hover: Color::rgb_u8(156, 216, 255),
            accent_foreground: Color::rgb_u8(0, 0, 0),
            destructive: Color::rgb_u8(255, 118, 118),
            destructive_foreground: Color::rgb_u8(0, 0, 0),
            success: Color::rgb_u8(94, 234, 148),
            warning: Color::rgb_u8(255, 216, 76),
            focus_ring: Color::rgb_u8(255, 230, 64),
            focus_ring_width: HIGH_CONTRAST_FOCUS_RING_PX,
            overlay_backdrop: Color::rgba_u8(0, 0, 0, 0.78),
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 10.0,
        }
    }

    /// WCAG AAA (`>= 7:1`) high-contrast light theme with `2px` focus ring.
    pub const fn high_contrast_light(density: Density) -> Self {
        Self {
            mode: ThemeMode::HighContrastLight,
            density,
            background: Color::rgb_u8(255, 255, 255),
            surface: Color::rgb_u8(248, 248, 252),
            surface_elevated: Color::rgb_u8(236, 238, 246),
            surface_hover: Color::rgb_u8(220, 224, 236),
            border: Color::rgb_u8(28, 32, 44),
            border_strong: Color::rgb_u8(0, 0, 0),
            text_primary: Color::rgb_u8(0, 0, 0),
            text_secondary: Color::rgb_u8(18, 22, 34),
            text_muted: Color::rgb_u8(42, 48, 64),
            accent: Color::rgb_u8(0, 56, 168),
            accent_hover: Color::rgb_u8(0, 38, 128),
            accent_foreground: Color::rgb_u8(255, 255, 255),
            destructive: Color::rgb_u8(152, 0, 0),
            destructive_foreground: Color::rgb_u8(255, 255, 255),
            success: Color::rgb_u8(0, 96, 40),
            warning: Color::rgb_u8(118, 66, 0),
            focus_ring: Color::rgb_u8(0, 56, 168),
            focus_ring_width: HIGH_CONTRAST_FOCUS_RING_PX,
            overlay_backdrop: Color::rgba_u8(0, 0, 0, 0.60),
            radius_sm: 4.0,
            radius_md: 6.0,
            radius_lg: 10.0,
        }
    }

    pub fn with_density(mut self, density: Density) -> Self {
        self.density = density;
        self
    }

    /// Returns `true` if primary text, accent foreground, and destructive foreground all
    /// satisfy WCAG 2.1 AAA (`>= 7.0:1`) contrast against their surfaces.
    pub fn meets_wcag_aaa_palette(&self) -> bool {
        meets_wcag_aaa(
            color_to_rgb(self.text_primary),
            color_to_rgb(self.background),
        ) && meets_wcag_aaa(color_to_rgb(self.text_primary), color_to_rgb(self.surface))
            && meets_wcag_aaa(
                color_to_rgb(self.accent_foreground),
                color_to_rgb(self.accent),
            )
            && meets_wcag_aaa(
                color_to_rgb(self.destructive_foreground),
                color_to_rgb(self.destructive),
            )
    }

    /// Contrast ratio between primary text and background (`1.0..=21.0`).
    pub fn primary_text_contrast(&self) -> f64 {
        contrast_ratio(
            color_to_rgb(self.text_primary),
            color_to_rgb(self.background),
        )
    }
}

pub(crate) fn color_to_rgb(c: Color) -> RgbColor {
    RgbColor::new(
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}
