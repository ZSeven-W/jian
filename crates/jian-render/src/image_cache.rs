//! Pure-Rust decoded image cache (`GpuImageCache`) backed by `image` crate and
//! non-linear `Rgba8Unorm` textures (NEVER `-Srgb`).
//!
//! Retains encoded bytes so textures can be re-uploaded seamlessly after a
//! `DeviceLost` recovery (`device_epoch` increment).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use jian_gpu::{assert_non_srgb_format, wgpu};
use jian_widgets::VideoFrame;

use crate::error::RenderError;

const MAX_IMAGE_EDGE: u32 = 16_384;
const MAX_IMAGE_RGBA_BYTES: u64 = 128 * 1024 * 1024;
const DEFAULT_CACHE_BUDGET_BYTES: usize = 128 * 1024 * 1024;

/// Cached GPU texture for one decoded raster image.
pub struct CachedGpuImage {
    pub width: u32,
    pub height: u32,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub byte_size: usize,
    pub last_used_frame: u64,
}

/// GPU image cache storing decoded `Rgba8Unorm` textures + encoded sources for recovery.
pub struct GpuImageCache {
    encoded_sources: HashMap<String, Arc<Vec<u8>>>,
    textures: HashMap<String, CachedGpuImage>,
    /// Keys of externally owned textures (cached layers): never evicted by
    /// the byte budget and never re-decoded.
    external: HashSet<String>,
    /// Which video picture each playing texture holds. These have no encoded
    /// source to restore them from, so one drawn this frame is not evicted.
    frames: HashMap<String, u64>,
    sampler: wgpu::Sampler,
    used_bytes: usize,
    budget_bytes: usize,
    frame_counter: u64,
    device_epoch: u64,
}

impl GpuImageCache {
    pub fn new(device: &wgpu::Device, device_epoch: u64) -> Self {
        let sampler = create_image_sampler(device);
        Self {
            encoded_sources: HashMap::new(),
            textures: HashMap::new(),
            external: HashSet::new(),
            frames: HashMap::new(),
            sampler,
            used_bytes: 0,
            budget_bytes: DEFAULT_CACHE_BUDGET_BYTES,
            frame_counter: 0,
            device_epoch,
        }
    }

    pub fn sampler(&self) -> &wgpu::Sampler {
        &self.sampler
    }

    pub fn begin_frame(&mut self, device: &wgpu::Device, device_epoch: u64) {
        if device_epoch != self.device_epoch {
            // Re-upload from retained `encoded_sources` lazily on next draw.
            self.textures.clear();
            self.external.clear();
            self.frames.clear();
            self.used_bytes = 0;
            self.sampler = create_image_sampler(device);
            self.device_epoch = device_epoch;
        }
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    /// Pre-register encoded image bytes under `key` (validates dimensions).
    pub fn register_encoded(
        &mut self,
        key: String,
        bytes: Arc<Vec<u8>>,
    ) -> Result<(), RenderError> {
        let _ = decode_rgba8(&bytes)?;
        self.encoded_sources.insert(key, bytes);
        Ok(())
    }

    /// Publish a texture this cache does not own (a cached layer) under
    /// `key`, replacing any earlier one. It is drawn like any decoded image.
    pub fn insert_external(
        &mut self,
        key: String,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        self.release(&key);
        self.external.insert(key.clone());
        self.textures.insert(
            key,
            CachedGpuImage {
                width,
                height,
                texture,
                view,
                byte_size: 0,
                last_used_frame: self.frame_counter,
            },
        );
    }

    pub fn release(&mut self, key: &str) {
        self.external.remove(key);
        self.frames.remove(key);
        self.encoded_sources.remove(key);
        if let Some(removed) = self.textures.remove(key) {
            self.used_bytes = self.used_bytes.saturating_sub(removed.byte_size);
        }
    }

    pub fn is_resident(&self, key: &str) -> bool {
        self.textures.contains_key(key) || self.encoded_sources.contains_key(key)
    }

    /// Look up or decode + upload an image to `Rgba8Unorm`, also returning the
    /// cache's sampler to avoid split-borrow friction at call sites.
    pub fn get_or_upload_with_sampler(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        inline_bytes: Option<&Arc<Vec<u8>>>,
    ) -> Result<(&CachedGpuImage, &wgpu::Sampler), RenderError> {
        let _ = self.get_or_upload(device, queue, key, inline_bytes)?;
        let img = self.textures.get(key).expect("just verified/inserted");
        Ok((img, &self.sampler))
    }

    /// Look up or decode + upload an image to `Rgba8Unorm`.
    pub fn get_or_upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        inline_bytes: Option<&Arc<Vec<u8>>>,
    ) -> Result<&CachedGpuImage, RenderError> {
        if let Some(entry) = self.textures.get_mut(key) {
            entry.last_used_frame = self.frame_counter;
            return Ok(self.textures.get(key).expect("verified key"));
        }

        let bytes = if let Some(b) = inline_bytes {
            self.encoded_sources
                .entry(key.to_string())
                .or_insert_with(|| Arc::clone(b));
            Arc::clone(b)
        } else if let Some(b) = self.encoded_sources.get(key) {
            Arc::clone(b)
        } else {
            return Err(RenderError::ImageDecode(format!(
                "image key '{key}' is not registered and no inline bytes were supplied"
            )));
        };

        let (width, height, rgba) = decode_rgba8(&bytes)?;
        let byte_size = rgba.len();
        self.evict_until_fits(byte_size);

        self.insert_rgba(device, queue, key, width, height, &rgba)?;
        Ok(self.textures.get(key).expect("just inserted"))
    }

    /// Make `frame` the picture under `key`, writing into the texture of the
    /// previous picture when the size is unchanged.
    pub fn upload_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        frame: &VideoFrame,
    ) -> Result<(), RenderError> {
        let (width, height) = (frame.width, frame.height);
        let byte_size = checked_rgba_bytes(width, height)?;
        if frame.rgba.len() != byte_size {
            return Err(RenderError::ImageDecode(format!(
                "video frame of {width}x{height} holds {} bytes",
                frame.rgba.len()
            )));
        }
        let shown = self.frames.get(key).copied();
        if let Some(entry) = self.textures.get_mut(key) {
            if shown.is_some() && (entry.width, entry.height) == (width, height) {
                entry.last_used_frame = self.frame_counter;
                if shown != Some(frame.id) {
                    write_rgba(queue, &entry.texture, width, height, &frame.rgba);
                    self.frames.insert(key.to_owned(), frame.id);
                }
                return Ok(());
            }
        }
        self.release(key);
        self.evict_until_fits(byte_size);
        self.insert_rgba(device, queue, key, width, height, &frame.rgba)?;
        self.frames.insert(key.to_owned(), frame.id);
        Ok(())
    }

    fn insert_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), RenderError> {
        let byte_size = rgba.len();
        let format = assert_non_srgb_format(wgpu::TextureFormat::Rgba8Unorm)?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-render-image"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        write_rgba(queue, &texture, width, height, rgba);
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });

        self.used_bytes += byte_size;
        self.textures.insert(
            key.to_string(),
            CachedGpuImage {
                width,
                height,
                texture,
                view,
                byte_size,
                last_used_frame: self.frame_counter,
            },
        );
        Ok(())
    }

    fn evict_until_fits(&mut self, incoming: usize) {
        while self.used_bytes.saturating_add(incoming) > self.budget_bytes
            && !self.textures.is_empty()
        {
            let Some(oldest) = self
                .textures
                .iter()
                .filter(|(key, image)| {
                    let playing = self.frames.contains_key(*key)
                        && image.last_used_frame == self.frame_counter;
                    !self.external.contains(*key) && !playing
                })
                .min_by_key(|(_, img)| img.last_used_frame)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.frames.remove(&oldest);
            if let Some(removed) = self.textures.remove(&oldest) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.byte_size);
            }
        }
    }
}

fn write_rgba(queue: &wgpu::Queue, texture: &wgpu::Texture, width: u32, height: u32, rgba: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn create_image_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("jian-image-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

fn decode_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), RenderError> {
    let img =
        image::load_from_memory(bytes).map_err(|e| RenderError::ImageDecode(e.to_string()))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    checked_rgba_bytes(w, h)?;
    Ok((w, h, rgba.into_raw()))
}

/// Size of the pixels of a `w` x `h` picture, refusing what no texture holds.
fn checked_rgba_bytes(w: u32, h: u32) -> Result<usize, RenderError> {
    let total = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    if w == 0 || h == 0 || w > MAX_IMAGE_EDGE || h > MAX_IMAGE_EDGE || total > MAX_IMAGE_RGBA_BYTES
    {
        return Err(RenderError::ImageDecode(format!(
            "image dimensions {w}x{h} exceed safety budget"
        )));
    }
    Ok(total as usize)
}
