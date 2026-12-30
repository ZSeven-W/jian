//! Persistent per-frame GPU vertex, index, and dynamic-uniform staging arenas
//! (`FrameBufferArena`) plus cached global bind groups.
//!
//! Eliminates per-draw `device.create_buffer_init` and `device.create_bind_group`
//! churn so 500+ node scenes render in a single upload with zero steady-state
//! GPU allocations.

#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

use std::num::NonZeroU64;
use std::sync::Arc;

use bytemuck::Pod;
use jian_gpu::wgpu;

use crate::atlas::GlyphAndIconAtlas;
use crate::gradient_atlas::GradientRampAtlas;
use crate::pipelines::DrawPipelines;
use crate::tables::{ClipScopeTable, TransformTable};

/// Dynamic uniform slot stride (aligned to 256 bytes, large enough for every
/// uniform struct including `CustomShaderUniform` at 320 bytes).
pub const UNIFORM_SLOT_SIZE: u64 = 512;

const INITIAL_VERTEX_BYTES: u64 = 512 * 1024;
const INITIAL_INDEX_BYTES: u64 = 128 * 1024;
const INITIAL_UNIFORM_BYTES: u64 = 512 * 1024;

/// Persistent grow-only GPU buffer paired with a reusable CPU staging vec.
struct GpuArena {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: Arc<wgpu::Buffer>,
    capacity: u64,
    staging: Vec<u8>,
    uploaded_end: usize,
    generation: u64,
}

impl GpuArena {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        init_cap: u64,
    ) -> Self {
        let capacity = init_cap.max(4096);
        let buffer = Arc::new(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        Self {
            label,
            usage,
            buffer,
            capacity,
            staging: Vec::with_capacity(capacity as usize),
            uploaded_end: 0,
            generation: 1,
        }
    }

    fn reset(&mut self) {
        self.staging.clear();
        self.uploaded_end = 0;
    }

    fn align_to(&mut self, align: usize) {
        let rem = self.staging.len() % align;
        if rem != 0 {
            self.staging.resize(self.staging.len() + (align - rem), 0);
        }
    }

    fn push_bytes(&mut self, bytes: &[u8], align: usize) -> (u64, u64) {
        self.align_to(align);
        let offset = self.staging.len() as u64;
        self.staging.extend_from_slice(bytes);
        (offset, bytes.len() as u64)
    }

    fn push_uniform_slot(&mut self, bytes: &[u8]) -> u32 {
        debug_assert!(bytes.len() as u64 <= UNIFORM_SLOT_SIZE);
        self.align_to(UNIFORM_SLOT_SIZE as usize);
        let offset = self.staging.len();
        self.staging.extend_from_slice(bytes);
        // Always pad to full UNIFORM_SLOT_SIZE so binding size == UNIFORM_SLOT_SIZE stays in bounds.
        let pad = (UNIFORM_SLOT_SIZE as usize) - bytes.len();
        self.staging.resize(self.staging.len() + pad, 0);
        offset as u32
    }

    /// Ensure the GPU buffer fits `staging.len()` and upload any pending bytes.
    /// Returns `true` if the backing `wgpu::Buffer` was reallocated.
    fn sync(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if self.staging.is_empty() {
            return false;
        }
        let needed = (self.staging.len() as u64).max(UNIFORM_SLOT_SIZE);
        if needed > self.capacity {
            let mut new_cap = self.capacity * 2;
            while new_cap < needed {
                new_cap *= 2;
            }
            self.buffer = Arc::new(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: new_cap,
                usage: self.usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            self.capacity = new_cap;
            self.generation += 1;
            // Upload full current staging to the new buffer.
            queue.write_buffer(&self.buffer, 0, &self.staging);
            self.uploaded_end = self.staging.len();
            return true;
        }
        if self.staging.len() > self.uploaded_end {
            queue.write_buffer(
                &self.buffer,
                self.uploaded_end as u64,
                &self.staging[self.uploaded_end..],
            );
            self.uploaded_end = self.staging.len();
        }
        false
    }

    fn buffer(&self) -> Arc<wgpu::Buffer> {
        Arc::clone(&self.buffer)
    }

    fn generation(&self) -> u64 {
        self.generation
    }
}

/// Persistent per-frame arenas for vertices/instances, indices, and uniforms.
pub struct FrameBufferArena {
    vertex: GpuArena,
    index: GpuArena,
    uniform: GpuArena,
}

impl FrameBufferArena {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            vertex: GpuArena::new(
                device,
                "jian-vertex-arena",
                wgpu::BufferUsages::VERTEX,
                INITIAL_VERTEX_BYTES,
            ),
            index: GpuArena::new(
                device,
                "jian-index-arena",
                wgpu::BufferUsages::INDEX,
                INITIAL_INDEX_BYTES,
            ),
            uniform: GpuArena::new(
                device,
                "jian-uniform-arena",
                wgpu::BufferUsages::UNIFORM,
                INITIAL_UNIFORM_BYTES,
            ),
        }
    }

    pub fn begin_frame(&mut self) {
        self.vertex.reset();
        self.index.reset();
        self.uniform.reset();
    }

    pub fn push_vertices<T: Pod>(&mut self, items: &[T]) -> (u64, u64) {
        self.vertex.push_bytes(bytemuck::cast_slice(items), 16)
    }

    pub fn push_indices(&mut self, indices: &[u32]) -> (u64, u64) {
        self.index.push_bytes(bytemuck::cast_slice(indices), 4)
    }

    pub fn push_uniform<T: Pod>(&mut self, value: &T) -> u32 {
        self.uniform.push_uniform_slot(bytemuck::bytes_of(value))
    }

    /// Upload all pending vertex, index, and uniform bytes. Returns `true` if
    /// the uniform arena buffer was reallocated (dynamic bind groups need refresh).
    pub fn flush_uploads(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let _ = self.vertex.sync(device, queue);
        let _ = self.index.sync(device, queue);
        self.uniform.sync(device, queue)
    }

    pub fn vertex_buffer(&self) -> Arc<wgpu::Buffer> {
        self.vertex.buffer()
    }

    pub fn index_buffer(&self) -> Arc<wgpu::Buffer> {
        self.index.buffer()
    }

    pub fn uniform_buffer(&self) -> Arc<wgpu::Buffer> {
        self.uniform.buffer()
    }

    pub fn uniform_generation(&self) -> u64 {
        self.uniform.generation()
    }

    pub fn uniform_binding(&self) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.uniform.buffer,
            offset: 0,
            size: NonZeroU64::new(UNIFORM_SLOT_SIZE),
        })
    }

    pub fn uniform_binding_at(&self, offset: u32) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.uniform.buffer,
            offset: u64::from(offset),
            size: NonZeroU64::new(UNIFORM_SLOT_SIZE),
        })
    }
}

/// Cached per-frame bind groups rebuilt only when backing textures or the
/// uniform arena buffer reallocate (zero bind-group allocations in steady state).
pub struct CachedFrameBindGroups {
    format: wgpu::TextureFormat,
    sample_count: u32,
    uniform_gen: u64,
    transform_gen: u64,
    clip_gen: u64,
    pub global_bg: wgpu::BindGroup,
    pub global_grad_bg: wgpu::BindGroup,
    pub atlas_bg: wgpu::BindGroup,
    pub dynamic_uniform_bg: wgpu::BindGroup,
    pub custom_frame_bg: wgpu::BindGroup,
}

impl CachedFrameBindGroups {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        pipelines: &DrawPipelines,
        custom_frame_bgl: &wgpu::BindGroupLayout,
        arena: &FrameBufferArena,
        transform_table: &TransformTable,
        clip_table: &ClipScopeTable,
        gradient_atlas: &GradientRampAtlas,
        glyph_atlas: &GlyphAndIconAtlas,
    ) -> Self {
        let global_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-cached-global-bg"),
            layout: &pipelines.global_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: arena.uniform_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(transform_table.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(clip_table.view()),
                },
            ],
        });
        let global_grad_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-cached-global-grad-bg"),
            layout: &pipelines.global_grad_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: arena.uniform_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(transform_table.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(clip_table.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(gradient_atlas.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(gradient_atlas.sampler()),
                },
            ],
        });
        let atlas_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-cached-atlas-bg"),
            layout: &pipelines.atlas_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(glyph_atlas.alpha_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(glyph_atlas.color_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(glyph_atlas.sampler()),
                },
            ],
        });
        let dynamic_uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-cached-dyn-uniform-bg"),
            layout: &pipelines.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.uniform_binding(),
            }],
        });
        let custom_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-cached-custom-frame-bg"),
            layout: custom_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: arena.uniform_binding(),
            }],
        });

        Self {
            format: pipelines.format,
            sample_count: pipelines.sample_count,
            uniform_gen: arena.uniform_generation(),
            transform_gen: transform_table.generation(),
            clip_gen: clip_table.generation(),
            global_bg,
            global_grad_bg,
            atlas_bg,
            dynamic_uniform_bg,
            custom_frame_bg,
        }
    }

    pub fn matches(
        &self,
        format: wgpu::TextureFormat,
        sample_count: u32,
        uniform_gen: u64,
        transform_gen: u64,
        clip_gen: u64,
    ) -> bool {
        self.format == format
            && self.sample_count == sample_count
            && self.uniform_gen == uniform_gen
            && self.transform_gen == transform_gen
            && self.clip_gen == clip_gen
    }
}

pub(crate) fn create_linear_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("jian-render-linear-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

pub(crate) fn create_1x1_transparent(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jian-1x1-transparent"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[0u8, 0, 0, 0],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}
