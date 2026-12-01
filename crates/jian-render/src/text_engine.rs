//! Pure-Rust typography engine wiring `jian-text` (`FontSystem`, `JianMeasure`,
//! `TextShaper`, `GlyphRasterizer`) directly into `jian-render`.
//!
//! Produces `AtlasSpritePrimitive`s backed by:
//! - `R8Unorm` grayscale masks with 4-phase horizontal subpixel positioning
//!   (`0.0, 0.25, 0.5, 0.75` px) and Gamma stem darkening in `atlas_sprite.wgsl`
//! - `Rgba8Unorm` color emoji bitmaps (`COLR`/`CPAL`, `sbix`, `CBDT`)

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use jian_core::layout::measure::{FontStyleKind, MeasureBackend, MeasureRequest, StyledRun};
use jian_core::render::{TextAlign as CoreTextAlign, TextRun, TextSpan};
use jian_text::{
    FontSystem, GlyphBitmapFormat, GlyphRasterizer, JianMeasure, ParagraphSpec, RasterKey,
    RasterRequest, SubpixelBin, TextAlign as JianTextAlign, TextShaper,
};
use jian_widgets::{TextBaselineRequest, TextMetrics};

use crate::text_engine_cache::{
    hash_measure_key, hash_shape_key, CachedShapedParagraph, MeasureCaches, MAX_CACHED_GLYPHS,
    MAX_CACHED_MEASURES, MAX_CACHED_SHAPES,
};
use crate::text_fallback::TextRasterizer;
use crate::types::{AtlasSpritePrimitive, AtlasUpload, Color4, RectF, SpriteFormat};

#[derive(Clone)]
struct CachedRasterGlyph {
    width: u32,
    height: u32,
    left: i32,
    top: i32,
    format: SpriteFormat,
    pixels: Arc<Vec<u8>>,
}

struct TextEngineInner {
    font_system: FontSystem,
    shaper: TextShaper,
    rasterizer: GlyphRasterizer,
    font_gen: u64,
    shape_cache: HashMap<u64, Arc<CachedShapedParagraph>>,
    glyph_cache: HashMap<u64, Option<CachedRasterGlyph>>,
    shape_hits: u64,
}

/// Thread-safe pure-Rust shaping, measurement, and subpixel glyph rasterization
/// engine backed by `jian-text`.
pub struct JianTextEngine {
    inner: Mutex<TextEngineInner>,
    measure: Mutex<JianMeasure>,
    measure_cache: Mutex<MeasureCaches>,
}

impl JianTextEngine {
    /// Create a `JianTextEngine` backed by host system fonts + registered bundled fonts.
    pub fn new() -> Self {
        Self::from_font_systems(FontSystem::new(), FontSystem::new())
    }

    /// Create a deterministic `JianTextEngine` using only registered bundled/imported fonts.
    pub fn bundled_only() -> Self {
        Self::from_font_systems(FontSystem::bundled_only(), FontSystem::bundled_only())
    }

    /// Bundled/imported fonts only, with every registered family backing the
    /// generic fallbacks (see [`FontSystem::bundled_with_registered_fallback`]),
    /// for hosts without platform font fallback such as the web build.
    pub fn bundled_with_registered_fallback() -> Self {
        Self::from_font_systems(
            FontSystem::bundled_with_registered_fallback(),
            FontSystem::bundled_with_registered_fallback(),
        )
    }

    fn from_font_systems(render_fs: FontSystem, measure_fs: FontSystem) -> Self {
        let font_gen = jian_text::font_generation();
        Self {
            inner: Mutex::new(TextEngineInner {
                font_system: render_fs,
                shaper: TextShaper::new(),
                rasterizer: GlyphRasterizer::new(),
                font_gen,
                shape_cache: HashMap::new(),
                glyph_cache: HashMap::new(),
                shape_hits: 0,
            }),
            measure: Mutex::new(JianMeasure::with_font_system(measure_fs)),
            measure_cache: Mutex::new(MeasureCaches::new(font_gen)),
        }
    }

    /// Register a font face (TTF/OTF/TTC) into both shaping and measurement font systems.
    pub fn register_font_bytes(&self, bytes: Vec<u8>) {
        let shared = Arc::new(bytes);
        if let Ok(mut guard) = self.inner.lock() {
            let _ = guard.font_system.register_font_bytes((*shared).clone());
            guard.shape_cache.clear();
            guard.glyph_cache.clear();
        }
        if let Ok(measure) = self.measure.lock() {
            measure.with_font_system_mut(|fs| {
                let _ = fs.register_font_bytes((*shared).clone());
            });
        }
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.clear();
        }
    }

    /// Whether the registered fonts can shape every visible character of
    /// `text` (see [`jian_text::FontSystem::covers_text`]). Hosts without
    /// system fonts route uncovered runs to a platform text fallback.
    pub fn covers_text(&self, text: &str) -> bool {
        self.inner
            .lock()
            .map(|mut guard| guard.font_system.covers_text(text))
            .unwrap_or(true)
    }

    /// Number of entries currently resident in the shaped-paragraph cache.
    pub fn shape_cache_len(&self) -> usize {
        self.inner.lock().map_or(0, |g| g.shape_cache.len())
    }

    /// Cumulative warm hits served from the shaped-paragraph cache.
    pub fn shape_cache_hits(&self) -> u64 {
        self.inner.lock().map_or(0, |g| g.shape_hits)
    }

    /// Total entries resident across width, metrics, and baseline caches.
    pub fn measure_cache_len(&self) -> usize {
        self.measure_cache.lock().map_or(0, |c| c.total_len())
    }

    /// Cumulative warm hits served from the width, metrics, and baseline caches.
    pub fn measure_cache_hits(&self) -> u64 {
        self.measure_cache.lock().map_or(0, |c| c.hits)
    }

    /// Shape and rasterize a [`jian_core::render::TextRun`] into GPU atlas sprites
    /// using a top-left line-box `origin` at `dpi_scale = 1.0`.
    pub fn rasterize_text_run(
        &self,
        run: &TextRun,
        origin: [f32; 2],
        italic: bool,
    ) -> Vec<AtlasSpritePrimitive> {
        self.rasterize_text_run_with_options(run, origin, italic, false, 1.0)
    }

    /// Shape and rasterize a [`jian_core::render::TextRun`] into GPU atlas sprites
    /// where `origin[1]` is the first line's alphabetic baseline (Skia `draw_str`
    /// / OpenPencil host convention) at `dpi_scale = 1.0`.
    pub fn rasterize_text_run_baseline(
        &self,
        run: &TextRun,
        origin: [f32; 2],
        italic: bool,
    ) -> Vec<AtlasSpritePrimitive> {
        self.rasterize_text_run_with_options(run, origin, italic, true, 1.0)
    }

    /// Shape and rasterize a [`jian_core::render::TextRun`] with explicit
    /// `baseline_origin` mode and HiDPI `dpi_scale` (rasterizing glyphs at
    /// physical `font_size * dpi_scale` while returning logical sprite rects
    /// aligned to integer physical pixels).
    pub fn rasterize_text_run_with_options(
        &self,
        run: &TextRun,
        origin: [f32; 2],
        italic: bool,
        baseline_origin: bool,
        dpi_scale: f32,
    ) -> Vec<AtlasSpritePrimitive> {
        if run.content.is_empty() {
            return Vec::new();
        }
        let family = (!run.font_family.is_empty()).then_some(run.font_family.as_str());
        let styled = [StyledRun {
            text: &run.content,
            font_family: family,
            font_size: sanitize_size(run.font_size),
            font_weight: run.font_weight,
            font_style: if italic {
                FontStyleKind::Italic
            } else {
                FontStyleKind::Normal
            },
            letter_spacing: 0.0,
        }];
        let color = Color4::from_jian_color(run.color);
        let max_width = (run.max_width.is_finite() && run.max_width > 0.0).then_some(run.max_width);
        self.shape_and_rasterize_styled(
            &styled,
            &[color],
            run.line_height,
            max_width,
            run.align,
            origin,
            baseline_origin,
            dpi_scale,
        )
    }

    /// Shape and rasterize multi-span rich text (`RenderBackend::draw_text_runs`)
    /// using a top-left line-box `origin`.
    pub fn rasterize_text_spans(
        &self,
        run: &TextRun,
        spans: &[TextSpan],
        origin: [f32; 2],
    ) -> Vec<AtlasSpritePrimitive> {
        self.rasterize_text_spans_with_options(run, spans, origin, false, 1.0)
    }

    /// Shape and rasterize multi-span rich text where `origin[1]` is the first
    /// line's alphabetic baseline.
    pub fn rasterize_text_spans_baseline(
        &self,
        run: &TextRun,
        spans: &[TextSpan],
        origin: [f32; 2],
    ) -> Vec<AtlasSpritePrimitive> {
        self.rasterize_text_spans_with_options(run, spans, origin, true, 1.0)
    }

    /// Shape and rasterize multi-span rich text with explicit `baseline_origin`
    /// and HiDPI `dpi_scale`.
    pub fn rasterize_text_spans_with_options(
        &self,
        run: &TextRun,
        spans: &[TextSpan],
        origin: [f32; 2],
        baseline_origin: bool,
        dpi_scale: f32,
    ) -> Vec<AtlasSpritePrimitive> {
        if spans.is_empty() {
            return self.rasterize_text_run_with_options(
                run,
                origin,
                false,
                baseline_origin,
                dpi_scale,
            );
        }
        let styled: Vec<StyledRun<'_>> = spans
            .iter()
            .map(|s| StyledRun {
                text: &s.content,
                font_family: (!s.font_family.is_empty()).then_some(s.font_family.as_str()),
                font_size: sanitize_size(s.font_size),
                font_weight: s.font_weight,
                font_style: if s.italic {
                    FontStyleKind::Italic
                } else {
                    FontStyleKind::Normal
                },
                letter_spacing: s.letter_spacing,
            })
            .collect();
        let colors: Vec<Color4> = spans
            .iter()
            .map(|s| Color4::from_jian_color(s.color))
            .collect();
        let max_width = (run.max_width.is_finite() && run.max_width > 0.0).then_some(run.max_width);
        self.shape_and_rasterize_styled(
            &styled,
            &colors,
            run.line_height,
            max_width,
            run.align,
            origin,
            baseline_origin,
            dpi_scale,
        )
    }

    /// Measure single-line styled text advance width using `JianMeasure`.
    pub fn measure_text_family_styled(
        &self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let size = sanitize_size(font_size);
        let key = hash_measure_key(0x5749_4454, text, family, size, weight, italic, 0.0);
        let current_gen = jian_text::font_generation();
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if let Some(&cached) = caches.width_cache.get(&key) {
                caches.hits += 1;
                return cached;
            }
        }
        let Ok(measure) = self.measure.lock() else {
            return 0.0;
        };
        let run = StyledRun {
            text,
            font_family: (!family.is_empty()).then_some(family),
            font_size: size,
            font_weight: weight,
            font_style: if italic {
                FontStyleKind::Italic
            } else {
                FontStyleKind::Normal
            },
            letter_spacing: 0.0,
        };
        let width = measure
            .measure(&MeasureRequest {
                runs: &[run],
                max_width: None,
                line_height: 0.0,
            })
            .width;
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if caches.width_cache.len() >= MAX_CACHED_MEASURES {
                caches.width_cache.clear();
            }
            caches.width_cache.insert(key, width);
        }
        width
    }

    /// Distance from top of line box to alphabetic baseline for a family/weight.
    pub fn text_ascent_family(&self, font_size: f32, family: &str, weight: u16) -> f32 {
        self.text_first_baseline(&TextBaselineRequest {
            text: "Hg",
            font_family: family,
            font_size,
            font_weight: weight,
            italic: false,
            line_height: 0.0,
        })
    }

    /// First alphabetic baseline matching `Painter::text_first_baseline`.
    pub fn text_first_baseline(&self, request: &TextBaselineRequest<'_>) -> f32 {
        let sample = if request.text.is_empty() {
            "Hg"
        } else {
            request.text
        };
        let size = sanitize_size(request.font_size);
        let key = hash_measure_key(
            0x4241_5345,
            sample,
            request.font_family,
            size,
            request.font_weight,
            request.italic,
            request.line_height,
        );
        let current_gen = jian_text::font_generation();
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if let Some(&cached) = caches.baseline_cache.get(&key) {
                caches.hits += 1;
                return cached;
            }
        }
        let Ok(measure) = self.measure.lock() else {
            return request.font_size * 0.8;
        };
        let run = StyledRun {
            text: sample,
            font_family: (!request.font_family.is_empty()).then_some(request.font_family),
            font_size: size,
            font_weight: request.font_weight,
            font_style: if request.italic {
                FontStyleKind::Italic
            } else {
                FontStyleKind::Normal
            },
            letter_spacing: 0.0,
        };
        let layout = measure.shape_paragraph(&ParagraphSpec {
            runs: &[run],
            line_height: request.line_height,
            max_width: None,
            align: JianTextAlign::Start,
            quantize: false,
        });
        let baseline = layout.first_baseline();
        let result = if baseline > 0.0 {
            baseline
        } else {
            request.font_size * 0.8
        };
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if caches.baseline_cache.len() >= MAX_CACHED_MEASURES {
                caches.baseline_cache.clear();
            }
            caches.baseline_cache.insert(key, result);
        }
        result
    }

    /// Full line box and ink bounds for one styled line (`Painter::measure_text_metrics_family_styled`).
    pub fn measure_text_metrics(
        &self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> TextMetrics {
        let size = sanitize_size(font_size);
        let key = hash_measure_key(0x4d45_5452, text, family, size, weight, italic, 0.0);
        let current_gen = jian_text::font_generation();
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if let Some(&cached) = caches.metrics_cache.get(&key) {
                caches.hits += 1;
                return cached;
            }
        }
        let Ok(measure) = self.measure.lock() else {
            return TextMetrics::line_box(0.0, size);
        };
        let run = StyledRun {
            text: if text.is_empty() { " " } else { text },
            font_family: (!family.is_empty()).then_some(family),
            font_size: size,
            font_weight: weight,
            font_style: if italic {
                FontStyleKind::Italic
            } else {
                FontStyleKind::Normal
            },
            letter_spacing: 0.0,
        };
        let runs = [run];
        let width = if text.is_empty() {
            0.0
        } else {
            measure
                .measure(&MeasureRequest {
                    runs: &runs,
                    max_width: None,
                    line_height: 0.0,
                })
                .width
        };
        let layout = measure.shape_paragraph(&ParagraphSpec {
            runs: &runs,
            line_height: 0.0,
            max_width: None,
            align: JianTextAlign::Start,
            quantize: false,
        });
        let result = if let Some(line) = layout.lines().first() {
            let m = line.metrics;
            let line_height = if m.line_height > 0.0 {
                m.line_height
            } else {
                size
            };
            let baseline = if m.baseline > 0.0 {
                m.baseline
            } else {
                size * 0.8
            };
            let ink_top = m.content_top.min(baseline).max(0.0);
            let ink_bottom = m.content_bottom.max(ink_top).min(line_height);
            TextMetrics {
                width,
                line_height,
                baseline,
                ink_top,
                ink_bottom,
            }
        } else {
            TextMetrics::line_box(width, size)
        };
        if let Ok(mut caches) = self.measure_cache.lock() {
            caches.sync_font_generation(current_gen);
            if caches.metrics_cache.len() >= MAX_CACHED_MEASURES {
                caches.metrics_cache.clear();
            }
            caches.metrics_cache.insert(key, result);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_and_rasterize_styled(
        &self,
        runs: &[StyledRun<'_>],
        span_colors: &[Color4],
        line_height: f32,
        max_width: Option<f32>,
        align: CoreTextAlign,
        origin: [f32; 2],
        baseline_origin: bool,
        dpi_scale: f32,
    ) -> Vec<AtlasSpritePrimitive> {
        let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale.clamp(1.0, 4.0)
        } else {
            1.0
        };
        let shape_key = hash_shape_key(runs, line_height, max_width, align);
        let current_gen = jian_text::font_generation();
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let TextEngineInner {
            font_system,
            shaper,
            rasterizer,
            font_gen,
            shape_cache,
            glyph_cache,
            shape_hits,
        } = &mut *guard;

        if *font_gen != current_gen {
            shape_cache.clear();
            glyph_cache.clear();
            *font_gen = current_gen;
        }

        let shaped = if let Some(hit) = shape_cache.get(&shape_key) {
            *shape_hits += 1;
            Arc::clone(hit)
        } else {
            let spec = ParagraphSpec {
                runs,
                line_height,
                max_width,
                align: match align {
                    CoreTextAlign::Start => JianTextAlign::Start,
                    CoreTextAlign::Center => JianTextAlign::Center,
                    CoreTextAlign::End => JianTextAlign::End,
                },
                quantize: false,
            };
            let layout = shaper.shape(font_system, &spec);
            let cached = Arc::new(CachedShapedParagraph::from_layout(&layout));
            if shape_cache.len() >= MAX_CACHED_SHAPES {
                shape_cache.clear();
            }
            shape_cache.insert(shape_key, Arc::clone(&cached));
            cached
        };

        let first_baseline = shaped.first_baseline;
        let y_shift = if baseline_origin && first_baseline.is_finite() && first_baseline > 0.0 {
            -first_baseline
        } else {
            0.0
        };
        let default_color = span_colors.first().copied().unwrap_or(Color4::BLACK);
        let mut sprites = Vec::new();

        for shaped_run in &shaped.runs {
            let run_color = span_colors
                .get(shaped_run.run_idx)
                .copied()
                .unwrap_or(default_color);
            let phys_font_size = shaped_run.font_size * scale;

            for &(glyph_id, gx, gy) in &shaped_run.glyphs {
                let abs_x_phys = (origin[0] + gx) * scale;
                let (pixel_x, bin) = SubpixelBin::from_position(abs_x_phys);
                let req = RasterRequest {
                    font: &shaped_run.font,
                    glyph_id,
                    font_size: phys_font_size,
                    subpixel_bin: bin,
                    normalized_coords: &shaped_run.normalized_coords,
                    synthetic_bold: shaped_run.synthetic_bold,
                    synthetic_italic_skew: shaped_run.synthetic_italic_skew,
                    hint: false,
                };
                let key_u64 = hash_raster_key(&req.cache_key());

                let cached = if let Some(hit) = glyph_cache.get(&key_u64) {
                    hit.clone()
                } else {
                    if glyph_cache.len() >= MAX_CACHED_GLYPHS {
                        glyph_cache.clear();
                    }
                    let entry = rasterizer.rasterize(&req).ok().and_then(|rg| {
                        if rg.is_empty() {
                            return None;
                        }
                        let format = match rg.format {
                            GlyphBitmapFormat::R8Unorm => SpriteFormat::AlphaR8,
                            GlyphBitmapFormat::Rgba8Unorm => SpriteFormat::ColorRgba8,
                        };
                        Some(CachedRasterGlyph {
                            width: rg.width,
                            height: rg.height,
                            left: rg.left,
                            top: rg.top,
                            format,
                            pixels: Arc::new(rg.data),
                        })
                    });
                    glyph_cache.insert(key_u64, entry.clone());
                    entry
                };

                let Some(glyph) = cached else {
                    continue;
                };

                let draw_x = (pixel_x as f32 + glyph.left as f32) / scale;
                let draw_y =
                    ((origin[1] + gy + y_shift) * scale - glyph.top as f32).round() / scale;
                let draw_w = glyph.width as f32 / scale;
                let draw_h = glyph.height as f32 / scale;
                let tint = match glyph.format {
                    SpriteFormat::AlphaR8 => run_color,
                    // Color emoji keeps its authored RGBA channels, modulated only by opacity.
                    SpriteFormat::ColorRgba8 => Color4::new(1.0, 1.0, 1.0, run_color.a),
                };

                sprites.push(AtlasSpritePrimitive {
                    key: key_u64,
                    rect: RectF::new(draw_x, draw_y, draw_w, draw_h),
                    color: tint,
                    format: glyph.format,
                    upload: Some(AtlasUpload {
                        width: glyph.width,
                        height: glyph.height,
                        pixels: Arc::clone(&glyph.pixels),
                    }),
                });
            }
        }
        sprites
    }
}

impl Default for JianTextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRasterizer for JianTextEngine {
    fn rasterize_line(
        &self,
        text: &str,
        font_family: &str,
        font_size: f32,
        font_weight: u16,
        italic: bool,
        color: Color4,
        origin: [f32; 2],
    ) -> Vec<AtlasSpritePrimitive> {
        let run = TextRun {
            content: text.to_string(),
            font_family: font_family.to_string(),
            font_size,
            font_weight,
            color: jian_core::scene::Color::rgba(
                (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
                (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
            ),
            origin: jian_core::geometry::Point::new(origin[0], origin[1]),
            max_width: 0.0,
            align: CoreTextAlign::Start,
            line_height: 0.0,
        };
        self.rasterize_text_run(&run, origin, italic)
    }

    fn measure_width(&self, text: &str, font_size: f32, font_weight: u16) -> f32 {
        self.measure_text_family_styled(text, font_size, "", font_weight, false)
    }
}

fn sanitize_size(size: f32) -> f32 {
    if size.is_finite() && size > 0.0 {
        size
    } else {
        14.0
    }
}

fn hash_raster_key(key: &RasterKey) -> u64 {
    let mut h = DefaultHasher::new();
    0x4a54_5854u32.hash(&mut h);
    key.hash(&mut h);
    h.finish()
}
