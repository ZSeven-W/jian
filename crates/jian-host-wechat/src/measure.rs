//! Pure-WASM text measurement backend delegating single-segment width
//! queries to WeChat `<canvas type="2d">` (`ctx.measureText`) across a cached
//! WASM C-ABI boundary, with deterministic fallback to `EstimateBackend`.

use jian_core::layout::measure::{EstimateBackend, MeasureBackend, MeasureRequest, MeasureResult};
use jian_core::text_wrap::is_wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const MAX_CACHE_ENTRIES: usize = 4096;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn jian_wx_measure_text(
        text_ptr: *const u8,
        text_len: usize,
        family_ptr: *const u8,
        family_len: usize,
        font_size: f32,
        font_weight: u16,
        italic: u32,
    ) -> f32;
}

/// Optional host measurement callback signature (`text, family, font_size, font_weight, italic -> width_px`).
pub type MeasureTextFn = Rc<dyn Fn(&str, &str, f32, u16, bool) -> f32>;

#[derive(Hash, PartialEq, Eq)]
struct MeasureCacheKey {
    text: String,
    family: String,
    size_bits: u32,
    weight: u16,
    italic: bool,
}

/// Cached WeChat Canvas 2D text measurer implementing [`MeasureBackend`].
pub struct WeChatMeasureBackend {
    custom: Option<MeasureTextFn>,
    cache: RefCell<HashMap<MeasureCacheKey, f32>>,
    fallback: EstimateBackend,
}

impl Default for WeChatMeasureBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WeChatMeasureBackend {
    /// Create a measurer wired to `env.jian_wx_measure_text` on `wasm32` (or
    /// `EstimateBackend` in headless unit tests).
    pub fn new() -> Self {
        Self {
            custom: None,
            cache: RefCell::new(HashMap::new()),
            fallback: EstimateBackend,
        }
    }

    /// Create a measurer backed by an explicit Rust closure (for unit tests).
    pub fn with_callback(callback: MeasureTextFn) -> Self {
        Self {
            custom: Some(callback),
            cache: RefCell::new(HashMap::new()),
            fallback: EstimateBackend,
        }
    }

    /// Clear cached measurements (e.g. when DPR or custom font configuration changes).
    pub fn clear_cache(&self) {
        self.cache.borrow_mut().clear();
    }

    /// Measure a single newline-free text segment advance width in logical px.
    pub fn measure_segment(
        &self,
        text: &str,
        family: &str,
        font_size: f32,
        font_weight: u16,
        italic: bool,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let size = if font_size.is_finite() && font_size > 0.0 {
            font_size
        } else {
            14.0
        };
        let key = MeasureCacheKey {
            text: text.to_owned(),
            family: family.to_owned(),
            size_bits: size.to_bits(),
            weight: font_weight,
            italic,
        };
        if let Some(hit) = self.cache.borrow().get(&key) {
            return *hit;
        }

        let raw_w = self.query_host_advance(text, family, size, font_weight, italic);
        let width = if raw_w.is_finite() && raw_w > 0.0 {
            raw_w
        } else {
            self.heuristic_advance(text, size, font_weight)
        };

        let mut cache = self.cache.borrow_mut();
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, width);
        width
    }

    fn query_host_advance(
        &self,
        text: &str,
        family: &str,
        font_size: f32,
        font_weight: u16,
        italic: bool,
    ) -> f32 {
        if let Some(cb) = &self.custom {
            return cb(text, family, font_size, font_weight, italic);
        }
        #[cfg(target_arch = "wasm32")]
        {
            // Safety: `text` and `family` are valid UTF-8 byte slices passed read-only across
            // the synchronous single-threaded WASM import boundary.
            unsafe {
                jian_wx_measure_text(
                    text.as_ptr(),
                    text.len(),
                    family.as_ptr(),
                    family.len(),
                    font_size,
                    font_weight,
                    u32::from(italic),
                )
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (text, family, font_size, font_weight, italic);
            0.0
        }
    }

    fn heuristic_advance(&self, text: &str, font_size: f32, font_weight: u16) -> f32 {
        let ratio = if font_weight >= 700 {
            0.64
        } else if font_weight >= 600 {
            0.60
        } else {
            0.58
        };
        text.chars()
            .map(|c| {
                if is_wide(c) {
                    font_size
                } else {
                    font_size * ratio
                }
            })
            .sum()
    }
}

impl MeasureBackend for WeChatMeasureBackend {
    fn measure(&self, req: &MeasureRequest<'_>) -> MeasureResult {
        if req.runs.is_empty() {
            return self.fallback.measure(req);
        }

        let mut max_size = 0.0_f32;
        for run in req.runs {
            if run.font_size.is_finite() && run.font_size > max_size {
                max_size = run.font_size;
            }
        }
        if max_size <= 0.0 {
            max_size = 14.0;
        }
        let line_mult = if req.line_height.is_finite() && req.line_height > 0.0 {
            req.line_height
        } else {
            1.3
        };

        type SpanSlice<'a> = (&'a str, &'a str, f32, u16, bool, f32);
        let mut explicit_lines: Vec<Vec<SpanSlice<'_>>> = vec![Vec::new()];
        for run in req.runs {
            let family = run.font_family.unwrap_or("sans-serif");
            let spacing = if run.letter_spacing.is_finite() {
                run.letter_spacing
            } else {
                0.0
            };
            let italic = matches!(
                run.font_style,
                jian_core::layout::measure::FontStyleKind::Italic
            );
            let mut first_part = true;
            for part in run.text.split('\n') {
                if !first_part {
                    explicit_lines.push(Vec::new());
                }
                first_part = false;
                if !part.is_empty() {
                    explicit_lines.last_mut().expect("nonempty lines").push((
                        part,
                        family,
                        run.font_size,
                        run.font_weight,
                        italic,
                        spacing,
                    ));
                }
            }
        }

        let mut widest = 0.0_f32;
        let mut total_lines = 0_usize;

        for line_runs in &explicit_lines {
            let mut natural_line_w = 0.0_f32;
            for (part, family, size, weight, italic, spacing) in line_runs {
                let chars = part.chars().count() as f32;
                let w = self.measure_segment(part, family, *size, *weight, *italic)
                    + chars * (*spacing);
                natural_line_w += w.max(0.0);
            }
            widest = widest.max(natural_line_w);
            match req.max_width {
                Some(budget) if budget.is_finite() && budget > 0.0 && natural_line_w > budget => {
                    total_lines += count_wrapped_lines(self, line_runs, budget).max(1);
                }
                _ => {
                    total_lines += 1;
                }
            }
        }

        let final_lines = total_lines.max(1);
        let width = match req.max_width {
            Some(budget) if budget.is_finite() && budget > 0.0 && widest > budget => budget,
            _ => widest,
        };
        MeasureResult {
            width,
            height: max_size * line_mult * final_lines as f32,
            line_count: final_lines.min(usize::from(u16::MAX)) as u16,
            baseline: max_size * 0.8,
        }
    }
}

fn count_wrapped_lines(
    backend: &WeChatMeasureBackend,
    line_runs: &[(&str, &str, f32, u16, bool, f32)],
    budget: f32,
) -> usize {
    let mut lines = 1_usize;
    let mut cur_w = 0.0_f32;

    for &(part, family, size, weight, italic, spacing) in line_runs {
        for tok in tokenize_for_wrap(part) {
            let chars = tok.chars().count() as f32;
            let tw = (backend.measure_segment(&tok, family, size, weight, italic)
                + chars * spacing)
                .max(0.0);
            let is_space = tok.chars().all(|c| c == ' ' || c == '\t');
            if cur_w > 0.0 && cur_w + tw > budget {
                lines += 1;
                cur_w = 0.0;
                if is_space {
                    continue;
                }
            }
            if tw > budget {
                for ch in tok.chars() {
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    let cw = (backend.measure_segment(s, family, size, weight, italic) + spacing)
                        .max(0.0);
                    if cur_w > 0.0 && cur_w + cw > budget {
                        lines += 1;
                        cur_w = 0.0;
                    }
                    cur_w += cw;
                }
            } else {
                cur_w += tw;
            }
        }
    }
    lines
}

fn tokenize_for_wrap(seg: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    let mut buf_space = false;
    for c in seg.chars() {
        if is_wide(c) {
            if !buf.is_empty() {
                tokens.push(std::mem::take(&mut buf));
            }
            tokens.push(c.to_string());
            continue;
        }
        let is_space = c == ' ' || c == '\t';
        if !buf.is_empty() && is_space != buf_space {
            tokens.push(std::mem::take(&mut buf));
        }
        buf_space = is_space;
        buf.push(c);
    }
    if !buf.is_empty() {
        tokens.push(buf);
    }
    tokens
}
