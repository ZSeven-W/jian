//! Render-pass command buffer preparation & dispatch for [`crate::GpuRenderer`].
//!
//! Uses persistent [`FrameBufferArena`] (single vertex/index/dynamic-uniform
//! uploads) and [`CachedFrameBindGroups`] so steady-state frames incur ZERO
//! per-draw buffer or bind-group allocations.

use std::sync::Arc;

use jian_gpu::{wgpu, GpuContext, TransientTexture, TransientTexturePool};

use crate::atlas::GlyphAndIconAtlas;
use crate::custom_shader::{
    pack_user_uniforms, CustomShaderCache, CustomShaderUniform, TurbulenceUniform,
};
use crate::error::RenderError;
use crate::frame_buffers::{CachedFrameBindGroups, FrameBufferArena};
use crate::gradient_atlas::GradientRampAtlas;
use crate::image_cache::GpuImageCache;
use crate::path_cache::PathMeshCache;
use crate::pipelines::{
    CompositeUniform, ImageUniform, LineInstance, MeshUniform, MeshVertex, PathUniform,
    PipelineSet, SdfQuadInstance, ShadowInstance, SpriteInstance, ViewportUniform,
};
use crate::render_pass_graph::BlitMode;
use crate::tables::{ClipScopeTable, TransformTable};
use crate::types::{
    Color4, CustomShaderSource, FillRule, PathSeg, RectF, ShaderUniformBinding, StrokeStyle,
};

pub(crate) struct ImageDrawCmd {
    pub cache_key: String,
    pub encoded_bytes: Option<Arc<Vec<u8>>>,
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
}

struct PendingImageSlot {
    cache_key: String,
    u_off: u32,
    st: bool,
    sref: u32,
}

enum PreparedCmd {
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
    fc: &mut FlushContext<'_>,
) -> Result<(), RenderError> {
    if pending.is_empty() && clear_color_if_first.is_none() {
        return Ok(());
    }
    let cmds = std::mem::take(pending);
    let device = ctx.device();
    let queue = ctx.queue();

    fc.transform_table.upload(device, queue);
    fc.clip_table.upload(device, queue);

    let viewport = ViewportUniform {
        size: [pass_viewport.0 as f32, pass_viewport.1 as f32],
        inv_size: [1.0 / pass_viewport.0 as f32, 1.0 / pass_viewport.1 as f32],
    };
    let vp_u_off = fc.arena.push_uniform(&viewport);

    // Stage all draw vertices, indices, and uniforms into persistent arenas BEFORE
    // flushing uploads once for the whole batch!
    let mut prepared = Vec::with_capacity(cmds.len());
    let mut pending_images: Vec<PendingImageSlot> = Vec::new();
    let mut image_slots: Vec<usize> = Vec::new();
    let mut pending_blits: Vec<(usize, Box<LayerBlitCmd>, u32)> = Vec::new();

    for cmd in cmds {
        match cmd {
            PendingDraw::SdfQuads(list) => {
                if list.is_empty() {
                    continue;
                }
                let st = list[0].ids[2] != 0;
                let sref = list[0].ids[3];
                let (v_off, v_len) = fc.arena.push_vertices(&list);
                prepared.push(PreparedCmd::SdfQuads {
                    v_off,
                    v_len,
                    count: list.len() as u32,
                    st,
                    sref,
                });
            }
            PendingDraw::Shadows(list) => {
                if list.is_empty() {
                    continue;
                }
                let sref = list[0].ids[3];
                let (v_off, v_len) = fc.arena.push_vertices(&list);
                prepared.push(PreparedCmd::Shadows {
                    v_off,
                    v_len,
                    count: list.len() as u32,
                    st: sref > 0,
                    sref,
                });
            }
            PendingDraw::Sprites(list) => {
                if list.is_empty() {
                    continue;
                }
                let sref = list[0].ids[3];
                let (v_off, v_len) = fc.arena.push_vertices(&list);
                prepared.push(PreparedCmd::Sprites {
                    v_off,
                    v_len,
                    count: list.len() as u32,
                    st: sref > 0,
                    sref,
                });
            }
            PendingDraw::Lines(list) => {
                if list.is_empty() {
                    continue;
                }
                let sref = list[0].ids[3];
                let (v_off, v_len) = fc.arena.push_vertices(&list);
                prepared.push(PreparedCmd::Lines {
                    v_off,
                    v_len,
                    count: list.len() as u32,
                    st: sref > 0,
                    sref,
                });
            }
            PendingDraw::Image(mut img_cmd) => {
                if fc
                    .image_cache
                    .get_or_upload(
                        device,
                        queue,
                        &img_cmd.cache_key,
                        img_cmd.encoded_bytes.as_ref(),
                    )
                    .is_err()
                {
                    let placeholder = SdfQuadInstance {
                        bounds: img_cmd.uniform.bounds,
                        radii: img_cmd.uniform.radii,
                        fill_color: [0.5, 0.5, 0.5, img_cmd.uniform.adj1[3]],
                        stroke_color: [0.0; 4],
                        stroke_params: [0.0, 0.0, 0.0, 1.0],
                        grad_params: [0.0; 4],
                        ids: [
                            img_cmd.uniform.meta[0],
                            img_cmd.uniform.meta[1],
                            u32::from(img_cmd.stencil_active),
                            img_cmd.stencil_ref,
                        ],
                    };
                    let (v_off, v_len) = fc.arena.push_vertices(&[placeholder]);
                    prepared.push(PreparedCmd::SdfQuads {
                        v_off,
                        v_len,
                        count: 1,
                        st: img_cmd.stencil_active,
                        sref: img_cmd.stencil_ref,
                    });
                    continue;
                }
                let cached = fc
                    .image_cache
                    .get_or_upload(device, queue, &img_cmd.cache_key, None)
                    .expect("just uploaded");
                img_cmd.uniform.meta[2] = cached.width;
                img_cmd.uniform.meta[3] = cached.height;
                let u_off = fc.arena.push_uniform(&img_cmd.uniform);
                image_slots.push(prepared.len());
                pending_images.push(PendingImageSlot {
                    cache_key: img_cmd.cache_key,
                    u_off,
                    st: img_cmd.stencil_active,
                    sref: img_cmd.stencil_ref,
                });
                // Placeholder slot replaced right after arena.flush_uploads
                prepared.push(PreparedCmd::Turbulence {
                    u_off,
                    st: img_cmd.stencil_active,
                    sref: img_cmd.stencil_ref,
                });
            }
            PendingDraw::Path(mut p_cmd) => {
                let mesh = if let Some(rule) = p_cmd.fill_rule {
                    fc.path_cache
                        .get_or_tessellate_fill(&p_cmd.segments, rule, p_cmd.zoom)?
                } else if let Some(stroke) = &p_cmd.stroke {
                    fc.path_cache
                        .get_or_tessellate_stroke(&p_cmd.segments, stroke, p_cmd.zoom)?
                } else {
                    continue;
                };
                if mesh.indices.is_empty() {
                    continue;
                }
                if p_cmd.uniform.bounds[2] <= 0.0 || p_cmd.uniform.bounds[3] <= 0.0 {
                    p_cmd.uniform.bounds = mesh.bounds.to_array();
                }
                let (v_off, v_len) = fc.arena.push_vertices(&mesh.vertices);
                let (i_off, i_len) = fc.arena.push_indices(&mesh.indices);
                let u_off = fc.arena.push_uniform(&p_cmd.uniform);
                prepared.push(PreparedCmd::Path {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count: mesh.indices.len() as u32,
                    u_off,
                    st: p_cmd.stencil_active,
                    sref: p_cmd.stencil_ref,
                });
            }
            PendingDraw::StencilMask {
                is_push,
                segments,
                fill_rule,
                transform_id,
                zoom,
                ref_val,
            } => {
                let mesh = fc
                    .path_cache
                    .get_or_tessellate_fill(&segments, fill_rule, zoom)?;
                if mesh.indices.is_empty() {
                    continue;
                }
                let (v_off, v_len) = fc.arena.push_vertices(&mesh.vertices);
                let (i_off, i_len) = fc.arena.push_indices(&mesh.indices);
                let u = PathUniform {
                    color: [1.0; 4],
                    bounds: RectF::ZERO.to_array(),
                    grad_params: [0.0; 4],
                    paint_meta: [0.0, 0.0, 1.0, 0.0],
                    ids: [transform_id, 0, 0, 0],
                };
                let u_off = fc.arena.push_uniform(&u);
                prepared.push(PreparedCmd::StencilMask {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count: mesh.indices.len() as u32,
                    u_off,
                    is_push,
                    sref: ref_val,
                });
            }
            PendingDraw::Mesh(m_cmd) => {
                if m_cmd.indices.is_empty() {
                    continue;
                }
                let (v_off, v_len) = fc.arena.push_vertices(&m_cmd.vertices);
                let (i_off, i_len) = fc.arena.push_indices(&m_cmd.indices);
                let u_off = fc.arena.push_uniform(&m_cmd.uniform);
                prepared.push(PreparedCmd::Mesh {
                    v_off,
                    v_len,
                    i_off,
                    i_len,
                    idx_count: m_cmd.indices.len() as u32,
                    u_off,
                    st: m_cmd.stencil_active,
                    sref: m_cmd.stencil_ref,
                });
            }
            PendingDraw::Turbulence(u, st, sref) => {
                let u_off = fc.arena.push_uniform(u.as_ref());
                prepared.push(PreparedCmd::Turbulence { u_off, st, sref });
            }
            PendingDraw::CustomShader(cs) => {
                let CustomShaderDrawCmd {
                    source,
                    mut uniform,
                    bindings,
                    fallback,
                    stencil_active,
                    stencil_ref,
                } = *cs;
                if let Some(compiled) = fc.custom_shaders.get_or_compile(
                    device,
                    &fc.pipelines.global_bgl,
                    &source,
                    format,
                    sample_count,
                    stencil_active,
                ) {
                    uniform.user = pack_user_uniforms(&compiled.uniform_slots, &bindings);
                    let u_off = fc.arena.push_uniform(&uniform);
                    prepared.push(PreparedCmd::CustomCompiled {
                        source,
                        u_off,
                        st: stencil_active,
                        sref: stencil_ref,
                    });
                } else {
                    let (v_off, v_len) = fc.arena.push_vertices(&[fallback]);
                    prepared.push(PreparedCmd::SdfQuads {
                        v_off,
                        v_len,
                        count: 1,
                        st: stencil_active,
                        sref: stencil_ref,
                    });
                }
            }
            PendingDraw::LayerBlit(blit_cmd) => {
                let uniform = CompositeUniform {
                    src_uv_offset: blit_cmd.src_uv_offset,
                    src_uv_scale: blit_cmd.src_uv_scale,
                    dst_uv_offset: blit_cmd.dst_uv_offset,
                    dst_uv_scale: blit_cmd.dst_uv_scale,
                    opacity: blit_cmd.opacity.clamp(0.0, 1.0),
                    mode: blit_cmd.mode_code,
                    _pad0: 0,
                    _pad1: 0,
                };
                let u_off = fc.arena.push_uniform(&uniform);
                pending_blits.push((prepared.len(), blit_cmd, u_off));
                prepared.push(PreparedCmd::Turbulence {
                    u_off,
                    st: false,
                    sref: 0,
                });
            }
            PendingDraw::SetScissor(rect) => {
                prepared.push(PreparedCmd::SetScissor(rect));
            }
        }
    }

    // Single batch upload for all vertices, indices, and uniforms!
    fc.arena.flush_uploads(device, queue);

    // Finalize deferred layer-blit bind groups (keeping owned source textures alive until pass ends)
    let mut blit_textures_to_release: Vec<TransientTexture> =
        Vec::with_capacity(pending_blits.len());
    for (slot_idx, blit_cmd, u_off) in pending_blits {
        let src_view = match &blit_cmd.source {
            LayerBlitSource::Owned(tex) => &tex.color_view,
            LayerBlitSource::Scratch => fc.scratch_view.unwrap_or(fc.transparent_view),
        };
        let dst_view = if blit_cmd.use_backdrop_snapshot {
            fc.backdrop_view.unwrap_or(fc.transparent_view)
        } else {
            fc.transparent_view
        };
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-deferred-layer-blit-bg"),
            layout: &fc.pipelines.composite_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: fc.arena.uniform_binding_at(u_off),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(dst_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(fc.linear_sampler),
                },
            ],
        });
        prepared[slot_idx] = PreparedCmd::LayerBlit {
            bg,
            dst_rect: blit_cmd.dst_rect,
            blit_mode: blit_cmd.blit_mode,
        };
        if let LayerBlitSource::Owned(tex) = blit_cmd.source {
            blit_textures_to_release.push(*tex);
        }
    }

    // Finalize image bind groups against the synced uniform arena buffer
    for (slot_idx, img_slot) in image_slots.into_iter().zip(pending_images) {
        let (cached, sampler) = fc
            .image_cache
            .get_or_upload_with_sampler(device, queue, &img_slot.cache_key, None)
            .expect("image already uploaded");
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-image-bg"),
            layout: &fc.pipelines.image_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: fc.arena.uniform_binding_at(img_slot.u_off),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&cached.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        prepared[slot_idx] = PreparedCmd::Image {
            bg,
            st: img_slot.st,
            sref: img_slot.sref,
        };
    }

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
    let bgs = fc
        .cached_bgs
        .as_ref()
        .expect("cached bind groups initialized");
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

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-render-main-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: render_view,
            depth_slice: None,
            resolve_target: resolve_view,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: ds_view,
            depth_ops: None,
            stencil_ops: Some(wgpu::Operations {
                load: stencil_load,
                store: wgpu::StoreOp::Store,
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

    drop(pass);
    for tex in blit_textures_to_release {
        fc.transient_pool.release(tex);
    }

    Ok(())
}
