use super::skin::PALETTE_BYTES;
use super::{wgpu, DEPTH, INSTANCE_BYTES, VERTEX_BYTES};
use std::num::NonZeroU64;

/// Cached WGSL shader modules compiled once per device so creating format/mode
/// pipeline variants avoids re-parsing the same WGSL source repeatedly.
pub(super) struct ShaderModules {
    vert: Option<wgpu::ShaderModule>,
    main: Option<wgpu::ShaderModule>,
    lite: Option<wgpu::ShaderModule>,
    clay: Option<wgpu::ShaderModule>,
    optical: Option<wgpu::ShaderModule>,
    shadow: Option<wgpu::ShaderModule>,
    skybox: Option<wgpu::ShaderModule>,
}

impl ShaderModules {
    pub(super) fn new(_device: &wgpu::Device) -> Self {
        Self {
            vert: None,
            main: None,
            lite: None,
            clay: None,
            optical: None,
            shadow: None,
            skybox: None,
        }
    }

    fn ensure_vert(&mut self, device: &wgpu::Device) {
        self.vert.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-vert"),
                source: wgpu::ShaderSource::Wgsl(
                    include_str!("../shaders/viewport3d_vert.wgsl").into(),
                ),
            })
        });
    }

    fn ensure_shadow(&mut self, device: &wgpu::Device) {
        self.shadow.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-shadow"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/shadow3d.wgsl").into()),
            })
        });
    }

    fn ensure_skybox(&mut self, device: &wgpu::Device) {
        self.skybox.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-skybox"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/skybox3d.wgsl").into()),
            })
        });
    }

    fn ensure_main(&mut self, device: &wgpu::Device) {
        self.main.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-shader"),
                source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/viewport3d.wgsl").into()),
            })
        });
    }

    fn ensure_lite(&mut self, device: &wgpu::Device) {
        self.lite.get_or_insert_with(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("jian-3d-lite"),
                source: wgpu::ShaderSource::Wgsl(
                    include_str!("../shaders/viewport3d_lite.wgsl").into(),
                ),
            })
        });
    }

    fn ensure_fragment(&mut self, device: &wgpu::Device, mode: FragmentMode) {
        match mode {
            FragmentMode::Color => self.ensure_main(device),
            FragmentMode::Clay => {
                self.clay.get_or_insert_with(|| {
                    device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("jian-3d-clay"),
                        source: wgpu::ShaderSource::Wgsl(
                            include_str!("../shaders/clay3d.wgsl").into(),
                        ),
                    })
                });
            }
            FragmentMode::Optical => {
                self.optical.get_or_insert_with(|| {
                    device.create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("jian-3d-optics"),
                        source: wgpu::ShaderSource::Wgsl(
                            include_str!("../shaders/optics3d.wgsl").into(),
                        ),
                    })
                });
            }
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

pub(super) struct ColorLayoutBundle {
    pub(super) pipeline_layout: wgpu::PipelineLayout,
    pub(super) view_bgl: wgpu::BindGroupLayout,
    pub(super) mat_bgl: wgpu::BindGroupLayout,
}

// Color pipelines share an explicit layout so switching opaque/cutout/blend/
// lite modes never invalidates camera, instance-data, or material bind groups.
pub(super) fn color_layout(device: &wgpu::Device, rig: bool) -> ColorLayoutBundle {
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
    // Non-filterable Rgba32Float instance material table (native on WebGL2 via texelFetch).
    entries.push(slot(
        4,
        Stages::FRAGMENT,
        tex(wgpu::TextureSampleType::Float { filterable: false }),
    ));
    let view_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-view"),
        entries: &entries,
    });
    let rgba = tex(wgpu::TextureSampleType::Float { filterable: true });
    let mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-images"),
        entries: &[
            slot(0, Stages::FRAGMENT, rgba),
            slot(1, Stages::FRAGMENT, B::Sampler(Sampler::Filtering)),
            slot(2, Stages::FRAGMENT, rgba),
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jian-3d-color"),
        bind_group_layouts: &[Some(&view_bgl), Some(&mat_bgl)],
        immediate_size: 0,
    });
    ColorLayoutBundle {
        pipeline_layout,
        view_bgl,
        mat_bgl,
    }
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
    lite: bool,
    mode: FragmentMode,
) -> wgpu::RenderPipeline {
    // Pack occlusion with the normal to keep locations 14 and 15 for skinning.
    const VERTEX: &[wgpu::VertexAttribute] =
        &wgpu::vertex_attr_array![0 => Float32x3, 6 => Float32x2, 7 => Float32x4, 13 => Unorm8x4];
    // 64-byte instance row: affine 3x4 transform + capture params + u32 inst_id (+ 4B pad).
    const INSTANCE: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        1 => Float32x4,
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x2,
        5 => Uint32,
    ];
    const RIG: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![14 => Uint8x4, 15 => Float32x4];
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
    if !depth && !lite {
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
    let entry = match (depth, rig, lite) {
        (true, true, _) => "vs_shadow_skin",
        (true, false, _) => "vs_shadow",
        (false, true, true) => "vs_skin_lite",
        (false, true, false) => "vs_skin",
        (false, false, true) => "vs_lite",
        (false, false, false) => "vs_main",
    };
    let frag_entry = if lite { "fs_lite" } else { "fs_main" };
    let use_lite = !depth && lite;
    if depth {
        shaders.ensure_shadow(device);
    } else if use_lite {
        shaders.ensure_lite(device);
    } else {
        shaders.ensure_vert(device);
        shaders.ensure_fragment(device, mode);
    }
    let vertex_module = if depth {
        shaders.shadow.as_ref().expect("shadow shader")
    } else if use_lite {
        shaders.lite.as_ref().expect("lite shader")
    } else {
        shaders.vert.as_ref().expect("vert shader")
    };
    let fragment_module = if depth {
        shaders.shadow.as_ref().expect("shadow shader")
    } else if use_lite {
        shaders.lite.as_ref().expect("lite shader")
    } else {
        match mode {
            FragmentMode::Color => shaders.main.as_ref().expect("main shader"),
            FragmentMode::Clay => shaders.clay.as_ref().expect("clay shader"),
            FragmentMode::Optical => shaders.optical.as_ref().expect("optical shader"),
        }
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
            entry_point: Some(frag_entry),
            // Specialize away discard on opaque draws so TBDR HSR and Early-Z
            // stay active per material even when other objects in the scene use cutoff.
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
            bias: if depth {
                wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.85,
                    clamp: 0.0,
                }
            } else {
                Default::default()
            },
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// Lazy rigid color pipelines indexed by `[lite][blend][cutout]`.
#[derive(Default)]
pub(super) struct SurfacePipelines {
    pub(super) optical: OpticalPipelines,
    pub(super) rig: Option<super::skin::Pipelines>,
    skybox: Option<wgpu::RenderPipeline>,
    variants: [[[Option<wgpu::RenderPipeline>; 2]; 2]; 2],
}

impl SurfacePipelines {
    pub(super) fn prepare_skybox(
        &mut self,
        device: &wgpu::Device,
        shaders: &mut ShaderModules,
        color_format: wgpu::TextureFormat,
        samples: u32,
        view_bgl: &wgpu::BindGroupLayout,
    ) {
        self.skybox.get_or_insert_with(|| {
            shaders.ensure_skybox(device);
            let module = shaders.skybox.as_ref().expect("skybox shader");
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("jian-3d-skybox-layout"),
                bind_group_layouts: &[Some(view_bgl)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("jian-3d-skybox-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_sky"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_sky"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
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
        });
    }

    pub(super) fn skybox(&self) -> Option<&wgpu::RenderPipeline> {
        self.skybox.as_ref()
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_variant(
        &mut self,
        device: &wgpu::Device,
        shaders: &mut ShaderModules,
        color_format: wgpu::TextureFormat,
        samples: u32,
        layout: &wgpu::PipelineLayout,
        clay: bool,
        lite: bool,
        blend: bool,
        cutout: bool,
    ) {
        let use_lite = lite && !clay;
        let cutout_key = usize::from(blend || cutout);
        self.variants[usize::from(use_lite)][usize::from(blend)][cutout_key].get_or_insert_with(
            || {
                create_pipeline(
                    device,
                    shaders,
                    color_format,
                    samples,
                    Some(layout),
                    false,
                    blend,
                    !blend && !cutout,
                    false,
                    use_lite,
                    FragmentMode::for_scene(clay),
                )
            },
        );
    }

    pub(super) fn get(&self, lite: bool, blend: bool, cutout: bool) -> &wgpu::RenderPipeline {
        let cutout_key = usize::from(blend || cutout);
        self.variants[usize::from(lite)][usize::from(blend)][cutout_key]
            .as_ref()
            .expect("rigid 3D color pipeline prepared")
    }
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
                false,
                FragmentMode::Optical,
            )
        });
    }

    pub(super) fn get(&self, skin: bool, blend: bool) -> &wgpu::RenderPipeline {
        self.variants[usize::from(skin)][usize::from(blend)]
            .as_ref()
            .expect("optics prepared")
    }
}
