//! `GpuRenderer` — spine coordinating Tier-1 instanced WGSL pipelines and Tier-2
//! MSAA/Stencil/Mesh/CustomShader/RenderPassGraph execution.

mod capture;
use std::collections::HashMap;

use jian_gpu::{
    assert_non_srgb_format, wgpu, GpuContext, OffscreenTarget, PanTileCache, TransientTexture,
    TransientTexturePool,
};

use crate::atlas::GlyphAndIconAtlas;
use crate::cached_layers::CachedLayerStore;
use crate::custom_shader::CustomShaderCache;
use crate::error::RenderError;
use crate::flush::PendingDraw;
use crate::frame_buffers::{
    create_1x1_transparent, create_linear_sampler, CachedFrameBindGroups, FrameBufferArena,
};
use crate::gradient_atlas::GradientRampAtlas;
use crate::image_cache::GpuImageCache;
use crate::path_aa_fringe::AaFringePolicy;
use crate::path_cache::PathMeshCache;
use crate::pipelines::{LineInstance, PipelineSet};
use crate::renderer_layers::{
    compute_layer_bbox, fixed_function_blit_mode, DirtyState, ScratchBatch,
};
use crate::renderer_prep::push_sdf_quad_cmd;
use crate::scene::{RenderScene, SceneOp};
use crate::tables::{ClipScopeTable, TransformTable};
use crate::types::{
    Affine2D, BlendMode, Color4, CornerRadii, FillRule, MaskMode, PathSeg, RectF, StrokeCap,
};

#[derive(Clone)]
pub(crate) struct StencilClipEntry {
    pub segments: Vec<PathSeg>,
    pub fill_rule: FillRule,
    pub transform: Affine2D,
}

#[derive(Clone)]
struct SavedState {
    transform: Affine2D,
    analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
    stencil_depth: usize,
}

pub(crate) enum ActiveLayerKind {
    Composite {
        opacity: f32,
        blend_mode: BlendMode,
    },
    /// Top-level composite layer batched into the shared root-sized `ScratchBatch`.
    ScratchComposite {
        layer_rect: (u32, u32, u32, u32),
        opacity: f32,
        blend_mode: BlendMode,
        scratch_dirty: DirtyState,
    },
    Blur {
        sigma: f32,
    },
    BackdropBlur,
    MaskSource {
        mode: MaskMode,
    },
}

pub(crate) struct ActiveLayer {
    pub kind: ActiveLayerKind,
    pub texture: TransientTexture,
    /// Root-space pixel bounding box `(x, y, width, height)` of this layer.
    pub bbox: (u32, u32, u32, u32),
    /// Whether this layer's transient texture still needs a `LoadOp::Clear`.
    pub needs_clear: bool,
    pub saved_transform: Affine2D,
    pub saved_stencil_stack: Vec<StencilClipEntry>,
    pub saved_analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
    pub saved_pending: Vec<PendingDraw>,
    pub saved_dirty: DirtyState,
}

/// Unified pure-Rust GPU renderer executing [`RenderScene`] onto offscreen or
/// swapchain targets.
pub struct GpuRenderer {
    pub(crate) viewports: crate::viewport3d::Viewports,
    device_epoch: u64,
    pub(crate) pipelines: HashMap<(wgpu::TextureFormat, u32), PipelineSet>,
    pub(crate) transform_table: TransformTable,
    pub(crate) clip_table: ClipScopeTable,
    pub(crate) gradient_atlas: GradientRampAtlas,
    pub(crate) glyph_atlas: GlyphAndIconAtlas,
    pub(crate) image_cache: GpuImageCache,
    pub(crate) path_cache: PathMeshCache,
    pub(crate) custom_shaders: CustomShaderCache,
    pub(crate) transient_pool: TransientTexturePool,
    pub(crate) tile_cache: PanTileCache,
    pub(crate) cached_layers: CachedLayerStore,
    pub(crate) frame_arena: FrameBufferArena,
    pub(crate) cached_bgs: Option<CachedFrameBindGroups>,
    pub(crate) pending_root_clear: Option<Color4>,
    pub(crate) leading_3d: Option<crate::viewport3d::PreparedDirect3d>,
    pub(crate) scratch_batch: Option<ScratchBatch>,
    pub(crate) backdrop_snapshot: Option<TransientTexture>,
    pub(crate) linear_sampler: wgpu::Sampler,
    pub(crate) transparent_tex: wgpu::Texture,
    pub(crate) transparent_view: wgpu::TextureView,
    pub(crate) aa_fringe_policy: AaFringePolicy,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) in_flight: std::collections::VecDeque<wgpu::SubmissionIndex>,
}

impl GpuRenderer {
    /// Create a new `GpuRenderer` bound to `ctx`.
    pub fn new(ctx: &GpuContext) -> Self {
        let device = ctx.device();
        let queue = ctx.queue();
        let epoch = ctx.device_epoch();
        let (transparent_tex, transparent_view) = create_1x1_transparent(device, queue);
        let linear_sampler = create_linear_sampler(device);

        Self {
            device_epoch: epoch,
            viewports: Default::default(),
            pipelines: HashMap::new(),
            transform_table: TransformTable::new(device),
            clip_table: ClipScopeTable::new(device),
            gradient_atlas: GradientRampAtlas::new(
                device,
                ctx.capabilities().supports_rgba16f_filtering,
            ),
            glyph_atlas: GlyphAndIconAtlas::new(device),
            image_cache: GpuImageCache::new(device, epoch),
            path_cache: PathMeshCache::new(),
            custom_shaders: CustomShaderCache::new(device),
            transient_pool: TransientTexturePool::new(epoch),
            tile_cache: PanTileCache::with_defaults(epoch),
            cached_layers: CachedLayerStore::default(),
            frame_arena: FrameBufferArena::new(device),
            cached_bgs: None,
            pending_root_clear: None,
            leading_3d: None,
            scratch_batch: None,
            backdrop_snapshot: None,
            linear_sampler,
            transparent_tex,
            transparent_view,
            aa_fringe_policy: AaFringePolicy::AutoWhenNoMsaa,
            #[cfg(not(target_arch = "wasm32"))]
            in_flight: std::collections::VecDeque::new(),
        }
    }

    /// Return the active `1px` analytical AA Fringe fallback policy for `VectorPathBatch`.
    pub fn aa_fringe_policy(&self) -> AaFringePolicy {
        self.aa_fringe_policy
    }

    /// Override the `1px` analytical AA Fringe policy (default: [`AaFringePolicy::AutoWhenNoMsaa`]).
    pub fn set_aa_fringe_policy(&mut self, policy: AaFringePolicy) {
        self.aa_fringe_policy = policy;
    }

    pub fn glyph_atlas(&self) -> &GlyphAndIconAtlas {
        &self.glyph_atlas
    }

    pub fn glyph_atlas_mut(&mut self) -> &mut GlyphAndIconAtlas {
        &mut self.glyph_atlas
    }

    pub fn image_cache(&self) -> &GpuImageCache {
        &self.image_cache
    }

    pub fn image_cache_mut(&mut self) -> &mut GpuImageCache {
        &mut self.image_cache
    }

    pub fn gradient_atlas(&self) -> &GradientRampAtlas {
        &self.gradient_atlas
    }

    pub fn path_cache(&self) -> &PathMeshCache {
        &self.path_cache
    }

    pub fn custom_shaders(&self) -> &CustomShaderCache {
        &self.custom_shaders
    }

    pub fn tile_cache_mut(&mut self) -> &mut PanTileCache {
        &mut self.tile_cache
    }

    /// Synchronize GPU resources if `ctx.device_epoch()` changed after `DeviceLost`.
    pub fn sync_epoch(&mut self, ctx: &GpuContext) {
        let epoch = ctx.device_epoch();
        if epoch == self.device_epoch {
            return;
        }
        let device = ctx.device();
        let queue = ctx.queue();
        self.pipelines.clear();
        self.viewports = Default::default();
        self.transform_table = TransformTable::new(device);
        self.clip_table = ClipScopeTable::new(device);
        self.gradient_atlas =
            GradientRampAtlas::new(device, ctx.capabilities().supports_rgba16f_filtering);
        self.glyph_atlas = GlyphAndIconAtlas::new(device);
        self.image_cache.begin_frame(device, epoch);
        self.path_cache.clear();
        self.custom_shaders = CustomShaderCache::new(device);
        self.transient_pool.begin_frame(epoch);
        self.tile_cache.begin_frame(epoch);
        self.cached_layers = CachedLayerStore::default();
        self.frame_arena = FrameBufferArena::new(device);
        self.cached_bgs = None;
        self.pending_root_clear = None;
        self.leading_3d = None;
        self.scratch_batch = None;
        self.backdrop_snapshot = None;
        self.linear_sampler = create_linear_sampler(device);
        let (tex, view) = create_1x1_transparent(device, queue);
        self.transparent_tex = tex;
        self.transparent_view = view;
        #[cfg(not(target_arch = "wasm32"))]
        self.in_flight.clear();
        self.device_epoch = epoch;
    }

    /// Pre-upload 3D meshes, their referenced textures/materials, and required
    /// rendering pipelines into GPU caches ahead of rendering (e.g. on level
    /// load) to eliminate mid-playback upload spikes on camera cuts or spawns.
    ///
    /// Uploads are flushed in bounded staging batches on native targets to keep
    /// peak host `UPLOAD` working set small on DX12 and Vulkan. Cached entries
    /// stay resident while the caller retains its `Mesh3d` / `Texture3d` handles.
    pub fn preload_meshes_3d<'a>(
        &mut self,
        ctx: &GpuContext,
        meshes: impl IntoIterator<Item = &'a jian_widgets::scene3d::Mesh3d>,
    ) -> Result<(), RenderError> {
        self.sync_epoch(ctx);
        self.viewports.preload_meshes(ctx, meshes, false, false)
    }

    /// Pre-upload all 3D meshes, textures, materials, and pipelines referenced
    /// by `scene` (matching `scene.clay` and `scene.shadow`) ahead of the first frame.
    pub fn preload_scene_3d(
        &mut self,
        ctx: &GpuContext,
        scene: &jian_widgets::scene3d::Scene3d,
    ) -> Result<(), RenderError> {
        self.sync_epoch(ctx);
        self.viewports.preload_meshes(
            ctx,
            scene.objects.iter().map(|o| &o.mesh),
            scene.clay,
            scene.shadow.is_some(),
        )
    }

    /// Render `scene` onto a headless [`OffscreenTarget`] and submit to the GPU queue.
    pub fn render_to_offscreen(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: &RenderScene,
    ) -> Result<(), RenderError> {
        let format = assert_non_srgb_format(target.format().to_wgpu())?;
        self.render_to_views(
            ctx,
            target.color_texture(),
            target.color_view(),
            target.render_view(),
            target.resolve_target(),
            target.depth_stencil_view(),
            (target.width(), target.height()),
            format,
            target.sample_count(),
            scene,
        )
    }

    // Keep the normal frame and readback paths on a single encoding path.
    #[allow(clippy::too_many_arguments)]
    fn render_with_submit<T>(
        &mut self,
        ctx: &GpuContext,
        root_color_texture: &wgpu::Texture,
        root_color_view: &wgpu::TextureView,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        viewport_size: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        scene: &RenderScene,
        submit: impl FnOnce(wgpu::CommandEncoder) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        assert_non_srgb_format(format)?;
        self.sync_epoch(ctx);
        self.render_pending_layers(ctx, scene)?;
        let device = ctx.device();
        let queue = ctx.queue();

        self.transient_pool.begin_frame(ctx.device_epoch());
        self.transient_pool.set_format(format);
        self.tile_cache.begin_frame(ctx.device_epoch());
        self.image_cache.begin_frame(device, ctx.device_epoch());
        self.path_cache.begin_frame();
        self.glyph_atlas.begin_frame();
        self.custom_shaders.begin_frame();
        self.gradient_atlas.reset_batch(false);
        self.transform_table.reset();
        self.clip_table.reset();
        self.frame_arena.begin_frame();
        self.viewports.begin_frame();
        self.pending_root_clear = Some(scene.clear_color);
        self.leading_3d = None;

        self.pipelines
            .entry((format, sample_count))
            .or_insert_with(|| PipelineSet::new(device, format, sample_count));

        let (vw, vh) = (viewport_size.0.max(1), viewport_size.1.max(1));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("jian-render-frame"),
        });

        let can_direct_3d = |rect: RectF, scene3d: &jian_widgets::scene3d::Scene3d| {
            let max_dim = device.limits().max_texture_dimension_2d.min(4096);
            (scene.clear_color.a == 0.0 || scene.clear_color.a >= 0.999)
                && sample_count == ctx.capabilities().msaa_sample_count
                && rect.x.round() == 0.0
                && rect.y.round() == 0.0
                && rect.w.round() == vw as f32
                && rect.h.round() == vh as f32
                && vw <= max_dim
                && vh <= max_dim
                && !scene3d
                    .objects
                    .iter()
                    .any(|o| o.mesh.has_strands() && o.mesh.opacity() > 0. && o.is_affine())
        };

        // Fast path: a lone, unclipped, full-viewport 3D scene renders directly
        // into the root attachments (Rgba8Unorm or Bgra8Unorm), avoiding both a
        // duplicate MSAA target/blit and 2D table setup.
        if let [SceneOp::Viewport3d(rect, scene3d)] = scene.ops.as_slice() {
            let c = scene.clear_color.to_premul_array();
            if can_direct_3d(*rect, scene3d)
                && self.viewports.draw_direct(
                    ctx,
                    &mut encoder,
                    *rect,
                    scene3d,
                    crate::viewport3d::ColorTargetViews {
                        render_view: root_render_view,
                        resolve_target: root_resolve_view,
                        depth_stencil_view: root_depth_stencil_view,
                        color_format: format,
                        sample_count,
                        clear_color: wgpu::Color {
                            r: f64::from(c[0]),
                            g: f64::from(c[1]),
                            b: f64::from(c[2]),
                            a: f64::from(c[3]),
                        },
                    },
                )?
            {
                let submitted = submit(encoder);
                self.viewports.end_frame(&mut self.image_cache);
                self.transient_pool.end_frame();
                return submitted;
            }
        }

        let mut root_is_opaque = scene.clear_color.a >= 0.999;

        let mut cur_transform = Affine2D::IDENTITY;
        let mut analytic_clip: Option<(Affine2D, RectF, CornerRadii)> = None;
        let mut stencil_stack: Vec<StencilClipEntry> = Vec::new();
        let mut save_stack: Vec<SavedState> = Vec::new();
        let mut layer_stack: Vec<ActiveLayer> = Vec::new();
        let mut pending: Vec<PendingDraw> = Vec::new();
        let mut dirty = DirtyState::Empty;

        // Single-pass 3D + 2D HUD fusion: when the scene opens with a full-
        // viewport 3D scene followed by 2D overlays, prepare the 3D scene and
        // run its shadow pass up front so its color pass executes directly
        // inside the root 4x MSAA pass ahead of the 2D HUD draws.
        let mut ops_start = 0usize;
        if scene.ops.len() > 1 {
            if let Some(SceneOp::Viewport3d(rect, scene3d)) = scene.ops.first() {
                if can_direct_3d(*rect, scene3d) {
                    self.leading_3d = self.viewports.prepare_direct(
                        ctx,
                        &mut encoder,
                        *rect,
                        scene3d,
                        format,
                        sample_count,
                    )?;
                    if self.leading_3d.is_some() {
                        dirty.mark_full();
                    }
                    ops_start = 1;
                }
            }
        }

        for op in &scene.ops[ops_start..] {
            match op {
                SceneOp::Save => save_stack.push(SavedState {
                    transform: cur_transform,
                    analytic_clip,
                    stencil_depth: stencil_stack.len(),
                }),
                SceneOp::Restore => {
                    let Some(saved) = save_stack.pop() else {
                        continue;
                    };
                    while stencil_stack.len() > saved.stencil_depth {
                        let popped = stencil_stack.pop().expect("non-empty stencil stack");
                        let xf_id = self.transform_table.push(popped.transform);
                        pending.push(PendingDraw::StencilMask {
                            is_push: false,
                            segments: popped.segments,
                            fill_rule: popped.fill_rule,
                            transform_id: xf_id,
                            zoom: popped.transform.max_scale(),
                            ref_val: (stencil_stack.len() + 1) as u32,
                        });
                        dirty.mark_full();
                    }
                    cur_transform = saved.transform;
                    analytic_clip = saved.analytic_clip;
                }
                SceneOp::ConcatTransform(m) => cur_transform = cur_transform.concat(*m),
                SceneOp::PushClip(shape) => {
                    let prev_stencil = stencil_stack.len();
                    self.handle_push_clip(
                        shape,
                        cur_transform,
                        &mut analytic_clip,
                        &mut stencil_stack,
                        &mut pending,
                    );
                    if stencil_stack.len() != prev_stencil {
                        dirty.mark_full();
                    }
                }
                SceneOp::SdfQuad(quad) => {
                    if self.pending_root_clear.is_some()
                        && self.leading_3d.is_none()
                        && layer_stack.is_empty()
                        && pending.is_empty()
                        && stencil_stack.is_empty()
                    {
                        if let Some(color) = crate::renderer_prep::initial_fill(
                            quad,
                            (vw, vh),
                            cur_transform,
                            analytic_clip,
                        ) {
                            self.pending_root_clear = Some(color);
                            root_is_opaque = true;
                            continue;
                        }
                    }
                    let inst = self.prepare_sdf_quad(
                        ctx,
                        &mut encoder,
                        &mut pending,
                        &mut layer_stack,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        format,
                        sample_count,
                        quad,
                        cur_transform,
                        analytic_clip,
                        !stencil_stack.is_empty(),
                        stencil_stack.len() as u32,
                    )?;
                    push_sdf_quad_cmd(&mut pending, inst);
                    dirty.mark_full();
                }
                SceneOp::SolidRects { items, color } => {
                    let ids = [
                        self.transform_table.push(cur_transform),
                        self.push_analytic_clip(analytic_clip),
                        u32::from(!stencil_stack.is_empty()),
                        stencil_stack.len() as u32,
                    ];
                    crate::renderer_prep::push_solid_rects(&mut pending, items, *color, ids);
                    dirty.mark_full();
                }
                SceneOp::AnalyticShadow(shadow) => {
                    self.prep_shadow(
                        &mut pending,
                        shadow,
                        cur_transform,
                        analytic_clip,
                        stencil_stack.len() as u32,
                    );
                    dirty.mark_full();
                }
                SceneOp::AtlasSprite(sprite) => {
                    if self.prep_sprite(
                        queue,
                        &mut pending,
                        sprite,
                        cur_transform,
                        analytic_clip,
                        stencil_stack.len() as u32,
                    )? {
                        dirty.mark_full();
                    }
                }
                // Built before this frame by `render_pending_layers`.
                SceneOp::RenderLayer(_) => {}
                SceneOp::Viewport3d(rect, scene) => {
                    if let Some(img) = self.viewports.draw(
                        ctx,
                        &mut encoder,
                        &mut self.image_cache,
                        *rect,
                        Some(cur_transform.max_scale()),
                        scene,
                    )? {
                        let mut cmd = self.prepare_image_cmd(
                            &img,
                            cur_transform,
                            analytic_clip,
                            !stencil_stack.is_empty(),
                            stencil_stack.len() as u32,
                        );
                        // Resolved color already includes coverage at triangle edges.
                        cmd.uniform.uv_affine1[3] = 5.0; // premultiplied stretch
                        pending.push(PendingDraw::Image(Box::new(cmd)));
                        dirty.mark_full();
                    }
                }
                SceneOp::ImageQuad(img) => {
                    let cmd = self.prepare_image_cmd(
                        img,
                        cur_transform,
                        analytic_clip,
                        !stencil_stack.is_empty(),
                        stencil_stack.len() as u32,
                    );
                    pending.push(PendingDraw::Image(Box::new(cmd)));
                    dirty.mark_full();
                }
                SceneOp::CrispLine(line) => {
                    let xf_id = self.transform_table.push(cur_transform);
                    let clip_id = self.push_analytic_clip(analytic_clip);
                    let inst = LineInstance {
                        endpoints: [line.from[0], line.from[1], line.to[0], line.to[1]],
                        color: line.color.to_array(),
                        params: [line.width, line.dash_len, line.gap_len, line.dash_offset],
                        ids: [
                            xf_id,
                            clip_id,
                            u32::from(line.cap == StrokeCap::Round),
                            stencil_stack.len() as u32,
                        ],
                    };
                    if let Some(PendingDraw::Lines(list)) = pending.last_mut() {
                        if list.last().map(|l| l.ids[3]) == Some(inst.ids[3]) {
                            list.push(inst);
                        } else {
                            pending.push(PendingDraw::Lines(vec![inst]));
                        }
                    } else {
                        pending.push(PendingDraw::Lines(vec![inst]));
                    }
                    dirty.mark_full();
                }
                SceneOp::VectorPath(path) => {
                    self.prepare_vector_path(
                        ctx,
                        &mut encoder,
                        &mut pending,
                        &mut layer_stack,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        format,
                        sample_count,
                        path,
                        cur_transform,
                        analytic_clip,
                        !stencil_stack.is_empty(),
                        stencil_stack.len() as u32,
                    )?;
                    dirty.mark_full();
                }
                SceneOp::MeshGradient(mesh) => {
                    if let Some(cmd) = self.prepare_mesh_cmd(
                        mesh,
                        cur_transform,
                        analytic_clip,
                        !stencil_stack.is_empty(),
                        stencil_stack.len() as u32,
                    ) {
                        pending.push(PendingDraw::Mesh(Box::new(cmd)));
                        dirty.mark_full();
                    }
                }
                SceneOp::CustomShader(shader) => {
                    self.prepare_custom_shader(
                        shader,
                        cur_transform,
                        analytic_clip,
                        !stencil_stack.is_empty(),
                        stencil_stack.len() as u32,
                        &mut pending,
                    );
                    dirty.mark_full();
                }
                SceneOp::PushCompositeLayer {
                    bounds,
                    opacity,
                    blend_mode,
                } => {
                    let (parent_ox, parent_oy, parent_w, parent_h) = match layer_stack.last() {
                        Some(p) => p.bbox,
                        None => (0, 0, vw, vh),
                    };
                    let (rx, ry, bw, bh) =
                        compute_layer_bbox(*bounds, cur_transform, (parent_w, parent_h), 2);
                    let layer_rect = (rx, ry, bw, bh);

                    // Top-level bounded composite layers batch into one shared `ScratchBatch`
                    // so N disjoint blend layers execute in ONE GPU render pass instead of N!
                    if layer_stack.is_empty() && bounds.is_some() {
                        let needs_backdrop =
                            fixed_function_blit_mode(*blend_mode, root_is_opaque).is_none();
                        let scratch_conflict = self
                            .scratch_batch
                            .as_ref()
                            .is_some_and(|s| s.dirty.overlaps(layer_rect));
                        let backdrop_conflict = needs_backdrop
                            && (self.pending_root_clear.is_some() || dirty.overlaps(layer_rect));
                        if scratch_conflict || backdrop_conflict {
                            self.flush_current(
                                ctx,
                                &mut encoder,
                                &mut pending,
                                &mut layer_stack,
                                root_render_view,
                                root_resolve_view,
                                root_depth_stencil_view,
                                (vw, vh),
                                format,
                                sample_count,
                                false,
                            )?;
                            dirty.clear();
                        }
                        let mut scratch = match self.scratch_batch.take() {
                            Some(sb) => sb,
                            None => ScratchBatch {
                                texture: self.transient_pool.acquire(
                                    ctx,
                                    vw,
                                    vh,
                                    sample_count,
                                    true,
                                )?,
                                pending: Vec::new(),
                                dirty: DirtyState::Empty,
                                needs_clear: true,
                            },
                        };
                        let saved_pending = std::mem::replace(&mut pending, scratch.pending);
                        pending.push(PendingDraw::SetScissor(Some(layer_rect)));
                        layer_stack.push(ActiveLayer {
                            kind: ActiveLayerKind::ScratchComposite {
                                layer_rect,
                                opacity: *opacity,
                                blend_mode: *blend_mode,
                                scratch_dirty: std::mem::take(&mut scratch.dirty),
                            },
                            texture: scratch.texture,
                            bbox: (0, 0, vw, vh),
                            needs_clear: scratch.needs_clear,
                            saved_transform: cur_transform,
                            saved_stencil_stack: std::mem::take(&mut stencil_stack),
                            saved_analytic_clip: analytic_clip.take(),
                            saved_pending,
                            saved_dirty: std::mem::take(&mut dirty),
                        });
                    } else {
                        let tex = self
                            .transient_pool
                            .acquire(ctx, bw, bh, sample_count, true)?;
                        let saved_transform = cur_transform;
                        cur_transform =
                            Affine2D::translation(-(rx as f32), -(ry as f32)).concat(cur_transform);
                        layer_stack.push(ActiveLayer {
                            kind: ActiveLayerKind::Composite {
                                opacity: *opacity,
                                blend_mode: *blend_mode,
                            },
                            texture: tex,
                            bbox: (parent_ox + rx, parent_oy + ry, bw, bh),
                            needs_clear: true,
                            saved_transform,
                            saved_stencil_stack: std::mem::take(&mut stencil_stack),
                            saved_analytic_clip: analytic_clip.take(),
                            saved_pending: std::mem::take(&mut pending),
                            saved_dirty: std::mem::take(&mut dirty),
                        });
                    }
                }
                SceneOp::PushBlurLayer { bounds, sigma } => {
                    let (parent_ox, parent_oy, parent_w, parent_h) = match layer_stack.last() {
                        Some(p) => p.bbox,
                        None => (0, 0, vw, vh),
                    };
                    let pad = (*sigma * 3.0).ceil().max(4.0) as u32;
                    let (rx, ry, bw, bh) =
                        compute_layer_bbox(*bounds, cur_transform, (parent_w, parent_h), pad);
                    let tex = self
                        .transient_pool
                        .acquire(ctx, bw, bh, sample_count, true)?;
                    let saved_transform = cur_transform;
                    cur_transform =
                        Affine2D::translation(-(rx as f32), -(ry as f32)).concat(cur_transform);
                    layer_stack.push(ActiveLayer {
                        kind: ActiveLayerKind::Blur { sigma: *sigma },
                        texture: tex,
                        bbox: (parent_ox + rx, parent_oy + ry, bw, bh),
                        needs_clear: true,
                        saved_transform,
                        saved_stencil_stack: std::mem::take(&mut stencil_stack),
                        saved_analytic_clip: analytic_clip.take(),
                        saved_pending: std::mem::take(&mut pending),
                        saved_dirty: std::mem::take(&mut dirty),
                    });
                }
                SceneOp::PushBackdropBlurLayer { sigma, glass } => {
                    self.push_backdrop_blur_layer(
                        ctx,
                        &mut encoder,
                        &mut pending,
                        &mut dirty,
                        &mut layer_stack,
                        &mut cur_transform,
                        &mut stencil_stack,
                        &mut analytic_clip,
                        root_color_texture,
                        root_color_view,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        format,
                        sample_count,
                        *sigma,
                        *glass,
                    )?;
                }
                SceneOp::PushMaskSourceLayer { mode } => {
                    if layer_stack.is_empty() {
                        root_is_opaque = false;
                    }
                    let parent_bbox = match layer_stack.last() {
                        Some(p) => p.bbox,
                        None => (0, 0, vw, vh),
                    };
                    let tex = self.transient_pool.acquire(
                        ctx,
                        parent_bbox.2,
                        parent_bbox.3,
                        sample_count,
                        true,
                    )?;
                    layer_stack.push(ActiveLayer {
                        kind: ActiveLayerKind::MaskSource { mode: *mode },
                        texture: tex,
                        bbox: parent_bbox,
                        needs_clear: true,
                        saved_transform: cur_transform,
                        saved_stencil_stack: std::mem::take(&mut stencil_stack),
                        saved_analytic_clip: analytic_clip.take(),
                        saved_pending: std::mem::take(&mut pending),
                        saved_dirty: std::mem::take(&mut dirty),
                    });
                }
                SceneOp::PopLayer => {
                    if layer_stack.is_empty() {
                        continue;
                    }
                    self.mask_layer_to_saved_clip(
                        ctx,
                        &mut encoder,
                        &mut pending,
                        &mut dirty,
                        &mut layer_stack,
                        &mut cur_transform,
                        &mut stencil_stack,
                        &mut analytic_clip,
                        root_color_texture,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        root_is_opaque,
                        format,
                        sample_count,
                    )?;
                    if matches!(
                        layer_stack.last().map(|l| &l.kind),
                        Some(ActiveLayerKind::ScratchComposite { .. })
                    ) {
                        let popped = layer_stack.pop().expect("non-empty layer_stack");
                        let ActiveLayerKind::ScratchComposite {
                            layer_rect,
                            opacity,
                            blend_mode,
                            scratch_dirty,
                        } = popped.kind
                        else {
                            unreachable!();
                        };
                        let scratch_pending = std::mem::replace(&mut pending, popped.saved_pending);
                        cur_transform = popped.saved_transform;
                        stencil_stack = popped.saved_stencil_stack;
                        analytic_clip = popped.saved_analytic_clip;
                        dirty = popped.saved_dirty;
                        self.finish_scratch_composite_layer(
                            ctx,
                            &mut encoder,
                            popped.texture,
                            scratch_pending,
                            scratch_dirty,
                            popped.needs_clear,
                            layer_rect,
                            opacity,
                            blend_mode,
                            &mut pending,
                            &mut dirty,
                            root_color_texture,
                            (vw, vh),
                            root_is_opaque,
                        )?;
                        continue;
                    }
                    self.flush_current(
                        ctx,
                        &mut encoder,
                        &mut pending,
                        &mut layer_stack,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        format,
                        sample_count,
                        true,
                    )?;
                    let mut popped = layer_stack.pop().expect("non-empty layer_stack");
                    cur_transform = popped.saved_transform;
                    stencil_stack = std::mem::take(&mut popped.saved_stencil_stack);
                    analytic_clip = popped.saved_analytic_clip.take();
                    pending = std::mem::take(&mut popped.saved_pending);
                    dirty = std::mem::take(&mut popped.saved_dirty);
                    self.composite_popped_layer(
                        ctx,
                        &mut encoder,
                        popped,
                        &mut pending,
                        &mut dirty,
                        &mut layer_stack,
                        root_color_texture,
                        root_render_view,
                        root_resolve_view,
                        root_depth_stencil_view,
                        (vw, vh),
                        root_is_opaque,
                        format,
                        sample_count,
                    )?;
                }
            }
        }

        let is_final_root = layer_stack.is_empty();
        self.flush_current(
            ctx,
            &mut encoder,
            &mut pending,
            &mut layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            (vw, vh),
            format,
            sample_count,
            is_final_root,
        )?;
        self.release_pending_blits(&mut pending);
        self.release_scratch_and_backdrop();
        while let Some(mut layer) = layer_stack.pop() {
            self.release_pending_blits(&mut layer.saved_pending);
            self.transient_pool.release(layer.texture);
        }

        let submitted = submit(encoder);
        self.viewports.end_frame(&mut self.image_cache);
        self.transient_pool.end_frame();
        submitted
    }
}
