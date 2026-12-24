//! Canonical [`RenderBackend`] command recorder feeding [`RenderScene`] for
//! zero-copy `wgpu` swapchain, offscreen, desktop, FFI, and Web hosts.
//!
//! Replaces the previously duplicated `wgpu_recorder` / `wgpu_presenter`
//! `RenderBackend` implementations across `jian-engine-ffi`,
//! `jian-host-desktop`, `jian-host-web`, and `jian-render::backend_adapter`.

use std::sync::Arc;

use base64::Engine as _;
use jian_core::geometry::{Affine2, Rect, Size};
use jian_core::render::{
    paint_scene_commands, probe_image_bounds, DecodeError, DrawOp, ImageSource, Paint,
    RenderBackend, RichTextPlan, ScenePaintCommand, ShadowSpec, StrokeOp, TextAlign, TextRun,
    TextSpan,
};
use jian_core::Runtime;

use crate::image_cache::GpuImageCache;
use crate::path_cache::{parse_svg_path_in_rect, parse_svg_path_scaled};
use crate::scene::RenderScene;
use crate::text_engine::JianTextEngine;
use crate::text_fallback::TextRasterizer;
use crate::types::{
    Affine2D, BlendMode, ClipShape, Color4, CornerRadii, CustomShaderPrimitive, CustomShaderSource,
    FillRule, GradientStopF, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive,
    LinearGradientDef, MeshGradientPrimitive, PathSeg, QuadFill, RadialGradientDef, RectF,
    SdfQuadPrimitive, ShaderUniformBinding, ShadowKind, ShadowPrimitive, StrokeStyle,
    VectorPathPrimitive,
};

/// Pending layer filter queued by `apply_blur` or `apply_shadow` before `push_layer`.
#[derive(Debug, Clone)]
pub(crate) enum PendingLayerEffect {
    Blur(f32),
    Shadow(ShadowSpec),
}

/// Shared [`RenderBackend`] recorder translating `jian-core` [`DrawOp`] /
/// [`ScenePaintCommand`] streams into a [`RenderScene`] for `wgpu` rendering.
pub struct SceneCommandRecorder<'a> {
    scene: &'a mut RenderScene,
    image_cache: &'a mut GpuImageCache,
    text_rasterizer: &'a dyn TextRasterizer,
    text_engine: Option<&'a JianTextEngine>,
    pending_effect: Option<PendingLayerEffect>,
}

impl<'a> SceneCommandRecorder<'a> {
    /// Construct a recorder writing into `scene` and registering images in `image_cache`.
    pub fn new(
        scene: &'a mut RenderScene,
        image_cache: &'a mut GpuImageCache,
        text_rasterizer: &'a dyn TextRasterizer,
    ) -> Self {
        Self {
            scene,
            image_cache,
            text_rasterizer,
            text_engine: None,
            pending_effect: None,
        }
    }

    /// Attach a [`JianTextEngine`] to enable rich styled-span shaping in `draw_text_runs`.
    pub fn with_text_engine(mut self, text_engine: &'a JianTextEngine) -> Self {
        self.text_engine = Some(text_engine);
        self
    }

    /// Replay a complete [`ScenePaintCommand`] stream into this recorder.
    pub fn record_scene_commands(&mut self, commands: Vec<ScenePaintCommand>) {
        paint_scene_commands(self, commands);
    }

    /// Prepare and record a full standalone [`Runtime`] frame (with optional DPR
    /// scaling) into a fresh [`RenderScene`].
    pub fn record_runtime_scene(
        runtime: &mut Runtime,
        backend_generation: u64,
        dpr: f32,
        clear_argb: u32,
        image_cache: &mut GpuImageCache,
        text_rasterizer: &dyn TextRasterizer,
    ) -> RenderScene {
        let mut scene = RenderScene::default();
        scene.clear(Color4::from_argb_u32(clear_argb));
        {
            let mut recorder = SceneCommandRecorder::new(&mut scene, image_cache, text_rasterizer);
            runtime.prepare_frame(&mut recorder, backend_generation);
            let commands = runtime.standalone_paint_commands();
            let scaled = (dpr - 1.0).abs() > f32::EPSILON;
            if scaled {
                recorder.push_transform(&Affine2::scale(dpr, dpr));
            }
            paint_scene_commands(&mut recorder, commands);
            if scaled {
                recorder.pop();
            }
        }
        scene
    }

    fn emit_text_run(&mut self, run: &TextRun) {
        let color = Color4::from_jian_color(run.color);
        let mut x = run.origin.x;
        if run.max_width > 0.0 {
            let width =
                self.text_rasterizer
                    .measure_width(&run.content, run.font_size, run.font_weight);
            match run.align {
                TextAlign::Start => {}
                TextAlign::Center => x += (run.max_width - width) * 0.5,
                TextAlign::End => x += run.max_width - width,
            }
        }
        for sprite in self.text_rasterizer.rasterize_line(
            &run.content,
            &run.font_family,
            run.font_size,
            run.font_weight,
            false,
            color,
            [x, run.origin.y],
        ) {
            self.scene.push_sprite(sprite);
        }
    }
}

impl RenderBackend for SceneCommandRecorder<'_> {
    type Surface = ();

    fn new_surface(&mut self, _size: Size) -> Self::Surface {}

    fn begin_frame(&mut self, _surface: &mut Self::Surface, clear: u32) {
        self.scene.clear(Color4::from_argb_u32(clear));
        self.pending_effect = None;
    }

    fn end_frame(&mut self, _surface: &mut Self::Surface) {}

    fn push_clip(&mut self, rect: Rect) {
        self.scene.save();
        self.scene
            .push_clip(ClipShape::Rect(RectF::from_jian(rect)));
    }

    fn push_transform(&mut self, m: &Affine2) {
        self.scene.save();
        self.scene.concat_transform(Affine2D::from_jian(m));
    }

    fn pop(&mut self) {
        self.scene.restore();
    }

    fn push_layer(&mut self, bounds: Rect) {
        push_layer_with_effect(self.scene, bounds, self.pending_effect.take());
    }

    fn pop_layer(&mut self) {
        self.scene.pop_layer();
    }

    fn push_opacity(&mut self, alpha: f32) {
        self.scene
            .push_composite_layer(None, alpha.clamp(0.0, 1.0), BlendMode::Normal);
    }

    fn apply_blur(&mut self, sigma: f32) {
        self.pending_effect = Some(PendingLayerEffect::Blur(sigma));
    }

    fn apply_shadow(&mut self, shadow: &ShadowSpec) {
        self.pending_effect = Some(PendingLayerEffect::Shadow(shadow.clone()));
    }

    fn draw(&mut self, op: &DrawOp) {
        if let DrawOp::Text(run) = op {
            self.emit_text_run(run);
            return;
        }
        append_non_text_draw_op(self.scene, op);
    }

    fn draw_text_runs(&mut self, run: &TextRun, spans: &[TextSpan]) {
        if let Some(engine) = self.text_engine {
            let origin = [run.origin.x, run.origin.y];
            for sprite in engine.rasterize_text_spans(run, spans, origin) {
                self.scene.push_sprite(sprite);
            }
        } else {
            self.emit_text_run(run);
        }
    }

    fn draw_text_plan(&mut self, run: &TextRun, plan: &RichTextPlan) {
        self.draw_text_runs(run, &plan.spans);
    }

    fn register_image(&mut self, url_key: &str, bytes: &[u8]) -> Result<(), DecodeError> {
        probe_image_bounds(bytes)?;
        self.image_cache
            .register_encoded(url_key.to_owned(), Arc::new(bytes.to_vec()))
            .map_err(|err| DecodeError(err.to_string()))
    }

    fn release_image(&mut self, url_key: &str) {
        self.image_cache.release(url_key);
    }
}

pub(crate) fn push_layer_with_effect(
    scene: &mut RenderScene,
    bounds: Rect,
    effect: Option<PendingLayerEffect>,
) {
    let r = RectF::from_jian(bounds);
    match effect {
        Some(PendingLayerEffect::Blur(sigma)) if sigma > 0.0 => {
            scene.push_blur_layer(Some(r), sigma);
        }
        Some(PendingLayerEffect::Shadow(s)) => {
            scene.push_shadow(ShadowPrimitive {
                rect: r,
                radii: CornerRadii::ZERO,
                color: Color4::from_jian_color(s.color),
                offset: [s.dx, s.dy],
                blur_sigma: s.blur,
                spread: s.spread,
                kind: ShadowKind::Drop,
            });
            scene.push_composite_layer(Some(r), 1.0, BlendMode::Normal);
        }
        _ => {
            scene.push_composite_layer(Some(r), 1.0, BlendMode::Normal);
        }
    }
}

/// Append a single [`DrawOp`] onto a [`RenderScene`], rasterizing text via `text_engine`.
pub(crate) fn append_draw_op_to_scene(
    scene: &mut RenderScene,
    text_engine: &JianTextEngine,
    op: &DrawOp,
) {
    if let DrawOp::Text(run) = op {
        let origin = [run.origin.x, run.origin.y];
        for sprite in text_engine.rasterize_text_run(run, origin, false) {
            scene.push_sprite(sprite);
        }
        return;
    }
    append_non_text_draw_op(scene, op);
}

fn append_non_text_draw_op(scene: &mut RenderScene, op: &DrawOp) {
    match op {
        DrawOp::Rect { rect, paint } => {
            scene.push_sdf_quad(paint_to_sdf_quad(
                RectF::from_jian(*rect),
                CornerRadii::ZERO,
                paint,
            ));
        }
        DrawOp::RoundedRect { rect, radii, paint } => {
            scene.push_sdf_quad(paint_to_sdf_quad(
                RectF::from_jian(*rect),
                CornerRadii::from_jian(*radii),
                paint,
            ));
        }
        DrawOp::Path { commands, paint } => {
            let segments: Vec<PathSeg> = commands.iter().copied().map(PathSeg::from).collect();
            let fill = paint
                .fill
                .map(|c| QuadFill::Solid(Color4::from_jian_color(c)))
                .unwrap_or(QuadFill::None);
            let stroke = paint
                .stroke
                .as_ref()
                .map(|s| StrokeStyle::simple(Color4::from_jian_color(s.color), s.width));
            scene.push_path(VectorPathPrimitive {
                segments,
                fill,
                fill_rule: FillRule::NonZero,
                stroke,
                opacity: paint.opacity,
                gradient_bounds: None,
            });
        }
        DrawOp::Image {
            source,
            dst,
            opacity,
        } => {
            let (key, bytes) = resolve_image_source(source);
            scene.push_image(ImageQuadPrimitive {
                cache_key: key,
                encoded_bytes: bytes,
                frame: None,
                rect: RectF::from_jian(*dst),
                radii: CornerRadii::ZERO,
                mode: ImageFitMode::Fill,
                uv_transform: None,
                tile_scale: 1.0,
                adjustments: ImageColorAdjustments::default(),
                opacity: *opacity,
            });
        }
        DrawOp::Text(_) => {}
        DrawOp::LinearGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            let stops = gradient
                .stops
                .iter()
                .map(|s| GradientStopF {
                    offset: s.offset,
                    color: Color4::from_jian_color(s.color),
                })
                .collect();
            let (sc, sw) = stroke_pair(stroke.as_ref());
            scene.push_sdf_quad(SdfQuadPrimitive {
                rect: RectF::from_jian(*rect),
                radii: CornerRadii::from_jian(*radii),
                fill: QuadFill::LinearGradient(LinearGradientDef {
                    angle_deg: gradient.screen_angle_deg(),
                    stops,
                    opacity: gradient.opacity,
                }),
                stroke_color: sc,
                stroke_width: sw,
                opacity: 1.0,
            });
        }
        DrawOp::RadialGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            let stops = gradient
                .stops
                .iter()
                .map(|s| GradientStopF {
                    offset: s.offset,
                    color: Color4::from_jian_color(s.color),
                })
                .collect();
            let (sc, sw) = stroke_pair(stroke.as_ref());
            scene.push_sdf_quad(SdfQuadPrimitive {
                rect: RectF::from_jian(*rect),
                radii: CornerRadii::from_jian(*radii),
                fill: QuadFill::RadialGradient(RadialGradientDef {
                    cx: gradient.cx,
                    cy: gradient.cy,
                    radius: gradient.radius,
                    stops,
                    opacity: gradient.opacity,
                }),
                stroke_color: sc,
                stroke_width: sw,
                opacity: 1.0,
            });
        }
        DrawOp::MeshGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            scene.push_mesh_gradient(MeshGradientPrimitive {
                rect: RectF::from_jian(*rect),
                radii: CornerRadii::from_jian(*radii),
                rows: gradient.rows,
                cols: gradient.cols,
                colors: gradient
                    .colors
                    .iter()
                    .copied()
                    .map(Color4::from_jian_color)
                    .collect(),
                opacity: gradient.opacity,
            });
            push_optional_stroke_quad(scene, *rect, *radii, stroke.as_ref());
        }
        DrawOp::ShaderRect {
            rect,
            radii,
            shader,
            stroke,
        } => {
            let uniforms = shader
                .uniforms
                .iter()
                .map(|u| ShaderUniformBinding {
                    name: u.name.clone(),
                    values: u.values.clone(),
                })
                .collect();
            scene.push_custom_shader(CustomShaderPrimitive {
                rect: RectF::from_jian(*rect),
                radii: CornerRadii::from_jian(*radii),
                source: classify_shader_source(&shader.sksl),
                uniforms,
                opacity: shader.opacity,
                fallback: Color4::from_jian_color(shader.fallback),
            });
            push_optional_stroke_quad(scene, *rect, *radii, stroke.as_ref());
        }
        DrawOp::ShadowedRect {
            rect,
            radii,
            shadow,
        } => {
            scene.push_shadow(ShadowPrimitive {
                rect: RectF::from_jian(*rect),
                radii: CornerRadii::from_jian(*radii),
                color: Color4::from_jian_color(shadow.color),
                offset: [shadow.dx, shadow.dy],
                blur_sigma: shadow.blur,
                spread: shadow.spread,
                kind: ShadowKind::Drop,
            });
        }
        DrawOp::Icon {
            rect,
            name,
            family,
            color,
        } => {
            let r = RectF::from_jian(*rect);
            if let Some((segments, alpha)) = icon_segments(r, name, family.as_deref()) {
                scene.push_path(VectorPathPrimitive {
                    segments,
                    fill: QuadFill::Solid(Color4::from_jian_color(*color).with_opacity(alpha)),
                    fill_rule: FillRule::NonZero,
                    stroke: None,
                    opacity: 1.0,
                    gradient_bounds: Some(r),
                });
            }
        }
    }
}

fn push_optional_stroke_quad(
    scene: &mut RenderScene,
    rect: Rect,
    radii: jian_core::render::BorderRadii,
    stroke: Option<&StrokeOp>,
) {
    if let Some(st) = stroke {
        scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::from_jian(rect),
            radii: CornerRadii::from_jian(radii),
            fill: QuadFill::None,
            stroke_color: Color4::from_jian_color(st.color),
            stroke_width: st.width,
            opacity: 1.0,
        });
    }
}

fn paint_to_sdf_quad(rect: RectF, radii: CornerRadii, paint: &Paint) -> SdfQuadPrimitive {
    let fill = paint
        .fill
        .map(|c| QuadFill::Solid(Color4::from_jian_color(c)))
        .unwrap_or(QuadFill::None);
    let (stroke_color, stroke_width) = stroke_pair(paint.stroke.as_ref());
    SdfQuadPrimitive {
        rect,
        radii,
        fill,
        stroke_color,
        stroke_width,
        opacity: paint.opacity.clamp(0.0, 1.0),
    }
}

fn stroke_pair(stroke: Option<&StrokeOp>) -> (Color4, f32) {
    match stroke {
        Some(s) => (Color4::from_jian_color(s.color), s.width),
        None => (Color4::TRANSPARENT, 0.0),
    }
}

pub(crate) fn classify_shader_source(src: &str) -> CustomShaderSource {
    let trimmed = src.trim();
    if trimmed.eq_ignore_ascii_case("turbulence") || trimmed.contains("preset:turbulence") {
        CustomShaderSource::PresetTurbulence
    } else if trimmed.contains("@fragment") || trimmed.contains("fn fs_main") {
        CustomShaderSource::Wgsl(src.to_string())
    } else {
        CustomShaderSource::LegacySksl(src.to_string())
    }
}

fn resolve_image_source(source: &ImageSource) -> (String, Option<Arc<Vec<u8>>>) {
    let key = source.cache_key().into_owned();
    match source {
        ImageSource::Bytes(b) | ImageSource::KeyedBytes { bytes: b, .. } => {
            (key, Some(Arc::clone(b)))
        }
        ImageSource::DataUrl(url) => {
            if let Some((_, b64)) = url.split_once(";base64,") {
                if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64) {
                    return (key, Some(Arc::new(decoded)));
                }
            }
            (key, None)
        }
        ImageSource::Url(_) => (key, None),
    }
}

/// Path segments (and an alpha multiplier) for an `icon_font` node.
///
/// Icon *fonts* (any family outside the SVG catalogs, e.g. Material
/// Symbols) resolve `name` through the font's ligature / code point tables
/// and paint the real glyph; when the family or glyph is unavailable they
/// paint the dimmed "missing icon" box instead of nothing. Catalog families
/// (lucide, feather) keep the stub glyphs below.
fn icon_segments(rect: RectF, name: &str, family: Option<&str>) -> Option<(Vec<PathSeg>, f32)> {
    let (x, y, side) = jian_text::icon_square(rect.x, rect.y, rect.w, rect.h);
    if side <= 0.0 {
        return None;
    }
    if jian_ops_schema::node::icon_font::is_svg_catalog_icon_family(family) {
        let segments = parse_svg_path_in_rect(icon_fallback_svg(name), rect).ok()?;
        return Some((segments, 1.0));
    }
    let lookup = jian_text::resolve_icon_glyph(family.unwrap_or_default(), name);
    let (d, viewbox, alpha) = lookup.paint_path();
    let segments = parse_svg_path_scaled(d, [x, y], side, viewbox).ok()?;
    Some((segments, alpha))
}

fn icon_fallback_svg(name: &str) -> &'static str {
    match name {
        "check" => "M3 12 L9 18 L21 6 L19 4 L9 14 L5 10 Z",
        "plus" => "M11 3 H13 V11 H21 V13 H13 V21 H11 V13 H3 V11 H11 Z",
        "x" | "close" => {
            "M4 6 L6 4 L12 10 L18 4 L20 6 L14 12 L20 18 L18 20 L12 14 L6 20 L4 18 L10 12 Z"
        }
        _ => "M4 4 H20 V20 H4 Z",
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::text_fallback::FallbackTextRasterizer;
    use jian_core::geometry::rect;
    use jian_core::scene::Color;
    use jian_gpu::{GpuConfig, GpuContext};

    #[test]
    fn scene_command_recorder_records_clips_layers_and_draw_ops() {
        let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless gpu");
        let mut scene = RenderScene::default();
        let mut images = GpuImageCache::new(ctx.device(), ctx.device_epoch());
        let text_raster = FallbackTextRasterizer;
        let mut recorder = SceneCommandRecorder::new(&mut scene, &mut images, &text_raster);

        recorder.begin_frame(&mut (), 0xff10_2030);
        recorder.push_clip(rect(0.0, 0.0, 200.0, 120.0));
        recorder.apply_blur(4.0);
        recorder.push_layer(rect(10.0, 10.0, 80.0, 40.0));
        recorder.draw(&DrawOp::Rect {
            rect: rect(10.0, 10.0, 80.0, 40.0),
            paint: Paint::solid(Color::rgb(220, 80, 40)),
        });
        recorder.pop_layer();
        recorder.pop();
        recorder.end_frame(&mut ());

        assert!(scene.ops.len() >= 4);
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../../jian-text/tests/fixtures/icon_ligature_test.ttf");

    fn bounds(segments: &[PathSeg]) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut add = |[x, y]: [f32; 2]| {
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        };
        for seg in segments {
            match *seg {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => add(p),
                PathSeg::QuadTo(c, p) => {
                    add(c);
                    add(p);
                }
                PathSeg::CubicTo(c0, c1, p) => {
                    add(c0);
                    add(c1);
                    add(p);
                }
                PathSeg::Close => {}
            }
        }
        b
    }

    #[test]
    fn icon_font_glyph_scales_into_the_node_square() {
        jian_text::register_imported_font(FIXTURE.to_vec()).expect("register fixture");
        let rect = RectF {
            x: 10.0,
            y: 20.0,
            w: 48.0,
            h: 24.0,
        };
        let (segments, alpha) =
            icon_segments(rect, "home", Some("Jian Icon Test")).expect("home glyph");
        assert_eq!(alpha, 1.0);
        // 24px square centred in the 48×24 box (x 22..46); the fixture's
        // house spans 80..880 of a 960 em, i.e. 2..22 px of the square.
        let (x0, y0, x1, y1) = bounds(&segments);
        assert!(
            (x0 - 24.0).abs() < 0.01 && (x1 - 44.0).abs() < 0.01,
            "{x0}..{x1}"
        );
        assert!(
            (y0 - 22.0).abs() < 0.01 && (y1 - 42.0).abs() < 0.01,
            "{y0}..{y1}"
        );
    }

    #[test]
    fn unavailable_icon_fonts_paint_the_missing_icon_box() {
        let rect = RectF {
            x: 0.0,
            y: 0.0,
            w: 24.0,
            h: 24.0,
        };
        for (name, family) in [
            ("home", "Jian Icon Font Not Installed"),
            ("no_such_icon", "Jian Icon Test"),
        ] {
            if family == "Jian Icon Test" {
                jian_text::register_imported_font(FIXTURE.to_vec()).expect("register fixture");
            }
            let (segments, alpha) = icon_segments(rect, name, Some(family)).expect("fallback");
            assert_eq!(alpha, jian_text::MISSING_ICON_ALPHA, "{family}");
            assert_eq!(bounds(&segments), (3.0, 3.0, 21.0, 21.0), "{family}");
        }
        // Catalog families keep their stub glyphs at full strength.
        let (_, alpha) = icon_segments(rect, "check", Some("lucide")).expect("stub");
        assert_eq!(alpha, 1.0);
    }
}
