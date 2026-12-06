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

/// Pair of pipelines: `plain` (no stencil test) and `tested` (`Equal` stencil test).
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
pub struct PipelineSet {
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,

    pub global_bgl: wgpu::BindGroupLayout,
    pub global_grad_bgl: wgpu::BindGroupLayout,
    pub atlas_bgl: wgpu::BindGroupLayout,
    pub image_bgl: wgpu::BindGroupLayout,
    pub uniform_bgl: wgpu::BindGroupLayout,
    pub composite_bgl: wgpu::BindGroupLayout,
    pub kawase_bgl: wgpu::BindGroupLayout,

    pub sdf_quad: StencilPair,
    pub analytic_shadow: StencilPair,
    pub atlas_sprite: StencilPair,
    pub image_quad: StencilPair,
    pub crisp_line: StencilPair,
    pub vector_path: StencilPair,
    pub stencil_push: wgpu::RenderPipeline,
    pub stencil_pop: wgpu::RenderPipeline,
    pub mesh_gradient: StencilPair,
    pub turbulence: StencilPair,

    pub composite_replace: wgpu::RenderPipeline,
    pub composite_replace_target: wgpu::RenderPipeline,
    pub composite_over: wgpu::RenderPipeline,
    pub composite_screen: wgpu::RenderPipeline,
    pub composite_multiply: wgpu::RenderPipeline,
    pub composite_plus: wgpu::RenderPipeline,
    pub kawase_down: wgpu::RenderPipeline,
    pub kawase_up: wgpu::RenderPipeline,
    /// Liquid-glass refraction of a backdrop into a layer (composite bind layout).
    pub glass_refract: wgpu::RenderPipeline,
}

impl PipelineSet {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let global_bgl = create_global_bgl(device, false);
        let global_grad_bgl = create_global_bgl(device, true);
        let atlas_bgl = create_atlas_bgl(device);
        let image_bgl = create_image_bgl(device);
        let uniform_bgl = create_single_uniform_bgl(device);
        let composite_bgl = create_composite_bgl(device);
        let kawase_bgl = create_kawase_bgl(device);

        let load = |label, src: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            })
        };

        let sdf_quad_mod = load("jian-sdf-quad-wgsl", include_str!("shaders/sdf_quad.wgsl"));
        let shadow_mod = load(
            "jian-analytic-shadow-wgsl",
            include_str!("shaders/analytic_shadow.wgsl"),
        );
        let sprite_mod = load(
            "jian-atlas-sprite-wgsl",
            include_str!("shaders/atlas_sprite.wgsl"),
        );
        let image_mod = load(
            "jian-image-quad-wgsl",
            include_str!("shaders/image_quad.wgsl"),
        );
        let line_mod = load(
            "jian-crisp-line-wgsl",
            include_str!("shaders/crisp_line.wgsl"),
        );
        let path_mod = load(
            "jian-vector-path-wgsl",
            include_str!("shaders/vector_path.wgsl"),
        );
        let mesh_mod = load(
            "jian-mesh-gradient-wgsl",
            include_str!("shaders/mesh_gradient.wgsl"),
        );
        let turb_mod = load(
            "jian-turbulence-wgsl",
            include_str!("shaders/turbulence.wgsl"),
        );
        let comp_mod = load(
            "jian-composite-wgsl",
            include_str!("shaders/composite.wgsl"),
        );
        let kawase_mod = load(
            "jian-kawase-blur-wgsl",
            include_str!("shaders/kawase_blur.wgsl"),
        );
        let glass_mod = load(
            "jian-glass-refract-wgsl",
            include_str!("shaders/glass_refract.wgsl"),
        );
        let glass_refract = build_fullscreen_pipeline(
            device,
            "glass-refract",
            &composite_bgl,
            &glass_mod,
            "fs_main",
            format,
            sample_count,
            None,
            true,
        );

        let sdf_quad = build_stencil_pair(
            device,
            "sdf-quad",
            &[Some(&global_grad_bgl)],
            &sdf_quad_mod,
            &[sdf_quad_layout()],
            format,
            sample_count,
        );
        let analytic_shadow = build_stencil_pair(
            device,
            "analytic-shadow",
            &[Some(&global_bgl)],
            &shadow_mod,
            &[shadow_layout()],
            format,
            sample_count,
        );
        let atlas_sprite = build_stencil_pair(
            device,
            "atlas-sprite",
            &[Some(&global_bgl), Some(&atlas_bgl)],
            &sprite_mod,
            &[sprite_layout()],
            format,
            sample_count,
        );
        let image_quad = build_stencil_pair(
            device,
            "image-quad",
            &[Some(&global_bgl), Some(&image_bgl)],
            &image_mod,
            &[],
            format,
            sample_count,
        );
        let crisp_line = build_stencil_pair(
            device,
            "crisp-line",
            &[Some(&global_bgl)],
            &line_mod,
            &[line_layout()],
            format,
            sample_count,
        );
        let vector_path = build_stencil_pair(
            device,
            "vector-path",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            &[path_vertex_layout()],
            format,
            sample_count,
        );
        let stencil_push = build_stencil_mask_pipeline(
            device,
            "stencil-push",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            format,
            sample_count,
            wgpu::StencilOperation::IncrementClamp,
        );
        let stencil_pop = build_stencil_mask_pipeline(
            device,
            "stencil-pop",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            format,
            sample_count,
            wgpu::StencilOperation::DecrementClamp,
        );
        let mesh_gradient = build_stencil_pair(
            device,
            "mesh-gradient",
            &[Some(&global_bgl), Some(&uniform_bgl)],
            &mesh_mod,
            &[mesh_vertex_layout()],
            format,
            sample_count,
        );
        let turbulence = build_stencil_pair(
            device,
            "turbulence",
            &[Some(&global_bgl), Some(&uniform_bgl)],
            &turb_mod,
            &[],
            format,
            sample_count,
        );

        let composite_replace = build_fullscreen_pipeline(
            device,
            "composite-replace",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            1,
            None,
            false,
        );
        let composite_replace_target = build_fullscreen_pipeline(
            device,
            "composite-replace-target",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            None,
            true,
        );
        let composite_over = build_fullscreen_pipeline(
            device,
            "composite-over",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(PREMULTIPLIED_SRGB_BLEND),
            true,
        );
        // Fixed-function Premultiplied sRGB Screen: src + (1 - src) * dst
        let screen_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_screen = build_fullscreen_pipeline(
            device,
            "composite-screen",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(screen_blend),
            true,
        );
        // Fixed-function Premultiplied sRGB Multiply (exact when backdrop alpha == 1):
        // dst * src + (1 - src.a) * dst
        let multiply_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_multiply = build_fullscreen_pipeline(
            device,
            "composite-multiply",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(multiply_blend),
            true,
        );
        // Fixed-function additive Plus/Add blend
        let plus_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_plus = build_fullscreen_pipeline(
            device,
            "composite-plus",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(plus_blend),
            true,
        );
        let kawase_down = build_fullscreen_pipeline(
            device,
            "kawase-down",
            &kawase_bgl,
            &kawase_mod,
            "fs_down",
            format,
            1,
            None,
            false,
        );
        let kawase_up = build_fullscreen_pipeline(
            device,
            "kawase-up",
            &kawase_bgl,
            &kawase_mod,
            "fs_up",
            format,
            1,
            None,
            false,
        );

        Self {
            format,
            sample_count,
            global_bgl,
            global_grad_bgl,
            atlas_bgl,
            image_bgl,
            uniform_bgl,
            composite_bgl,
            kawase_bgl,
            sdf_quad,
            analytic_shadow,
            atlas_sprite,
            image_quad,
            crisp_line,
            vector_path,
            stencil_push,
            stencil_pop,
            mesh_gradient,
            turbulence,
            composite_replace,
            composite_replace_target,
            composite_over,
            composite_screen,
            composite_multiply,
            composite_plus,
            kawase_down,
            kawase_up,
            glass_refract,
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
