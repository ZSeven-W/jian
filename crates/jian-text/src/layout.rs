//! Pure-Rust paragraph shaping and layout built on `parley`.
//!
//! Exposes a clean anti-corruption layer (`ShapedLayout`, `ShapedLine`,
//! `ShapedGlyphRun`, `PositionedGlyph`) so downstream crates (`jian-render`,
//! `jian-ui`) never depend on `parley` or `fontique` types directly.

use std::borrow::Cow;
use std::ops::Range;

use jian_core::layout::measure::{FontStyleKind, StyledRun};
use parley::{
    Alignment, AlignmentOptions, FontFamily, FontStyle, FontWeight, Layout, LayoutContext,
    LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty, WhiteSpaceCollapse,
};

use crate::emoji::emoji_ranges;
use crate::font_stack::{
    concrete_family_candidates, parse_font_family_stack, system_fallback_families, FontFamilyItem,
};
use crate::font_system::{FontFaceRef, FontSystem};

/// Horizontal text alignment within the layout width.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// Inputs describing a paragraph to shape and line-break.
#[derive(Clone, Debug)]
pub struct ParagraphSpec<'a> {
    pub runs: &'a [StyledRun<'a>],
    /// Line-height multiplier (`0.0` = font metrics default).
    pub line_height: f32,
    /// Optional wrapping width budget in logical pixels (`None` = unwrapped).
    pub max_width: Option<f32>,
    /// Horizontal paragraph alignment.
    pub align: TextAlign,
    /// Whether to quantize glyph/line coordinates to integer pixels.
    pub quantize: bool,
}

/// Metrics for a single laid-out visual line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapedLineMetrics {
    pub line_height: f32,
    pub baseline: f32,
    pub offset: f32,
    pub advance: f32,
    pub hanging_advance: f32,
    pub top: f32,
    pub bottom: f32,
    pub content_top: f32,
    pub content_bottom: f32,
}

/// One positioned glyph ready for atlas rasterization and quad emission.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub id: u16,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
}

/// A run of glyphs sharing one font face, size, variation coordinates, and style.
#[derive(Clone, Debug)]
pub struct ShapedGlyphRun {
    pub font: FontFaceRef,
    pub font_size: f32,
    pub normalized_coords: Vec<i16>,
    pub synthetic_bold: bool,
    pub synthetic_italic_skew: Option<f32>,
    pub is_rtl: bool,
    pub offset: f32,
    pub baseline: f32,
    pub advance: f32,
    pub ascent: f32,
    pub descent: f32,
    pub glyphs: Vec<PositionedGlyph>,
}

/// One laid-out visual line within a [`ShapedLayout`].
#[derive(Clone, Debug)]
pub struct ShapedLine {
    pub text_range: Range<usize>,
    pub metrics: ShapedLineMetrics,
    pub runs: Vec<ShapedGlyphRun>,
    pub is_explicit_break: bool,
}

/// Shaped and line-broken paragraph result.
///
/// Retains the internal `parley::Layout` privately so [`crate::JianTextGeometry`]
/// can answer caret, selection-rect, and hit-test queries without re-shaping.
#[derive(Clone)]
pub struct ShapedLayout {
    text: String,
    lines: Vec<ShapedLine>,
    width: f32,
    full_width: f32,
    height: f32,
    first_baseline: f32,
    is_rtl: bool,
    pub(crate) inner: Layout<[u8; 4]>,
}

impl ShapedLayout {
    /// Full concatenated UTF-8 text of the shaped paragraph.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Longest laid-out line width excluding trailing hanging whitespace.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Longest laid-out line width including trailing whitespace.
    pub fn full_width(&self) -> f32 {
        self.full_width
    }

    /// Total laid-out paragraph height from font/line-height metrics.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Number of laid-out visual lines.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Distance from top of paragraph to the first line's alphabetic baseline.
    pub fn first_baseline(&self) -> f32 {
        self.first_baseline
    }

    /// Whether the dominant paragraph direction is right-to-left.
    pub fn is_rtl(&self) -> bool {
        self.is_rtl
    }

    /// Laid-out lines in top-to-bottom visual order.
    pub fn lines(&self) -> &[ShapedLine] {
        &self.lines
    }
}

impl std::fmt::Debug for ShapedLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShapedLayout")
            .field("text_len", &self.text.len())
            .field("width", &self.width)
            .field("full_width", &self.full_width)
            .field("height", &self.height)
            .field("line_count", &self.lines.len())
            .field("is_rtl", &self.is_rtl)
            .finish()
    }
}

/// Reusable shaping scratch context wrapping `parley::LayoutContext`.
pub struct TextShaper {
    layout_cx: LayoutContext<[u8; 4]>,
}

impl TextShaper {
    pub fn new() -> Self {
        Self {
            layout_cx: LayoutContext::new(),
        }
    }

    /// Shape and break a paragraph against `font_system`.
    pub fn shape(
        &mut self,
        font_system: &mut FontSystem,
        spec: &ParagraphSpec<'_>,
    ) -> ShapedLayout {
        let mut full_text = String::new();
        let mut ranges: Vec<Range<usize>> = Vec::with_capacity(spec.runs.len());
        for run in spec.runs {
            let start = full_text.len();
            full_text.push_str(run.text);
            ranges.push(start..full_text.len());
        }

        let default_size = spec
            .runs
            .first()
            .map(|r| sanitize_font_size(r.font_size))
            .unwrap_or(14.0);

        // Determine per-run family stacks and whether each run resolves to a
        // concrete/generic family or falls back to the platform default face.
        // When an authored family is absent (or omitted) and bold weight >= 600
        // is requested, Skia falls back to its single-weight Regular default
        // typeface + synthetic bold (`1.03x` natural advance). Mirroring that
        // keeps missing-family bold fallback metrics aligned with SkiaMeasure.
        let mut family_stacks: Vec<Option<String>> = Vec::with_capacity(spec.runs.len());
        let mut fallback_synthetic_bold_ranges: Vec<Range<usize>> = Vec::new();
        for (run, range) in spec.runs.iter().zip(ranges.iter()) {
            let resolved = run_family_resolves(font_system, run.font_family);
            if !resolved && run.font_weight >= 600 {
                fallback_synthetic_bold_ranges.push(range.clone());
            }
            family_stacks.push(build_parley_family_source(run.font_family));
        }

        let mut builder = self.layout_cx.ranged_builder(
            font_system.context_mut(),
            &full_text,
            1.0,
            spec.quantize,
        );

        // Preserve authored whitespace and explicit newlines identically to
        // Skia Paragraph, and break overflowing unbreakable words by grapheme
        // cluster (`overflow-wrap: break-word`) when a finite wrap budget is set.
        builder.push_default(StyleProperty::WhiteSpaceCollapse(
            WhiteSpaceCollapse::Preserve,
        ));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        builder.push_default(StyleProperty::FontSize(default_size));
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(
            with_system_fallback(default_fallback_family().to_owned()),
        ))));

        if spec.line_height.is_finite() && spec.line_height > 0.0 {
            builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
                spec.line_height,
            )));
        } else {
            builder.push_default(StyleProperty::LineHeight(LineHeight::NORMAL));
        }

        // The system fallback fonts include plain versions of many emoji, which
        // would win over the color emoji font.
        let emoji = if system_fallback_families().is_empty() {
            Vec::new()
        } else {
            emoji_ranges(&full_text)
        };

        for ((run, range), family_source) in spec.runs.iter().zip(ranges).zip(family_stacks.iter())
        {
            let size = sanitize_font_size(run.font_size);
            let use_fallback_regular = fallback_synthetic_bold_ranges
                .iter()
                .any(|r| r.start == range.start && r.end == range.end);
            let effective_weight = if use_fallback_regular {
                400.0
            } else {
                f32::from(run.font_weight.clamp(1, 1000))
            };
            builder.push(StyleProperty::FontSize(size), range.clone());
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(effective_weight)),
                range.clone(),
            );
            let style = match run.font_style {
                FontStyleKind::Normal => FontStyle::Normal,
                FontStyleKind::Italic => FontStyle::Italic,
            };
            builder.push(StyleProperty::FontStyle(style), range.clone());

            if let Some(stack) = family_source.as_deref() {
                builder.push(
                    StyleProperty::FontFamily(FontFamily::Source(Cow::Owned(
                        with_system_fallback(stack.to_owned()),
                    ))),
                    range.clone(),
                );
            }
            let stack = family_source
                .as_deref()
                .unwrap_or(default_fallback_family());
            for emoji in &emoji {
                let part = emoji.start.max(range.start)..emoji.end.min(range.end);
                if !part.is_empty() {
                    builder.push(
                        StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(stack))),
                        part,
                    );
                }
            }

            if run.letter_spacing.is_finite() && run.letter_spacing != 0.0 {
                builder.push(
                    StyleProperty::LetterSpacing(run.letter_spacing),
                    range.clone(),
                );
            }
        }

        let mut layout = builder.build(&full_text);
        let parley_align = match spec.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::Center => Alignment::Center,
            TextAlign::End => Alignment::End,
            TextAlign::Justify => Alignment::Justify,
        };
        layout.set_alignment(parley_align, AlignmentOptions::default());

        let max_advance = spec.max_width.filter(|w| w.is_finite() && *w > 0.0);
        layout.break_all_lines(max_advance);

        extract_shaped_layout(full_text, layout, &fallback_synthetic_bold_ranges)
    }
}

impl Default for TextShaper {
    fn default() -> Self {
        Self::new()
    }
}

fn run_family_resolves(font_system: &mut FontSystem, stack: Option<&str>) -> bool {
    let items = parse_font_family_stack(stack);
    if items.is_empty() {
        return false;
    }
    if items
        .iter()
        .any(|item| matches!(item, FontFamilyItem::Generic(_)))
    {
        return true;
    }
    concrete_family_candidates(stack)
        .iter()
        .any(|candidate| font_system.has_family(candidate))
}

fn extract_shaped_layout(
    text: String,
    layout: Layout<[u8; 4]>,
    fallback_synthetic_bold_ranges: &[Range<usize>],
) -> ShapedLayout {
    let mut lines = Vec::with_capacity(layout.len());
    for line in layout.lines() {
        let m = line.metrics();
        let mut runs = Vec::new();
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let run_range = run.text_range();
            let synthesis = run.synthesis();
            let synthetic_bold = synthesis.embolden()
                || fallback_synthetic_bold_ranges
                    .iter()
                    .any(|r| r.start < run_range.end && run_range.start < r.end);
            let font_metrics = run.font_metrics();
            let glyphs = glyph_run
                .positioned_glyphs()
                .filter_map(|g| {
                    u16::try_from(g.id).ok().map(|id| PositionedGlyph {
                        id,
                        x: g.x,
                        y: g.y,
                        advance: g.advance,
                    })
                })
                .collect();

            runs.push(ShapedGlyphRun {
                font: FontFaceRef::from_parley(run.font().clone()),
                font_size: run.font_size(),
                normalized_coords: run
                    .normalized_coords()
                    .iter()
                    .map(|coord| coord.to_bits())
                    .collect(),
                synthetic_bold,
                synthetic_italic_skew: synthesis.skew(),
                is_rtl: run.is_rtl(),
                offset: glyph_run.offset(),
                baseline: glyph_run.baseline(),
                advance: glyph_run.advance(),
                ascent: font_metrics.ascent,
                descent: font_metrics.descent,
                glyphs,
            });
        }

        lines.push(ShapedLine {
            text_range: line.text_range(),
            metrics: ShapedLineMetrics {
                line_height: m.line_height,
                baseline: m.baseline,
                offset: m.offset,
                advance: m.advance,
                hanging_advance: m.hanging_advance,
                top: m.block_min_coord,
                bottom: m.block_max_coord,
                content_top: m.content_block_min_coord,
                content_bottom: m.content_block_max_coord,
            },
            runs,
            is_explicit_break: matches!(line.break_reason(), parley::BreakReason::Explicit),
        });
    }

    let width = layout.width();
    let full_width = layout.full_width();
    let height = layout.height();
    let first_baseline = layout.first_baseline().unwrap_or(0.0);
    let is_rtl = layout.is_rtl();

    ShapedLayout {
        text,
        lines,
        width,
        full_width,
        height,
        first_baseline,
        is_rtl,
        inner: layout,
    }
}

fn sanitize_font_size(size: f32) -> f32 {
    if size.is_finite() && size > 0.0 {
        size
    } else {
        14.0
    }
}

/// Build a CSS `font-family` string for `parley` that matches `SkiaMeasure`'s
/// platform family expansion while preserving quoted names with commas/spaces.
pub(crate) fn build_parley_family_source(stack: Option<&str>) -> Option<String> {
    let candidates = concrete_family_candidates(stack);
    if candidates.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = Vec::with_capacity(candidates.len() + 1);
    for candidate in candidates {
        let lower = candidate.to_ascii_lowercase();
        let is_generic = matches!(
            lower.as_str(),
            "sans-serif"
                | "serif"
                | "monospace"
                | "system-ui"
                | "ui-sans-serif"
                | "ui-serif"
                | "ui-monospace"
                | "ui-rounded"
                | "cursive"
                | "fantasy"
                | "emoji"
        );
        if is_generic {
            parts.push(lower);
        } else {
            let escaped = candidate.replace('\\', "\\\\").replace('"', "\\\"");
            parts.push(format!("\"{escaped}\""));
        }
    }
    // Always append a generic sans-serif tail so missing authored families
    // gracefully fall back to the platform default.
    if !parts.iter().any(|p| p == "sans-serif" || p == "system-ui") {
        parts.push("sans-serif".to_string());
    }
    Some(parts.join(", "))
}

fn with_system_fallback(mut stack: String) -> String {
    for family in system_fallback_families() {
        stack.push_str(", \"");
        stack.push_str(family);
        stack.push('"');
    }
    stack
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn default_fallback_family() -> &'static str {
    "\"Helvetica\", sans-serif"
}

#[cfg(target_os = "windows")]
fn default_fallback_family() -> &'static str {
    "\"Segoe UI\", sans-serif"
}

#[cfg(target_env = "ohos")]
fn default_fallback_family() -> &'static str {
    "\"HarmonyOS Sans SC\", sans-serif"
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "windows",
    target_env = "ohos"
)))]
fn default_fallback_family() -> &'static str {
    "sans-serif"
}
