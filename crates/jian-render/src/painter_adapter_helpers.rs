//! Helper primitive emitters for [`crate::PainterSceneAdapter`], split out to
//! keep `painter_adapter.rs` concise and well under the 800-line file cap.

use std::sync::Arc;

use jian_widgets::{
    Color, ImageAdjustments, ImageBlendMode, ImageDrawMode, Point2D, Rect, TextLayout, VideoFrame,
    VideoFramePlacement,
};

use crate::backend_adapter::classify_shader_source;
use crate::painter_adapter::PainterSceneAdapter;
use crate::path_cache::{parse_svg_path_in_rect, parse_svg_path_scaled_cached, polygon_segments};
use crate::types::{
    Affine2D, BlendMode, Color4, CornerRadii, CustomShaderPrimitive, FillRule, GradientStopF,
    ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, LinearGradientDef,
    MeshGradientPrimitive, PathSeg, QuadFill, RadialGradientDef, RectF, SdfQuadPrimitive,
    ShaderUniformBinding, ShadowKind, ShadowPrimitive, StrokeStyle, VectorPathPrimitive,
};

impl PainterSceneAdapter {
    pub(crate) fn emit_path_fill(
        &mut self,
        segments: Vec<PathSeg>,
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

    pub(crate) fn emit_svg_path_stroke(
        &mut self,
        d: &str,
        top_left: Point2D,
        size: f32,
        color: Color,
        width: f32,
    ) {
        if let Ok(segments) = parse_svg_path_scaled_cached(d, size, 24.0) {
            self.scene.save();
            self.scene
                .concat_transform(Affine2D::translation(top_left.x, top_left.y));
            self.scene.push_path(VectorPathPrimitive {
                segments: (*segments).clone(),
                fill: QuadFill::None,
                fill_rule: FillRule::NonZero,
                stroke: Some(StrokeStyle::simple(Color4::from_widget_color(color), width)),
                opacity: 1.0,
                gradient_bounds: None,
            });
            self.scene.restore();
        }
    }

    pub(crate) fn emit_svg_path_fill(
        &mut self,
        d: &str,
        top_left: Point2D,
        size: f32,
        viewbox: f32,
        color: Color,
        even_odd: bool,
    ) {
        if let Ok(segments) = parse_svg_path_scaled_cached(d, size, viewbox) {
            self.scene.save();
            self.scene
                .concat_transform(Affine2D::translation(top_left.x, top_left.y));
            self.emit_path_fill(
                (*segments).clone(),
                QuadFill::Solid(Color4::from_widget_color(color)),
                even_odd,
                None,
            );
            self.scene.restore();
        }
    }

    pub(crate) fn emit_svg_path_in_rect_fill(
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_inner_shadow_svg_path(
        &mut self,
        d: &str,
        rect: Rect,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: Color,
        even_odd: bool,
    ) {
        use jian_widgets::Painter as _;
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

    pub(crate) fn emit_drop_shadow(&mut self, rect: Rect, radius: f32, blur: f32, color: Color) {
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

    pub(crate) fn emit_polygon_fill(&mut self, points: &[Point2D], color: Color) {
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

    pub(crate) fn emit_svg_path_in_rect_stroke(
        &mut self,
        d: &str,
        rect: Rect,
        color: Color,
        width: f32,
    ) {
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

    pub(crate) fn emit_svg_path_linear_gradient(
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_svg_path_radial_gradient(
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_image_quad(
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
        tile_scale: f32,
    ) {
        self.push_image_quad(
            ImageQuadPrimitive {
                cache_key: format!("img:{image_id:016x}"),
                encoded_bytes: Some(Arc::new(encoded.to_vec())),
                frame: None,
                rect: RectF::from_widget(rect),
                radii: CornerRadii::uniform(corner_radius),
                mode: ImageFitMode::from(mode),
                uv_transform: transform.map(Affine2D),
                tile_scale: tile_scale.max(0.01),
                adjustments: ImageColorAdjustments::from(adjustments),
                opacity: opacity.clamp(0.0, 1.0),
            },
            blend_mode,
        );
    }

    pub(crate) fn emit_video_frame(
        &mut self,
        slot: u64,
        frame: &VideoFrame,
        placement: VideoFramePlacement,
    ) {
        self.push_image_quad(
            ImageQuadPrimitive {
                cache_key: format!("video:{slot:016x}"),
                encoded_bytes: None,
                frame: Some(frame.clone()),
                rect: RectF::from_widget(placement.rect),
                radii: CornerRadii::uniform(placement.corner_radius),
                mode: ImageFitMode::from(placement.mode),
                uv_transform: placement.transform.map(Affine2D),
                tile_scale: placement.tile_scale.max(0.01),
                adjustments: ImageColorAdjustments::from(placement.adjustments),
                opacity: placement.opacity.clamp(0.0, 1.0),
            },
            placement.blend_mode,
        );
    }

    fn push_image_quad(&mut self, image: ImageQuadPrimitive, blend_mode: ImageBlendMode) {
        let needs_blend = blend_mode != ImageBlendMode::Normal;
        if needs_blend {
            self.scene
                .push_composite_layer(Some(image.rect), 1.0, BlendMode::from(blend_mode));
        }
        self.scene.push_image(image);
        if needs_blend {
            self.scene.pop_layer();
        }
    }

    pub(crate) fn emit_sdf_linear_gradient(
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_sdf_radial_gradient(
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

    pub(crate) fn emit_mesh_gradient(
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

    pub(crate) fn emit_custom_shader(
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
}

pub(crate) fn convert_stops(stops: &[(f32, Color)]) -> Vec<GradientStopF> {
    stops
        .iter()
        .map(|(off, c)| GradientStopF {
            offset: *off,
            color: Color4::from_widget_color(*c),
        })
        .collect()
}

impl PainterSceneAdapter {
    /// `Painter::draw_text`: shape and rasterize each run into atlas sprites.
    pub(crate) fn draw_text_runs(&mut self, layout: &TextLayout, origin: Point2D) {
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
                self.text_engine.rasterize_text_run_with_options(
                    run,
                    run_origin,
                    layout.italic(),
                    self.baseline_text_origin,
                    self.dpi_scale,
                )
            };
            for sprite in sprites {
                self.scene.push_sprite(sprite);
            }
        }
    }
}
