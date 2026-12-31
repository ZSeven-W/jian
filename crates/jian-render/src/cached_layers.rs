//! Retained offscreen layers behind [`jian_widgets::Painter::begin_cached_layer`].
//!
//! A host records an expensive, rarely changing part of a frame (an editor
//! canvas during a pan gesture) once into a layer, then draws that layer as
//! a single textured quad on later frames instead of re-recording it.
//!
//! [`SceneOp::RenderLayer`] carries the layer's own physical-pixel scene. It
//! renders into a persistent [`OffscreenTarget`] before the frame that holds
//! it draws, and the target's texture is published to the image cache under
//! [`cached_layer_image_key`] so an ordinary [`SceneOp::ImageQuad`] draws it.

use std::collections::HashMap;

use jian_gpu::{wgpu, GpuContext, OffscreenTarget};

use crate::error::RenderError;
use crate::renderer::GpuRenderer;
use crate::scene::{LayerRender, RenderScene, SceneOp};

/// Layers kept resident at once. Each is a canvas-sized RGBA texture.
const MAX_CACHED_LAYERS: usize = 2;

/// Frames a layer may go undrawn before it is released.
const MAX_IDLE_FRAMES: u64 = 240;

/// Frames without a layer build before the multisampled build target is
/// released. It is the large allocation (MSAA color + depth/stencil); the
/// resident layers keep only their resolved RGBA texture.
const SCRATCH_IDLE_FRAMES: u64 = 120;

const IMAGE_KEY_PREFIX: &str = "\u{1}jian-cached-layer:";

/// Image-cache key under which cached layer `key` is drawn.
pub fn cached_layer_image_key(key: u64) -> String {
    format!("{IMAGE_KEY_PREFIX}{key:016x}")
}

pub(crate) fn parse_cached_layer_image_key(image_key: &str) -> Option<u64> {
    u64::from_str_radix(image_key.strip_prefix(IMAGE_KEY_PREFIX)?, 16).ok()
}

struct LayerTexture {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

struct CachedLayer {
    texture: LayerTexture,
    last_used_frame: u64,
}

/// Persistent layer textures owned by [`GpuRenderer`].
#[derive(Default)]
pub(crate) struct CachedLayerStore {
    layers: HashMap<u64, CachedLayer>,
    /// Multisampled target layers render into before their resolve is
    /// copied out; reused while consecutive builds keep the same size.
    scratch: Option<OffscreenTarget>,
    last_build_frame: u64,
    /// An evicted layer's texture, recycled by the next same-sized build.
    spare: Option<LayerTexture>,
    frame: u64,
    /// Set while a layer's own scene renders, so that nested pass neither
    /// builds layers nor ages the store.
    building: bool,
}

impl CachedLayerStore {
    pub(crate) fn layer_view(&self, key: u64, size: (u32, u32)) -> Option<&wgpu::TextureView> {
        let layer = &self.layers.get(&key)?.texture;
        (size == (layer.width, layer.height)).then_some(&layer.view)
    }
    pub(crate) fn keys(&self) -> Vec<u64> {
        self.layers.keys().copied().collect()
    }
}

impl GpuRenderer {
    /// Keys of the cached layers currently resident. Hosts hand these to
    /// `PainterSceneAdapter::set_resident_cached_layers` before recording a
    /// frame so `draw_cached_layer` knows which layers it can reuse.
    pub fn cached_layer_keys(&self) -> Vec<u64> {
        self.cached_layers.keys()
    }

    /// Largest cached layer edge this device supports, for
    /// `PainterSceneAdapter::set_max_cached_layer_edge_px`.
    pub fn max_cached_layer_edge_px(&self, ctx: &GpuContext) -> u32 {
        ctx.device().limits().max_texture_dimension_2d
    }

    /// Drop every cached layer and its texture.
    pub fn release_cached_layers(&mut self) {
        for key in self.cached_layers.keys() {
            self.image_cache.release(&cached_layer_image_key(key));
        }
        self.cached_layers = CachedLayerStore {
            frame: self.cached_layers.frame,
            ..CachedLayerStore::default()
        };
    }

    /// Build the layers `scene` records and age out the ones it no longer
    /// draws. Runs before the frame itself so each layer texture is complete
    /// (and its commands submitted) by the time the frame samples it.
    pub(crate) fn render_pending_layers(
        &mut self,
        ctx: &GpuContext,
        scene: &RenderScene,
        allow_raster: bool,
    ) -> Result<(), RenderError> {
        if self.cached_layers.building {
            return Ok(());
        }
        let frame = self.cached_layers.frame.wrapping_add(1);
        self.cached_layers.frame = frame;
        for op in &scene.ops {
            match op {
                SceneOp::RenderLayer(layer) => {
                    self.cached_layers.building = true;
                    let built = self.build_cached_layer(ctx, layer, allow_raster);
                    self.cached_layers.building = false;
                    let texture = built?;
                    self.cached_layers.last_build_frame = frame;
                    self.cached_layers.layers.insert(
                        layer.key,
                        CachedLayer {
                            texture,
                            last_used_frame: frame,
                        },
                    );
                }
                SceneOp::ImageQuad(img) => {
                    if let Some(key) = parse_cached_layer_image_key(&img.cache_key) {
                        if let Some(cached) = self.cached_layers.layers.get_mut(&key) {
                            cached.last_used_frame = frame;
                        }
                    }
                }
                _ => {}
            }
        }
        let store = &mut self.cached_layers;
        if (store.scratch.is_some() || store.spare.is_some())
            && frame.wrapping_sub(store.last_build_frame) > SCRATCH_IDLE_FRAMES
        {
            store.scratch = None;
            store.spare = None;
        }
        if !store.layers.is_empty() {
            self.evict_cached_layers(frame);
        }
        Ok(())
    }

    fn build_cached_layer(
        &mut self,
        ctx: &GpuContext,
        layer: &LayerRender,
        allow_raster: bool,
    ) -> Result<LayerTexture, RenderError> {
        let (width, height) = (layer.width_px, layer.height_px);
        jian_gpu::validate_dimensions(width, height)?;
        let limit = self.max_cached_layer_edge_px(ctx);
        if width > limit || height > limit {
            return Err(RenderError::GeometryTooLarge);
        }
        let texture = self.layer_texture(ctx, width, height);
        // Upload directly into the persistent RGBA texture. Avoid a second
        // full-size color attachment, multisample/depth storage and a copy.
        if !(allow_raster && self.upload_layer(ctx, &texture.texture, &layer.scene)) {
            let scratch = match self.cached_layers.scratch.take().filter(|target| {
                target.width() == width
                    && target.height() == height
                    && target.device_epoch() == ctx.device_epoch()
            }) {
                Some(target) => target,
                None => OffscreenTarget::new(ctx, width, height)?,
            };
            let rendered = self.render_to_offscreen(ctx, &scratch, &layer.scene);
            if rendered.is_ok() {
                Self::copy_layer(ctx, &scratch, &texture);
            }
            self.cached_layers.scratch = Some(scratch);
            rendered?;
        }
        self.image_cache.insert_external(
            cached_layer_image_key(layer.key),
            texture.texture.clone(),
            texture.view.clone(),
            width,
            height,
        );
        Ok(texture)
    }

    fn layer_texture(&mut self, ctx: &GpuContext, width: u32, height: u32) -> LayerTexture {
        match self
            .cached_layers
            .spare
            .take()
            .filter(|spare| spare.width == width && spare.height == height)
        {
            Some(spare) => spare,
            None => {
                let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
                    label: Some("jian-render-cached-layer"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                LayerTexture {
                    texture,
                    view,
                    width,
                    height,
                }
            }
        }
    }

    fn copy_layer(ctx: &GpuContext, scratch: &OffscreenTarget, texture: &LayerTexture) {
        let (width, height) = (texture.width, texture.height);
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("jian-render-cached-layer-copy"),
            });
        encoder.copy_texture_to_texture(
            scratch.color_texture().as_image_copy(),
            texture.texture.as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue().submit([encoder.finish()]);
    }

    fn evict_cached_layers(&mut self, frame: u64) {
        let store = &mut self.cached_layers;
        let mut by_age: Vec<(u64, u64)> = store
            .layers
            .iter()
            .map(|(key, layer)| (layer.last_used_frame, *key))
            .collect();
        by_age.sort_unstable_by(|a, b| b.cmp(a));
        for (index, (last_used, key)) in by_age.into_iter().enumerate() {
            let idle = frame.wrapping_sub(last_used) > MAX_IDLE_FRAMES;
            if index >= MAX_CACHED_LAYERS || idle {
                if let Some(evicted) = store.layers.remove(&key) {
                    if !idle {
                        store.spare = Some(evicted.texture);
                    }
                }
                self.image_cache.release(&cached_layer_image_key(key));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cached_layer_image_key, parse_cached_layer_image_key};

    #[test]
    fn image_keys_round_trip_and_never_collide_with_plain_keys() {
        let key = 0xdead_beef_0123_4567;
        assert_eq!(
            parse_cached_layer_image_key(&cached_layer_image_key(key)),
            Some(key)
        );
        assert_eq!(parse_cached_layer_image_key("photo.png"), None);
    }
}
