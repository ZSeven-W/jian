//! LRU spatial tile cache (`PanTileCache`) for smooth canvas panning and
//! cached subtree reuse.

use std::collections::HashMap;

use crate::error::GpuError;
use crate::format::assert_non_srgb_format;

/// Default tile edge size in physical pixels.
pub const DEFAULT_TILE_SIZE: u32 = 256;

/// Default VRAM budget for cached pan tiles (64 MiB).
pub const DEFAULT_TILE_CACHE_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Cache key identifying a single spatial tile for a layer at a zoom bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub layer_id: u64,
    pub zoom_bucket: i32,
    pub tile_x: i32,
    pub tile_y: i32,
}

/// Cached GPU texture backing one spatial tile.
pub struct CachedTile {
    pub key: TileKey,
    pub content_hash: u64,
    pub width: u32,
    pub height: u32,
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub last_used_frame: u64,
    pub byte_size: usize,
}

/// Budget-bounded LRU cache of `Rgba8Unorm` spatial pan tiles.
pub struct PanTileCache {
    tile_size: u32,
    budget_bytes: usize,
    used_bytes: usize,
    frame_counter: u64,
    device_epoch: u64,
    tiles: HashMap<TileKey, CachedTile>,
}

impl PanTileCache {
    /// Create a new `PanTileCache` with the given tile edge size and VRAM budget.
    pub fn new(tile_size: u32, budget_bytes: usize, device_epoch: u64) -> Self {
        Self {
            tile_size: tile_size.max(64),
            budget_bytes: budget_bytes.max(1024 * 1024),
            used_bytes: 0,
            frame_counter: 0,
            device_epoch,
            tiles: HashMap::new(),
        }
    }

    /// Create a cache with default 256px tiles and 64 MiB VRAM budget.
    pub fn with_defaults(device_epoch: u64) -> Self {
        Self::new(
            DEFAULT_TILE_SIZE,
            DEFAULT_TILE_CACHE_BUDGET_BYTES,
            device_epoch,
        )
    }

    pub fn tile_size(&self) -> u32 {
        self.tile_size
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Advance the frame counter and flush all tiles if `device_epoch` changed.
    pub fn begin_frame(&mut self, device_epoch: u64) {
        if device_epoch != self.device_epoch {
            self.clear();
            self.device_epoch = device_epoch;
        }
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    /// Look up a cached tile if its `content_hash` still matches.
    pub fn get(&mut self, key: TileKey, expected_content_hash: u64) -> Option<&CachedTile> {
        let frame = self.frame_counter;
        let entry = self.tiles.get_mut(&key)?;
        if entry.content_hash != expected_content_hash {
            return None;
        }
        entry.last_used_frame = frame;
        Some(entry)
    }

    /// Allocate or reuse a cached `Rgba8Unorm` tile texture for `key`,
    /// evicting least-recently-used entries to stay within budget.
    pub fn get_or_allocate(
        &mut self,
        device: &wgpu::Device,
        key: TileKey,
        content_hash: u64,
    ) -> Result<&CachedTile, GpuError> {
        let format = assert_non_srgb_format(wgpu::TextureFormat::Rgba8Unorm)?;
        let size = self.tile_size;
        let byte_size = (size as usize) * (size as usize) * 4;

        if let Some(existing) = self.tiles.get_mut(&key) {
            existing.content_hash = content_hash;
            existing.last_used_frame = self.frame_counter;
            return Ok(self.tiles.get(&key).expect("tile just verified"));
        }

        self.evict_until_fits(byte_size);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gpu-pan-tile"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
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
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });

        self.used_bytes += byte_size;
        self.tiles.insert(
            key,
            CachedTile {
                key,
                content_hash,
                width: size,
                height: size,
                texture,
                view,
                last_used_frame: self.frame_counter,
                byte_size,
            },
        );
        Ok(self.tiles.get(&key).expect("tile just inserted"))
    }

    /// Invalidate all tiles belonging to a layer.
    pub fn invalidate_layer(&mut self, layer_id: u64) {
        let mut freed = 0usize;
        self.tiles.retain(|k, v| {
            if k.layer_id == layer_id {
                freed += v.byte_size;
                false
            } else {
                true
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(freed);
    }

    /// Drop all cached GPU tiles.
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.used_bytes = 0;
    }

    fn evict_until_fits(&mut self, incoming_bytes: usize) {
        while self.used_bytes.saturating_add(incoming_bytes) > self.budget_bytes
            && !self.tiles.is_empty()
        {
            let Some(oldest_key) = self
                .tiles
                .iter()
                .min_by_key(|(_, tile)| tile.last_used_frame)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(removed) = self.tiles.remove(&oldest_key) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.byte_size);
            }
        }
    }
}
