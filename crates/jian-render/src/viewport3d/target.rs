//! Per-viewport GPU target state: optional offscreen color/depth target,
//! camera uniform buffer, shadow map attachment, instance buffer, per-instance
//! material data texture (`Rgba32Float`), and pose pool.

use super::{skin, INSTANCE_BYTES};
use crate::{GpuImageCache, RenderError};
use jian_gpu::{wgpu, GpuContext, OffscreenTarget};

/// Camera + lighting + skybox + 8 dynamic lights uniform buffer size (`53 * 16 = 848` bytes).
pub(super) const CAMERA_UNIFORM_BYTES: u64 = 53 * 16;

/// 4 `Rgba32Float` texels per color instance × 256 instances per 1024-texel row.
/// Width 1024 fits within WebGL2's 2048 `max_texture_dimension_2d` downlevel floor.
pub(super) const INST_TEX_WIDTH: u32 = 1024;
pub(super) const INST_PER_ROW: usize = 256;
pub(super) const INST_TEXELS: usize = 4;

pub(super) struct Target {
    pub(super) size: (u32, u32),
    pub(super) frame: Option<OffscreenTarget>,
    pub(super) camera: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) instances: wgpu::Buffer,
    pub(super) inst_data: wgpu::Texture,
    pub(super) inst_view: wgpu::TextureView,
    pub(super) inst_rows: u32,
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

fn create_inst_texture(device: &wgpu::Device, rows: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jian-3d-inst-data"),
        size: wgpu::Extent3d {
            width: INST_TEX_WIDTH,
            height: rows,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn create_camera_bind_group(
    device: &wgpu::Device,
    view_bgl: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    inst_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jian-3d-camera"),
        layout: view_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(inst_view),
            },
        ],
    })
}

impl Target {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        ctx: &GpuContext,
        view_bgl: &wgpu::BindGroupLayout,
        cache: Option<&mut GpuImageCache>,
        slot: usize,
        size: (u32, u32),
        count: usize,
        color_instances: usize,
        depth: Option<&wgpu::RenderPipeline>,
        allocate_frame: bool,
    ) -> Result<Self, RenderError> {
        let (width, height) = size;
        let device = ctx.device();
        let max_dim = device.limits().max_texture_dimension_2d;
        let needed_rows = color_instances.div_ceil(INST_PER_ROW).max(1) as u32;
        if needed_rows > max_dim {
            return Err(RenderError::GeometryTooLarge);
        }
        let inst_rows = needed_rows
            .next_power_of_two()
            .max(4)
            .min(max_dim)
            .max(needed_rows);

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
            size: CAMERA_UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let edge = if depth.is_some() {
            max_dim.min(2048)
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
        let (inst_data, inst_view) = create_inst_texture(device, inst_rows);
        let bind_group = create_camera_bind_group(
            device,
            view_bgl,
            &camera,
            &shadow_view,
            &sampler,
            &inst_view,
        );
        Ok(Self {
            size,
            frame,
            camera,
            bind_group,
            shadow_bind,
            shadow_view,
            sampler,
            inst_data,
            inst_view,
            inst_rows,
            poses: skin::PosePool::default(),
            instances: instance_buffer(device, count),
        })
    }

    /// Grow the per-instance `Rgba32Float` data texture if needed and refresh
    /// Group 0 bind groups referencing its view.
    pub(super) fn ensure_inst_capacity(
        &mut self,
        device: &wgpu::Device,
        view_bgl: &wgpu::BindGroupLayout,
        color_instances: usize,
    ) -> Result<(), RenderError> {
        let needed_rows = color_instances.div_ceil(INST_PER_ROW).max(1) as u32;
        if needed_rows <= self.inst_rows {
            return Ok(());
        }
        let max_dim = device.limits().max_texture_dimension_2d;
        if needed_rows > max_dim {
            return Err(RenderError::GeometryTooLarge);
        }
        let new_rows = needed_rows
            .next_power_of_two()
            .min(max_dim)
            .max(needed_rows);
        let (inst_data, inst_view) = create_inst_texture(device, new_rows);
        self.bind_group = create_camera_bind_group(
            device,
            view_bgl,
            &self.camera,
            &self.shadow_view,
            &self.sampler,
            &inst_view,
        );
        self.inst_data = inst_data;
        self.inst_view = inst_view;
        self.inst_rows = new_rows;
        self.poses.invalidate_gpu();
        Ok(())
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
