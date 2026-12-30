//! Liquid-glass refraction pass (`shaders/glass_refract.wgsl`): writes a
//! backdrop layer by resampling a (blurred) source through a rounded-rect lens.

use bytemuck::{Pod, Zeroable};
use jian_gpu::{wgpu, GpuContext, TransientTexture};

use crate::frame_buffers::FrameBufferArena;
use crate::pipelines::DrawPipelines;

/// Uniform block of `glass_refract.wgsl` (all lengths in parent pixels).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct GlassUniform {
    pub shape: [f32; 4],
    pub radii: [f32; 4],
    /// strength, width, dispersion, unused.
    pub params: [f32; 4],
    pub layer_origin: [f32; 2],
    pub src_origin: [f32; 2],
    pub src_size: [f32; 2],
    pub src_extent: [f32; 2],
    /// Second lobe of a merged blob (x, y, w, h) and its radii.
    pub shape2: [f32; 4],
    pub radii2: [f32; 4],
    /// smooth-union radius, enabled (0 / 1), unused, unused.
    pub merge: [f32; 4],
}

/// Run the refraction shader over all of `target` (a freshly acquired layer
/// texture of `size`), reading `src_view`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_glass_refract_pass(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &DrawPipelines,
    arena: &mut FrameBufferArena,
    linear_sampler: &wgpu::Sampler,
    transparent_view: &wgpu::TextureView,
    src_view: &wgpu::TextureView,
    target: &TransientTexture,
    size: (u32, u32),
    uniform: &GlassUniform,
) {
    let (w, h) = size;
    if w == 0 || h == 0 {
        return;
    }
    let u_off = arena.push_uniform(uniform);
    arena.flush_uploads(ctx.device(), ctx.queue());
    let bg = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-glass-refract-bg"),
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
    let ds_attach =
        target
            .depth_stencil_view
            .as_ref()
            .map(|view| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: None,
                stencil_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Store,
                }),
            });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-glass-refract-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target.render_view(),
            depth_slice: None,
            resolve_target: target.resolve_target(),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: ds_attach,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
    pass.set_scissor_rect(0, 0, w, h);
    pass.set_pipeline(&pipelines.glass_refract);
    pass.set_bind_group(0, &bg, &[]);
    pass.draw(0..6, 0..1);
}
