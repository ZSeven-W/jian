//! [`PainterSceneAdapter`] side of retained cached layers: recording a layer
//! into its own scene and drawing a resident layer as one image quad.

use std::collections::HashSet;

use jian_widgets::Rect;

use crate::cached_layers::cached_layer_image_key;
use crate::painter_adapter::{FrameStackEntry, PainterSceneAdapter};
use crate::scene::{LayerRender, RenderScene, SceneOp};
use crate::types::{
    Affine2D, Color4, CornerRadii, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, RectF,
};

/// Largest layer edge in physical pixels. Larger requests paint directly.
pub const MAX_CACHED_LAYER_EDGE_PX: u32 = 4096;

/// Main-scene state parked while a cached layer records.
pub(crate) struct LayerRecording {
    key: u64,
    bounds: Rect,
    outer_ops: Vec<SceneOp>,
    outer_stack: Vec<FrameStackEntry>,
}

/// Cached-layer bookkeeping carried by [`PainterSceneAdapter`].
#[derive(Default)]
pub(crate) struct AdapterLayers {
    resident: HashSet<u64>,
    recording: Option<LayerRecording>,
}

fn layer_px(bounds: Rect, dpi: f32) -> Option<(u32, u32)> {
    let w = (bounds.size.x * dpi).ceil();
    let h = (bounds.size.y * dpi).ceil();
    let max = MAX_CACHED_LAYER_EDGE_PX as f32;
    (w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0 && w <= max && h <= max)
        .then_some((w as u32, h as u32))
}

impl PainterSceneAdapter {
    /// Declare which cached layers the renderer holds from earlier frames
    /// (`GpuRenderer::cached_layer_keys`).
    pub fn set_resident_cached_layers(&mut self, keys: impl IntoIterator<Item = u64>) {
        self.layers.resident = keys.into_iter().collect();
    }

    pub(crate) fn draw_cached_layer_impl(&mut self, key: u64, dest: Rect) -> bool {
        if self.layers.recording.is_some() || !self.layers.resident.contains(&key) {
            return false;
        }
        self.scene.push_image(ImageQuadPrimitive {
            cache_key: cached_layer_image_key(key),
            encoded_bytes: None,
            rect: RectF::from_widget(dest),
            radii: CornerRadii::ZERO,
            mode: ImageFitMode::Stretch,
            uv_transform: None,
            tile_scale: 1.0,
            adjustments: ImageColorAdjustments::default(),
            opacity: 1.0,
        });
        true
    }

    pub(crate) fn begin_cached_layer_impl(&mut self, key: u64, bounds: Rect) -> bool {
        if self.layers.recording.is_some() || layer_px(bounds, self.dpi_scale).is_none() {
            return false;
        }
        self.layers.recording = Some(LayerRecording {
            key,
            bounds,
            outer_ops: std::mem::take(&mut self.scene.ops),
            outer_stack: std::mem::take(&mut self.stack),
        });
        true
    }

    pub(crate) fn end_cached_layer_impl(&mut self) {
        let Some(recording) = self.layers.recording.take() else {
            return;
        };
        // Close whatever the layer content left open so it stays balanced.
        while let Some(entry) = self.stack.pop() {
            match entry {
                FrameStackEntry::Save => self.scene.restore(),
                FrameStackEntry::Layer => self.scene.pop_layer(),
            }
        }
        let layer_ops = std::mem::replace(&mut self.scene.ops, recording.outer_ops);
        self.stack = recording.outer_stack;
        let Some((width_px, height_px)) = layer_px(recording.bounds, self.dpi_scale) else {
            return;
        };
        let mut scene = RenderScene::new(Color4::TRANSPARENT);
        scene.save();
        scene.concat_transform(Affine2D::scale(self.dpi_scale, self.dpi_scale));
        scene.concat_transform(Affine2D::translation(
            -recording.bounds.origin.x,
            -recording.bounds.origin.y,
        ));
        scene.ops.extend(layer_ops);
        scene.restore();
        self.scene.push(SceneOp::RenderLayer(Box::new(LayerRender {
            key: recording.key,
            width_px,
            height_px,
            scene,
        })));
        self.layers.resident.insert(recording.key);
    }
}
