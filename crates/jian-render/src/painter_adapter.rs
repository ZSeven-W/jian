//! `PainterSceneAdapter` — implements every method of [`jian_widgets::Painter`]
//! by emitting [`RenderScene`] primitives so OpenPencil & Zode widgets run on
//! `wgpu` immediately without rewriting any widgets.

use std::sync::Arc;

use jian_widgets::{
    Color, GlassRefraction, ImageAdjustments, ImageBlendMode, ImageDrawMode, Painter, Point2D,
    Rect, TextBaselineRequest, TextLayout, TextMetrics, VideoFrame, VideoFramePlacement,
};

use crate::painter_adapter_layers::AdapterLayers;
use crate::path_cache::parse_svg_path_in_rect;
use crate::scene::{RenderScene, SceneOp};
use crate::text_engine::JianTextEngine;
use crate::text_fallback::TextRasterizer;
use crate::types::{
    Affine2D, AtlasSpritePrimitive, BlendMode, ClipShape, Color4, CornerRadii, FillRule,
    LinePrimitive, MaskMode, QuadFill, RectF, SdfQuadPrimitive, StrokeCap,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameStackEntry {
    Save,
    Layer,
}

/// Immediate-mode [`Painter`] adapter targeting [`RenderScene`].
pub struct PainterSceneAdapter {
    pub(crate) scene: RenderScene,
    width: u32,
    height: u32,
    pub(crate) dpi_scale: f32,
    pub(crate) stack: Vec<FrameStackEntry>,
    pub(crate) layers: AdapterLayers,
    pub(crate) text_engine: Arc<JianTextEngine>,
    pub(crate) custom_rasterizer: Option<Box<dyn TextRasterizer>>,
    pub(crate) baseline_text_origin: bool,
    logical_coordinates: bool,
}

impl PainterSceneAdapter {
    pub fn new(width: u32, height: u32, dpi_scale: f32) -> Self {
        Self::with_shared_text_engine(width, height, dpi_scale, Arc::new(JianTextEngine::new()))
    }

    /// Construct a [`PainterSceneAdapter`] reusing an already-initialized
    /// [`JianTextEngine`] without triggering a fresh system `FontSystem::new()` scan.
    pub fn with_shared_text_engine(
        width: u32,
        height: u32,
        dpi_scale: f32,
        text_engine: Arc<JianTextEngine>,
    ) -> Self {
        Self {
            scene: RenderScene::new(Color4::TRANSPARENT),
            width: width.max(1),
            height: height.max(1),
            dpi_scale: dpi_scale.max(0.25),
            stack: Vec::new(),
            layers: AdapterLayers::default(),
            text_engine,
            custom_rasterizer: None,
            baseline_text_origin: false,
            logical_coordinates: false,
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

    /// Configure whether [`Painter::draw_text`] interprets `origin.y` as the
    /// alphabetic baseline (`true`, Skia `draw_str` / OpenPencil host convention)
    /// rather than the line-box top (`false`, default).
    pub fn with_baseline_text_origin(mut self, enabled: bool) -> Self {
        self.baseline_text_origin = enabled;
        self
    }

    /// Update whether [`Painter::draw_text`] interprets `origin.y` as the
    /// alphabetic baseline.
    pub fn set_baseline_text_origin(&mut self, enabled: bool) {
        self.baseline_text_origin = enabled;
    }

    /// Whether [`Painter::draw_text`] interprets `origin.y` as the alphabetic baseline.
    pub fn baseline_text_origin(&self) -> bool {
        self.baseline_text_origin
    }

    /// Paint logical coordinates into a physical-pixel target using the adapter's DPI scale.
    /// Physical-pixel callers keep the default unscaled frame transform.
    pub fn with_logical_coordinates(mut self) -> Self {
        self.logical_coordinates = true;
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

    /// Append a host-rasterized sprite (for example platform-shaped fallback
    /// text) under the current transform and clip stack, exactly where
    /// [`Painter::draw_text`] would have placed its glyph sprites.
    pub fn push_sprite(&mut self, sprite: AtlasSpritePrimitive) {
        self.scene.push_sprite(sprite);
    }
}

impl Painter for PainterSceneAdapter {
    fn draw_scene_3d(&mut self, bounds: Rect, scene: Arc<jian_widgets::scene3d::Scene3d>) -> bool {
        self.scene
            .push(SceneOp::Viewport3d(RectF::from_widget(bounds), scene));
        true
    }

    fn begin_frame(&mut self) {
        let clear = self.scene.clear_color;
        self.scene.clear(clear);
        if self.logical_coordinates && self.dpi_scale != 1.0 {
            self.scene
                .concat_transform(Affine2D::scale(self.dpi_scale, self.dpi_scale));
        }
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

    fn supports_cached_layers(&self) -> bool {
        true
    }

    fn draw_cached_layer(&mut self, key: u64, dest: Rect) -> bool {
        self.draw_cached_layer_impl(key, dest)
    }

    fn begin_cached_layer(&mut self, key: u64, bounds: Rect) -> bool {
        self.begin_cached_layer_impl(key, bounds)
    }

    fn end_cached_layer(&mut self) {
        self.end_cached_layer_impl();
    }

    fn text_origin_is_baseline(&self) -> bool {
        self.baseline_text_origin
    }

    fn draw_text(&mut self, layout: &TextLayout, origin: Point2D) {
        self.draw_text_runs(layout, origin);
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

    fn fill_round_rects(&mut self, items: &[(Rect, f32)], color: Color) {
        match items {
            [] => {}
            &[(rect, radius)] => self.fill_round_rect(rect, radius, color),
            _ => self.scene.push(SceneOp::SolidRects {
                items: Arc::from(items),
                color: Color4::from_widget_color(color),
            }),
        }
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
        self.emit_svg_path_stroke(d, top_left, size, color, width);
    }

    fn fill_svg_path(&mut self, d: &str, top_left: Point2D, size: f32, viewbox: f32, color: Color) {
        self.emit_svg_path_fill(d, top_left, size, viewbox, color, false);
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
        self.emit_svg_path_fill(d, top_left, size, viewbox, color, even_odd);
    }

    fn fill_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color) {
        self.emit_svg_path_in_rect_fill(d, rect, color, false);
    }

    fn fill_svg_path_in_rect_with_fill_rule(
        &mut self,
        d: &str,
        rect: Rect,
        color: Color,
        even_odd: bool,
    ) {
        self.emit_svg_path_in_rect_fill(d, rect, color, even_odd);
    }

    fn stroke_svg_path_in_rect(&mut self, d: &str, rect: Rect, color: Color, width: f32) {
        self.emit_svg_path_in_rect_stroke(d, rect, color, width);
    }

    fn fill_svg_path_in_rect_linear_gradient(
        &mut self,
        d: &str,
        rect: Rect,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.emit_svg_path_linear_gradient(d, rect, stops, angle_deg, opacity, false);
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
        self.emit_svg_path_linear_gradient(d, rect, stops, angle_deg, opacity, even_odd);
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
        self.emit_inner_shadow_svg_path(d, rect, offset_x, offset_y, blur, color, even_odd);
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
        self.emit_svg_path_radial_gradient(
            d,
            rect,
            stops,
            cx_frac,
            cy_frac,
            radius_frac,
            opacity,
            even_odd,
        );
    }

    fn fill_drop_shadow(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
        self.emit_drop_shadow(rect, radius, blur, color);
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

    fn push_glass_layer(&mut self, sigma: f32, glass: GlassRefraction) {
        let glass = crate::types::GlassParams::from_widget(glass);
        self.scene.push_glass_layer(sigma.max(0.0), glass);
        self.stack.push(FrameStackEntry::Layer);
    }

    fn fill_polygon(&mut self, points: &[Point2D], color: Color) {
        self.emit_polygon_fill(points, color);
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
        self.emit_image_quad(
            rect,
            image_id,
            encoded,
            mode,
            adjustments,
            opacity,
            corner_radius,
            transform,
            blend_mode,
            tile_scale,
        );
    }

    fn draw_video_frame(
        &mut self,
        slot: u64,
        frame: &VideoFrame,
        placement: VideoFramePlacement,
    ) -> bool {
        self.emit_video_frame(slot, frame, placement);
        true
    }

    fn fill_round_rect_linear_gradient(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.emit_sdf_linear_gradient(rect, [radius; 4], stops, angle_deg, opacity);
    }

    fn fill_round_rect_linear_gradient_per_corner(
        &mut self,
        rect: Rect,
        radii: [f32; 4],
        stops: &[(f32, Color)],
        angle_deg: f32,
        opacity: f32,
    ) {
        self.emit_sdf_linear_gradient(rect, radii, stops, angle_deg, opacity);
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
        self.emit_sdf_radial_gradient(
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
        self.emit_sdf_radial_gradient(rect, radii, stops, cx_frac, cy_frac, radius_frac, opacity);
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
        self.emit_mesh_gradient(rect, [radius; 4], rows, cols, colors, opacity);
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
        self.emit_mesh_gradient(rect, radii, rows, cols, colors, opacity);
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
        self.emit_custom_shader(rect, [radius; 4], sksl, uniforms, opacity, fallback);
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
        self.emit_custom_shader(rect, radii, sksl, uniforms, opacity, fallback);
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
