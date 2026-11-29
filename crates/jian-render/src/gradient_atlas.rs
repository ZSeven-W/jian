//! Shared `1024 x 512` `GradientRampAtlas` (`Rgba16Float` with automatic
//! `Rgba8Unorm` fallback for constrained WebGL2 adapters).
//!
//! Deduplicates identical gradient stop lists within a batch and triggers a
//! batch flush whenever more than 512 unique gradient rows are needed in a frame.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use half::f16;
use jian_gpu::wgpu;

use crate::types::{Color4, GradientStopF};

/// Horizontal ramp resolution (texels per gradient row).
pub const GRADIENT_RAMP_WIDTH: u32 = 1024;

/// Maximum concurrent unique gradients per batch before flush & reuse.
pub const GRADIENT_RAMP_ROWS: u32 = 512;

/// Shared GPU gradient ramp texture storing up to 512 1D ramps of 1024 texels.
pub struct GradientRampAtlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    use_f16: bool,
    row_by_hash: HashMap<u64, u32>,
    rows_used: u32,
    flush_count: u64,
}

impl GradientRampAtlas {
    pub fn new(device: &wgpu::Device, supports_rgba16f_filtering: bool) -> Self {
        let format = if supports_rgba16f_filtering {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gradient-ramp-atlas"),
            size: wgpu::Extent3d {
                width: GRADIENT_RAMP_WIDTH,
                height: GRADIENT_RAMP_ROWS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("jian-gradient-ramp-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        Self {
            texture,
            view,
            sampler,
            use_f16: supports_rgba16f_filtering,
            row_by_hash: HashMap::new(),
            rows_used: 0,
            flush_count: 0,
        }
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    pub fn is_f16(&self) -> bool {
        self.use_f16
    }

    pub fn rows_used(&self) -> u32 {
        self.rows_used
    }

    pub fn flush_count(&self) -> u64 {
        self.flush_count
    }

    /// Clear row assignments after submitting/flushing the current draw batch.
    pub fn reset_batch(&mut self, count_as_overflow_flush: bool) {
        self.row_by_hash.clear();
        self.rows_used = 0;
        if count_as_overflow_flush {
            self.flush_count += 1;
        }
    }

    /// Allocate or look up a gradient row for `stops`.
    ///
    /// Returns `Some(row)` when space is available, or `None` when all 512 rows
    /// are occupied (caller must flush the active batch, call `reset_batch(true)`,
    /// and retry).
    pub fn allocate_row(&mut self, queue: &wgpu::Queue, stops: &[GradientStopF]) -> Option<u32> {
        let key = hash_stops(stops);
        if let Some(&row) = self.row_by_hash.get(&key) {
            return Some(row);
        }
        if self.rows_used >= GRADIENT_RAMP_ROWS {
            return None;
        }
        let row = self.rows_used;
        self.rows_used += 1;
        self.row_by_hash.insert(key, row);

        self.upload_row(queue, row, stops);
        Some(row)
    }

    fn upload_row(&self, queue: &wgpu::Queue, row: u32, stops: &[GradientStopF]) {
        let mut sorted = stops.to_vec();
        sorted.sort_by(|a, b| a.offset.total_cmp(&b.offset));

        let origin = wgpu::Origin3d { x: 0, y: row, z: 0 };
        let extent = wgpu::Extent3d {
            width: GRADIENT_RAMP_WIDTH,
            height: 1,
            depth_or_array_layers: 1,
        };

        if self.use_f16 {
            let mut buf = Vec::with_capacity((GRADIENT_RAMP_WIDTH * 4) as usize);
            for i in 0..GRADIENT_RAMP_WIDTH {
                let t = i as f32 / (GRADIENT_RAMP_WIDTH - 1) as f32;
                let c = sample_stops_premul(&sorted, t);
                buf.push(f16::from_f32(c[0]).to_bits());
                buf.push(f16::from_f32(c[1]).to_bits());
                buf.push(f16::from_f32(c[2]).to_bits());
                buf.push(f16::from_f32(c[3]).to_bits());
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&buf),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(GRADIENT_RAMP_WIDTH * 8),
                    rows_per_image: Some(1),
                },
                extent,
            );
        } else {
            let mut buf = Vec::with_capacity((GRADIENT_RAMP_WIDTH * 4) as usize);
            for i in 0..GRADIENT_RAMP_WIDTH {
                let t = i as f32 / (GRADIENT_RAMP_WIDTH - 1) as f32;
                let c = sample_stops_premul(&sorted, t);
                buf.push((c[0].clamp(0.0, 1.0) * 255.0).round() as u8);
                buf.push((c[1].clamp(0.0, 1.0) * 255.0).round() as u8);
                buf.push((c[2].clamp(0.0, 1.0) * 255.0).round() as u8);
                buf.push((c[3].clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                &buf,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(GRADIENT_RAMP_WIDTH * 4),
                    rows_per_image: Some(1),
                },
                extent,
            );
        }
    }
}

/// Evaluate sorted stops at `t in [0, 1]` and return Premultiplied sRGB RGBA.
pub fn sample_stops_premul(sorted: &[GradientStopF], t: f32) -> [f32; 4] {
    if sorted.is_empty() {
        return Color4::TRANSPARENT.to_premul_array();
    }
    if sorted.len() == 1 || t <= sorted[0].offset {
        return sorted[0].color.to_premul_array();
    }
    let last = sorted[sorted.len() - 1];
    if t >= last.offset {
        return last.color.to_premul_array();
    }
    for pair in sorted.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if t <= b.offset {
            let span = (b.offset - a.offset).max(1e-6);
            let f = ((t - a.offset) / span).clamp(0.0, 1.0);
            let ca = a.color.to_premul_array();
            let cb = b.color.to_premul_array();
            return [
                ca[0] + (cb[0] - ca[0]) * f,
                ca[1] + (cb[1] - ca[1]) * f,
                ca[2] + (cb[2] - ca[2]) * f,
                ca[3] + (cb[3] - ca[3]) * f,
            ];
        }
    }
    last.color.to_premul_array()
}

fn hash_stops(stops: &[GradientStopF]) -> u64 {
    let mut h = DefaultHasher::new();
    stops.len().hash(&mut h);
    for s in stops {
        s.offset.to_bits().hash(&mut h);
        s.color.r.to_bits().hash(&mut h);
        s.color.g.to_bits().hash(&mut h);
        s.color.b.to_bits().hash(&mut h);
        s.color.a.to_bits().hash(&mut h);
    }
    h.finish()
}
