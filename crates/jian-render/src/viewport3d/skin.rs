//! Per-geometry skin attributes and a shared dynamic-offset joint uniform buffer.
//! Poses may differ between instances of the same mesh and between viewports in one submit.
use super::pipeline::{shadow_layout, FragmentMode, ShaderModules};
use super::{color_layout, create_pipeline, Target, COLOR};
use crate::RenderError;
use jian_gpu::{
    wgpu::{self, util::DeviceExt},
    GpuContext,
};
use jian_widgets::scene3d::{Mat4, VertexWeights};
use std::num::NonZeroU64;

pub(super) const PALETTE_BYTES: u64 = 256 * 64;

pub(super) fn pack_weight(w: &VertexWeights) -> [u32; 5] {
    let mut row = [0; 5];
    row[0] = u32::from_ne_bytes(w.ids);
    let sum = w.weights.iter().sum::<f32>();
    for (v, weight) in row[1..].iter_mut().zip(w.weights) {
        *v = (weight / sum).to_bits();
    }
    row
}

pub(super) fn attributes(device: &wgpu::Device, weights: &[VertexWeights]) -> wgpu::Buffer {
    let packed: Vec<[u32; 5]> = weights.iter().map(pack_weight).collect();
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("jian-skin-weights"),
        contents: bytemuck::cast_slice(&packed),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

pub(super) struct Pipelines {
    pub(super) layout: wgpu::PipelineLayout,
    pub(super) solid: wgpu::RenderPipeline,
    pub(super) blend: wgpu::RenderPipeline,
    pub(super) shadow: wgpu::RenderPipeline,
}
impl Pipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        shaders: &mut ShaderModules,
        color_format: wgpu::TextureFormat,
        samples: u32,
        clay: bool,
        depth: &mut Option<wgpu::RenderPipeline>,
    ) -> Self {
        let layout = color_layout(device, true);
        let mode = FragmentMode::for_scene(clay);
        Self {
            solid: create_pipeline(
                device,
                shaders,
                color_format,
                samples,
                Some(&layout),
                false,
                false,
                false,
                true,
                mode,
            ),
            blend: create_pipeline(
                device,
                shaders,
                color_format,
                samples,
                Some(&layout),
                false,
                true,
                false,
                true,
                mode,
            ),
            shadow: depth
                .get_or_insert_with(|| {
                    let s_layout = shadow_layout(device, true);
                    create_pipeline(
                        device,
                        shaders,
                        COLOR,
                        1,
                        Some(&s_layout),
                        true,
                        false,
                        false,
                        true,
                        FragmentMode::Color,
                    )
                })
                .clone(),
            layout,
        }
    }
}

struct PoseGpu {
    uniform: wgpu::Buffer,
    capacity: u64,
    color: wgpu::BindGroup,
    shadow: wgpu::BindGroup,
}

#[derive(Default)]
pub(super) struct PosePool {
    gpu: Option<PoseGpu>,
    staging: Vec<u8>,
    offsets: Vec<u32>,
}

impl PosePool {
    pub(super) fn clear(&mut self) {
        self.offsets.clear();
    }

    pub(super) fn color_bind(&self) -> &wgpu::BindGroup {
        &self.gpu.as_ref().expect("active pose pool").color
    }

    pub(super) fn shadow_bind(&self) -> &wgpu::BindGroup {
        &self.gpu.as_ref().expect("active pose pool").shadow
    }

    pub(super) fn offset(&self, index: usize) -> u32 {
        self.offsets[index]
    }
}

fn create_pose_gpu(
    device: &wgpu::Device,
    camera_buf: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    pipes: &Pipelines,
    capacity: u64,
) -> PoseGpu {
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("jian-skin-palette-pool"),
        size: capacity,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let camera = wgpu::BindGroupEntry {
        binding: 0,
        resource: camera_buf.as_entire_binding(),
    };
    let bones = wgpu::BindGroupEntry {
        binding: 3,
        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &uniform,
            offset: 0,
            size: NonZeroU64::new(PALETTE_BYTES),
        }),
    };
    let shadow = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-skinned-shadow"),
        layout: &pipes.shadow.get_bind_group_layout(0),
        entries: &[camera.clone(), bones.clone()],
    });
    let color = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-skinned-color"),
        layout: &pipes.solid.get_bind_group_layout(0),
        entries: &[
            camera,
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            bones,
        ],
    });
    PoseGpu {
        uniform,
        capacity,
        color,
        shadow,
    }
}

impl Target {
    pub(super) fn update_poses(
        &mut self,
        ctx: &GpuContext,
        pipelines: &Pipelines,
        poses: &[&[Mat4]],
    ) -> Result<(), RenderError> {
        let device = ctx.device();
        let limits = device.limits();
        let align = limits.min_uniform_buffer_offset_alignment.max(16) as usize;
        let max_buf = limits.max_buffer_size;

        self.poses.offsets.clear();
        self.poses.staging.clear();
        let mut last_offset = 0u64;
        for (idx, matrices) in poses.iter().enumerate() {
            let offset = self.poses.staging.len() as u64;
            if offset > u32::MAX as u64 || offset + PALETTE_BYTES > max_buf {
                return Err(RenderError::GeometryTooLarge);
            }
            self.poses.offsets.push(offset as u32);
            last_offset = offset;
            for m in *matrices {
                self.poses
                    .staging
                    .extend_from_slice(bytemuck::cast_slice(&m.to_cols_array()));
            }
            if idx + 1 < poses.len() {
                let padded = self.poses.staging.len().div_ceil(align) * align;
                self.poses.staging.resize(padded, 0);
            }
        }
        let required = last_offset + PALETTE_BYTES;
        let need_alloc = self
            .poses
            .gpu
            .as_ref()
            .is_none_or(|g| g.capacity < required);
        if need_alloc {
            let capacity = required.next_power_of_two().min(max_buf).max(required);
            self.poses.gpu = Some(create_pose_gpu(
                device,
                &self.camera,
                &self.shadow_view,
                &self.sampler,
                pipelines,
                capacity,
            ));
        }
        if !self.poses.staging.is_empty() {
            let gpu = self.poses.gpu.as_ref().expect("pose pool allocated");
            ctx.queue()
                .write_buffer(&gpu.uniform, 0, &self.poses.staging);
        }
        Ok(())
    }
}
