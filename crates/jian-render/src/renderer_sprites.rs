//! Batched instance preparation for analytic shadows and atlas sprites,
//! split out of `renderer.rs`'s scene walk.

use jian_gpu::wgpu;

use crate::error::RenderError;
use crate::flush::PendingDraw;
use crate::pipelines::{ShadowInstance, SpriteInstance};
use crate::renderer::GpuRenderer;
use crate::types::{
    Affine2D, AtlasSpritePrimitive, CornerRadii, RectF, ShadowKind, ShadowPrimitive, SpriteFormat,
};

type AnalyticClip = Option<(Affine2D, RectF, CornerRadii)>;

impl GpuRenderer {
    pub(crate) fn prep_shadow(
        &mut self,
        pending: &mut Vec<PendingDraw>,
        shadow: &ShadowPrimitive,
        transform: Affine2D,
        analytic_clip: AnalyticClip,
        stencil_depth: u32,
    ) {
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        let inst = ShadowInstance {
            bounds: shadow.rect.to_array(),
            radii: shadow.radii.0,
            color: shadow.color.to_array(),
            params: [
                shadow.offset[0],
                shadow.offset[1],
                shadow.blur_sigma,
                shadow.spread,
            ],
            ids: [
                xf_id,
                clip_id,
                u32::from(shadow.kind == ShadowKind::Inner),
                stencil_depth,
            ],
        };
        if let Some(PendingDraw::Shadows(list)) = pending.last_mut() {
            if list.last().map(|s| s.ids[3]) == Some(inst.ids[3]) {
                list.push(inst);
                return;
            }
        }
        pending.push(PendingDraw::Shadows(vec![inst]));
    }

    /// Queue one glyph/icon sprite. Returns `false` when nothing was queued:
    /// the sprite has no raster, or this frame alone filled the atlas (the
    /// sprite is dropped rather than failing the whole frame).
    pub(crate) fn prep_sprite(
        &mut self,
        queue: &wgpu::Queue,
        pending: &mut Vec<PendingDraw>,
        sprite: &AtlasSpritePrimitive,
        transform: Affine2D,
        analytic_clip: AnalyticClip,
        stencil_depth: u32,
    ) -> Result<bool, RenderError> {
        let entry = if let Some(hit) = self.glyph_atlas.get(sprite.format, sprite.key) {
            hit
        } else if let Some(upload) = &sprite.upload {
            match self.glyph_atlas.insert(
                queue,
                sprite.format,
                sprite.key,
                upload.width,
                upload.height,
                &upload.pixels,
            ) {
                Ok(entry) => entry,
                Err(RenderError::AtlasFull) => return Ok(false),
                Err(err) => return Err(err),
            }
        } else {
            return Ok(false);
        };
        let xf_id = self.transform_table.push(transform);
        let clip_id = self.push_analytic_clip(analytic_clip);
        let inst = SpriteInstance {
            bounds: sprite.rect.to_array(),
            uv_rect: entry.uv_rect,
            color: sprite.color.to_array(),
            ids: [
                xf_id,
                clip_id,
                u32::from(sprite.format == SpriteFormat::ColorRgba8),
                stencil_depth,
            ],
        };
        if let Some(PendingDraw::Sprites(list)) = pending.last_mut() {
            if list.last().map(|s| s.ids[3]) == Some(inst.ids[3]) {
                list.push(inst);
                return Ok(true);
            }
        }
        pending.push(PendingDraw::Sprites(vec![inst]));
        Ok(true)
    }
}
