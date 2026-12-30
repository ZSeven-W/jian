//! Headless offscreen render target (`OffscreenTarget`) with `4x MSAA` resolve,
//! 8-bit stencil attachment (`Depth24PlusStencil8`), and tightly-packed RGBA8
//! CPU pixel readback for export and CI tests.

use std::sync::mpsc;

use crate::context::GpuContext;
use crate::error::{GpuError, MAX_OFFSCREEN_DIMENSION, MAX_OFFSCREEN_PIXELS};
use crate::format::{assert_non_srgb_format, SurfaceFormat};

/// Offscreen render target backed by non-linear `Rgba8Unorm` textures.
pub struct OffscreenTarget {
    staging: std::sync::Arc<std::sync::Mutex<Option<wgpu::Buffer>>>,
    width: u32,
    height: u32,
    sample_count: u32,
    device_epoch: u64,
    color_texture: wgpu::Texture,
    color_view: wgpu::TextureView,
    msaa_texture: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    depth_stencil_texture: wgpu::Texture,
    depth_stencil_view: wgpu::TextureView,
}

/// One complete CPU-accessible frame. The underlying staging buffer is
/// recycled only when the last read is complete. Padded rows are packed.
pub enum CaptureFrame {
    Owned(Vec<u8>),
    Shared(MappedPixels),
}
pub struct MappedPixels {
    view: Option<wgpu::BufferView>,
    buffer: wgpu::Buffer,
    pool: std::sync::Arc<std::sync::Mutex<Option<wgpu::Buffer>>>,
}
impl std::ops::Deref for CaptureFrame {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(frame) => frame.view.as_deref().expect("mapped pixels"),
        }
    }
}
impl Drop for MappedPixels {
    fn drop(&mut self) {
        drop(self.view.take());
        self.buffer.unmap();
        let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        if pool.is_none() {
            *pool = Some(self.buffer.clone());
        }
    }
}
impl OffscreenTarget {
    /// Allocate a new headless offscreen target using the adapter's preferred
    /// MSAA sample count (4x when supported).
    pub fn new(ctx: &GpuContext, width: u32, height: u32) -> Result<Self, GpuError> {
        Self::with_sample_count(ctx, width, height, ctx.capabilities().msaa_sample_count)
    }

    /// Allocate a new headless offscreen target with an explicit MSAA sample count
    /// (clamped to adapter support).
    pub fn with_sample_count(
        ctx: &GpuContext,
        width: u32,
        height: u32,
        requested_samples: u32,
    ) -> Result<Self, GpuError> {
        validate_dimensions(width, height)?;
        let format = assert_non_srgb_format(SurfaceFormat::Rgba8Unorm.to_wgpu())?;
        let sample_count = if requested_samples <= 1 {
            1
        } else {
            ctx.capabilities().msaa_sample_count.min(requested_samples)
        };

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let color_texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gpu-offscreen-color"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });

        let (msaa_texture, msaa_view) = if sample_count > 1 {
            let tex = ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-gpu-offscreen-msaa"),
                size,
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

        let depth_stencil_texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gpu-offscreen-depth-stencil"),
            size,
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_stencil_view =
            depth_stencil_texture.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Self {
            staging: Default::default(),
            width,
            height,
            sample_count,
            device_epoch: ctx.device_epoch(),
            color_texture,
            color_view,
            msaa_texture,
            msaa_view,
            depth_stencil_texture,
            depth_stencil_view,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    pub fn device_epoch(&self) -> u64 {
        self.device_epoch
    }

    pub fn format(&self) -> SurfaceFormat {
        SurfaceFormat::Rgba8Unorm
    }

    /// Single-sample resolved `Rgba8Unorm` texture (suitable for sampling / readback).
    pub fn color_texture(&self) -> &wgpu::Texture {
        &self.color_texture
    }

    /// Single-sample resolved `Rgba8Unorm` view.
    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color_view
    }

    /// Optional multisampled color texture (`Some` when `sample_count > 1`).
    pub fn msaa_texture(&self) -> Option<&wgpu::Texture> {
        self.msaa_texture.as_ref()
    }

    /// View to attach as `RenderPassColorAttachment::view` (MSAA view when enabled,
    /// otherwise the single-sample color view).
    pub fn render_view(&self) -> &wgpu::TextureView {
        self.msaa_view.as_ref().unwrap_or(&self.color_view)
    }

    /// Resolve target to attach as `RenderPassColorAttachment::resolve_target`
    /// (`Some(&color_view)` when MSAA is enabled, otherwise `None`).
    pub fn resolve_target(&self) -> Option<&wgpu::TextureView> {
        if self.msaa_view.is_some() {
            Some(&self.color_view)
        } else {
            None
        }
    }

    /// Depth/stencil attachment texture (`Depth24PlusStencil8`).
    pub fn depth_stencil_texture(&self) -> &wgpu::Texture {
        &self.depth_stencil_texture
    }

    /// Depth/stencil attachment view (`Depth24PlusStencil8`, matching `sample_count`).
    pub fn depth_stencil_view(&self) -> &wgpu::TextureView {
        &self.depth_stencil_view
    }

    /// Copy the resolved `Rgba8Unorm` color texture back to CPU memory as
    /// tightly-packed `width * height * 4` premultiplied RGBA8 bytes.
    pub fn readback_rgba8(&self, ctx: &GpuContext) -> Result<Vec<u8>, GpuError> {
        let encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("jian-gpu-readback-encoder"),
            });
        Ok(match self.submit_and_readback(ctx, encoder)? {
            CaptureFrame::Owned(v) => v,
            shared => shared.to_vec(),
        })
    }

    /// Append the final copy to the render commands so Metal sees one submission.
    pub fn submit_and_readback(
        &self,
        ctx: &GpuContext,
        mut encoder: wgpu::CommandEncoder,
    ) -> Result<CaptureFrame, GpuError> {
        if self.device_epoch != ctx.device_epoch() {
            return Err(GpuError::DeviceLost {
                epoch: self.device_epoch,
                reason: "offscreen target belongs to an older device epoch".to_string(),
            });
        }
        let unpadded_bpr = self.width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buffer_size = u64::from(padded_bpr) * u64::from(self.height);

        let mut saved = self.staging.lock().unwrap_or_else(|e| e.into_inner());
        let staging = saved.take().unwrap_or_else(|| {
            ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("jian-gpu-offscreen-readback"),
                size: buffer_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });

        drop(saved);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        let submission = ctx.queue().submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        wait_for_readback(ctx, submission, rx)?;

        let mapped = slice.get_mapped_range();
        let bytes = CaptureFrame::Shared(MappedPixels {
            view: Some(mapped),
            buffer: staging,
            pool: self.staging.clone(),
        });
        if unpadded_bpr == padded_bpr {
            return Ok(bytes);
        }
        let mut pixels = Vec::with_capacity((unpadded_bpr * self.height) as usize);
        for row in 0..self.height as usize {
            let src_start = row * padded_bpr as usize;
            pixels.extend_from_slice(&bytes[src_start..src_start + unpadded_bpr as usize]);
        }
        Ok(CaptureFrame::Owned(pixels))
    }

    /// Read back a single pixel `(x, y)` from a previously fetched RGBA8 buffer.
    pub fn sample_pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * width + x) * 4) as usize;
        [
            pixels[idx],
            pixels[idx + 1],
            pixels[idx + 2],
            pixels[idx + 3],
        ]
    }
}

/// Enforce `1 <= width, height <= 16,384` and `width * height <= 64,000,000`.
pub fn validate_dimensions(width: u32, height: u32) -> Result<(), GpuError> {
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if width == 0
        || height == 0
        || width > MAX_OFFSCREEN_DIMENSION
        || height > MAX_OFFSCREEN_DIMENSION
        || pixels > MAX_OFFSCREEN_PIXELS
    {
        return Err(GpuError::InvalidDimensions { width, height });
    }
    Ok(())
}

/// wgpu-hal 29's Metal fence wait sleeps for one millisecond per check.
/// Probe short captures with bounded, sleeping waits, then block on the
/// actual submission for long frames. Never read before the map callback.
fn wait_for_readback(
    ctx: &GpuContext,
    submission: wgpu::SubmissionIndex,
    rx: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
) -> Result<(), GpuError> {
    let mapped = |r: Result<(), wgpu::BufferAsyncError>| {
        r.map_err(|e| GpuError::ReadbackFailed(format!("buffer map error: {e}")))
    };
    let poll = |mode| {
        ctx.device()
            .poll(mode)
            .map_err(|e| GpuError::ReadbackFailed(format!("device poll error: {e}")))
    };
    #[cfg(target_vendor = "apple")]
    if ctx.capabilities().backend == wgpu::Backend::Metal {
        for _ in 0..8 {
            poll(wgpu::PollType::Poll)?;
            match rx.recv_timeout(std::time::Duration::from_micros(120)) {
                Ok(result) => return mapped(result),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(GpuError::ReadbackFailed("readback channel closed".into()))
                }
            }
        }
    }
    poll(wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    })?;
    mapped(
        rx.recv()
            .map_err(|e| GpuError::ReadbackFailed(format!("readback channel closed: {e}")))?,
    )
}
