//! `GlyphAndIconAtlas` — `etagere`-packed dual atlas textures:
//! - `R8Unorm` grayscale glyph & monochrome icon coverage atlas (used with Gamma
//!   stem darkening in `atlas_sprite.wgsl`)
//! - `Rgba8Unorm` color emoji & multicolor icon atlas (NEVER `-Srgb`).

use std::collections::HashMap;

use etagere::{size2, AllocId, AtlasAllocator};
use jian_gpu::wgpu;

use crate::error::RenderError;
use crate::types::SpriteFormat;

/// Default atlas dimensions (2048x2048).
pub const DEFAULT_ATLAS_SIZE: u32 = 2048;

/// Preferred edge of the `R8Unorm` glyph atlas (16 MiB). CJK-heavy pages keep
/// thousands of distinct glyphs on screen; clamped to the device limit.
pub const PREFERRED_ALPHA_ATLAS_SIZE: u32 = 4096;

/// Cached UV region inside one atlas texture.
#[derive(Debug, Clone, Copy)]
pub struct AtlasEntry {
    pub alloc_id: AllocId,
    pub uv_rect: [f32; 4], // u0, v0, u1, v1
    pub width: u32,
    pub height: u32,
}

struct Resident {
    entry: AtlasEntry,
    last_used_frame: u64,
}

struct SingleAtlas {
    size: u32,
    allocator: AtlasAllocator,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    entries: HashMap<u64, Resident>,
    bytes_per_pixel: u32,
    frame: u64,
}

impl SingleAtlas {
    fn new(device: &wgpu::Device, label: &str, size: u32, format: wgpu::TextureFormat) -> Self {
        let bytes_per_pixel = match format {
            wgpu::TextureFormat::R8Unorm => 1,
            _ => 4,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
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
        let allocator = AtlasAllocator::new(size2(size as i32, size as i32));
        Self {
            size,
            allocator,
            texture,
            view,
            entries: HashMap::new(),
            bytes_per_pixel,
            frame: 0,
        }
    }

    fn get(&mut self, key: u64) -> Option<AtlasEntry> {
        let frame = self.frame;
        let resident = self.entries.get_mut(&key)?;
        resident.last_used_frame = frame;
        Some(resident.entry)
    }

    /// Free every region the current frame has not referenced. Regions the
    /// frame already handed out stay intact: their sprites are recorded but
    /// not yet drawn, so overwriting them would paint the wrong glyphs.
    fn evict_unused_this_frame(&mut self) -> bool {
        let frame = self.frame;
        let before = self.entries.len();
        let allocator = &mut self.allocator;
        self.entries.retain(|_, resident| {
            let keep = resident.last_used_frame == frame;
            if !keep {
                allocator.deallocate(resident.entry.alloc_id);
            }
            keep
        });
        if self.entries.is_empty() {
            // Reset fully so the packer drops its fragmentation as well.
            self.allocator.clear();
        }
        self.entries.len() != before
    }

    fn insert(
        &mut self,
        queue: &wgpu::Queue,
        key: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasEntry, RenderError> {
        if let Some(hit) = self.get(key) {
            return Ok(hit);
        }
        if width == 0 || height == 0 {
            return Err(RenderError::AtlasFull);
        }
        let expected_len = (width * height * self.bytes_per_pixel) as usize;
        if pixels.len() < expected_len {
            return Err(RenderError::ImageDecode(format!(
                "atlas upload buffer too small: got {}, expected {expected_len}",
                pixels.len()
            )));
        }

        // Pad by 1px border to prevent linear sampling bleed across neighbors.
        let padded_w = (width + 2) as i32;
        let padded_h = (height + 2) as i32;

        let alloc = match self.allocator.allocate(size2(padded_w, padded_h)) {
            Some(a) => a,
            None => {
                // Never wipe regions this frame already referenced. When the
                // frame alone fills the atlas the caller skips the sprite;
                // the next frame starts with the stale regions reclaimable.
                if !self.evict_unused_this_frame() {
                    return Err(RenderError::AtlasFull);
                }
                self.allocator
                    .allocate(size2(padded_w, padded_h))
                    .ok_or(RenderError::AtlasFull)?
            }
        };

        let x = (alloc.rectangle.min.x + 1) as u32;
        let y = (alloc.rectangle.min.y + 1) as u32;

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &pixels[..expected_len],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * self.bytes_per_pixel),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        let inv = 1.0 / self.size as f32;
        let entry = AtlasEntry {
            alloc_id: alloc.id,
            uv_rect: [
                x as f32 * inv,
                y as f32 * inv,
                (x + width) as f32 * inv,
                (y + height) as f32 * inv,
            ],
            width,
            height,
        };
        self.entries.insert(
            key,
            Resident {
                entry,
                last_used_frame: self.frame,
            },
        );
        Ok(entry)
    }

    fn clear(&mut self) {
        self.allocator.clear();
        self.entries.clear();
    }
}

/// Dual `etagere`-packed GPU atlas (`R8Unorm` alpha + `Rgba8Unorm` color).
pub struct GlyphAndIconAtlas {
    alpha: SingleAtlas,
    color: SingleAtlas,
    sampler: wgpu::Sampler,
}

impl GlyphAndIconAtlas {
    pub fn new(device: &wgpu::Device) -> Self {
        let alpha_size = PREFERRED_ALPHA_ATLAS_SIZE
            .min(device.limits().max_texture_dimension_2d)
            .max(DEFAULT_ATLAS_SIZE.min(device.limits().max_texture_dimension_2d));
        let alpha = SingleAtlas::new(
            device,
            "jian-alpha-glyph-atlas",
            alpha_size,
            wgpu::TextureFormat::R8Unorm,
        );
        let color = SingleAtlas::new(
            device,
            "jian-color-emoji-atlas",
            DEFAULT_ATLAS_SIZE,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("jian-atlas-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        Self {
            alpha,
            color,
            sampler,
        }
    }

    pub fn alpha_view(&self) -> &wgpu::TextureView {
        &self.alpha.view
    }

    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color.view
    }

    pub fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    /// Start a new frame: regions referenced only by earlier frames become
    /// reclaimable when the atlas fills.
    pub fn begin_frame(&mut self) {
        self.alpha.frame = self.alpha.frame.wrapping_add(1);
        self.color.frame = self.color.frame.wrapping_add(1);
    }

    /// Edge length of the grayscale glyph atlas texture.
    pub fn alpha_size(&self) -> u32 {
        self.alpha.size
    }

    pub fn get(&mut self, format: SpriteFormat, key: u64) -> Option<AtlasEntry> {
        match format {
            SpriteFormat::AlphaR8 => self.alpha.get(key),
            SpriteFormat::ColorRgba8 => self.color.get(key),
        }
    }

    pub fn insert(
        &mut self,
        queue: &wgpu::Queue,
        format: SpriteFormat,
        key: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<AtlasEntry, RenderError> {
        match format {
            SpriteFormat::AlphaR8 => self.alpha.insert(queue, key, width, height, pixels),
            SpriteFormat::ColorRgba8 => self.color.insert(queue, key, width, height, pixels),
        }
    }

    pub fn clear(&mut self) {
        self.alpha.clear();
        self.color.clear();
    }
}
