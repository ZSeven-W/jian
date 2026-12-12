//! Bounded shaping, measurement, and baseline caches for [`crate::JianTextEngine`].
//!
//! Shaping and measurement execute in logical coordinates, so cached results
//! are shared across draw origins, colors, baseline modes, and HiDPI scales.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use jian_core::layout::measure::{FontStyleKind, StyledRun};
use jian_core::render::TextAlign as CoreTextAlign;
use jian_text::{FontFaceRef, ShapedLayout};
use jian_widgets::TextMetrics;

use crate::two_gen_cache::TwoGenCache;

// Per-generation caps for the two-generation caches below. A zoomed-out
// page of a large document keeps tens of thousands of text runs on screen,
// so these sit well above a single frame's typical working set.
pub(crate) const MAX_CACHED_GLYPHS: usize = 16_384;
pub(crate) const MAX_CACHED_SHAPES: usize = 32_768;
pub(crate) const MAX_CACHED_MEASURES: usize = 32_768;

pub(crate) struct CachedShapedRun {
    pub run_idx: usize,
    pub font: FontFaceRef,
    pub font_size: f32,
    pub normalized_coords: Vec<i16>,
    pub synthetic_bold: bool,
    pub synthetic_italic_skew: Option<f32>,
    pub glyphs: Vec<(u16, f32, f32)>,
}

pub(crate) struct CachedShapedParagraph {
    pub first_baseline: f32,
    pub runs: Vec<CachedShapedRun>,
}

impl CachedShapedParagraph {
    pub(crate) fn from_layout(layout: &ShapedLayout) -> Self {
        let mut runs = Vec::new();
        for line in layout.lines() {
            for (run_idx, shaped_run) in line.runs.iter().enumerate() {
                runs.push(CachedShapedRun {
                    run_idx,
                    font: shaped_run.font.clone(),
                    font_size: shaped_run.font_size,
                    normalized_coords: shaped_run.normalized_coords.clone(),
                    synthetic_bold: shaped_run.synthetic_bold,
                    synthetic_italic_skew: shaped_run.synthetic_italic_skew,
                    glyphs: shaped_run.glyphs.iter().map(|g| (g.id, g.x, g.y)).collect(),
                });
            }
        }
        Self {
            first_baseline: layout.first_baseline(),
            runs,
        }
    }
}

pub(crate) struct MeasureCaches {
    pub font_gen: u64,
    pub width_cache: TwoGenCache<u64, f32>,
    pub metrics_cache: TwoGenCache<u64, TextMetrics>,
    pub baseline_cache: TwoGenCache<u64, f32>,
    pub hits: u64,
}

impl MeasureCaches {
    pub(crate) fn new(font_gen: u64) -> Self {
        Self {
            font_gen,
            width_cache: TwoGenCache::new(MAX_CACHED_MEASURES),
            metrics_cache: TwoGenCache::new(MAX_CACHED_MEASURES),
            baseline_cache: TwoGenCache::new(MAX_CACHED_MEASURES),
            hits: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.width_cache.clear();
        self.metrics_cache.clear();
        self.baseline_cache.clear();
    }

    pub(crate) fn sync_font_generation(&mut self, current_gen: u64) {
        if self.font_gen != current_gen {
            self.clear();
            self.font_gen = current_gen;
        }
    }

    pub(crate) fn total_len(&self) -> usize {
        self.width_cache.len() + self.metrics_cache.len() + self.baseline_cache.len()
    }
}

pub(crate) fn hash_shape_key(
    runs: &[StyledRun<'_>],
    line_height: f32,
    max_width: Option<f32>,
    align: CoreTextAlign,
) -> u64 {
    let mut h = DefaultHasher::new();
    0x5348_4150_u32.hash(&mut h);
    runs.len().hash(&mut h);
    for run in runs {
        run.text.len().hash(&mut h);
        run.text.as_bytes().hash(&mut h);
        0xff_u8.hash(&mut h);
        match run.font_family {
            Some(family) => {
                1_u8.hash(&mut h);
                family.len().hash(&mut h);
                family.as_bytes().hash(&mut h);
            }
            None => 0_u8.hash(&mut h),
        }
        0xfe_u8.hash(&mut h);
        run.font_size.to_bits().hash(&mut h);
        run.font_weight.hash(&mut h);
        let style_tag: u8 = match run.font_style {
            FontStyleKind::Normal => 0,
            FontStyleKind::Italic => 1,
        };
        style_tag.hash(&mut h);
        run.letter_spacing.to_bits().hash(&mut h);
    }
    line_height.to_bits().hash(&mut h);
    match max_width {
        Some(w) => {
            1_u8.hash(&mut h);
            w.to_bits().hash(&mut h);
        }
        None => 0_u8.hash(&mut h),
    }
    let align_tag: u8 = match align {
        CoreTextAlign::Start => 0,
        CoreTextAlign::Center => 1,
        CoreTextAlign::End => 2,
    };
    align_tag.hash(&mut h);
    h.finish()
}

pub(crate) fn hash_measure_key(
    tag: u32,
    text: &str,
    family: &str,
    font_size: f32,
    weight: u16,
    italic: bool,
    line_height: f32,
) -> u64 {
    let mut h = DefaultHasher::new();
    tag.hash(&mut h);
    text.len().hash(&mut h);
    text.as_bytes().hash(&mut h);
    0xff_u8.hash(&mut h);
    family.len().hash(&mut h);
    family.as_bytes().hash(&mut h);
    0xfe_u8.hash(&mut h);
    font_size.to_bits().hash(&mut h);
    weight.hash(&mut h);
    italic.hash(&mut h);
    line_height.to_bits().hash(&mut h);
    h.finish()
}
