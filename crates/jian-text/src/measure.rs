//! `JianMeasure` — pure-Rust [`MeasureBackend`] built on `parley` + `fontique`.
//!
//! Aligns with `jian_skia::SkiaMeasure` semantics:
//! - Empty runs return zero metrics.
//! - Authored `line_height > 0.0` or explicit `\n` lines use exact
//!   `line_count * max_font_size * line_mult` (`DEFAULT_PAINT_LINE_HEIGHT = 1.2`
//!   when `line_height == 0.0`), preventing fractional pixel rounding drift.
//! - Unwrapped (`max_width == None`) natural extent includes trailing
//!   per-character `letter_spacing` and synthetic-bold advance compensation
//!   (`SYNTHETIC_BOLD_WIDTH_FACTOR = 1.03`) matching native paint & `SkiaMeasure`.
//! - Wrapped (`max_width == Some(w)`) returns the longest laid-out line width
//!   excluding hanging whitespace.

use std::cell::RefCell;

use jian_core::layout::measure::{MeasureBackend, MeasureRequest, MeasureResult};

use crate::font_system::FontSystem;
use crate::layout::{ParagraphSpec, ShapedLayout, TextAlign, TextShaper};

/// Default line-height multiplier for explicit multiline text when no authored
/// `line_height` is set, matching `SkiaMeasure::DEFAULT_PAINT_LINE_HEIGHT`.
const DEFAULT_PAINT_LINE_HEIGHT: f32 = 1.2;

/// Small advance compensation applied when a bold request resolves to an
/// unemboldened face requiring synthetic bold stroke, matching `jian-skia`.
const SYNTHETIC_BOLD_WIDTH_FACTOR: f32 = 1.03;

/// Pure-Rust shaping-backed text measurement backend.
pub struct JianMeasure {
    font_system: RefCell<FontSystem>,
    shaper: RefCell<TextShaper>,
}

impl JianMeasure {
    /// Construct a `JianMeasure` backed by the host platform's system fonts
    /// plus any globally registered bundled/imported fonts.
    pub fn new() -> Self {
        Self::with_font_system(FontSystem::new())
    }

    /// Construct a deterministic `JianMeasure` using only registered
    /// bundled/imported fonts (no system font discovery).
    pub fn bundled_only() -> Self {
        Self::with_font_system(FontSystem::bundled_only())
    }

    /// Construct a `JianMeasure` using a caller-configured [`FontSystem`].
    pub fn with_font_system(font_system: FontSystem) -> Self {
        Self {
            font_system: RefCell::new(font_system),
            shaper: RefCell::new(TextShaper::new()),
        }
    }

    /// Access the underlying [`FontSystem`] mutably (e.g. to register runtime
    /// fonts on this instance).
    pub fn with_font_system_mut<T>(&self, f: impl FnOnce(&mut FontSystem) -> T) -> T {
        let mut fs = self.font_system.borrow_mut();
        f(&mut fs)
    }

    /// Shape a full [`ShapedLayout`] for inspection or rendering.
    pub fn shape_paragraph(&self, spec: &ParagraphSpec<'_>) -> ShapedLayout {
        let mut fs = self.font_system.borrow_mut();
        let mut shaper = self.shaper.borrow_mut();
        shaper.shape(&mut fs, spec)
    }
}

impl Default for JianMeasure {
    fn default() -> Self {
        Self::new()
    }
}

impl MeasureBackend for JianMeasure {
    fn measure(&self, req: &MeasureRequest<'_>) -> MeasureResult {
        if req.runs.is_empty() {
            return MeasureResult {
                width: 0.0,
                height: 0.0,
                line_count: 0,
                baseline: 0.0,
            };
        }

        let spec = ParagraphSpec {
            runs: req.runs,
            line_height: req.line_height,
            max_width: req.max_width,
            align: TextAlign::Start,
            // Keep fractional precision so line-box and advance metrics match
            // Skia Paragraph closely without premature integer rounding.
            quantize: false,
        };

        let layout = self.shape_paragraph(&spec);
        let line_count = layout.line_count().clamp(1, usize::from(u16::MAX)) as u16;

        let width = match req.max_width {
            Some(_) => layout.width(),
            None => natural_extent_width(req, &layout),
        };

        let height =
            if (req.line_height.is_finite() && req.line_height > 0.0) || has_literal_newline(req) {
                painted_multiline_height(req, line_count)
            } else {
                layout.height()
            };

        MeasureResult {
            width: width.max(0.0),
            height: height.max(0.0),
            line_count,
            baseline: layout.first_baseline(),
        }
    }

    fn font_generation(&self) -> u64 {
        self.font_system.borrow().font_generation()
    }
}

/// Compute natural (unwrapped) width from a shaped layout, compensating for
/// synthetic bold on glyph advances only (not letter-spacing) so natural-extent
/// metrics match `SkiaMeasure`.
fn natural_extent_width(req: &MeasureRequest<'_>, layout: &ShapedLayout) -> f32 {
    let mut max_line_width = 0.0_f32;

    // Precompute per-line letter-spacing totals for each explicit line so
    // synthetic-bold compensation (`1.03x`) applies only to glyph advances,
    // matching `SkiaMeasure::resolved_natural_width`.
    let line_spacings = explicit_line_letter_spacings(req);

    for (line_idx, line) in layout.lines().iter().enumerate() {
        let spacing = line_spacings.get(line_idx).copied().unwrap_or(0.0);
        let any_synth_bold = line.runs.iter().any(|r| r.synthetic_bold);
        let mut line_width = 0.0_f32;
        if any_synth_bold && line.runs.len() == 1 {
            let run = &line.runs[0];
            let glyph_adv = run.advance - spacing;
            line_width = glyph_adv * SYNTHETIC_BOLD_WIDTH_FACTOR + spacing;
        } else {
            for run in &line.runs {
                let mut run_adv = run.advance;
                if run.synthetic_bold {
                    run_adv *= SYNTHETIC_BOLD_WIDTH_FACTOR;
                }
                line_width += run_adv;
            }
        }
        max_line_width = max_line_width.max(line_width.max(0.0));
    }

    // Fallback to parley's full_width when all runs had zero glyphs (e.g.
    // spaces-only line).
    if max_line_width == 0.0 && layout.full_width() > 0.0 {
        layout.full_width()
    } else {
        max_line_width
    }
}

fn explicit_line_letter_spacings(req: &MeasureRequest<'_>) -> Vec<f32> {
    let mut totals = vec![0.0_f32];
    for run in req.runs {
        let spacing = if run.letter_spacing.is_finite() {
            run.letter_spacing
        } else {
            0.0
        };
        let mut parts = run.text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if let Some(last) = totals.last_mut() {
                *last += part.chars().count() as f32 * spacing;
            }
            if parts.peek().is_some() {
                totals.push(0.0);
            }
        }
    }
    totals
}

fn has_literal_newline(req: &MeasureRequest<'_>) -> bool {
    req.runs.iter().any(|run| run.text.contains('\n'))
}

fn painted_multiline_height(req: &MeasureRequest<'_>, line_count: u16) -> f32 {
    let max_size = req
        .runs
        .iter()
        .map(|run| {
            if run.font_size.is_finite() && run.font_size > 0.0 {
                run.font_size
            } else {
                0.0
            }
        })
        .fold(0.0_f32, f32::max);
    let line_mult = if req.line_height.is_finite() && req.line_height > 0.0 {
        req.line_height
    } else {
        DEFAULT_PAINT_LINE_HEIGHT
    };
    f32::from(line_count) * max_size * line_mult
}
