//! `CustomShaderPass` — compiled cache and execution for built-in `turbulence`
//! WGSL, native custom WGSL shaders, and legacy SkSL shaders routed through
//! `sksl_compat` and the `naga` static safety guard, with graceful `fallback`
//! solid fill on failure or per-frame node budget overflow (`<= 16` nodes/frame).

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use bytemuck::{Pod, Zeroable};
use jian_gpu::{wgpu, PREMULTIPLIED_SRGB_BLEND};

use crate::error::RenderError;
use crate::shader_guard::{
    compile_legacy_sksl_to_wgsl, validate_and_audit_wgsl, MAX_SHADER_NODES_PER_FRAME,
};
use crate::sksl_compat::SkslUniformSlot;
use crate::types::{CustomShaderSource, ShaderUniformBinding};

/// Shared vertex shader for custom fragment shaders (native WGSL & legacy SkSL).
const CUSTOM_QUAD_VERTEX_WGSL: &str = r#"
struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

struct ShaderFrameUniform {
    bounds: vec4<f32>,
    radii: vec4<f32>,
    info: vec4<f32>,
    ids: vec4<u32>,
    user: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

@group(1) @binding(0) var<uniform> u_frame: ShaderFrameUniform;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOutput {
    var q = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        q.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        q.y = 1.0;
    }
    let local = q * u_frame.bounds.zw;
    let world_local = u_frame.bounds.xy + local;
    let row = i32(u_frame.ids.x);
    let m0 = textureLoad(t_transforms, vec2<i32>(0 + (row % 512) * 2, row / 512), 0);
    let m1 = textureLoad(t_transforms, vec2<i32>(1 + (row % 512) * 2, row / 512), 0);
    let screen_pos = vec2<f32>(
        m0.x * world_local.x + m0.z * world_local.y + m1.x,
        m0.y * world_local.x + m0.w * world_local.y + m1.y
    );
    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.screen_pos = screen_pos;
    return out;
}
"#;

/// Uniform payload matching `ShaderFrameUniform` in both custom WGSL and SkSL shaders.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CustomShaderUniform {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub meta: [f32; 4],
    pub ids: [u32; 4],
    pub user: [[f32; 4]; 16],
}

/// Uniform payload matching `TurbulenceUniform` in `shaders/turbulence.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct TurbulenceUniform {
    pub bounds: [f32; 4],
    pub radii: [f32; 4],
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub params: [f32; 4],
    pub meta: [u32; 4],
}

/// Cached compiled custom shader pipeline (or cached failure).
pub struct CompiledCustomShader {
    pub pipeline: wgpu::RenderPipeline,
    pub uniform_slots: Vec<SkslUniformSlot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ShaderCacheKey {
    source_hash: u64,
    format: wgpu::TextureFormat,
    sample_count: u32,
    stencil_test: bool,
}

/// Cache of compiled & safety-audited custom shaders + per-frame node budget tracker.
pub struct CustomShaderCache {
    vertex_module: wgpu::ShaderModule,
    frame_bgl: wgpu::BindGroupLayout,
    entries: HashMap<ShaderCacheKey, Option<CompiledCustomShader>>,
    frame_nodes_used: usize,
    compile_attempts: u64,
    rejected_count: u64,
}

impl CustomShaderCache {
    pub fn new(device: &wgpu::Device) -> Self {
        let vertex_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("jian-custom-shader-vs"),
            source: wgpu::ShaderSource::Wgsl(CUSTOM_QUAD_VERTEX_WGSL.into()),
        });
        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("jian-custom-shader-frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        Self {
            vertex_module,
            frame_bgl,
            entries: HashMap::new(),
            frame_nodes_used: 0,
            compile_attempts: 0,
            rejected_count: 0,
        }
    }

    pub fn frame_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.frame_bgl
    }

    pub fn begin_frame(&mut self) {
        self.frame_nodes_used = 0;
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn compile_attempts(&self) -> u64 {
        self.compile_attempts
    }

    pub fn rejected_count(&self) -> u64 {
        self.rejected_count
    }

    /// Consume one custom shader slot from the `<= 16` per-frame budget.
    pub fn try_consume_frame_budget(&mut self) -> bool {
        if self.frame_nodes_used >= MAX_SHADER_NODES_PER_FRAME {
            return false;
        }
        self.frame_nodes_used += 1;
        true
    }

    /// Compile (once) and fetch a custom WGSL or legacy SkSL pipeline.
    /// Returns `None` if safety guard or compilation fails (caller draws `fallback`).
    pub fn get_or_compile(
        &mut self,
        device: &wgpu::Device,
        global_bgl: &wgpu::BindGroupLayout,
        source: &CustomShaderSource,
        format: wgpu::TextureFormat,
        sample_count: u32,
        stencil_test: bool,
    ) -> Option<&CompiledCustomShader> {
        let key = ShaderCacheKey {
            source_hash: hash_shader_source(source),
            format,
            sample_count,
            stencil_test,
        };
        if !self.entries.contains_key(&key) {
            self.compile_attempts += 1;
            let compiled = self
                .compile_inner(
                    device,
                    global_bgl,
                    source,
                    format,
                    sample_count,
                    stencil_test,
                )
                .ok();
            if compiled.is_none() {
                self.rejected_count += 1;
            }
            self.entries.insert(key, compiled);
        }
        self.entries.get(&key).and_then(|v| v.as_ref())
    }

    fn compile_inner(
        &self,
        device: &wgpu::Device,
        global_bgl: &wgpu::BindGroupLayout,
        source: &CustomShaderSource,
        format: wgpu::TextureFormat,
        sample_count: u32,
        stencil_test: bool,
    ) -> Result<CompiledCustomShader, RenderError> {
        let (frag_wgsl, frag_entry, uniform_slots) = match source {
            CustomShaderSource::Wgsl(wgsl) => {
                let (module, _) = validate_and_audit_wgsl(wgsl)?;
                let entry = module
                    .entry_points
                    .iter()
                    .find(|ep| ep.stage == naga::ShaderStage::Fragment)
                    .map(|ep| ep.name.clone())
                    .ok_or_else(|| {
                        RenderError::ShaderCompile("WGSL shader has no fragment entry point".into())
                    })?;
                (wgsl.clone(), entry, Vec::new())
            }
            CustomShaderSource::LegacySksl(sksl) => {
                let (wgsl, slots, _) = compile_legacy_sksl_to_wgsl(sksl)?;
                (wgsl, "main".to_string(), slots)
            }
            CustomShaderSource::PresetTurbulence => {
                return Err(RenderError::ShaderCompile(
                    "PresetTurbulence uses dedicated turbulence pipeline".into(),
                ));
            }
        };

        let frag_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("jian-custom-shader-fs"),
            source: wgpu::ShaderSource::Wgsl(frag_wgsl.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("jian-custom-shader-layout"),
            bind_group_layouts: &[Some(global_bgl), Some(&self.frame_bgl)],
            immediate_size: 0,
        });

        let depth_stencil = make_stencil_state(stencil_test);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("jian-custom-shader-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.vertex_module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &frag_module,
                entry_point: Some(&frag_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(PREMULTIPLIED_SRGB_BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_stencil),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        Ok(CompiledCustomShader {
            pipeline,
            uniform_slots,
        })
    }
}

/// Pack named `ShaderUniformBinding`s into the 16-slot `vec4<f32>` user array.
pub fn pack_user_uniforms(
    slots: &[SkslUniformSlot],
    bindings: &[ShaderUniformBinding],
) -> [[f32; 4]; 16] {
    let mut out = [[0.0f32; 4]; 16];
    if !slots.is_empty() {
        for slot in slots {
            if slot.slot_index >= 16 {
                continue;
            }
            if let Some(binding) = bindings.iter().find(|b| b.name == slot.name) {
                for (i, v) in binding.values.iter().take(4).enumerate() {
                    out[slot.slot_index][i] = *v;
                }
            }
        }
    } else {
        for (idx, binding) in bindings.iter().take(16).enumerate() {
            for (i, v) in binding.values.iter().take(4).enumerate() {
                out[idx][i] = *v;
            }
        }
    }
    out
}

/// Build stencil test state shared by all render pipelines.
pub fn make_stencil_state(stencil_test: bool) -> wgpu::DepthStencilState {
    let face = if stencil_test {
        wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::Equal,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: wgpu::StencilOperation::Keep,
        }
    } else {
        wgpu::StencilFaceState::IGNORE
    };
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
        stencil: wgpu::StencilState {
            front: face,
            back: face,
            read_mask: 0xff,
            write_mask: 0x00,
        },
        bias: wgpu::DepthBiasState::default(),
    }
}

fn hash_shader_source(source: &CustomShaderSource) -> u64 {
    let mut h = DefaultHasher::new();
    match source {
        CustomShaderSource::PresetTurbulence => 0u8.hash(&mut h),
        CustomShaderSource::Wgsl(s) => {
            1u8.hash(&mut h);
            s.hash(&mut h);
        }
        CustomShaderSource::LegacySksl(s) => {
            2u8.hash(&mut h);
            s.hash(&mut h);
        }
    }
    h.finish()
}
