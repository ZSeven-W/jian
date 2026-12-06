//! Bucketed `TransientTexturePool` for offscreen compositing layers, blend-mode
//! backdrop copies, pixel masks, and Dual-Kawase blur passes.
//!
//! All textures allocated from this pool use non-linear `Rgba8Unorm` (NEVER `-Srgb`)
//! and automatically flush when `device_epoch` increments after `DeviceLost`.

use std::collections::HashMap;

use crate::context::GpuContext;
use crate::error::GpuError;
use crate::format::assert_non_srgb_format;

/// Number of idle frames before an unused bucket entry is released.
const MAX_IDLE_FRAMES: u64 = 16;

/// Size-quantized key for pooling transient textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PoolBucketKey {
    pub width: u32,
    pub height: u32,
    pub sample_count: u32,
    pub with_stencil: bool,
}

impl PoolBucketKey {
    /// Quantize `width`/`height` to 64px (or next power of two below 64) buckets
    /// so slight layer size changes reuse existing GPU allocations without
    /// excessive VRAM waste.
    pub fn quantized(width: u32, height: u32, sample_count: u32, with_stencil: bool) -> Self {
        Self {
            width: quantize_edge(width),
            height: quantize_edge(height),
            sample_count: sample_count.max(1),
            with_stencil,
        }
    }
}

fn quantize_edge(edge: u32) -> u32 {
    let e = edge.max(1);
    if e <= 64 {
        e.next_power_of_two().max(16)
    } else {
        e.div_ceil(64) * 64
    }
}

/// A pooled transient render target (`Rgba8Unorm` + optional MSAA + optional stencil).
pub struct TransientTexture {
    pub bucket: PoolBucketKey,
    pub logical_width: u32,
    pub logical_height: u32,
    pub color_texture: wgpu::Texture,
    pub color_view: wgpu::TextureView,
    pub msaa_texture: Option<wgpu::Texture>,
    pub msaa_view: Option<wgpu::TextureView>,
    pub depth_stencil_texture: Option<wgpu::Texture>,
    pub depth_stencil_view: Option<wgpu::TextureView>,
    last_used_frame: u64,
}

impl TransientTexture {
    /// Attachment view for rendering (MSAA view when `sample_count > 1`).
    pub fn render_view(&self) -> &wgpu::TextureView {
        self.msaa_view.as_ref().unwrap_or(&self.color_view)
    }

    /// Resolve target (`Some(&color_view)` when MSAA is enabled).
    pub fn resolve_target(&self) -> Option<&wgpu::TextureView> {
        if self.msaa_view.is_some() {
            Some(&self.color_view)
        } else {
            None
        }
    }
}

/// Bucketed pool of reusable transient `Rgba8Unorm` render targets.
pub struct TransientTexturePool {
    device_epoch: u64,
    frame_counter: u64,
    free_buckets: HashMap<PoolBucketKey, Vec<TransientTexture>>,
    allocations_total: u64,
    reuses_total: u64,
    /// Colour format of new textures: the format the frame renders in, so
    /// layers match the pipelines that draw into them.
    format: wgpu::TextureFormat,
}

impl TransientTexturePool {
    /// Create a new pool bound to `device_epoch`.
    pub fn new(device_epoch: u64) -> Self {
        Self {
            device_epoch,
            frame_counter: 0,
            free_buckets: HashMap::new(),
            allocations_total: 0,
            reuses_total: 0,
            format: wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// Set the colour format of the textures handed out from now on. Pooled
    /// textures of another format are dropped. A swapchain frame renders in
    /// its own format (often `Bgra8Unorm`), and every layer drawn with that
    /// frame's pipelines must share it.
    pub fn set_format(&mut self, format: wgpu::TextureFormat) {
        if format != self.format {
            self.free_buckets.clear();
            self.format = format;
        }
    }

    /// Colour format of the textures this pool hands out.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Sync with the current `device_epoch` (clearing stale textures if changed)
    /// and advance the frame counter.
    pub fn begin_frame(&mut self, device_epoch: u64) {
        if device_epoch != self.device_epoch {
            self.free_buckets.clear();
            self.device_epoch = device_epoch;
        }
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    /// Evict textures that have sat idle for more than `MAX_IDLE_FRAMES`.
    pub fn end_frame(&mut self) {
        let now = self.frame_counter;
        self.free_buckets.retain(|_, list| {
            list.retain(|tex| now.saturating_sub(tex.last_used_frame) <= MAX_IDLE_FRAMES);
            !list.is_empty()
        });
    }

    /// Acquire a transient render target of at least `width x height` pixels.
    pub fn acquire(
        &mut self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        requested_samples: u32,
        with_stencil: bool,
    ) -> Result<TransientTexture, GpuError> {
        if ctx.device_epoch() != self.device_epoch {
            self.free_buckets.clear();
            self.device_epoch = ctx.device_epoch();
        }
        let sample_count = if requested_samples <= 1 {
            1
        } else {
            ctx.capabilities().msaa_sample_count.min(requested_samples)
        };
        let bucket = PoolBucketKey::quantized(width, height, sample_count, with_stencil);

        if let Some(list) = self.free_buckets.get_mut(&bucket) {
            if let Some(mut tex) = list.pop() {
                tex.logical_width = width.max(1);
                tex.logical_height = height.max(1);
                tex.last_used_frame = self.frame_counter;
                self.reuses_total += 1;
                return Ok(tex);
            }
        }

        let format = assert_non_srgb_format(self.format)?;
        let extent = wgpu::Extent3d {
            width: bucket.width,
            height: bucket.height,
            depth_or_array_layers: 1,
        };

        let color_texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gpu-transient-color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });

        let (msaa_texture, msaa_view) = if sample_count > 1 {
            let tex = ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-gpu-transient-msaa"),
                size: extent,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor {
                format: Some(format),
                ..Default::default()
            });
            (Some(tex), Some(view))
        } else {
            (None, None)
        };

        let (depth_stencil_texture, depth_stencil_view) = if with_stencil {
            let tex = ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-gpu-transient-stencil"),
                size: extent,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth24PlusStencil8,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (Some(tex), Some(view))
        } else {
            (None, None)
        };

        self.allocations_total += 1;
        Ok(TransientTexture {
            bucket,
            logical_width: width.max(1),
            logical_height: height.max(1),
            color_texture,
            color_view,
            msaa_texture,
            msaa_view,
            depth_stencil_texture,
            depth_stencil_view,
            last_used_frame: self.frame_counter,
        })
    }

    /// Return a transient texture back to its size bucket for reuse.
    pub fn release(&mut self, mut tex: TransientTexture) {
        tex.last_used_frame = self.frame_counter;
        self.free_buckets.entry(tex.bucket).or_default().push(tex);
    }

    /// Total GPU texture allocations performed.
    pub fn allocations_total(&self) -> u64 {
        self.allocations_total
    }

    /// Total pool cache hits (reuses without new GPU allocation).
    pub fn reuses_total(&self) -> u64 {
        self.reuses_total
    }

    /// Number of currently idle pooled textures across all buckets.
    pub fn idle_count(&self) -> usize {
        self.free_buckets.values().map(Vec::len).sum()
    }

    /// Drop all pooled textures immediately.
    pub fn clear(&mut self) {
        self.free_buckets.clear();
    }
}
