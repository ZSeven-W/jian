//! Clip the content of an offscreen layer to the clip that was active when the
//! layer was pushed, before the layer composites back into its parent.
//!
//! Pushing a layer hands it a fresh target and takes the analytic clip and the
//! stencil stack with it, so nothing drawn inside the layer is clipped by its
//! ancestors, and the pop blit itself carries no clip either. Without this
//! pass an opacity layer escapes a `clipContent` frame, and a backdrop-blur
//! layer (initialised with the whole blurred parent) overwrites everything
//! outside the node it belongs to.
//!
//! The pass reuses the existing mask machinery: it opens an alpha mask-source
//! layer over the content layer, replays the saved clip state inside it (the
//! stencil entries plus the analytic clip, so their intersection comes out
//! exactly as the clip pipeline would produce it), fills the whole mask with
//! opaque white under that clip, and pops it, which composites DstIn into the
//! content layer.

use jian_gpu::{wgpu, GpuContext};

use crate::error::RenderError;
use crate::flush::PendingDraw;
use crate::renderer::{ActiveLayer, ActiveLayerKind, GpuRenderer, StencilClipEntry};
use crate::renderer_layers::DirtyState;
use crate::renderer_prep::push_sdf_quad_cmd;
use crate::types::{Affine2D, Color4, CornerRadii, MaskMode, QuadFill, RectF, SdfQuadPrimitive};

/// Whether the top layer must be masked by its saved clip before it pops.
///
/// Blur layers are left out: their content spreads past its bounds when the
/// blur runs at pop time, so a pre-blur mask would not keep the result inside
/// the clip. Mask sources are masks themselves.
pub(crate) fn layer_needs_clip_mask(layer: &ActiveLayer) -> bool {
    let clips = layer.saved_analytic_clip.is_some() || !layer.saved_stencil_stack.is_empty();
    clips
        && matches!(
            layer.kind,
            ActiveLayerKind::Composite { .. }
                | ActiveLayerKind::ScratchComposite { .. }
                | ActiveLayerKind::BackdropBlur
        )
}

/// Root-space pixel rect the mask must cover for `layer`.
fn mask_bbox(layer: &ActiveLayer) -> (u32, u32, u32, u32) {
    match layer.kind {
        // The scratch target is root-sized and shared; mask only this layer's rect so
        // the DstIn pass leaves the rest of the batch alone.
        ActiveLayerKind::ScratchComposite { layer_rect, .. } => layer_rect,
        _ => layer.bbox,
    }
}

impl GpuRenderer {
    /// Mask the top layer of `layer_stack` to the clip it was pushed under.
    ///
    /// Call at `PopLayer`, while `pending` / `dirty` / `stencil_stack` /
    /// `analytic_clip` / `cur_transform` still describe the inside of the
    /// layer. On return they describe it again, with the layer's content
    /// clipped; the caller then pops the layer as usual.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mask_layer_to_saved_clip(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pending: &mut Vec<PendingDraw>,
        dirty: &mut DirtyState,
        layer_stack: &mut Vec<ActiveLayer>,
        cur_transform: &mut Affine2D,
        stencil_stack: &mut Vec<StencilClipEntry>,
        analytic_clip: &mut Option<(Affine2D, RectF, CornerRadii)>,
        root_color_texture: &wgpu::Texture,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        root_is_opaque: bool,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Result<(), RenderError> {
        let Some(content) = layer_stack.last() else {
            return Ok(());
        };
        if !layer_needs_clip_mask(content) {
            return Ok(());
        }
        let (mx, my, mw, mh) = mask_bbox(content);
        if mw == 0 || mh == 0 {
            return Ok(());
        }
        // The saved clip lives in the parent target's pixel space. A scratch
        // composite draws in root space, so its parent origin is the root's.
        let parent_origin = match content.kind {
            ActiveLayerKind::ScratchComposite { .. } => (0, 0),
            _ => match layer_stack
                .len()
                .checked_sub(2)
                .map(|i| layer_stack[i].bbox)
            {
                Some((px, py, _, _)) => (px, py),
                None => (0, 0),
            },
        };
        let to_mask = Affine2D::translation(
            -(mx as f32 - parent_origin.0 as f32),
            -(my as f32 - parent_origin.1 as f32),
        );
        let saved_stencil = content.saved_stencil_stack.clone();
        let saved_analytic = content
            .saved_analytic_clip
            .map(|(xf, rect, radii)| (to_mask.concat(xf), rect, radii));

        let tex = self
            .transient_pool
            .acquire(ctx, mw, mh, sample_count, true)?;
        layer_stack.push(ActiveLayer {
            kind: ActiveLayerKind::MaskSource {
                mode: MaskMode::Alpha,
            },
            texture: tex,
            bbox: (mx, my, mw, mh),
            needs_clear: true,
            saved_transform: *cur_transform,
            saved_stencil_stack: std::mem::take(stencil_stack),
            saved_analytic_clip: analytic_clip.take(),
            saved_pending: std::mem::take(pending),
            saved_dirty: std::mem::take(dirty),
        });

        for entry in saved_stencil {
            self.push_stencil_entry(
                entry.segments,
                entry.fill_rule,
                to_mask.concat(entry.transform),
                stencil_stack,
                pending,
            );
        }
        let cover = SdfQuadPrimitive {
            rect: RectF {
                x: 0.0,
                y: 0.0,
                w: mw as f32,
                h: mh as f32,
            },
            radii: CornerRadii::ZERO,
            fill: QuadFill::Solid(Color4 {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            }),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        };
        let inst = self.prepare_sdf_quad(
            ctx,
            encoder,
            pending,
            layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            root_viewport,
            format,
            sample_count,
            &cover,
            Affine2D::IDENTITY,
            saved_analytic,
            !stencil_stack.is_empty(),
            stencil_stack.len() as u32,
        )?;
        push_sdf_quad_cmd(pending, inst);
        dirty.mark_full();

        self.flush_current(
            ctx,
            encoder,
            pending,
            layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            root_viewport,
            format,
            sample_count,
            true,
        )?;
        let mut mask = layer_stack.pop().expect("mask layer just pushed");
        *cur_transform = mask.saved_transform;
        *stencil_stack = std::mem::take(&mut mask.saved_stencil_stack);
        *analytic_clip = mask.saved_analytic_clip.take();
        *pending = std::mem::take(&mut mask.saved_pending);
        *dirty = std::mem::take(&mut mask.saved_dirty);
        self.composite_popped_layer(
            ctx,
            encoder,
            mask,
            pending,
            dirty,
            layer_stack,
            root_color_texture,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            root_viewport,
            root_is_opaque,
            format,
            sample_count,
        )
    }
}
