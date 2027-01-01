//! Per-viewport GPU target state: optional offscreen color/depth target,
//! camera uniform buffer, shadow map attachment, instance buffer, and pose pool.

use super::{skin, INSTANCE_BYTES};
use crate::{GpuImageCache, RenderError};
use jian_gpu::{wgpu, GpuContext, OffscreenTarget};

pub(super) struct Target {
    pub(super) size: (u32, u32),
    pub(super) frame: Option<OffscreenTarget>,
    pub(super) camera: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) instances: wgpu::Buffer,
    pub(super) shadow_view: wgpu::TextureView,
    pub(super) sampler: wgpu::Sampler,
    pub(super) poses: skin::PosePool,
    pub(super) shadow_bind: Option<wgpu::BindGroup>,
}

pub(super) fn key(slot: usize) -> String {
    format!("jian:viewport3d:{slot}")
}

pub(super) fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("jian-3d-instances"),
        size: INSTANCE_BYTES * count.max(1) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Target {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        cache: Option<&mut GpuImageCache>,
        slot: usize,
        size: (u32, u32),
        count: usize,
        depth: Option<&wgpu::RenderPipeline>,
        allocate_frame: bool,
    ) -> Result<Self, RenderError> {
        let (width, height) = size;
        let device = ctx.device();
        let frame = if allocate_frame {
            let offscreen = OffscreenTarget::new(ctx, width, height)?;
            if let Some(cache) = cache {
                cache.insert_external(
                    key(slot),
                    offscreen.color_texture().clone(),
                    offscreen.color_view().clone(),
                    width,
                    height,
                );
            }
            Some(offscreen)
        } else {
            None
        };
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("jian-3d-camera"),
            size: 12 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let edge = if depth.is_some() {
            device.limits().max_texture_dimension_2d.min(2048)
        } else {
            1
        };
        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-shadow-depth"),
                size: wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth24Plus,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_bind = depth.map(|pipe| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("jian-sun"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                }],
            })
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-3d-camera"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Ok(Self {
            size,
            frame,
            camera,
            bind_group,
            shadow_bind,
            shadow_view,
            sampler,
            poses: skin::PosePool::default(),
            instances: instance_buffer(device, count),
        })
    }

    /// Lazily allocate and register an offscreen color/depth target when a slot
    /// transitions from direct root rendering back to offscreen compositing,
    /// avoiding rebuilding the shadow map, pose pool, camera, and instance buffers.
    pub(super) fn ensure_frame(
        &mut self,
        ctx: &GpuContext,
        cache: Option<&mut GpuImageCache>,
        slot: usize,
    ) -> Result<(), RenderError> {
        if self.frame.is_some() {
            return Ok(());
        }
        let (width, height) = self.size;
        let offscreen = OffscreenTarget::new(ctx, width, height)?;
        if let Some(cache) = cache {
            cache.insert_external(
                key(slot),
                offscreen.color_texture().clone(),
                offscreen.color_view().clone(),
                width,
                height,
            );
        }
        self.frame = Some(offscreen);
        Ok(())
    }
}
