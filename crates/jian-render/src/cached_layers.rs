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

use jian_gpu::{GpuContext, OffscreenTarget};

use crate::error::RenderError;
use crate::renderer::GpuRenderer;
use crate::scene::{LayerRender, RenderScene, SceneOp};

/// Layers kept resident at once. Each is a canvas-sized RGBA texture.
const MAX_CACHED_LAYERS: usize = 2;

/// Frames a layer may go undrawn before it is released.
const MAX_IDLE_FRAMES: u64 = 600;

const IMAGE_KEY_PREFIX: &str = "\u{1}jian-cached-layer:";

/// Image-cache key under which cached layer `key` is drawn.
pub fn cached_layer_image_key(key: u64) -> String {
    format!("{IMAGE_KEY_PREFIX}{key:016x}")
}

fn parse_cached_layer_image_key(image_key: &str) -> Option<u64> {
    u64::from_str_radix(image_key.strip_prefix(IMAGE_KEY_PREFIX)?, 16).ok()
}

struct CachedLayer {
    target: OffscreenTarget,
    last_used_frame: u64,
}

/// Persistent layer targets owned by [`GpuRenderer`].
#[derive(Default)]
pub(crate) struct CachedLayerStore {
    layers: HashMap<u64, CachedLayer>,
    frame: u64,
    /// Set while a layer's own scene renders, so that nested pass neither
    /// builds layers nor ages the store.
    building: bool,
}

impl CachedLayerStore {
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

    /// Drop every cached layer and its texture.
    pub fn release_cached_layers(&mut self) {
        for key in self.cached_layers.keys() {
            self.image_cache.release(&cached_layer_image_key(key));
        }
        self.cached_layers.layers.clear();
    }

    /// Build the layers `scene` records and age out the ones it no longer
    /// draws. Runs before the frame itself so each layer texture is complete
    /// (and its commands submitted) by the time the frame samples it.
    pub(crate) fn render_pending_layers(
        &mut self,
        ctx: &GpuContext,
        scene: &RenderScene,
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
                    let built = self.build_cached_layer(ctx, layer);
                    self.cached_layers.building = false;
                    let target = built?;
                    self.cached_layers.layers.insert(
                        layer.key,
                        CachedLayer {
                            target,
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
        if !self.cached_layers.layers.is_empty() {
            self.evict_cached_layers(frame);
        }
        Ok(())
    }

    fn build_cached_layer(
        &mut self,
        ctx: &GpuContext,
        layer: &LayerRender,
    ) -> Result<OffscreenTarget, RenderError> {
        let reuse = self
            .cached_layers
            .layers
            .remove(&layer.key)
            .map(|cached| cached.target)
            .filter(|target| {
                target.width() == layer.width_px
                    && target.height() == layer.height_px
                    && target.device_epoch() == ctx.device_epoch()
            });
        let target = match reuse {
            Some(target) => target,
            None => OffscreenTarget::new(ctx, layer.width_px, layer.height_px)?,
        };
        self.render_to_offscreen(ctx, &target, &layer.scene)?;
        self.image_cache.insert_external(
            cached_layer_image_key(layer.key),
            target.color_texture().clone(),
            target.color_view().clone(),
            layer.width_px,
            layer.height_px,
        );
        Ok(target)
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
                store.layers.remove(&key);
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
