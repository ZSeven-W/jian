//! Primitive preparation, gradient atlas overflow flushing, and Tier-1 -> Tier-2
//! GPU Stencil Clip promotion for [`crate::GpuRenderer`].

use jian_gpu::{wgpu, GpuContext};

use crate::custom_shader::{CustomShaderUniform, TurbulenceUniform};
use crate::error::RenderError;
use crate::flush::{CustomShaderDrawCmd, ImageDrawCmd, MeshDrawCmd, PathDrawCmd, PendingDraw};
use crate::path_cache::{oval_segments, polygon_segments, rounded_rect_segments};
use crate::pipelines::{ImageUniform, MeshUniform, MeshVertex, PathUniform, SdfQuadInstance};
use crate::renderer::{ActiveLayer, GpuRenderer, StencilClipEntry};
use crate::tables::AnalyticClipScope;
use crate::types::{
    Affine2D, ClipShape, Color4, CornerRadii, CustomShaderPrimitive, CustomShaderSource, FillRule,
    GradientStopF, ImageFitMode, ImageQuadPrimitive, MeshGradientPrimitive, PathSeg, QuadFill,
    RectF, SdfQuadPrimitive, VectorPathPrimitive,
};

impl GpuRenderer {
    pub(crate) fn handle_push_clip(
        &mut self,
        shape: &ClipShape,
        cur_transform: Affine2D,
        analytic_clip: &mut Option<(Affine2D, RectF, CornerRadii)>,
        stencil_stack: &mut Vec<StencilClipEntry>,
        pending: &mut Vec<PendingDraw>,
    ) {
        match shape {
            ClipShape::Rect(rect) | ClipShape::RoundRect { rect, .. } => {
                let radii = match shape {
                    ClipShape::RoundRect { radii, .. } => *radii,
                    _ => CornerRadii::ZERO,
                };
                if stencil_stack.is_empty() {
                    if let Some((prev_xf, prev_rect, prev_radii)) = *analytic_clip {
                        if prev_xf == cur_transform && prev_radii.is_zero() && radii.is_zero() {
                            *analytic_clip = Some((
                                cur_transform,
                                prev_rect.intersect(*rect),
                                CornerRadii::ZERO,
                            ));
                            return;
                        }
                        *analytic_clip = None;
                        self.push_stencil_entry(
                            rounded_rect_segments(prev_rect, prev_radii),
                            FillRule::NonZero,
                            prev_xf,
                            stencil_stack,
                            pending,
                        );
                        self.push_stencil_entry(
                            rounded_rect_segments(*rect, radii),
                            FillRule::NonZero,
                            cur_transform,
                            stencil_stack,
                            pending,
                        );
                    } else {
                        *analytic_clip = Some((cur_transform, *rect, radii));
                    }
                } else {
                    self.push_stencil_entry(
                        rounded_rect_segments(*rect, radii),
                        FillRule::NonZero,
                        cur_transform,
                        stencil_stack,
                        pending,
                    );
                }
            }
            ClipShape::Oval(rect) => {
                self.promote_analytic_to_stencil(analytic_clip, stencil_stack, pending);
                self.push_stencil_entry(
                    oval_segments(*rect),
                    FillRule::NonZero,
                    cur_transform,
                    stencil_stack,
                    pending,
                );
            }
            ClipShape::Polygon(pts) => {
                self.promote_analytic_to_stencil(analytic_clip, stencil_stack, pending);
                self.push_stencil_entry(
                    polygon_segments(pts),
                    FillRule::NonZero,
                    cur_transform,
                    stencil_stack,
                    pending,
                );
            }
            ClipShape::Path {
                segments,
                fill_rule,
            } => {
                self.promote_analytic_to_stencil(analytic_clip, stencil_stack, pending);
                self.push_stencil_entry(
                    segments.clone(),
                    *fill_rule,
                    cur_transform,
                    stencil_stack,
                    pending,
                );
            }
        }
    }

    fn promote_analytic_to_stencil(
        &mut self,
        analytic_clip: &mut Option<(Affine2D, RectF, CornerRadii)>,
        stencil_stack: &mut Vec<StencilClipEntry>,
        pending: &mut Vec<PendingDraw>,
    ) {
        if let Some((prev_xf, prev_rect, prev_radii)) = analytic_clip.take() {
            self.push_stencil_entry(
                rounded_rect_segments(prev_rect, prev_radii),
                FillRule::NonZero,
                prev_xf,
                stencil_stack,
                pending,
            );
        }
    }

    pub(crate) fn push_stencil_entry(
        &mut self,
        segments: Vec<PathSeg>,
        fill_rule: FillRule,
        transform: Affine2D,
        stencil_stack: &mut Vec<StencilClipEntry>,
        pending: &mut Vec<PendingDraw>,
    ) {
        let xf_id = self.transform_table.push(transform);
        pending.push(PendingDraw::StencilMask {
            is_push: true,
            segments: segments.clone(),
            fill_rule,
            transform_id: xf_id,
            zoom: transform.max_scale(),
            ref_val: stencil_stack.len() as u32,
        });
        stencil_stack.push(StencilClipEntry {
            segments,
            fill_rule,
            transform,
        });
    }

    pub(crate) fn push_analytic_clip(
        &mut self,
        clip: Option<(Affine2D, RectF, CornerRadii)>,
    ) -> u32 {
        let Some((xf, rect, radii)) = clip else {
            return 0;
        };
        self.clip_table.push(AnalyticClipScope {
            inv_transform: xf.inverse().unwrap_or(Affine2D::IDENTITY),
            rect,
            radii,
            active: true,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn allocate_gradient_row_with_flush(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        layer_stack: &mut [ActiveLayer],
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        viewport_size: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        stops: &[GradientStopF],
    ) -> Result<u32, RenderError> {
        if let Some(row) = self.gradient_atlas.allocate_row(ctx.queue(), stops) {
            return Ok(row);
        }
        self.flush_current(
            ctx,
            encoder,
            pending,
            layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            viewport_size,
            format,
            sample_count,
        )?;
        let finished = std::mem::replace(
            encoder,
            ctx.device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("jian-render-post-gradient-flush"),
                }),
        );
        ctx.queue().submit(Some(finished.finish()));
        self.frame_arena.begin_frame();
        self.gradient_atlas.reset_batch(true);
        Ok(self
            .gradient_atlas
            .allocate_row(ctx.queue(), stops)
            .unwrap_or(0))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_sdf_quad(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        layer_stack: &mut [ActiveLayer],
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        viewport_size: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        quad: &SdfQuadPrimitive,
        transform: Affine2D,
        analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
        stencil_active: bool,
        stencil_ref: u32,
    ) -> Result<SdfQuadInstance, RenderError> {
        let (fill_color, fill_mode, grad_row, grad_params, effective_opacity) = match &quad.fill {
            QuadFill::None => ([0.0; 4], 0.0, 0.0, [0.0; 4], quad.opacity),
            QuadFill::Solid(c) => (c.to_array(), 0.0, 0.0, [0.0; 4], quad.opacity),
            QuadFill::LinearGradient(g) => {
                let row = self.allocate_gradient_row_with_flush(
                    ctx,
                    encoder,
                    pending,
                    layer_stack,
                    root_render_view,
                    root_resolve_view,
                    root_depth_stencil_view,
                    viewport_size,
                    format,
                    sample_count,
                    &g.stops,
                )?;
                (
                    [1.0; 4],
                    1.0,
                    row as f32,
                    g.normalized_endpoints(),
                    quad.opacity * g.opacity,
                )
            }
            QuadFill::RadialGradient(g) => {
                let row = self.allocate_gradient_row_with_flush(
                    ctx,
                    encoder,
                    pending,
                    layer_stack,
                    root_render_view,
                    root_resolve_view,
                    root_depth_stencil_view,
                    viewport_size,
                    format,
                    sample_count,
                    &g.stops,
                )?;
                let max_edge = quad.rect.w.max(quad.rect.h).max(1e-4);
                let rx = (g.radius * max_edge / quad.rect.w.max(1e-4)).max(1e-4);
                let ry = (g.radius * max_edge / quad.rect.h.max(1e-4)).max(1e-4);
                (
                    [1.0; 4],
                    2.0,
                    row as f32,
                    [g.cx, g.cy, rx, ry],
                    quad.opacity * g.opacity,
                )
            }
        };
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        Ok(SdfQuadInstance {
            bounds: quad.rect.to_array(),
            radii: quad.radii.0,
            fill_color,
            stroke_color: quad.stroke_color.to_array(),
            stroke_params: [quad.stroke_width, fill_mode, grad_row, effective_opacity],
            grad_params,
            ids: [xf_id, clip_id, u32::from(stencil_active), stencil_ref],
        })
    }

    pub(crate) fn prepare_image_cmd(
        &mut self,
        img: &ImageQuadPrimitive,
        transform: Affine2D,
        analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
        stencil_active: bool,
        stencil_ref: u32,
    ) -> ImageDrawCmd {
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        let uv_xf = img.uv_transform.unwrap_or(Affine2D::IDENTITY).0;
        let mode_f = match img.mode {
            ImageFitMode::Fill => 0.0,
            ImageFitMode::Fit => 1.0,
            ImageFitMode::Crop => 2.0,
            ImageFitMode::Tile => 3.0,
            // The retained texture already contains premultiplied color.
            // Applying alpha a second time darkens text and rounded edges.
            ImageFitMode::Stretch
                if img.frame.is_none()
                    && img.encoded_bytes.is_none()
                    && img.adjustments == Default::default()
                    && crate::cached_layers::parse_cached_layer_image_key(&img.cache_key)
                        .is_some() =>
            {
                5.0
            }
            ImageFitMode::Stretch => 4.0,
        };
        let a = img.adjustments;
        ImageDrawCmd {
            cache_key: img.cache_key.clone(),
            encoded_bytes: img.encoded_bytes.clone(),
            frame: img.frame.clone(),
            uniform: ImageUniform {
                bounds: img.rect.to_array(),
                radii: img.radii.0,
                uv_affine0: [uv_xf[0], uv_xf[1], uv_xf[2], uv_xf[3]],
                uv_affine1: [uv_xf[4], uv_xf[5], img.tile_scale.max(0.01), mode_f],
                adj0: [
                    a.exposure / 100.0,
                    a.contrast / 100.0,
                    a.saturation / 100.0,
                    a.temperature / 100.0,
                ],
                adj1: [
                    a.tint / 100.0,
                    a.highlights / 100.0,
                    a.shadows / 100.0,
                    img.opacity.clamp(0.0, 1.0),
                ],
                meta: [xf_id, clip_id, 1, 1],
            },
            stencil_active,
            stencil_ref,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_vector_path(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        layer_stack: &mut [ActiveLayer],
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        viewport_size: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        path: &VectorPathPrimitive,
        transform: Affine2D,
        analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
        stencil_active: bool,
        stencil_ref: u32,
    ) -> Result<(), RenderError> {
        let zoom = transform.max_scale();
        if !matches!(path.fill, QuadFill::None) {
            let (color, fill_mode, grad_row, grad_params, op) = match &path.fill {
                QuadFill::Solid(c) => (c.to_array(), 0.0, 0.0, [0.0; 4], path.opacity),
                QuadFill::LinearGradient(g) => {
                    let row = self.allocate_gradient_row_with_flush(
                        ctx,
                        encoder,
                        pending,
                        layer_stack,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        viewport_size,
                        format,
                        sample_count,
                        &g.stops,
                    )?;
                    (
                        [1.0; 4],
                        1.0,
                        row as f32,
                        g.normalized_endpoints(),
                        path.opacity * g.opacity,
                    )
                }
                QuadFill::RadialGradient(g) => {
                    let row = self.allocate_gradient_row_with_flush(
                        ctx,
                        encoder,
                        pending,
                        layer_stack,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        viewport_size,
                        format,
                        sample_count,
                        &g.stops,
                    )?;
                    (
                        [1.0; 4],
                        2.0,
                        row as f32,
                        [g.cx, g.cy, g.radius.max(1e-4), g.radius.max(1e-4)],
                        path.opacity * g.opacity,
                    )
                }
                QuadFill::None => unreachable!(),
            };
            let xf_id = self.transform_table.push(transform);
            let clip_id = self.push_analytic_clip(analytic_clip);
            pending.push(PendingDraw::Path(Box::new(PathDrawCmd {
                segments: path.segments.clone(),
                fill_rule: Some(path.fill_rule),
                stroke: None,
                uniform: PathUniform {
                    color,
                    bounds: path.gradient_bounds.unwrap_or(RectF::ZERO).to_array(),
                    grad_params,
                    paint_meta: [fill_mode, grad_row, op, 0.0],
                    ids: [xf_id, clip_id, 0, 0],
                },
                zoom,
                stencil_active,
                stencil_ref,
            })));
        }
        if let Some(stroke) = &path.stroke {
            if stroke.width > 0.0 && stroke.color.a > 0.0 {
                let xf_id = self.transform_table.push(transform);
                let clip_id = self.push_analytic_clip(analytic_clip);
                pending.push(PendingDraw::Path(Box::new(PathDrawCmd {
                    segments: path.segments.clone(),
                    fill_rule: None,
                    stroke: Some(stroke.clone()),
                    uniform: PathUniform {
                        color: stroke.color.to_array(),
                        bounds: [0.0; 4],
                        grad_params: [0.0; 4],
                        paint_meta: [0.0, 0.0, path.opacity, 0.0],
                        ids: [xf_id, clip_id, 0, 0],
                    },
                    zoom,
                    stencil_active,
                    stencil_ref,
                })));
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_mesh_cmd(
        &mut self,
        mesh: &MeshGradientPrimitive,
        transform: Affine2D,
        analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
        stencil_active: bool,
        stencil_ref: u32,
    ) -> Option<MeshDrawCmd> {
        if mesh.rows < 2 || mesh.cols < 2 || mesh.colors.len() < (mesh.rows * mesh.cols) as usize {
            return None;
        }
        let mut vertices = Vec::with_capacity((mesh.rows * mesh.cols) as usize);
        for r in 0..mesh.rows {
            let v = r as f32 / (mesh.rows - 1) as f32;
            for c in 0..mesh.cols {
                let u = c as f32 / (mesh.cols - 1) as f32;
                vertices.push(MeshVertex {
                    local_pos: [u * mesh.rect.w, v * mesh.rect.h],
                    color: mesh.colors[(r * mesh.cols + c) as usize].to_array(),
                });
            }
        }
        let mut indices = Vec::with_capacity(((mesh.rows - 1) * (mesh.cols - 1) * 6) as usize);
        for r in 0..(mesh.rows - 1) {
            for c in 0..(mesh.cols - 1) {
                let i0 = r * mesh.cols + c;
                indices.extend_from_slice(&[
                    i0,
                    i0 + 1,
                    i0 + mesh.cols,
                    i0 + 1,
                    i0 + mesh.cols + 1,
                    i0 + mesh.cols,
                ]);
            }
        }
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        Some(MeshDrawCmd {
            vertices,
            indices,
            uniform: MeshUniform {
                bounds: mesh.rect.to_array(),
                radii: mesh.radii.0,
                meta: [mesh.opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
                ids: [xf_id, clip_id, 0, 0],
            },
            stencil_active,
            stencil_ref,
        })
    }

    pub(crate) fn prepare_custom_shader(
        &mut self,
        shader: &CustomShaderPrimitive,
        transform: Affine2D,
        analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
        stencil_active: bool,
        stencil_ref: u32,
        pending: &mut Vec<PendingDraw>,
    ) {
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        let fallback_inst = SdfQuadInstance {
            bounds: shader.rect.to_array(),
            radii: shader.radii.0,
            fill_color: shader.fallback.to_array(),
            stroke_color: [0.0; 4],
            stroke_params: [0.0, 0.0, 0.0, shader.opacity.clamp(0.0, 1.0)],
            grad_params: [0.0; 4],
            ids: [xf_id, clip_id, u32::from(stencil_active), stencil_ref],
        };
        if !self.custom_shaders.try_consume_frame_budget() {
            push_sdf_quad_cmd(pending, fallback_inst);
            return;
        }
        match &shader.source {
            CustomShaderSource::PresetTurbulence => {
                let (mut fx, mut fy, mut oct, mut seed) = (0.05f32, 0.05f32, 4u32, 1.0f32);
                let (mut ca, mut cb) = (Color4::BLACK.to_array(), Color4::WHITE.to_array());
                for u in &shader.uniforms {
                    match u.name.as_str() {
                        "baseFrequency" | "frequency" if !u.values.is_empty() => {
                            fx = u.values[0];
                            fy = u.values.get(1).copied().unwrap_or(fx);
                        }
                        "octaves" | "numOctaves" if !u.values.is_empty() => {
                            oct = (u.values[0].round() as u32).clamp(1, 8);
                        }
                        "seed" if !u.values.is_empty() => seed = u.values[0],
                        "colorA" | "color0" if u.values.len() >= 4 => {
                            ca = [u.values[0], u.values[1], u.values[2], u.values[3]];
                        }
                        "colorB" | "color1" if u.values.len() >= 4 => {
                            cb = [u.values[0], u.values[1], u.values[2], u.values[3]];
                        }
                        _ => {}
                    }
                }
                pending.push(PendingDraw::Turbulence(
                    Box::new(TurbulenceUniform {
                        bounds: shader.rect.to_array(),
                        radii: shader.radii.0,
                        color_a: ca,
                        color_b: cb,
                        params: [fx, fy, seed, shader.opacity.clamp(0.0, 1.0)],
                        meta: [xf_id, clip_id, oct, 0],
                    }),
                    stencil_active,
                    stencil_ref,
                ));
            }
            CustomShaderSource::Wgsl(_) | CustomShaderSource::LegacySksl(_) => {
                pending.push(PendingDraw::CustomShader(Box::new(CustomShaderDrawCmd {
                    source: shader.source.clone(),
                    uniform: CustomShaderUniform {
                        bounds: shader.rect.to_array(),
                        radii: shader.radii.0,
                        meta: [shader.opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
                        ids: [xf_id, clip_id, 0, 0],
                        user: [[0.0; 4]; 16],
                    },
                    bindings: shader.uniforms.clone(),
                    fallback: fallback_inst,
                    stencil_active,
                    stencil_ref,
                })));
            }
        }
    }
}

pub(crate) fn push_sdf_quad_cmd(pending: &mut Vec<PendingDraw>, inst: SdfQuadInstance) {
    if let Some(PendingDraw::SdfQuads(list)) = pending.last_mut() {
        if list
            .last()
            .is_some_and(|p| p.ids[2] == inst.ids[2] && p.ids[3] == inst.ids[3])
        {
            list.push(inst);
            return;
        }
    }
    pending.push(PendingDraw::SdfQuads(vec![inst]));
}

/// A solid run cannot change the gradient atlas, clip or transform. Append
/// directly to the current instances without repeating per-quad table lookups.
pub(crate) fn push_solid_rects(
    pending: &mut Vec<PendingDraw>,
    items: &[(jian_widgets::Rect, f32)],
    color: crate::types::Color4,
    ids: [u32; 4],
    viewport: Option<[f32; 4]>,
) {
    if items.is_empty() {
        return;
    }
    let mut instances = items
        .iter()
        .filter(|(rect, _)| {
            viewport.is_none_or(|v| {
                crate::renderer::batching::visible(RectF::from_widget(*rect).to_array(), v, 0.)
            })
        })
        .map(|(rect, radius)| SdfQuadInstance {
            bounds: RectF::from_widget(*rect).to_array(),
            radii: [*radius; 4],
            fill_color: color.to_array(),
            stroke_color: [0.; 4],
            stroke_params: [0., 0., 0., 1.],
            grad_params: [0.; 4],
            ids,
        });
    if let Some(PendingDraw::SdfQuads(previous)) = pending.last_mut() {
        if previous.last().is_some_and(|p| p.ids[2..] == ids[2..]) {
            previous.extend(&mut instances);
            return;
        }
    }
    let list: Vec<_> = instances.collect();
    if !list.is_empty() {
        pending.push(PendingDraw::SdfQuads(list));
    }
}

/// An initial opaque, square-cornered fill that covers the attachment can be
/// folded into its load operation. Never fold a partial or transformed clip.
pub(crate) fn initial_fill(
    quad: &SdfQuadPrimitive,
    size: (u32, u32),
    transform: Affine2D,
    clip: Option<(Affine2D, RectF, CornerRadii)>,
) -> Option<Color4> {
    let QuadFill::Solid(color) = quad.fill else {
        return None;
    };
    let full = RectF::new(0., 0., size.0 as f32, size.1 as f32);
    if transform != Affine2D::IDENTITY
        || quad.rect != full
        || !quad.radii.is_zero()
        || quad.stroke_width != 0.
        || quad.opacity != 1.
        || color.a != 1.
    {
        return None;
    }
    if let Some((xf, rect, radii)) = clip {
        if xf != Affine2D::IDENTITY || rect != full || !radii.is_zero() {
            return None;
        }
    }
    Some(color)
}
