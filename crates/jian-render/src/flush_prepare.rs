//! Command staging & bind-group finalization helpers split out of `flush.rs`
//! to keep every `jian-render` source module well under the 800-line ceiling.

use jian_gpu::{wgpu, TransientTexture};

use crate::custom_shader::pack_user_uniforms;
use crate::error::RenderError;
use crate::flush::{FlushContext, LayerBlitCmd, LayerBlitSource, PendingDraw, PreparedCmd};
use crate::pipelines::{CompositeUniform, PathUniform, SdfQuadInstance};
use crate::types::RectF;

struct PendingImageSlot {
    cache_key: String,
    u_off: u32,
    st: bool,
    sref: u32,
}

/// Stage pending draw commands into persistent vertex/index/uniform arenas,
/// upload once, and build deferred image and layer-blit bind groups.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_and_prepare_cmds(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cmds: Vec<PendingDraw>,
    format: wgpu::TextureFormat,
    sample_count: u32,
    fc: &mut FlushContext<'_>,
) -> Result<(Vec<PreparedCmd>, Vec<TransientTexture>), RenderError> {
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
                let uploaded = match &img_cmd.frame {
                    Some(frame) => {
                        fc.image_cache
                            .upload_frame(device, queue, &img_cmd.cache_key, frame)
                    }
                    None => fc
                        .image_cache
                        .get_or_upload(
                            device,
                            queue,
                            &img_cmd.cache_key,
                            img_cmd.encoded_bytes.as_ref(),
                        )
                        .map(|_| ()),
                };
                if uploaded.is_err() {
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
                // Placeholder slot replaced right after arena.flush_uploads.
                prepared.push(PreparedCmd::Turbulence {
                    u_off,
                    st: img_cmd.stencil_active,
                    sref: img_cmd.stencil_ref,
                });
            }
            PendingDraw::Path(mut p_cmd) => {
                let mesh = if let Some(rule) = p_cmd.fill_rule {
                    fc.path_cache.get_or_tessellate_fill_with_aa(
                        &p_cmd.segments,
                        rule,
                        p_cmd.zoom,
                        fc.use_aa_fringe,
                    )?
                } else if let Some(stroke) = &p_cmd.stroke {
                    fc.path_cache.get_or_tessellate_stroke_with_aa(
                        &p_cmd.segments,
                        stroke,
                        p_cmd.zoom,
                        fc.use_aa_fringe,
                    )?
                } else {
                    continue;
                };
                if mesh.indices.is_empty() {
                    continue;
                }
                if p_cmd.uniform.bounds[2] <= 0.0 || p_cmd.uniform.bounds[3] <= 0.0 {
                    p_cmd.uniform.bounds = mesh.bounds.to_array();
                }
                let (v_off, v_len) = fc.arena.push_vertices(&mesh.gpu_vertices);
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
                // Stencil clip writes are strictly binary per-sample and never extrude AA fringe.
                let mesh = fc
                    .path_cache
                    .get_or_tessellate_fill(&segments, fill_rule, zoom)?;
                if mesh.indices.is_empty() {
                    continue;
                }
                let (v_off, v_len) = fc.arena.push_vertices(&mesh.gpu_vertices);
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
                let crate::flush::CustomShaderDrawCmd {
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

    Ok((prepared, blit_textures_to_release))
}
