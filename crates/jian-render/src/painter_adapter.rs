//! `PainterSceneAdapter` — implements every method of [`jian_widgets::Painter`]
//! by emitting [`RenderScene`] primitives so OpenPencil & Zode widgets run on
//! `wgpu` immediately without rewriting any widgets.

use std::sync::Arc;

use jian_widgets::{
    Color, ImageAdjustments, ImageBlendMode, ImageDrawMode, Painter, Point2D, Rect,
    TextBaselineRequest, TextLayout, TextMetrics,
};

use crate::backend_adapter::classify_shader_source;
use crate::path_cache::{parse_svg_path_in_rect, parse_svg_path_scaled, polygon_segments};
use crate::scene::RenderScene;
use crate::text_engine::JianTextEngine;
use crate::text_fallback::TextRasterizer;
use crate::types::{
    Affine2D, BlendMode, ClipShape, Color4, CornerRadii, CustomShaderPrimitive, FillRule,
    GradientStopF, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, LinePrimitive,
    LinearGradientDef, MaskMode, MeshGradientPrimitive, QuadFill, RadialGradientDef, RectF,
    SdfQuadPrimitive, ShaderUniformBinding, ShadowKind, ShadowPrimitive, StrokeCap, StrokeStyle,
    VectorPathPrimitive,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameStackEntry {
    Save,
    Layer,
}

/// Immediate-mode [`Painter`] adapter targeting [`RenderScene`].
pub struct PainterSceneAdapter {
    scene: RenderScene,
    width: u32,
    height: u32,
    dpi_scale: f32,
    stack: Vec<FrameStackEntry>,
    text_engine: Arc<JianTextEngine>,
    custom_rasterizer: Option<Box<dyn TextRasterizer>>,
}

impl PainterSceneAdapter {
    pub fn new(width: u32, height: u32, dpi_scale: f32) -> Self {
        Self {
            scene: RenderScene::new(Color4::TRANSPARENT),
            width: width.max(1),
            height: height.max(1),
            dpi_scale: dpi_scale.max(0.25),
            stack: Vec::new(),
            text_engine: Arc::new(JianTextEngine::new()),
            custom_rasterizer: None,
        }
    }

    pub fn with_text_engine(mut self, engine: Arc<JianTextEngine>) -> Self {
        self.text_engine = engine;
        self
    }

    pub fn with_text_rasterizer(mut self, rasterizer: Box<dyn TextRasterizer>) -> Self {
        self.custom_rasterizer = Some(rasterizer);
        self
    }

    pub fn text_engine(&self) -> &Arc<JianTextEngine> {
        &self.text_engine
    }

    pub fn set_clear_color(&mut self, color: Color) {
        self.scene.clear_color = Color4::from_widget_color(color);
    }

    pub fn viewport_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn scene(&self) -> &RenderScene {
        &self.scene
    }

    pub fn take_scene(&mut self) -> RenderScene {
        std::mem::take(&mut self.scene)
    }

    fn emit_path_fill(
        &mut self,
        segments: Vec<crate::types::PathSeg>,
        fill: QuadFill,
        even_odd: bool,
        bounds: Option<RectF>,
    ) {
        self.scene.push_path(VectorPathPrimitive {
            segments,
            fill,
            fill_rule: if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::NonZero
            },
            stroke: None,
            opacity: 1.0,
            gradient_bounds: bounds,
        });
    }
}

impl Painter for PainterSceneAdapter {
    fn begin_frame(&mut self) {
        let clear = self.scene.clear_color;
        self.scene.clear(clear);
        self.stack.clear();
    }

    fn end_frame(&mut self) {
        while let Some(entry) = self.stack.pop() {
            match entry {
                FrameStackEntry::Save => self.scene.restore(),
                FrameStackEntry::Layer => self.scene.pop_layer(),
            }
        }
    }

    fn fill_rect(&mut self, rect: Rect, color: Color) {
        self.fill_round_rect_per_corner(rect, [0.0; 4], color);
    }

    fn stroke_rect(&mut self, rect: Rect, color: Color, width: f32) {
        self.stroke_round_rect_per_corner(rect, [0.0; 4], color, width);
    }

    fn draw_text(&mut self, layout: &TextLayout, origin: Point2D) {
        for run in layout.runs() {
            let run_origin = [origin.x + run.origin.x, origin.y + run.origin.y];
            let sprites = if let Some(custom) = &self.custom_rasterizer {
                custom.rasterize_line(
                    &run.content,
                    &run.font_family,
                    run.font_size,
                    run.font_weight,
                    layout.italic(),
                    Color4::from_jian_color(run.color),
                    run_origin,
                )
            } else {
                self.text_engine
                    .rasterize_text_run(run, run_origin, layout.italic())
            };
            for sprite in sprites {
                self.scene.push_sprite(sprite);
            }
        }
    }

    fn clip_rect(&mut self, rect: Rect) {
        self.scene
            .push_clip(ClipShape::Rect(RectF::from_widget(rect)));
    }

    fn clip_round_rect(&mut self, rect: Rect, radius: f32) {
        self.clip_round_rect_per_corner(rect, [radius; 4]);
    }

    fn clip_round_rect_per_corner(&mut self, rect: Rect, radii: [f32; 4]) {
        self.scene.push_clip(ClipShape::RoundRect {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
        });
    }

    fn clip_oval(&mut self, bounds: Rect) {
        self.scene
            .push_clip(ClipShape::Oval(RectF::from_widget(bounds)));
    }

    fn clip_polygon(&mut self, points: &[Point2D]) {
        self.scene.push_clip(ClipShape::Polygon(
            points.iter().map(|p| [p.x, p.y]).collect(),
        ));
    }

    fn clip_svg_path_in_rect(&mut self, d: &str, rect: Rect, even_odd: bool) {
        if let Ok(segments) = parse_svg_path_in_rect(d, RectF::from_widget(rect)) {
            self.scene.push_clip(ClipShape::Path {
                segments,
                fill_rule: if even_odd {
                    FillRule::EvenOdd
                } else {
                    FillRule::NonZero
                },
            });
        } else {
            self.clip_rect(rect);
        }
    }

    fn stroke_line(&mut self, from: Point2D, to: Point2D, color: Color, width: f32) {
        self.scene.push_line(LinePrimitive {
            from: [from.x, from.y],
            to: [to.x, to.y],
            color: Color4::from_widget_color(color),
            width,
            cap: StrokeCap::Butt,
            dash_len: 0.0,
            gap_len: 0.0,
            dash_offset: 0.0,
        });
    }

    fn fill_round_rect(&mut self, rect: Rect, radius: f32, color: Color) {
        self.fill_round_rect_per_corner(rect, [radius; 4], color);
    }

    fn stroke_round_rect(&mut self, rect: Rect, radius: f32, color: Color, width: f32) {
        self.stroke_round_rect_per_corner(rect, [radius; 4], color, width);
    }

    fn fill_round_rect_per_corner(&mut self, rect: Rect, radii: [f32; 4], color: Color) {
        self.scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            fill: QuadFill::Solid(Color4::from_widget_color(color)),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
    }

    fn stroke_round_rect_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        color: Color,
        width: f32,
    ) {
        self.scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            fill: QuadFill::None,
            stroke_color: Color4::from_widget_color(color),
            stroke_width: width,
            opacity: 1.0,
        });
    }

    fn stroke_svg_path(&mut self, d: &str, top_left: Point2D, size: f32, color: Color, width: f32) {
        if let Ok(segments) = parse_svg_path_scaled(d, [top_left.x, top_left.y], size, 24.0) {
            self.scene.push_path(VectorPathPrimitive {
                segments,
                fill: QuadFill::None,
                fill_rule: FillRule::NonZero,
                stroke: Some(StrokeStyle::simple(Color4::from_widget_color(color), width)),
                opacity: 1.0,
                gradient_bounds: None,
            });
        }
    }

    fn fill_svg_path(&mut self, d: &str, top_left: Point2D, size: f32, viewbox: f32, color: Color) {
        self.fill_svg_path_with_fill_rule(d, top_left, size, viewbox, color, false);
    }

    fn fill_svg_path_with_fill_rule(
        &mut self,
        d: &str,
        top_left: Point2D,
        size: f32,
        viewbox: f32,
        color: Color,
        even_odd: bool,
    ) {
        if let Ok(segments) = parse_svg_path_scaled(d, [top_left.x, top_left.y], size, viewbox) {
            self.emit_path_fill(
                segments,
                QuadFill::Solid(Color4::from_widget_color(color)),
                even_odd,
                None,
            );
        }
    }

    fn fill_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color) {
        self.fill_svg_path_in_rect_with_fill_rule(d, rect, color, false);
    }

    fn fill_svg_path_in_rect_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        color: Color,
        even_odd: bool,
    ) {
        let r = RectF::from_widget(rect);
        if let Ok(segments) = parse_svg_path_in_rect(d, r) {
            self.emit_path_fill(
                segments,
                QuadFill::Solid(Color4::from_widget_color(color)),
                even_odd,
                Some(r),
            );
        }
    }

    fn stroke_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color, width: f32) {
        let r = RectF::from_widget(rect);
        if let Ok(segments) = parse_svg_path_in_rect(d, r) {
            self.scene.push_path(VectorPathPrimitive {
                segments,
                fill: QuadFill::None,
                fill_rule: FillRule::NonZero,
                stroke: Some(StrokeStyle::simple(Color4::from_widget_color(color), width)),
                opacity: 1.0,
                gradient_bounds: Some(r),
            });
        }
    }

    fn fill_svg_path_in_rect_linear_gradient(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.fill_svg_path_in_rect_linear_gradient_with_fill_rule(
            d, rect, stops, angle_deg, opacity, false,
        );
    }

    fn fill_svg_path_in_rect_linear_gradient_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
        even_odd: bool,
    ) {
        let r = RectF::from_widget(rect);
        if let Ok(segments) = parse_svg_path_in_rect(d, r) {
            let fill = QuadFill::LinearGradient(LinearGradientDef {
                angle_deg,
                stops: convert_stops(stops),
                opacity,
            });
            self.emit_path_fill(segments, fill, even_odd, Some(r));
        }
    }

    fn fill_inner_shadow_svg_path(
        &mut self,
        d: &str,
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
    ) {
        self.fill_inner_shadow_svg_path_with_fill_rule(
            d, rect, offset_x, offset_y, blur, color, false,
        );
    }

    fn fill_inner_shadow_svg_path_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        even_odd: bool,
    ) {
        self.scene.save();
        self.clip_svg_path_in_rect(d, rect, even_odd);
        self.scene.push_shadow(ShadowPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii::ZERO,
            color: Color4::from_widget_color(color),
            offset: [offset_x, offset_y],
            blur_sigma: (blur * 0.5).max(0.0),
            spread: 0.0,
            kind: ShadowKind::Inner,
        });
        self.scene.restore();
    }

    fn fill_svg_path_in_rect_radial_gradient(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        cx_frac: f32,
        cy_frac: f32,
        radius_frac: f32,
        opacity: f32,
    ) {
        self.fill_svg_path_in_rect_radial_gradient_with_fill_rule(
            d,
            rect,
            stops,
            cx_frac,
            cy_frac,
            radius_frac,
            opacity,
            false,
        );
    }

    fn fill_svg_path_in_rect_radial_gradient_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        cx_frac: f32,
        cy_frac: f32,
        radius_frac: f32,
        opacity: f32,
        even_odd: bool,
    ) {
        let r = RectF::from_widget(rect);
        if let Ok(segments) = parse_svg_path_in_rect(d, r) {
            let fill = QuadFill::RadialGradient(RadialGradientDef {
                cx: cx_frac,
                cy: cy_frac,
                radius: radius_frac,
                stops: convert_stops(stops),
                opacity,
            });
            self.emit_path_fill(segments, fill, even_odd, Some(r));
        }
    }

    fn fill_drop_shadow(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
        self.scene.push_shadow(ShadowPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii::uniform(radius),
            color: Color4::from_widget_color(color),
            offset: [0.0, 0.0],
            blur_sigma: (blur * 0.5).max(0.0),
            spread: 0.0,
            kind: ShadowKind::Drop,
        });
    }

    fn push_blur_layer(&mut self, sigma: f32) {
        if sigma <= 0.0 {
            self.save();
        } else {
            self.scene.push_blur_layer(None, sigma);
            self.stack.push(FrameStackEntry::Layer);
        }
    }

    fn push_composite_layer(&mut self, bounds: Rect, opacity: f32, mode: ImageBlendMode) {
        self.scene.push_composite_layer(
            Some(RectF::from_widget(bounds)),
            opacity.clamp(0.0, 1.0),
            BlendMode::from(mode),
        );
        self.stack.push(FrameStackEntry::Layer);
    }

    fn supports_pixel_masks(&self) -> bool {
        true
    }

    fn push_mask_source_layer(&mut self, luminance: bool) {
        self.scene.push_mask_source_layer(if luminance {
            MaskMode::Luminance
        } else {
            MaskMode::Alpha
        });
        self.stack.push(FrameStackEntry::Layer);
    }

    fn push_blend_layer(&mut self, mode: ImageBlendMode) {
        self.scene
            .push_composite_layer(None, 1.0, BlendMode::from(mode));
        self.stack.push(FrameStackEntry::Layer);
    }

    fn push_backdrop_blur_layer(&mut self, sigma: f32) {
        if sigma <= 0.0 {
            self.save();
        } else {
            self.scene.push_backdrop_blur_layer(sigma);
            self.stack.push(FrameStackEntry::Layer);
        }
    }

    fn fill_polygon(&mut self, points: &[Point2D], color: Color) {
        if points.len() < 3 {
            return;
        }
        let pts: Vec<[f32; 2]> = points.iter().map(|p| [p.x, p.y]).collect();
        self.emit_path_fill(
            polygon_segments(&pts),
            QuadFill::Solid(Color4::from_widget_color(color)),
            false,
            None,
        );
    }

    fn draw_image_thumb(&mut self, rect: Rect, image_id: u64, jpeg: &[u8]) {
        self.draw_image(rect, image_id ^ 0x5448_554d_4200_0000, jpeg);
    }

    fn draw_image(&mut self, rect: Rect, image_id: u64, encoded: &[u8]) {
        self.draw_image_with_mode(rect, image_id, encoded, ImageDrawMode::Fill);
    }

    fn draw_image_with_mode(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
    ) {
        self.draw_image_with_options(
            rect,
            image_id,
            encoded,
            mode,
            ImageAdjustments::default(),
            1.0,
            0.0,
        );
    }

    fn draw_image_with_options(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
    ) {
        self.draw_image_with_options_and_transform(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            None,
        );
    }

    fn draw_image_with_options_and_transform(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
    ) {
        self.draw_image_with_options_transform_and_blend(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            transform,
            ImageBlendMode::Normal,
        );
    }

    fn draw_image_with_options_transform_and_blend(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
        blend_mode: ImageBlendMode,
    ) {
        self.draw_image_with_options_transform_blend_and_tile_scale(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            transform,
            blend_mode,
            None,
            1.0,
        );
    }

    fn draw_image_with_options_transform_blend_and_tile_scale(
        &mut self,
        rect: Rect,
        image_id: u64,
        encoded: &[u8],
        mode: ImageDrawMode,
        adjustments: ImageAdjustments,
        opacity: f32,
        corner_radius: f32,
        transform: Option<[f32; 6]>,
        blend_mode: ImageBlendMode,
        _original_size: Option<[f32; 2]>,
        tile_scale: f32,
    ) {
        let needs_blend = blend_mode != ImageBlendMode::Normal;
        if needs_blend {
            self.scene.push_composite_layer(
                Some(RectF::from_widget(rect)),
                1.0,
                BlendMode::from(blend_mode),
            );
        }
        self.scene.push_image(ImageQuadPrimitive {
            cache_key: format!("img:{image_id:016x}"),
            encoded_bytes: Some(Arc::new(encoded.to_vec())),
            rect: RectF::from_widget(rect),
            radii: CornerRadii::uniform(corner_radius),
            mode: ImageFitMode::from(mode),
            uv_transform: transform.map(Affine2D),
            tile_scale: tile_scale.max(0.01),
            adjustments: ImageColorAdjustments::from(adjustments),
            opacity: opacity.clamp(0.0, 1.0),
        });
        if needs_blend {
            self.scene.pop_layer();
        }
    }

    fn fill_round_rect_linear_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.fill_round_rect_linear_gradient_per_corner(
            rect,
            [radius; 4],
            stops,
            angle_deg,
            opacity,
        );
    }

    fn fill_round_rect_linear_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            fill: QuadFill::LinearGradient(LinearGradientDef {
                angle_deg,
                stops: convert_stops(stops),
                opacity,
            }),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
    }

    fn fill_round_rect_radial_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, Color)],
        cx_frac: f32,
        cy_frac: f32,
        radius_frac: f32,
        opacity: f32,
    ) {
        self.fill_round_rect_radial_gradient_per_corner(
            rect,
            [radius; 4],
            stops,
            cx_frac,
            cy_frac,
            radius_frac,
            opacity,
        );
    }

    fn fill_round_rect_radial_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        stops: &[(f32, Color)],
        cx_frac: f32,
        cy_frac: f32,
        radius_frac: f32,
        opacity: f32,
    ) {
        self.scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            fill: QuadFill::RadialGradient(RadialGradientDef {
                cx: cx_frac,
                cy: cy_frac,
                radius: radius_frac,
                stops: convert_stops(stops),
                opacity,
            }),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
    }

    fn fill_round_rect_mesh_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        rows: u32,
        cols: u32,
        colors: &[Color],
        opacity: f32,
    ) {
        self.fill_round_rect_mesh_gradient_per_corner(
            rect,
            [radius; 4],
            rows,
            cols,
            colors,
            opacity,
        );
    }

    fn fill_round_rect_mesh_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        rows: u32,
        cols: u32,
        colors: &[Color],
        opacity: f32,
    ) {
        self.scene.push_mesh_gradient(MeshGradientPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            rows,
            cols,
            colors: colors
                .iter()
                .copied()
                .map(Color4::from_widget_color)
                .collect(),
            opacity,
        });
    }

    fn fill_round_rect_shader(
        &mut self,
        rect: Rect,
        radius: f32,
        sksl: &str,
        uniforms: &[(&str, &[f32])],
        opacity: f32,
        fallback: Color,
    ) {
        self.fill_round_rect_shader_per_corner(
            rect,
            [radius; 4],
            sksl,
            uniforms,
            opacity,
            fallback,
        );
    }

    fn fill_round_rect_shader_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        sksl: &str,
        uniforms: &[(&str, &[f32])],
        opacity: f32,
        fallback: Color,
    ) {
        self.scene.push_custom_shader(CustomShaderPrimitive {
            rect: RectF::from_widget(rect),
            radii: CornerRadii(radii),
            source: classify_shader_source(sksl),
            uniforms: uniforms
                .iter()
                .map(|(name, vals)| ShaderUniformBinding {
                    name: (*name).to_string(),
                    values: vals.to_vec(),
                })
                .collect(),
            opacity,
            fallback: Color4::from_widget_color(fallback),
        });
    }

    fn save(&mut self) {
        self.scene.save();
        self.stack.push(FrameStackEntry::Save);
    }

    fn restore(&mut self) {
        match self.stack.pop() {
            Some(FrameStackEntry::Layer) => self.scene.pop_layer(),
            Some(FrameStackEntry::Save) | None => self.scene.restore(),
        }
    }

    fn translate(&mut self, offset: Point2D) {
        self.scene
            .concat_transform(Affine2D::translation(offset.x, offset.y));
    }

    fn scale(&mut self, scale: Point2D, pivot: Point2D) {
        let m = Affine2D::translation(pivot.x, pivot.y)
            .concat(Affine2D::scale(scale.x, scale.y))
            .concat(Affine2D::translation(-pivot.x, -pivot.y));
        self.scene.concat_transform(m);
    }

    fn rotate(&mut self, radians: f32, pivot: Point2D) {
        let m = Affine2D::translation(pivot.x, pivot.y)
            .concat(Affine2D::rotation(radians))
            .concat(Affine2D::translation(-pivot.x, -pivot.y));
        self.scene.concat_transform(m);
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
    }

    fn dpi_scale(&self) -> f32 {
        self.dpi_scale
    }

    fn measure_text_weighted(&mut self, text: &str, font_size: f32, weight: u16) -> f32 {
        self.measure_text_family_styled(text, font_size, "", weight, false)
    }

    fn text_ascent(&mut self, font_size: f32, weight: u16) -> f32 {
        self.text_ascent_family(font_size, "", weight)
    }

    fn text_ascent_family(&mut self, font_size: f32, family: &str, weight: u16) -> f32 {
        self.text_engine
            .text_ascent_family(font_size, family, weight)
    }

    fn text_first_baseline(&mut self, request: &TextBaselineRequest<'_>) -> f32 {
        self.text_engine.text_first_baseline(request)
    }

    fn measure_text_styled(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        italic: bool,
    ) -> f32 {
        self.measure_text_family_styled(text, font_size, "", weight, italic)
    }

    fn measure_text_family(&mut self, text: &str, font_size: f32, family: &str) -> f32 {
        self.measure_text_family_styled(text, font_size, family, 400, false)
    }

    fn measure_text_family_styled(
        &mut self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> f32 {
        if let Some(custom) = &self.custom_rasterizer {
            return custom.measure_width(text, font_size, weight);
        }
        self.text_engine
            .measure_text_family_styled(text, font_size, family, weight, italic)
    }

    fn measure_text_metrics_family_styled(
        &mut self,
        text: &str,
        font_size: f32,
        family: &str,
        weight: u16,
        italic: bool,
    ) -> TextMetrics {
        if let Some(custom) = &self.custom_rasterizer {
            return TextMetrics::line_box(custom.measure_width(text, font_size, weight), font_size);
        }
        self.text_engine
            .measure_text_metrics(text, font_size, family, weight, italic)
    }
}

fn convert_stops(stops: &[(f32, Color)]) -> Vec<GradientStopF> {
    stops
        .iter()
        .map(|(off, c)| GradientStopF {
            offset: *off,
            color: Color4::from_widget_color(*c),
        })
        .collect()
}
