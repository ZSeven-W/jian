//! GPU pipeline creation for Tier-1 and Tier-2 `jian-render` passes.
//!
//! ZERO compute pipelines; every color target uses non-linear `*Unorm` with
//! Premultiplied sRGB Gamma-space blending.

use jian_gpu::{wgpu, PREMULTIPLIED_SRGB_BLEND};

use crate::custom_shader::make_stencil_state;
use crate::pipeline_types::{
    line_layout, mesh_vertex_layout, path_vertex_layout, sdf_quad_layout, shadow_layout,
    sprite_layout,
};
pub use crate::pipeline_types::{
    CompositeUniform, ImageUniform, KawaseUniform, LineInstance, MeshUniform, MeshVertex,
    PathUniform, SdfQuadInstance, ShadowInstance, SpriteInstance, ViewportUniform,
};

mod deferred;
pub(crate) use deferred::DrawPipelines;

/// Pair of pipelines: `plain` (no stencil test) and `tested` (`Equal` stencil test).
#[derive(Clone)]
pub struct StencilPair {
    pub plain: wgpu::RenderPipeline,
    pub tested: wgpu::RenderPipeline,
}

impl StencilPair {
    pub fn pick(&self, stencil_active: bool) -> &wgpu::RenderPipeline {
        if stencil_active {
            &self.tested
        } else {
            &self.plain
        }
    }
}

/// All bind group layouts and compiled WGSL pipelines for one `(format, sample_count)`.
pub struct PipelineSet<S = StencilPair, P = wgpu::RenderPipeline> {
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,

    pub global_bgl: wgpu::BindGroupLayout,
    pub global_grad_bgl: wgpu::BindGroupLayout,
    pub atlas_bgl: wgpu::BindGroupLayout,
    pub image_bgl: wgpu::BindGroupLayout,
    pub uniform_bgl: wgpu::BindGroupLayout,
    pub composite_bgl: wgpu::BindGroupLayout,
    pub kawase_bgl: wgpu::BindGroupLayout,

    pub sdf_quad: S,
    pub analytic_shadow: S,
    pub atlas_sprite: S,
    pub image_quad: S,
    pub crisp_line: S,
    pub vector_path: S,
    pub stencil_push: P,
    pub stencil_pop: P,
    pub mesh_gradient: S,
    pub turbulence: S,

    pub composite_replace: P,
    pub composite_replace_target: P,
    pub composite_over: P,
    pub composite_screen: P,
    pub composite_multiply: P,
    pub composite_plus: P,
    pub kawase_down: P,
    pub kawase_up: P,
    /// Liquid-glass refraction of a backdrop into a layer (composite bind layout).
    pub glass_refract: P,
}

impl PipelineSet {
    /// Construct every pipeline eagerly for callers that want to prewarm the device.
    /// The renderer itself only builds pipelines that are actually drawn.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let set = DrawPipelines::deferred(device, format, sample_count);
        Self {
            format,
            sample_count,
            global_bgl: set.global_bgl,
            global_grad_bgl: set.global_grad_bgl,
            atlas_bgl: set.atlas_bgl,
            image_bgl: set.image_bgl,
            uniform_bgl: set.uniform_bgl,
            composite_bgl: set.composite_bgl,
            kawase_bgl: set.kawase_bgl,
            sdf_quad: set.sdf_quad.clone(),
            analytic_shadow: set.analytic_shadow.clone(),
            atlas_sprite: set.atlas_sprite.clone(),
            image_quad: set.image_quad.clone(),
            crisp_line: set.crisp_line.clone(),
            vector_path: set.vector_path.clone(),
            mesh_gradient: set.mesh_gradient.clone(),
            turbulence: set.turbulence.clone(),
            stencil_push: set.stencil_push.clone(),
            stencil_pop: set.stencil_pop.clone(),
            composite_replace: set.composite_replace.clone(),
            composite_replace_target: set.composite_replace_target.clone(),
            composite_over: set.composite_over.clone(),
            composite_screen: set.composite_screen.clone(),
            composite_multiply: set.composite_multiply.clone(),
            composite_plus: set.composite_plus.clone(),
            kawase_down: set.kawase_down.clone(),
            kawase_up: set.kawase_up.clone(),
            glass_refract: set.glass_refract.clone(),
        }
    }
}

fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    has_dynamic_offset: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: None,
        },
        count: None,
    }
}

fn tex2d_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    filterable: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn create_global_bgl(device: &wgpu::Device, with_grad: bool) -> wgpu::BindGroupLayout {
    let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let mut entries = vec![
        uniform_entry(0, vf, true),
        tex2d_entry(1, vf, false),
        tex2d_entry(2, vf, false),
    ];
    if with_grad {
        entries.push(tex2d_entry(3, wgpu::ShaderStages::FRAGMENT, true));
        entries.push(sampler_entry(4));
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(if with_grad {
            "jian-global-grad-bgl"
        } else {
            "jian-global-bgl"
        }),
        entries: &entries,
    })
}

fn create_atlas_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let f = wgpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-atlas-bgl"),
        entries: &[
            tex2d_entry(0, f, true),
            tex2d_entry(1, f, true),
            sampler_entry(2),
        ],
    })
}

fn create_image_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-image-bgl"),
        entries: &[
            uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, false),
            tex2d_entry(1, wgpu::ShaderStages::FRAGMENT, true),
            sampler_entry(2),
        ],
    })
}

fn create_single_uniform_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-uniform-bgl"),
        entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, true)],
    })
}

fn create_composite_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let f = wgpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-composite-bgl"),
        entries: &[
            uniform_entry(0, f, false),
            tex2d_entry(1, f, true),
            tex2d_entry(2, f, true),
            sampler_entry(3),
        ],
    })
}

fn create_kawase_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let f = wgpu::ShaderStages::FRAGMENT;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-kawase-bgl"),
        entries: &[
            uniform_entry(0, f, false),
            tex2d_entry(1, f, true),
            sampler_entry(2),
        ],
    })
}

fn build_stencil_pair(
    device: &wgpu::Device,
    name: &str,
    bgls: &[Option<&wgpu::BindGroupLayout>],
    module: &wgpu::ShaderModule,
    buffers: &[wgpu::VertexBufferLayout<'_>],
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> StencilPair {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: bgls,
        immediate_size: 0,
    });
    let make = |stencil_test: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(name),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(PREMULTIPLIED_SRGB_BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(make_stencil_state(stencil_test)),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        })
    };
    StencilPair {
        plain: make(false),
        tested: make(true),
    }
}

fn build_stencil_mask_pipeline(
    device: &wgpu::Device,
    name: &str,
    bgls: &[Option<&wgpu::BindGroupLayout>],
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    sample_count: u32,
    pass_op: wgpu::StencilOperation,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: bgls,
        immediate_size: 0,
    });
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::Equal,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[path_vertex_layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState {
                front: face,
                back: face,
                read_mask: 0xff,
                write_mask: 0xff,
            },
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_fullscreen_pipeline(
    device: &wgpu::Device,
    name: &str,
    bgl: &wgpu::BindGroupLayout,
    module: &wgpu::ShaderModule,
    frag_entry: &str,
    format: wgpu::TextureFormat,
    sample_count: u32,
    blend: Option<wgpu::BlendState>,
    with_depth_stencil: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(name),
        bind_group_layouts: &[Some(bgl)],
        immediate_size: 0,
    });
    let depth_stencil = if with_depth_stencil {
        Some(make_stencil_state(false))
    } else {
        None
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(frag_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil,
        multisample: wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
}
