use super::skin::PALETTE_BYTES;
use super::{wgpu, DEPTH, INSTANCE_BYTES, VERTEX_BYTES};
use std::num::NonZeroU64;

/// Cached WGSL shader modules compiled once per device so creating format/mode
/// pipeline variants avoids re-parsing the same WGSL source repeatedly.
pub(super) struct ShaderModules {
    main: wgpu::ShaderModule,
    clay: Option<wgpu::ShaderModule>,
    optical: Option<wgpu::ShaderModule>,
}

impl ShaderModules {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        Self {
            main: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-shader"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/viewport3d.wgsl").into()),
            }),
            clay: None,
            optical: None,
        }
    }

    pub(super) fn main(&self) -> &wgpu::ShaderModule {
        &self.main
    }

    pub(super) fn fragment(
        &mut self,
        device: &wgpu::Device,
        mode: FragmentMode,
    ) -> &wgpu::ShaderModule {
        match mode {
            FragmentMode::Color => &self.main,
            FragmentMode::Clay => self.clay.get_or_insert_with(|| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("jian-3d-clay"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/clay3d.wgsl").into()),
                })
            }),
            FragmentMode::Optical => self.optical.get_or_insert_with(|| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("jian-3d-optics"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!("../shaders/optics3d.wgsl").into(),
                    ),
                })
            }),
        }
    }
}

pub(super) fn shadow_layout(device: &wgpu::Device, rig: bool) -> wgpu::PipelineLayout {
    use wgpu::{BindingType as B, ShaderStages as Stages};
    let mut entries = vec![wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: Stages::VERTEX,
        ty: B::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }];
    if rig {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: Stages::VERTEX,
            ty: B::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: NonZeroU64::new(PALETTE_BYTES),
            },
            count: None,
        });
    }
    let camera = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-shadow-view"),
        entries: &entries,
    });
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jian-3d-shadow"),
        bind_group_layouts: &[Some(&camera)],
        immediate_size: 0,
    })
}

// The two color pipelines share an explicit layout so switching depth writes
// off for translucent surfaces never invalidates the camera or material groups.
pub(super) fn color_layout(device: &wgpu::Device, rig: bool) -> wgpu::PipelineLayout {
    use wgpu::{BindingType as B, SamplerBindingType as Sampler, ShaderStages as Stages};
    let slot = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let tex = |sample_type| B::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let mut entries = vec![
        slot(
            0,
            Stages::VERTEX_FRAGMENT,
            B::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        slot(1, Stages::FRAGMENT, tex(wgpu::TextureSampleType::Depth)),
        slot(2, Stages::FRAGMENT, B::Sampler(Sampler::Comparison)),
    ];
    if rig {
        entries.push(slot(
            3,
            Stages::VERTEX,
            B::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: NonZeroU64::new(PALETTE_BYTES),
            },
        ));
    }
    let camera = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-view"),
        entries: &entries,
    });
    let rgba = tex(wgpu::TextureSampleType::Float { filterable: true });
    let images = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-images"),
        entries: &[
            slot(0, Stages::FRAGMENT, rgba),
            slot(1, Stages::FRAGMENT, B::Sampler(Sampler::Filtering)),
            slot(2, Stages::FRAGMENT, rgba),
        ],
    });
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jian-3d-color"),
        bind_group_layouts: &[Some(&camera), Some(&images)],
        immediate_size: 0,
    })
}

#[derive(Clone, Copy)]
pub(super) enum FragmentMode {
    Color,
    Clay,
    Optical,
}

impl FragmentMode {
    pub(super) fn for_scene(clay: bool) -> Self {
        if clay {
            Self::Clay
        } else {
            Self::Color
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn create_pipeline(
    device: &wgpu::Device,
    shaders: &mut ShaderModules,
    color_format: wgpu::TextureFormat,
    samples: u32,
    layout: Option<&wgpu::PipelineLayout>,
    depth: bool,
    blend: bool,
    opaque: bool,
    rig: bool,
    mode: FragmentMode,
) -> wgpu::RenderPipeline {
    // Pack occlusion with the normal to keep locations 14 and 15 for skinning.
    const VERTEX: &[wgpu::VertexAttribute] =
        &wgpu::vertex_attr_array![0 => Float32x3,6 => Float32x2,7 => Float32x4,13 => Unorm8x4];
    const INSTANCE: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,9=>Float32x4,11=>Float32x4,12=>Float32x3];
    const RIG: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![14=>Uint8x4,15=>Float32x4];
    let mut buffers = vec![
        wgpu::VertexBufferLayout {
            array_stride: VERTEX_BYTES,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: VERTEX,
        },
        wgpu::VertexBufferLayout {
            array_stride: INSTANCE_BYTES,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: INSTANCE,
        },
    ];
    if !depth {
        const FIRST: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![8 => Unorm8x4];
        const SECOND: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![10 => Unorm8x4];
        for attributes in [FIRST, SECOND] {
            buffers.push(wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes,
            });
        }
    }
    if rig {
        buffers.push(wgpu::VertexBufferLayout {
            array_stride: 20,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: RIG,
        });
    }
    let entry = match (depth, rig) {
        (true, true) => "vs_shadow_skin",
        (true, false) => "vs_shadow",
        (false, true) => "vs_skin",
        (false, false) => "vs_main",
    };
    // Ensure fragment shader module is compiled before taking immutable borrows.
    if !depth {
        let _ = shaders.fragment(device, mode);
    }
    let vertex_module = shaders.main();
    let fragment_module = match mode {
        FragmentMode::Color => &shaders.main,
        FragmentMode::Clay => shaders.clay.as_ref().expect("clay shader"),
        FragmentMode::Optical => shaders.optical.as_ref().expect("optical shader"),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("jian-3d-pipeline"),
        layout,
        vertex: wgpu::VertexState {
            module: vertex_module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: (!depth).then_some(wgpu::FragmentState {
            module: fragment_module,
            entry_point: Some("fs_main"),
            // Specialize away discard on opaque draws. Alpha-tested or blended
            // textures still use the full shader.
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: if opaque { &[("alpha_test", 0.0)] } else { &[] },
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: if depth {
                wgpu::TextureFormat::Depth24Plus
            } else {
                DEPTH
            },
            depth_write_enabled: Some(!blend),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

// Lazy per-mode color pipelines. Both modes use a single depth pipeline
// so cached shadow bind groups remain compatible between viewport toggles.
#[derive(Default)]
pub(super) struct SurfacePipelines {
    pub(super) optical: OpticalPipelines,
    pub(super) opaque_pipe: Option<wgpu::RenderPipeline>,
    pub(super) pipeline: Option<wgpu::RenderPipeline>,
    pub(super) rig: Option<super::skin::Pipelines>,
    pub(super) blend_pipeline: Option<wgpu::RenderPipeline>,
}

/// Created only when at least one instance selects a specialty finish.
/// Keep ordinary and skinned layouts separate for each depth-write mode.
#[derive(Default)]
pub(super) struct OpticalPipelines {
    variants: [[Option<wgpu::RenderPipeline>; 2]; 2],
}

impl OpticalPipelines {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_variant(
        &mut self,
        device: &wgpu::Device,
        shaders: &mut ShaderModules,
        color_format: wgpu::TextureFormat,
        samples: u32,
        layout: &wgpu::PipelineLayout,
        rig: Option<&super::skin::Pipelines>,
        skin: bool,
        blend: bool,
    ) {
        self.variants[usize::from(skin)][usize::from(blend)].get_or_insert_with(|| {
            let active = if skin {
                &rig.expect("active rig").layout
            } else {
                layout
            };
            create_pipeline(
                device,
                shaders,
                color_format,
                samples,
                Some(active),
                false,
                blend,
                false,
                skin,
                FragmentMode::Optical,
            )
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        shaders: &mut ShaderModules,
        color_format: wgpu::TextureFormat,
        samples: u32,
        layout: &wgpu::PipelineLayout,
        rig: Option<&super::skin::Pipelines>,
        batches: &[super::ColorBatch],
    ) {
        for batch in batches.iter().filter(|batch| batch.optical) {
            self.prepare_variant(
                device,
                shaders,
                color_format,
                samples,
                layout,
                rig,
                batch.pose.is_some(),
                batch.blend,
            );
        }
    }

    pub(super) fn get(&self, skin: bool, blend: bool) -> &wgpu::RenderPipeline {
        self.variants[usize::from(skin)][usize::from(blend)]
            .as_ref()
            .expect("optics prepared")
    }
}
