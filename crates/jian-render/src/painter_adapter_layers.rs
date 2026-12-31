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

/// Default largest layer edge in physical pixels, until the host reports
/// the device limit through
/// [`PainterSceneAdapter::set_max_cached_layer_edge_px`]. Larger requests
/// paint directly.
pub const MAX_CACHED_LAYER_EDGE_PX: u32 = 4096;

/// Main-scene state parked while a cached layer records.
pub(crate) struct LayerRecording {
    key: u64,
    bounds: Rect,
    outer_ops: Vec<SceneOp>,
    outer_stack: Vec<FrameStackEntry>,
}

/// Cached-layer bookkeeping carried by [`PainterSceneAdapter`].
pub(crate) struct AdapterLayers {
    resident: HashSet<u64>,
    recording: Option<LayerRecording>,
    max_edge_px: u32,
    defer: bool,
    skipped: bool,
}

impl Default for AdapterLayers {
    fn default() -> Self {
        Self {
            resident: HashSet::new(),
            recording: None,
            max_edge_px: MAX_CACHED_LAYER_EDGE_PX,
            defer: false,
            skipped: false,
        }
    }
}

fn layer_px(bounds: Rect, dpi: f32, max_edge_px: u32) -> Option<(u32, u32)> {
    let w = (bounds.size.x * dpi).round();
    let h = (bounds.size.y * dpi).round();
    let max = max_edge_px as f32;
    (w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0 && w <= max && h <= max)
        .then_some((w as u32, h as u32))
}

impl PainterSceneAdapter {
    /// Record ordinary paint operations for optional cache hints while the
    /// GPU is being prepared. Returns whether a hint was skipped since the
    /// preceding call. The caller can request a fresh frame once ready.
    pub fn defer_cached_layers(&mut self, defer: bool) -> bool {
        self.layers.defer = defer;
        std::mem::take(&mut self.layers.skipped)
    }

    /// Declare which cached layers the renderer holds from earlier frames
    /// (`GpuRenderer::cached_layer_keys`).
    pub fn set_resident_cached_layers(&mut self, keys: impl IntoIterator<Item = u64>) {
        self.layers.resident = keys.into_iter().collect();
    }

    /// Largest layer edge the device can hold
    /// (`GpuRenderer::max_cached_layer_edge_px`).
    pub fn set_max_cached_layer_edge_px(&mut self, max_edge_px: u32) {
        self.layers.max_edge_px = max_edge_px.max(1);
    }

    pub(crate) fn draw_cached_layer_impl(&mut self, key: u64, dest: Rect) -> bool {
        // A layer may draw an earlier resident layer into itself (a pan
        // shifting last frame's pixels), never itself.
        let recording_this = self.layers.recording.as_ref().is_some_and(|r| r.key == key);
        if self.layers.defer || recording_this || !self.layers.resident.contains(&key) {
            return false;
        }
        self.scene.push_image(ImageQuadPrimitive {
            cache_key: cached_layer_image_key(key),
            encoded_bytes: None,
            frame: None,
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
        if self.layers.recording.is_some()
            || layer_px(bounds, self.dpi_scale, self.layers.max_edge_px).is_none()
        {
            return false;
        }
        if self.layers.defer {
            self.layers.skipped = true;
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
        let Some((width_px, height_px)) =
            layer_px(recording.bounds, self.dpi_scale, self.layers.max_edge_px)
        else {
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
