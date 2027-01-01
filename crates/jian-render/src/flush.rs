//! Render-pass command buffer preparation & dispatch for [`crate::GpuRenderer`].
//!
//! Uses persistent [`FrameBufferArena`] (single vertex/index/dynamic-uniform
//! uploads) and [`CachedFrameBindGroups`] so steady-state frames incur ZERO
//! per-draw buffer or bind-group allocations.

use std::sync::Arc;

use jian_gpu::{wgpu, GpuContext, TransientTexture, TransientTexturePool};

use crate::atlas::GlyphAndIconAtlas;
use crate::custom_shader::{CustomShaderCache, CustomShaderUniform, TurbulenceUniform};
use crate::error::RenderError;
use crate::flush_prepare::stage_and_prepare_cmds;
use crate::frame_buffers::{CachedFrameBindGroups, FrameBufferArena};
use crate::gradient_atlas::GradientRampAtlas;
use crate::image_cache::GpuImageCache;
use crate::path_cache::PathMeshCache;
use crate::pipelines::{
    ImageUniform, LineInstance, MeshUniform, MeshVertex, PathUniform, PipelineSet, SdfQuadInstance,
    ShadowInstance, SpriteInstance, ViewportUniform,
};
use crate::render_pass_graph::BlitMode;
use crate::tables::{ClipScopeTable, TransformTable};
use crate::types::{
    Color4, CustomShaderSource, FillRule, PathSeg, ShaderUniformBinding, StrokeStyle,
};
use crate::viewport3d::{PreparedDirect3d, Viewports};

pub(crate) struct ImageDrawCmd {
    pub cache_key: String,
    pub encoded_bytes: Option<Arc<Vec<u8>>>,
    pub frame: Option<jian_widgets::VideoFrame>,
    pub uniform: ImageUniform,
    pub stencil_active: bool,
    pub stencil_ref: u32,
}

pub(crate) struct PathDrawCmd {
    pub segments: Vec<PathSeg>,
    pub fill_rule: Option<FillRule>,
    pub stroke: Option<StrokeStyle>,
    pub uniform: PathUniform,
    pub zoom: f32,
    pub stencil_active: bool,
    pub stencil_ref: u32,
}

pub(crate) struct MeshDrawCmd {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub uniform: MeshUniform,
    pub stencil_active: bool,
    pub stencil_ref: u32,
}

pub(crate) struct CustomShaderDrawCmd {
    pub source: CustomShaderSource,
    pub uniform: CustomShaderUniform,
    pub bindings: Vec<ShaderUniformBinding>,
    pub fallback: SdfQuadInstance,
    pub stencil_active: bool,
    pub stencil_ref: u32,
}

pub(crate) enum LayerBlitSource {
    Owned(Box<TransientTexture>),
    Scratch,
}

pub(crate) struct LayerBlitCmd {
    pub source: LayerBlitSource,
    pub src_uv_offset: [f32; 2],
    pub src_uv_scale: [f32; 2],
    pub dst_uv_offset: [f32; 2],
    pub dst_uv_scale: [f32; 2],
    pub dst_rect: (u32, u32, u32, u32),
    pub opacity: f32,
    pub mode_code: u32,
    pub blit_mode: BlitMode,
    pub use_backdrop_snapshot: bool,
}

pub(crate) enum PendingDraw {
    SdfQuads(Vec<SdfQuadInstance>),
    Shadows(Vec<ShadowInstance>),
    Sprites(Vec<SpriteInstance>),
    Lines(Vec<LineInstance>),
    Image(Box<ImageDrawCmd>),
    Path(Box<PathDrawCmd>),
    StencilMask {
        is_push: bool,
        segments: Vec<PathSeg>,
        fill_rule: FillRule,
        transform_id: u32,
        zoom: f32,
        ref_val: u32,
    },
    Mesh(Box<MeshDrawCmd>),
    Turbulence(Box<TurbulenceUniform>, bool, u32),
    CustomShader(Box<CustomShaderDrawCmd>),
    LayerBlit(Box<LayerBlitCmd>),
    SetScissor(Option<(u32, u32, u32, u32)>),
}

pub(crate) struct FlushContext<'a> {
    pub transform_table: &'a mut TransformTable,
    pub clip_table: &'a mut ClipScopeTable,
    pub gradient_atlas: &'a GradientRampAtlas,
    pub glyph_atlas: &'a GlyphAndIconAtlas,
    pub image_cache: &'a mut GpuImageCache,
    pub path_cache: &'a mut PathMeshCache,
    pub custom_shaders: &'a mut CustomShaderCache,
    pub transient_pool: &'a mut TransientTexturePool,
    pub linear_sampler: &'a wgpu::Sampler,
    pub transparent_view: &'a wgpu::TextureView,
    pub scratch_view: Option<&'a wgpu::TextureView>,
    pub backdrop_view: Option<&'a wgpu::TextureView>,
    pub arena: &'a mut FrameBufferArena,
    pub cached_bgs: &'a mut Option<CachedFrameBindGroups>,
    pub pipelines: &'a PipelineSet,
    /// Whether `VectorPathBatch` should engage the `1px` analytical AA Fringe fallback.
    pub use_aa_fringe: bool,
}

pub(crate) enum PreparedCmd {
    SdfQuads {
        v_off: u64,
        v_len: u64,
        count: u32,
        st: bool,
        sref: u32,
    },
    Shadows {
        v_off: u64,
        v_len: u64,
        count: u32,
        st: bool,
        sref: u32,
    },
    Sprites {
        v_off: u64,
        v_len: u64,
        count: u32,
        st: bool,
        sref: u32,
    },
    Lines {
        v_off: u64,
        v_len: u64,
        count: u32,
        st: bool,
        sref: u32,
    },
    Image {
        bg: wgpu::BindGroup,
        st: bool,
        sref: u32,
    },
    Path {
        v_off: u64,
        v_len: u64,
        i_off: u64,
        i_len: u64,
        idx_count: u32,
        u_off: u32,
        st: bool,
        sref: u32,
    },
    StencilMask {
        v_off: u64,
        v_len: u64,
        i_off: u64,
        i_len: u64,
        idx_count: u32,
        u_off: u32,
        is_push: bool,
        sref: u32,
    },
    Mesh {
        v_off: u64,
        v_len: u64,
        i_off: u64,
        i_len: u64,
        idx_count: u32,
        u_off: u32,
        st: bool,
        sref: u32,
    },
    Turbulence {
        u_off: u32,
        st: bool,
        sref: u32,
    },
    CustomCompiled {
        source: CustomShaderSource,
        u_off: u32,
        st: bool,
        sref: u32,
    },
    LayerBlit {
        bg: wgpu::BindGroup,
        dst_rect: (u32, u32, u32, u32),
        blit_mode: BlitMode,
    },
    SetScissor(Option<(u32, u32, u32, u32)>),
}

/// Upload pending tables/arena slices and encode a single render pass for all
/// accumulated draws targeting either the active transient layer or root target.
#[allow(clippy::too_many_arguments)]
pub(crate) fn flush_pending(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    pending: &mut Vec<PendingDraw>,
    active_layer_tex: Option<&TransientTexture>,
    root_render_view: &wgpu::TextureView,
    root_resolve_view: Option<&wgpu::TextureView>,
    root_depth_stencil_view: &wgpu::TextureView,
    pass_viewport: (u32, u32),
    format: wgpu::TextureFormat,
    sample_count: u32,
    clear_color_if_first: Option<Color4>,
    discard_transient: bool,
    leading_3d: Option<(&Viewports, &PreparedDirect3d)>,
    fc: &mut FlushContext<'_>,
) -> Result<(), RenderError> {
    if pending.is_empty() && clear_color_if_first.is_none() && leading_3d.is_none() {
        return Ok(());
    }
    let cmds = std::mem::take(pending);
    let device = ctx.device();
    let queue = ctx.queue();

    let (vp_u_off, prepared, blit_textures_to_release) = if cmds.is_empty() {
        (0u32, Vec::new(), Vec::new())
    } else {
        fc.transform_table.upload(device, queue);
        fc.clip_table.upload(device, queue);

        let viewport = ViewportUniform {
            size: [pass_viewport.0 as f32, pass_viewport.1 as f32],
            inv_size: [1.0 / pass_viewport.0 as f32, 1.0 / pass_viewport.1 as f32],
        };
        let vp_u_off = fc.arena.push_uniform(&viewport);

        let (prepared, blit_textures_to_release) =
            stage_and_prepare_cmds(device, queue, cmds, format, sample_count, fc)?;

        // Ensure cached bind groups match current generations (0 allocations in steady state!)
        let u_gen = fc.arena.uniform_generation();
        let xf_gen = fc.transform_table.generation();
        let cl_gen = fc.clip_table.generation();
        let needs_bgs = fc
            .cached_bgs
            .as_ref()
            .is_none_or(|b| !b.matches(format, sample_count, u_gen, xf_gen, cl_gen));
        if needs_bgs {
            *fc.cached_bgs = Some(CachedFrameBindGroups::new(
                device,
                fc.pipelines,
                fc.custom_shaders.frame_bind_group_layout(),
                fc.arena,
                fc.transform_table,
                fc.clip_table,
                fc.gradient_atlas,
                fc.glyph_atlas,
            ));
        }
        (vp_u_off, prepared, blit_textures_to_release)
    };
    let bgs = fc.cached_bgs.as_ref();
    let vbuf = fc.arena.vertex_buffer();
    let ibuf = fc.arena.index_buffer();

    let (render_view, resolve_view, ds_view) = match active_layer_tex {
        Some(tex) => (
            tex.render_view(),
            tex.resolve_target(),
            tex.depth_stencil_view
                .as_ref()
                .unwrap_or(root_depth_stencil_view),
        ),
        None => (root_render_view, root_resolve_view, root_depth_stencil_view),
    };

    let (color_load, stencil_load) = match clear_color_if_first {
        Some(clear) => {
            let c = clear.to_premul_array();
            (
                wgpu::LoadOp::Clear(wgpu::Color {
                    r: f64::from(c[0]),
                    g: f64::from(c[1]),
                    b: f64::from(c[2]),
                    a: f64::from(c[3]),
                }),
                wgpu::LoadOp::Clear(0),
            )
        }
        None => (wgpu::LoadOp::Load, wgpu::LoadOp::Load),
    };

    // On the final pass of a target (no subsequent pass will load its MSAA
    // samples or stencil values), discard transient attachments after resolve
    // so TBDR GPUs skip writing full-res MSAA color and stencil back to RAM.
    let color_store = if discard_transient && sample_count > 1 && resolve_view.is_some() {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    };
    let stencil_store = if discard_transient {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    };

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-render-main-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: render_view,
            depth_slice: None,
            resolve_target: resolve_view,
            ops: wgpu::Operations {
                load: color_load,
                store: color_store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: ds_view,
            depth_ops: leading_3d.map(|_| wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: Some(wgpu::Operations {
                load: stencil_load,
                store: stencil_store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(
        0.0,
        0.0,
        pass_viewport.0 as f32,
        pass_viewport.1 as f32,
        0.0,
        1.0,
    );
    if let Some((viewports, d3d)) = leading_3d {
        viewports.encode_prepared_color(&mut pass, d3d);
        pass.set_viewport(
            0.0,
            0.0,
            pass_viewport.0 as f32,
            pass_viewport.1 as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(0, 0, pass_viewport.0, pass_viewport.1);
    }

    if !prepared.is_empty() {
        let bgs = bgs.expect("cached bind groups initialized");
        let mut active_scissor: Option<(u32, u32, u32, u32)> = None;
        for item in &prepared {
            match item {
                PreparedCmd::SdfQuads {
                    v_off,
                    v_len,
                    count,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.sdf_quad.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_grad_bg, &[vp_u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.draw(0..6, 0..*count);
                }
                PreparedCmd::Shadows {
                    v_off,
                    v_len,
                    count,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.analytic_shadow.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.draw(0..6, 0..*count);
                }
                PreparedCmd::Sprites {
                    v_off,
                    v_len,
                    count,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.atlas_sprite.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_bind_group(1, &bgs.atlas_bg, &[]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.draw(0..6, 0..*count);
                }
                PreparedCmd::Lines {
                    v_off,
                    v_len,
                    count,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.crisp_line.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.draw(0..6, 0..*count);
                }
                PreparedCmd::Image { bg, st, sref } => {
                    pass.set_pipeline(fc.pipelines.image_quad.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_bind_group(1, bg, &[]);
                    pass.draw(0..6, 0..1);
                }
                PreparedCmd::Path {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count,
                    u_off,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.vector_path.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_grad_bg, &[vp_u_off]);
                    pass.set_bind_group(1, &bgs.dynamic_uniform_bg, &[*u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.set_index_buffer(
                        ibuf.slice(*i_off..*i_off + *i_len),
                        wgpu::IndexFormat::Uint32,
                    );
                    pass.draw_indexed(0..*idx_count, 0, 0..1);
                }
                PreparedCmd::StencilMask {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count,
                    u_off,
                    is_push,
                    sref,
                } => {
                    pass.set_pipeline(if *is_push {
                        &fc.pipelines.stencil_push
                    } else {
                        &fc.pipelines.stencil_pop
                    });
                    pass.set_stencil_reference(*sref);
                    pass.set_bind_group(0, &bgs.global_grad_bg, &[vp_u_off]);
                    pass.set_bind_group(1, &bgs.dynamic_uniform_bg, &[*u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.set_index_buffer(
                        ibuf.slice(*i_off..*i_off + *i_len),
                        wgpu::IndexFormat::Uint32,
                    );
                    pass.draw_indexed(0..*idx_count, 0, 0..1);
                }
                PreparedCmd::Mesh {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count,
                    u_off,
                    st,
                    sref,
                } => {
                    pass.set_pipeline(fc.pipelines.mesh_gradient.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_bind_group(1, &bgs.dynamic_uniform_bg, &[*u_off]);
                    pass.set_vertex_buffer(0, vbuf.slice(*v_off..*v_off + *v_len));
                    pass.set_index_buffer(
                        ibuf.slice(*i_off..*i_off + *i_len),
                        wgpu::IndexFormat::Uint32,
                    );
                    pass.draw_indexed(0..*idx_count, 0, 0..1);
                }
                PreparedCmd::Turbulence { u_off, st, sref } => {
                    pass.set_pipeline(fc.pipelines.turbulence.pick(*st));
                    if *st {
                        pass.set_stencil_reference(*sref);
                    }
                    pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                    pass.set_bind_group(1, &bgs.dynamic_uniform_bg, &[*u_off]);
                    pass.draw(0..6, 0..1);
                }
                PreparedCmd::CustomCompiled {
                    source,
                    u_off,
                    st,
                    sref,
                } => {
                    if let Some(compiled) = fc.custom_shaders.get_or_compile(
                        device,
                        &fc.pipelines.global_bgl,
                        source,
                        format,
                        sample_count,
                        *st,
                    ) {
                        pass.set_pipeline(&compiled.pipeline);
                        if *st {
                            pass.set_stencil_reference(*sref);
                        }
                        pass.set_bind_group(0, &bgs.global_bg, &[vp_u_off]);
                        pass.set_bind_group(1, &bgs.custom_frame_bg, &[*u_off]);
                        pass.draw(0..6, 0..1);
                    }
                }
                PreparedCmd::LayerBlit {
                    bg,
                    dst_rect: (dx, dy, dw, dh),
                    blit_mode,
                } => {
                    if *dw == 0 || *dh == 0 {
                        continue;
                    }
                    let pipeline = match blit_mode {
                        BlitMode::Normal => &fc.pipelines.composite_over,
                        BlitMode::Screen => &fc.pipelines.composite_screen,
                        BlitMode::Multiply => &fc.pipelines.composite_multiply,
                        BlitMode::Plus => &fc.pipelines.composite_plus,
                        BlitMode::Replace => &fc.pipelines.composite_replace_target,
                    };
                    pass.set_viewport(*dx as f32, *dy as f32, *dw as f32, *dh as f32, 0.0, 1.0);
                    pass.set_scissor_rect(*dx, *dy, *dw, *dh);
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, bg, &[]);
                    pass.draw(0..6, 0..1);
                    pass.set_viewport(
                        0.0,
                        0.0,
                        pass_viewport.0 as f32,
                        pass_viewport.1 as f32,
                        0.0,
                        1.0,
                    );
                    let (sx, sy, sw, sh) =
                        active_scissor.unwrap_or((0, 0, pass_viewport.0, pass_viewport.1));
                    pass.set_scissor_rect(sx, sy, sw, sh);
                }
                PreparedCmd::SetScissor(rect) => {
                    active_scissor = *rect;
                    let (sx, sy, sw, sh) =
                        active_scissor.unwrap_or((0, 0, pass_viewport.0, pass_viewport.1));
                    pass.set_scissor_rect(sx, sy, sw, sh);
                }
            }
        }
    }

    drop(pass);
    for tex in blit_textures_to_release {
        fc.transient_pool.release(tex);
    }

    Ok(())
}
