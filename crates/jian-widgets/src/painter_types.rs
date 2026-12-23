//! Value types shared by [`crate::Painter`] implementations and widget callers.

use jian_core::render::{TextAlign, TextRun};

use crate::geometry::Point2D;

/// Text layout passed through to a backend-owned text renderer.
#[derive(Debug, Clone)]
pub struct TextLayout {
    runs: Vec<TextRun>,
    italic: bool,
}

/// Inputs used to locate the first alphabetic baseline inside a text line.
///
/// `line_height` is the authored multiplier (`0` means backend default).
/// Including the actual line text lets a backend resolve the same fallback
/// face used for CJK/emoji paint instead of sampling an unrelated Latin glyph.
#[derive(Debug, Clone, Copy)]
pub struct TextBaselineRequest<'a> {
    pub text: &'a str,
    pub font_family: &'a str,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub line_height: f32,
}

/// One shaped line's geometry relative to the top-left paragraph origin.
///
/// `ink_top` and `ink_bottom` describe the visible glyph bounds, while
/// `baseline` and `line_height` describe the paragraph line box. Keeping both
/// lets controls optically center glyphs without changing top-aligned text
/// blocks into baseline-positioned content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub line_height: f32,
    pub baseline: f32,
    pub ink_top: f32,
    pub ink_bottom: f32,
}

impl TextMetrics {
    pub const fn line_box(width: f32, line_height: f32) -> Self {
        Self {
            width,
            line_height,
            baseline: line_height,
            ink_top: 0.0,
            ink_bottom: line_height,
        }
    }

    pub fn ink_center(self) -> Option<f32> {
        (self.ink_top.is_finite() && self.ink_bottom.is_finite() && self.ink_bottom >= self.ink_top)
            .then_some((self.ink_top + self.ink_bottom) * 0.5)
    }
}

/// Raster image placement mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageDrawMode {
    #[default]
    Fill,
    Fit,
    Crop,
    Tile,
    Stretch,
}

/// Compositing mode applied to an isolated paint layer or raster image.
///
/// `Normal` preserves the historical source-over behaviour. The remaining
/// variants mirror the blend modes supported by the canonical `.op` schema
/// and map directly onto Skia / CanvasKit paint modes in host backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageBlendMode {
    #[default]
    Normal,
    Darken,
    Multiply,
    Screen,
    Overlay,
    Lighten,
    Difference,
    Hue,
    Saturation,
    Color,
    Luminosity,
    SoftLight,
    ColorDodge,
    ColorBurn,
    HardLight,
    Exclusion,
}

/// Per-image adjustment values in the UI slider range `[-100, 100]`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImageAdjustments {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
}

impl ImageAdjustments {
    pub fn is_neutral(self) -> bool {
        self.exposure == 0.0
            && self.contrast == 0.0
            && self.saturation == 0.0
            && self.temperature == 0.0
            && self.tint == 0.0
            && self.highlights == 0.0
            && self.shadows == 0.0
    }
}

/// One decoded picture of a playing video, shared between the scene that shows
/// it and the painter that draws it.
#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// Tells this picture apart from every other one drawn in the same place.
    pub id: u64,
    /// `width * height` opaque sRGB pixels as tightly packed RGBA bytes.
    pub rgba: std::sync::Arc<[u8]>,
}

impl PartialEq for VideoFrame {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.width, self.height) == (other.id, other.width, other.height)
    }
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Where and how [`crate::Painter::draw_video_frame`] places a picture; the
/// fields mean what they do for an encoded image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoFramePlacement {
    pub rect: crate::geometry::Rect,
    pub mode: ImageDrawMode,
    pub adjustments: ImageAdjustments,
    pub opacity: f32,
    pub corner_radius: f32,
    pub transform: Option<[f32; 6]>,
    pub blend_mode: ImageBlendMode,
    pub tile_scale: f32,
}

impl TextLayout {
    /// Creates one text run whose `origin` is a top-left offset from the
    /// top-left `origin` later passed to [`crate::Painter::draw_text`]. Backends are
    /// responsible for deriving the font baseline from that top-left point.
    pub fn single_run(
        content: &str,
        font_family: &str,
        font_size: f32,
        color: jian_core::scene::Color,
        origin: Point2D,
    ) -> Self {
        let run = TextRun {
            content: content.to_string(),
            font_family: font_family.to_string(),
            font_size,
            font_weight: 400,
            color,
            origin: jian_core::geometry::Point::new(origin.x, origin.y),
            max_width: 0.0,
            align: TextAlign::Start,
            line_height: 0.0,
        };
        Self {
            runs: vec![run],
            italic: false,
        }
    }

    /// Rebuilds a layout from already-positioned runs, for backends that
    /// split one layout across different text paths without losing any run
    /// field (`max_width`, `align`, `line_height`).
    pub fn from_runs(runs: Vec<TextRun>, italic: bool) -> Self {
        Self { runs, italic }
    }

    pub fn runs(&self) -> &[TextRun] {
        &self.runs
    }

    pub fn with_font_weight(mut self, weight: u16) -> Self {
        for r in &mut self.runs {
            r.font_weight = weight;
        }
        self
    }

    pub fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    pub fn italic(&self) -> bool {
        self.italic
    }

    pub fn translated(&self, offset: Point2D) -> Self {
        let runs = self
            .runs
            .iter()
            .map(|r| {
                let mut r2 = r.clone();
                r2.origin =
                    jian_core::geometry::Point::new(r.origin.x + offset.x, r.origin.y + offset.y);
                r2
            })
            .collect();
        Self {
            runs,
            italic: self.italic,
        }
    }
}

/// Refraction for a glass backdrop layer (see [`crate::Painter::push_glass_layer`]):
/// the backdrop under `rect` is resampled as if seen through a lens whose rim
/// bends it. `strength` is the displacement at the rim in device px (negative
/// pulls from outside instead of inside), `width` the depth in device px of
/// the band that bends, and `dispersion` (0..1) splits red and blue apart by
/// that fraction of the displacement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassRefraction {
    pub rect: crate::geometry::Rect,
    /// Corner radii, clockwise from top-left, in device px.
    pub radii: [f32; 4],
    pub strength: f32,
    pub width: f32,
    pub dispersion: f32,
    /// A second lobe the lens smoothly melts into, for liquid blobs.
    pub merge: Option<GlassMerge>,
}

/// The second lobe of a merged glass blob: a rounded rect in device px and
/// the smooth-union radius over which its rim bridges into the main shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassMerge {
    pub rect: crate::geometry::Rect,
    pub radii: [f32; 4],
    pub smooth: f32,
}
