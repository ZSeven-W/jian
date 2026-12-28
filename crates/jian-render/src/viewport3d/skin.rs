//! Per-geometry skin attributes and per-draw joint uniforms. Poses may differ
//! between two instances of the same mesh and between viewports in one submit.
use super::pipeline::FragmentMode;
use super::{color_layout, create_pipeline, Target};
use jian_gpu::{
    wgpu::{self, util::DeviceExt},
    GpuContext,
};
use jian_widgets::scene3d::{Mat4, VertexWeights};

pub(super) fn attributes(device: &wgpu::Device, weights: &[VertexWeights]) -> wgpu::Buffer {
    let packed: Vec<[u32; 5]> = weights
        .iter()
        .map(|w| {
            let mut row = [0; 5];
            row[0] = u32::from_ne_bytes(w.ids);
            let sum = w.weights.iter().sum::<f32>();
            for (v, weight) in row[1..].iter_mut().zip(w.weights) {
                *v = (weight / sum).to_bits();
            }
            row
        })
        .collect();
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
        samples: u32,
        clay: bool,
        depth: &mut Option<wgpu::RenderPipeline>,
    ) -> Self {
        let layout = color_layout(device, true);
        let mode = FragmentMode::for_scene(clay);
        Self {
            solid: create_pipeline(device, samples, Some(&layout), false, false, true, mode),
            blend: create_pipeline(device, samples, Some(&layout), true, false, true, mode),
            shadow: depth
                .get_or_insert_with(|| {
                    create_pipeline(device, 1, None, false, false, true, FragmentMode::Color)
                })
                .clone(),
            layout,
        }
    }
}
pub(super) struct Pose {
    uniform: wgpu::Buffer,
    pub(super) color: wgpu::BindGroup,
    pub(super) shadow: wgpu::BindGroup,
}
impl Pose {
    fn new(device: &wgpu::Device, target: &Target, pipes: &Pipelines) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("jian-skin-palette"),
            size: 256 * 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = wgpu::BindGroupEntry {
            binding: 0,
            resource: target.camera.as_entire_binding(),
        };
        let bones = wgpu::BindGroupEntry {
            binding: 3,
            resource: uniform.as_entire_binding(),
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
                    resource: wgpu::BindingResource::TextureView(&target.shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&target.sampler),
                },
                bones,
            ],
        });
        Self {
            uniform,
            color,
            shadow,
        }
    }
}
impl Target {
    pub(super) fn update_poses(
        &mut self,
        ctx: &GpuContext,
        pipelines: &Pipelines,
        poses: &[&[Mat4]],
    ) {
        self.poses.truncate(poses.len());
        for (i, matrices) in poses.iter().enumerate() {
            if i == self.poses.len() {
                self.poses.push(Pose::new(ctx.device(), self, pipelines));
            }
            let bytes: Vec<_> = matrices.iter().map(|m| m.to_cols_array()).collect();
            ctx.queue()
                .write_buffer(&self.poses[i].uniform, 0, bytemuck::cast_slice(&bytes));
        }
    }
}
