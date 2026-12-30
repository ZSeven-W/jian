//! Tier-2 `RenderPassGraph` operations: Dual-Kawase multi-pass blur,
//! `BackdropBlur`, 16-mode WGSL compositing, fixed-function `BlendState`
//! fast-paths (`Normal`, `Screen`, `Multiply`, `Plus`), bbox-clipped blits,
//! and `DstIn` Alpha & Luminance masks.

use jian_gpu::{wgpu, GpuContext, TransientTexture, TransientTexturePool};

use crate::error::RenderError;
use crate::frame_buffers::FrameBufferArena;
use crate::pipelines::{CompositeUniform, KawaseUniform, PipelineSet};
use crate::types::{BlendMode, MaskMode};
use std::borrow::Borrow;

/// Hardware-accelerated fixed-function blit blend mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlitMode {
    Normal,
    Screen,
    Multiply,
    Plus,
    /// Overwrites the destination scissor/viewport rect (`blend: None`).
    Replace,
}

/// Run Dual-Kawase multi-pass downsample + upsample blur on `src` (logical size
/// `width x height`), returning a newly acquired pooled `TransientTexture`
/// holding the blurred result.
#[allow(clippy::too_many_arguments)]
pub fn run_dual_kawase_blur(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &PipelineSet<impl Sized, impl Borrow<wgpu::RenderPipeline>>,
    arena: &mut FrameBufferArena,
    pool: &mut TransientTexturePool,
    linear_sampler: &wgpu::Sampler,
    src_view: &wgpu::TextureView,
    src_bucket_size: (u32, u32),
    logical_size: (u32, u32),
    sigma: f32,
) -> Result<TransientTexture, RenderError> {
    let passes = kawase_pass_count(sigma);
    let mut chain: Vec<TransientTexture> = Vec::with_capacity(passes);

    let (mut cur_w, mut cur_h) = logical_size;
    let mut prev_bucket = src_bucket_size;
    let mut prev_logical = logical_size;

    for step in 0..passes {
        cur_w = (cur_w / 2).max(1);
        cur_h = (cur_h / 2).max(1);
        let dst = pool.acquire(ctx, cur_w, cur_h, 1, false)?;
        let offset_scale = 1.0 + (step as f32) * 0.5 + (sigma * 0.1).min(2.0);
        let src_v = if step == 0 {
            src_view
        } else {
            &chain[step - 1].color_view
        };
        dispatch_kawase_pass(
            ctx,
            encoder,
            arena,
            pipelines.kawase_down.borrow(),
            &pipelines.kawase_bgl,
            linear_sampler,
            src_v,
            prev_bucket,
            prev_logical,
            &dst.color_view,
            (cur_w, cur_h),
            offset_scale,
        );
        prev_bucket = (dst.bucket.width, dst.bucket.height);
        prev_logical = (cur_w, cur_h);
        chain.push(dst);
    }

    let mut current = chain.pop().expect("passes >= 1");
    while let Some(target) = chain.pop() {
        let target_logical = (target.logical_width, target.logical_height);
        dispatch_kawase_pass(
            ctx,
            encoder,
            arena,
            pipelines.kawase_up.borrow(),
            &pipelines.kawase_bgl,
            linear_sampler,
            &current.color_view,
            (current.bucket.width, current.bucket.height),
            (current.logical_width, current.logical_height),
            &target.color_view,
            target_logical,
            1.25,
        );
        pool.release(current);
        current = target;
    }

    let final_tex = pool.acquire(ctx, logical_size.0, logical_size.1, 1, false)?;
    dispatch_kawase_pass(
        ctx,
        encoder,
        arena,
        pipelines.kawase_up.borrow(),
        &pipelines.kawase_bgl,
        linear_sampler,
        &current.color_view,
        (current.bucket.width, current.bucket.height),
        (current.logical_width, current.logical_height),
        &final_tex.color_view,
        logical_size,
        1.0 + (sigma * 0.08).min(1.5),
    );
    pool.release(current);

    Ok(final_tex)
}

/// Composite `src_view` over `dst_backdrop_view` into `out_view` using any of
/// the 16 `BlendMode`s or `DstIn` Alpha / Luminance pixel masks.
#[allow(clippy::too_many_arguments)]
pub fn run_composite_pass(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &PipelineSet<impl Sized, impl Borrow<wgpu::RenderPipeline>>,
    arena: &mut FrameBufferArena,
    linear_sampler: &wgpu::Sampler,
    src_view: &wgpu::TextureView,
    src_uv_scale: [f32; 2],
    dst_backdrop_view: &wgpu::TextureView,
    dst_uv_scale: [f32; 2],
    out_view: &wgpu::TextureView,
    out_size: (u32, u32),
    opacity: f32,
    mode_code: u32,
) {
    let uniform = CompositeUniform {
        src_uv_offset: [0.0, 0.0],
        src_uv_scale,
        dst_uv_offset: [0.0, 0.0],
        dst_uv_scale,
        opacity: opacity.clamp(0.0, 1.0),
        mode: mode_code,
        _pad0: 0,
        _pad1: 0,
    };
    let u_off = arena.push_uniform(&uniform);
    arena.flush_uploads(ctx.device(), ctx.queue());
    let bg = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-composite-bg"),
        layout: &pipelines.composite_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.uniform_binding_at(u_off),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(dst_backdrop_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
        ],
    });

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-composite-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: out_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(0.0, 0.0, out_size.0 as f32, out_size.1 as f32, 0.0, 1.0);
    pass.set_pipeline(pipelines.composite_replace.borrow());
    pass.set_bind_group(0, &bg, &[]);
    pass.draw(0..6, 0..1);
}

/// Blit `src_view` into `dst_rect = (x, y, w, h)` on a target using a fixed-function
/// hardware [`BlitMode`] (`Normal`, `Screen`, `Multiply`, `Plus`, or `Replace`).
///
/// Using `dst_rect` with `set_viewport` + `set_scissor_rect` ensures bbox-clipped
/// layers touch ONLY their dirty pixels instead of the entire viewport.
#[allow(clippy::too_many_arguments)]
pub fn blit_layer_over_target(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &PipelineSet<impl Sized, impl Borrow<wgpu::RenderPipeline>>,
    arena: &mut FrameBufferArena,
    linear_sampler: &wgpu::Sampler,
    src_view: &wgpu::TextureView,
    src_uv_offset: [f32; 2],
    src_uv_scale: [f32; 2],
    transparent_view: &wgpu::TextureView,
    target_render_view: &wgpu::TextureView,
    target_resolve_view: Option<&wgpu::TextureView>,
    target_depth_stencil_view: Option<&wgpu::TextureView>,
    dst_rect: (u32, u32, u32, u32),
    opacity: f32,
    blit_mode: BlitMode,
    clear_target: bool,
) {
    let (dx, dy, dw, dh) = dst_rect;
    if dw == 0 || dh == 0 {
        return;
    }
    let uniform = CompositeUniform {
        src_uv_offset,
        src_uv_scale,
        dst_uv_offset: [0.0, 0.0],
        dst_uv_scale: [1.0, 1.0],
        opacity: opacity.clamp(0.0, 1.0),
        mode: 0,
        _pad0: 0,
        _pad1: 0,
    };
    let u_off = arena.push_uniform(&uniform);
    arena.flush_uploads(ctx.device(), ctx.queue());
    let bg = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-layer-blit-bg"),
        layout: &pipelines.composite_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.uniform_binding_at(u_off),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(transparent_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(linear_sampler),
            },
        ],
    });

    let load = if clear_target {
        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
    } else {
        wgpu::LoadOp::Load
    };
    let ds_attach = target_depth_stencil_view.map(|view| wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: None,
        stencil_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Load,
            store: wgpu::StoreOp::Store,
        }),
    });

    let pipeline = match blit_mode {
        BlitMode::Normal => pipelines.composite_over.borrow(),
        BlitMode::Screen => pipelines.composite_screen.borrow(),
        BlitMode::Multiply => pipelines.composite_multiply.borrow(),
        BlitMode::Plus => pipelines.composite_plus.borrow(),
        BlitMode::Replace => pipelines.composite_replace_target.borrow(),
    };

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-layer-blit-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_render_view,
            depth_slice: None,
            resolve_target: target_resolve_view,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: ds_attach,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(dx as f32, dy as f32, dw as f32, dh as f32, 0.0, 1.0);
    pass.set_scissor_rect(dx, dy, dw, dh);
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bg, &[]);
    pass.draw(0..6, 0..1);
}

pub fn blend_mode_code(mode: BlendMode) -> u32 {
    mode as u32
}

pub fn mask_mode_code(mode: MaskMode) -> u32 {
    match mode {
        MaskMode::Alpha => 16,
        MaskMode::Luminance => 17,
    }
}

fn kawase_pass_count(sigma: f32) -> usize {
    if sigma <= 2.0 {
        1
    } else if sigma <= 6.0 {
        2
    } else if sigma <= 16.0 {
        3
    } else {
        4
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_kawase_pass(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    arena: &mut FrameBufferArena,
    pipeline: &wgpu::RenderPipeline,
    bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    src_view: &wgpu::TextureView,
    src_bucket: (u32, u32),
    src_logical: (u32, u32),
    dst_view: &wgpu::TextureView,
    dst_logical: (u32, u32),
    offset_scale: f32,
) {
    let bw = src_bucket.0.max(1) as f32;
    let bh = src_bucket.1.max(1) as f32;
    let lw = src_logical.0.max(1) as f32;
    let lh = src_logical.1.max(1) as f32;
    let uniform = KawaseUniform {
        texel_offset: [offset_scale / bw, offset_scale / bh],
        uv_max: [(lw - 0.5).max(0.5) / bw, (lh - 0.5).max(0.5) / bh],
        uv_scale: [lw / bw, lh / bh],
        _pad: [0.0, 0.0],
    };
    let u_off = arena.push_uniform(&uniform);
    arena.flush_uploads(ctx.device(), ctx.queue());
    let bg = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-kawase-bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.uniform_binding_at(u_off),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(src_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    });

    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-kawase-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: dst_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(
        0.0,
        0.0,
        dst_logical.0 as f32,
        dst_logical.1 as f32,
        0.0,
        1.0,
    );
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bg, &[]);
    pass.draw(0..6, 0..1);
}
