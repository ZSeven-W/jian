//! Offscreen layer compositing (fixed-function hardware blend fast-paths,
//! batched `ScratchBatch` multi-layer coalescing, single-snapshot two-texture
//! shader composite, Dual-Kawase blur), and flush delegation for [`crate::GpuRenderer`].

use jian_gpu::{wgpu, GpuContext, TransientTexture};

use crate::error::RenderError;
use crate::flush::{
    flush_pending as dispatch_flush, FlushContext, LayerBlitCmd, LayerBlitSource, PendingDraw,
};
use crate::render_pass_graph::{
    blend_mode_code, blit_layer_over_target, mask_mode_code, run_composite_pass,
    run_dual_kawase_blur, BlitMode,
};
use crate::renderer::{ActiveLayer, ActiveLayerKind, GpuRenderer, StencilClipEntry};
use crate::types::{Affine2D, BlendMode, Color4, CornerRadii, RectF};

/// Tracks which regions of the active render target have unflushed draws in `pending`.
#[derive(Default)]
pub(crate) enum DirtyState {
    #[default]
    Empty,
    Rects(Vec<(u32, u32, u32, u32)>),
    Full,
}

impl DirtyState {
    pub fn mark_full(&mut self) {
        *self = Self::Full;
    }

    pub fn mark_rect(&mut self, rect: (u32, u32, u32, u32)) {
        match self {
            Self::Full => {}
            Self::Empty => *self = Self::Rects(vec![rect]),
            Self::Rects(list) => {
                if list.len() >= 64 {
                    *self = Self::Full;
                } else {
                    list.push(rect);
                }
            }
        }
    }

    pub fn overlaps(&self, rect: (u32, u32, u32, u32)) -> bool {
        match self {
            Self::Empty => false,
            Self::Full => true,
            Self::Rects(list) => list.iter().any(|&r| rects_overlap(r, rect)),
        }
    }

    pub fn clear(&mut self) {
        *self = Self::Empty;
    }
}

fn rects_overlap(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> bool {
    let ax1 = a.0.saturating_add(a.2);
    let ay1 = a.1.saturating_add(a.3);
    let bx1 = b.0.saturating_add(b.2);
    let by1 = b.1.saturating_add(b.3);
    a.0 < bx1 && b.0 < ax1 && a.1 < by1 && b.1 < ay1
}

/// Shared root-sized scratch texture accumulating multiple disjoint top-level
/// composite layers into ONE GPU render pass instead of N separate passes.
pub(crate) struct ScratchBatch {
    pub texture: TransientTexture,
    pub pending: Vec<PendingDraw>,
    pub dirty: DirtyState,
    pub needs_clear: bool,
}

/// Returns the fixed-function hardware [`BlitMode`] if `blend_mode` can execute
/// directly in hardware without reading the parent backdrop texture.
pub(crate) fn fixed_function_blit_mode(
    blend_mode: BlendMode,
    parent_opaque: bool,
) -> Option<BlitMode> {
    match blend_mode {
        BlendMode::Normal => Some(BlitMode::Normal),
        BlendMode::Screen => Some(BlitMode::Screen),
        BlendMode::Multiply if parent_opaque => Some(BlitMode::Multiply),
        _ => None,
    }
}

impl GpuRenderer {
    /// Return any unexecuted deferred `LayerBlit` textures back to the pool.
    pub(crate) fn release_pending_blits(&mut self, pending: &mut Vec<PendingDraw>) {
        for cmd in pending.drain(..) {
            if let PendingDraw::LayerBlit(blit) = cmd {
                if let LayerBlitSource::Owned(tex) = blit.source {
                    self.transient_pool.release(*tex);
                }
            }
        }
    }

    /// Release any held `scratch_batch` and `backdrop_snapshot` textures back to the pool.
    pub(crate) fn release_scratch_and_backdrop(&mut self) {
        if let Some(mut sb) = self.scratch_batch.take() {
            self.release_pending_blits(&mut sb.pending);
            self.transient_pool.release(sb.texture);
        }
        if let Some(bd) = self.backdrop_snapshot.take() {
            self.transient_pool.release(bd);
        }
    }

    /// Snapshot the full `root_color_texture` once for all disjoint two-texture
    /// shader blend layers in the current root render batch.
    pub(crate) fn ensure_root_backdrop_snapshot(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        root_color_texture: &wgpu::Texture,
        root_viewport: (u32, u32),
    ) -> Result<(), RenderError> {
        if self.backdrop_snapshot.is_some() {
            return Ok(());
        }
        let (vw, vh) = root_viewport;
        let snap = self.transient_pool.acquire(ctx, vw, vh, 1, false)?;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: root_color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &snap.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: vw,
                height: vh,
                depth_or_array_layers: 1,
            },
        );
        self.backdrop_snapshot = Some(snap);
        Ok(())
    }

    /// Pop a `ScratchComposite` layer back into `self.scratch_batch` without
    /// flushing, and enqueue its `LayerBlit` onto `root_pending`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_scratch_composite_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scratch_tex: TransientTexture,
        mut scratch_pending: Vec<PendingDraw>,
        mut scratch_dirty: DirtyState,
        scratch_needs_clear: bool,
        layer_rect: (u32, u32, u32, u32),
        opacity: f32,
        blend_mode: BlendMode,
        root_pending: &mut Vec<PendingDraw>,
        root_dirty: &mut DirtyState,
        root_color_texture: &wgpu::Texture,
        root_viewport: (u32, u32),
        root_is_opaque: bool,
    ) -> Result<(), RenderError> {
        scratch_pending.push(PendingDraw::SetScissor(None));
        scratch_dirty.mark_rect(layer_rect);
        let (rx, ry, bw, bh) = layer_rect;
        let sb_w = scratch_tex.bucket.width as f32;
        let sb_h = scratch_tex.bucket.height as f32;
        let src_uv_offset = [rx as f32 / sb_w, ry as f32 / sb_h];
        let src_uv_scale = [bw as f32 / sb_w, bh as f32 / sb_h];

        self.scratch_batch = Some(ScratchBatch {
            texture: scratch_tex,
            pending: scratch_pending,
            dirty: scratch_dirty,
            needs_clear: scratch_needs_clear,
        });

        if let Some(blit_mode) = fixed_function_blit_mode(blend_mode, root_is_opaque) {
            root_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
                source: LayerBlitSource::Scratch,
                src_uv_offset,
                src_uv_scale,
                dst_uv_offset: [0.0, 0.0],
                dst_uv_scale: [1.0, 1.0],
                dst_rect: layer_rect,
                opacity,
                mode_code: 0,
                blit_mode,
                use_backdrop_snapshot: false,
            })));
        } else {
            self.ensure_root_backdrop_snapshot(ctx, encoder, root_color_texture, root_viewport)?;
            let snap = self.backdrop_snapshot.as_ref().expect("snapshot ensured");
            let db_w = snap.bucket.width as f32;
            let db_h = snap.bucket.height as f32;
            root_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
                source: LayerBlitSource::Scratch,
                src_uv_offset,
                src_uv_scale,
                dst_uv_offset: [rx as f32 / db_w, ry as f32 / db_h],
                dst_uv_scale: [bw as f32 / db_w, bh as f32 / db_h],
                dst_rect: layer_rect,
                opacity,
                mode_code: blend_mode_code(blend_mode),
                blit_mode: BlitMode::Replace,
                use_backdrop_snapshot: true,
            })));
        }
        root_dirty.mark_rect(layer_rect);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_popped_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        popped: ActiveLayer,
        parent_pending: &mut Vec<PendingDraw>,
        parent_dirty: &mut DirtyState,
        layer_stack: &mut [ActiveLayer],
        root_color_texture: &wgpu::Texture,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        root_is_opaque: bool,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Result<(), RenderError> {
        let (parent_origin, parent_opaque) = match layer_stack.last() {
            Some(p) => ((p.bbox.0, p.bbox.1), false),
            None => ((0, 0), root_is_opaque),
        };

        let (bx, by, bw, bh) = popped.bbox;
        let rel_x = bx.saturating_sub(parent_origin.0);
        let rel_y = by.saturating_sub(parent_origin.1);
        let dst_rect = (rel_x, rel_y, bw, bh);
        let src_uv = [
            bw as f32 / popped.texture.bucket.width as f32,
            bh as f32 / popped.texture.bucket.height as f32,
        ];

        match popped.kind {
            ActiveLayerKind::ScratchComposite { .. } => {
                // Handled directly in `renderer.rs` PopLayer fast path.
                self.transient_pool.release(popped.texture);
            }
            ActiveLayerKind::Composite {
                opacity,
                blend_mode,
            } => {
                if let Some(blit_mode) = fixed_function_blit_mode(blend_mode, parent_opaque) {
                    parent_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
                        source: LayerBlitSource::Owned(Box::new(popped.texture)),
                        src_uv_offset: [0.0, 0.0],
                        src_uv_scale: src_uv,
                        dst_uv_offset: [0.0, 0.0],
                        dst_uv_scale: [1.0, 1.0],
                        dst_rect,
                        opacity,
                        mode_code: 0,
                        blit_mode,
                        use_backdrop_snapshot: false,
                    })));
                    parent_dirty.mark_rect(dst_rect);
                } else {
                    self.composite_two_tex_deferred(
                        ctx,
                        encoder,
                        popped.texture,
                        parent_pending,
                        parent_dirty,
                        layer_stack,
                        root_color_texture,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        root_viewport,
                        dst_rect,
                        format,
                        sample_count,
                        opacity,
                        blend_mode_code(blend_mode),
                    )?;
                }
            }
            ActiveLayerKind::Blur { sigma } => {
                let pipelines = self
                    .pipelines
                    .get(&(format, sample_count))
                    .expect("pipeline");
                let blurred = run_dual_kawase_blur(
                    ctx,
                    encoder,
                    pipelines,
                    &mut self.frame_arena,
                    &mut self.transient_pool,
                    &self.linear_sampler,
                    &popped.texture.color_view,
                    (popped.texture.bucket.width, popped.texture.bucket.height),
                    (bw, bh),
                    sigma,
                )?;
                let uv = [
                    bw as f32 / blurred.bucket.width as f32,
                    bh as f32 / blurred.bucket.height as f32,
                ];
                self.transient_pool.release(popped.texture);
                parent_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
                    source: LayerBlitSource::Owned(Box::new(blurred)),
                    src_uv_offset: [0.0, 0.0],
                    src_uv_scale: uv,
                    dst_uv_offset: [0.0, 0.0],
                    dst_uv_scale: [1.0, 1.0],
                    dst_rect,
                    opacity: 1.0,
                    mode_code: 0,
                    blit_mode: BlitMode::Normal,
                    use_backdrop_snapshot: false,
                })));
                parent_dirty.mark_rect(dst_rect);
            }
            ActiveLayerKind::BackdropBlur => {
                parent_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
                    source: LayerBlitSource::Owned(Box::new(popped.texture)),
                    src_uv_offset: [0.0, 0.0],
                    src_uv_scale: src_uv,
                    dst_uv_offset: [0.0, 0.0],
                    dst_uv_scale: [1.0, 1.0],
                    dst_rect,
                    opacity: 1.0,
                    mode_code: 0,
                    blit_mode: BlitMode::Normal,
                    use_backdrop_snapshot: false,
                })));
                parent_dirty.mark_rect(dst_rect);
            }
            ActiveLayerKind::MaskSource { mode } => {
                self.composite_two_tex_deferred(
                    ctx,
                    encoder,
                    popped.texture,
                    parent_pending,
                    parent_dirty,
                    layer_stack,
                    root_color_texture,
                    root_render_view,
                    root_resolve_view,
                    root_depth_stencil_view,
                    root_viewport,
                    dst_rect,
                    format,
                    sample_count,
                    1.0,
                    mask_mode_code(mode),
                )?;
            }
        }
        Ok(())
    }

    /// Bbox-clipped two-texture shader composite with dirty-rect flush elision.
    #[allow(clippy::too_many_arguments)]
    fn composite_two_tex_deferred(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        src_layer: TransientTexture,
        parent_pending: &mut Vec<PendingDraw>,
        parent_dirty: &mut DirtyState,
        layer_stack: &mut [ActiveLayer],
        root_color_texture: &wgpu::Texture,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        dst_rect: (u32, u32, u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        opacity: f32,
        mode_code: u32,
    ) -> Result<(), RenderError> {
        let (rx, ry, bw, bh) = dst_rect;
        if bw == 0 || bh == 0 {
            self.transient_pool.release(src_layer);
            return Ok(());
        }

        let parent_needs_clear = match layer_stack.last() {
            Some(p) => p.needs_clear,
            None => self.pending_root_clear.is_some(),
        };
        if parent_needs_clear || parent_dirty.overlaps(dst_rect) {
            self.flush_current(
                ctx,
                encoder,
                parent_pending,
                layer_stack,
                root_render_view,
                root_resolve_view,
                root_depth_stencil_view,
                root_viewport,
                format,
                sample_count,
            )?;
            parent_dirty.clear();
        }

        let parent_tex = match layer_stack.last() {
            Some(p) => &p.texture.color_texture,
            None => root_color_texture,
        };

        let backdrop = self.transient_pool.acquire(ctx, bw, bh, 1, false)?;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: parent_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: rx, y: ry, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &backdrop.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: bw,
                height: bh,
                depth_or_array_layers: 1,
            },
        );
        let merged = self.transient_pool.acquire(ctx, bw, bh, 1, false)?;
        let pipelines = self
            .pipelines
            .get(&(format, sample_count))
            .expect("pipeline");
        run_composite_pass(
            ctx,
            encoder,
            pipelines,
            &mut self.frame_arena,
            &self.linear_sampler,
            &src_layer.color_view,
            [
                bw as f32 / src_layer.bucket.width as f32,
                bh as f32 / src_layer.bucket.height as f32,
            ],
            &backdrop.color_view,
            [
                bw as f32 / backdrop.bucket.width as f32,
                bh as f32 / backdrop.bucket.height as f32,
            ],
            &merged.color_view,
            (bw, bh),
            opacity,
            mode_code,
        );
        let merged_uv = [
            bw as f32 / merged.bucket.width as f32,
            bh as f32 / merged.bucket.height as f32,
        ];
        self.transient_pool.release(backdrop);
        self.transient_pool.release(src_layer);

        parent_pending.push(PendingDraw::LayerBlit(Box::new(LayerBlitCmd {
            source: LayerBlitSource::Owned(Box::new(merged)),
            src_uv_offset: [0.0, 0.0],
            src_uv_scale: merged_uv,
            dst_uv_offset: [0.0, 0.0],
            dst_uv_scale: [1.0, 1.0],
            dst_rect,
            opacity: 1.0,
            mode_code: 0,
            blit_mode: BlitMode::Replace,
            use_backdrop_snapshot: false,
        })));
        parent_dirty.mark_rect(dst_rect);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn flush_current(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        layer_stack: &mut [ActiveLayer],
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Result<(), RenderError> {
        let is_root = layer_stack.is_empty();
        // Take root scratch_batch & backdrop_snapshot before flushing root so scratch
        // renders first and both views stay alive during the root pass, then release.
        let mut scratch = if is_root {
            self.scratch_batch.take()
        } else {
            None
        };
        let backdrop = if is_root {
            self.backdrop_snapshot.take()
        } else {
            None
        };

        if let Some(sb) = &mut scratch {
            let sb_clear = if sb.needs_clear {
                sb.needs_clear = false;
                Some(Color4::TRANSPARENT)
            } else {
                None
            };
            if !sb.pending.is_empty() || sb_clear.is_some() {
                let pipelines = self
                    .pipelines
                    .get(&(format, sample_count))
                    .expect("pipeline");
                let mut fc = FlushContext {
                    transform_table: &mut self.transform_table,
                    clip_table: &mut self.clip_table,
                    gradient_atlas: &self.gradient_atlas,
                    glyph_atlas: &self.glyph_atlas,
                    image_cache: &mut self.image_cache,
                    path_cache: &mut self.path_cache,
                    custom_shaders: &mut self.custom_shaders,
                    transient_pool: &mut self.transient_pool,
                    linear_sampler: &self.linear_sampler,
                    transparent_view: &self.transparent_view,
                    scratch_view: None,
                    backdrop_view: None,
                    arena: &mut self.frame_arena,
                    cached_bgs: &mut self.cached_bgs,
                    pipelines,
                    use_aa_fringe: self.aa_fringe_policy.should_use_fringe(sample_count),
                };
                dispatch_flush(
                    ctx,
                    encoder,
                    &mut sb.pending,
                    Some(&sb.texture),
                    root_render_view,
                    root_resolve_view,
                    root_depth_stencil_view,
                    root_viewport,
                    format,
                    sample_count,
                    sb_clear,
                    &mut fc,
                )?;
            }
        }

        let (clear_color_if_first, pass_viewport) = match layer_stack.last_mut() {
            Some(layer) => {
                let clear = if layer.needs_clear {
                    layer.needs_clear = false;
                    Some(Color4::TRANSPARENT)
                } else {
                    None
                };
                (clear, (layer.bbox.2, layer.bbox.3))
            }
            None => (self.pending_root_clear.take(), root_viewport),
        };
        let pipelines = self
            .pipelines
            .get(&(format, sample_count))
            .expect("pipeline");
        let mut fc = FlushContext {
            transform_table: &mut self.transform_table,
            clip_table: &mut self.clip_table,
            gradient_atlas: &self.gradient_atlas,
            glyph_atlas: &self.glyph_atlas,
            image_cache: &mut self.image_cache,
            path_cache: &mut self.path_cache,
            custom_shaders: &mut self.custom_shaders,
            transient_pool: &mut self.transient_pool,
            linear_sampler: &self.linear_sampler,
            transparent_view: &self.transparent_view,
            scratch_view: scratch.as_ref().map(|s| &s.texture.color_view),
            backdrop_view: backdrop.as_ref().map(|b| &b.color_view),
            arena: &mut self.frame_arena,
            cached_bgs: &mut self.cached_bgs,
            pipelines,
            use_aa_fringe: self.aa_fringe_policy.should_use_fringe(sample_count),
        };
        let res = dispatch_flush(
            ctx,
            encoder,
            pending,
            layer_stack.last().map(|l| &l.texture),
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            pass_viewport,
            format,
            sample_count,
            clear_color_if_first,
            &mut fc,
        );

        if let Some(mut sb) = scratch {
            self.release_pending_blits(&mut sb.pending);
            self.transient_pool.release(sb.texture);
        }
        if let Some(bd) = backdrop {
            self.transient_pool.release(bd);
        }
        res
    }

    /// Flush active target and push a `BackdropBlur` layer initialized with the
    /// Dual-Kawase blurred parent backdrop.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_backdrop_blur_layer(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        dirty: &mut DirtyState,
        layer_stack: &mut Vec<ActiveLayer>,
        cur_transform: Affine2D,
        stencil_stack: &mut Vec<StencilClipEntry>,
        analytic_clip: &mut Option<(Affine2D, RectF, CornerRadii)>,
        root_color_view: &wgpu::TextureView,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        sigma: f32,
    ) -> Result<(), RenderError> {
        let (vw, vh) = root_viewport;
        self.flush_current(
            ctx,
            encoder,
            pending,
            layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            (vw, vh),
            format,
            sample_count,
        )?;
        dirty.clear();
        let (src_view, src_bucket, parent_bbox) = match layer_stack.last() {
            Some(p) => (
                &p.texture.color_view,
                (p.texture.bucket.width, p.texture.bucket.height),
                p.bbox,
            ),
            None => (root_color_view, (vw, vh), (0, 0, vw, vh)),
        };
        let (bw, bh) = (parent_bbox.2, parent_bbox.3);
        let pipelines = self
            .pipelines
            .get(&(format, sample_count))
            .expect("pipeline");
        let blurred = run_dual_kawase_blur(
            ctx,
            encoder,
            pipelines,
            &mut self.frame_arena,
            &mut self.transient_pool,
            &self.linear_sampler,
            src_view,
            src_bucket,
            (bw, bh),
            sigma,
        )?;
        let tex = self
            .transient_pool
            .acquire(ctx, bw, bh, sample_count, true)?;
        blit_layer_over_target(
            ctx,
            encoder,
            pipelines,
            &mut self.frame_arena,
            &self.linear_sampler,
            &blurred.color_view,
            [
                bw as f32 / blurred.bucket.width as f32,
                bh as f32 / blurred.bucket.height as f32,
            ],
            &self.transparent_view,
            tex.render_view(),
            tex.resolve_target(),
            tex.depth_stencil_view.as_ref(),
            (0, 0, bw, bh),
            1.0,
            BlitMode::Normal,
            true,
        );
        self.transient_pool.release(blurred);
        layer_stack.push(ActiveLayer {
            kind: ActiveLayerKind::BackdropBlur,
            texture: tex,
            bbox: parent_bbox,
            needs_clear: false,
            saved_transform: cur_transform,
            saved_stencil_stack: std::mem::take(stencil_stack),
            saved_analytic_clip: analytic_clip.take(),
            saved_pending: std::mem::take(pending),
            saved_dirty: std::mem::take(dirty),
        });
        Ok(())
    }
}

/// Compute a clamped parent-relative pixel bounding box `(rx, ry, width, height)`
/// for a layer with optional local-space `bounds` and extra `pad` pixels.
pub(crate) fn compute_layer_bbox(
    bounds: Option<RectF>,
    transform: Affine2D,
    parent_size: (u32, u32),
    pad: u32,
) -> (u32, u32, u32, u32) {
    let (pw, ph) = (parent_size.0.max(1), parent_size.1.max(1));
    let Some(r) = bounds else {
        return (0, 0, pw, ph);
    };
    if r.w <= 0.0 || r.h <= 0.0 {
        return (0, 0, pw, ph);
    }
    let corners = [
        transform.transform_point(r.x, r.y),
        transform.transform_point(r.x + r.w, r.y),
        transform.transform_point(r.x, r.y + r.h),
        transform.transform_point(r.x + r.w, r.y + r.h),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for [cx, cy] in corners {
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    let pad_i = i64::from(pad);
    let pw_i = i64::from(pw);
    let ph_i = i64::from(ph);
    let x0 = (min_x.floor() as i64 - pad_i).clamp(0, pw_i - 1) as u32;
    let y0 = (min_y.floor() as i64 - pad_i).clamp(0, ph_i - 1) as u32;
    let x1 = (max_x.ceil() as i64 + pad_i).clamp(i64::from(x0) + 1, pw_i) as u32;
    let y1 = (max_y.ceil() as i64 + pad_i).clamp(i64::from(y0) + 1, ph_i) as u32;
    (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}
