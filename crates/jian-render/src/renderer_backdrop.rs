//! `BackdropBlur` layers for [`crate::GpuRenderer`].
//!
//! A backdrop blur only ever shows through the clip it is pushed under (the
//! node silhouette, intersected with its ancestors' clips; see
//! `renderer_layer_clip`). So the layer covers just that clip's pixel bounds,
//! and only those bounds plus the blur's reach are copied out of the parent
//! and blurred. A glass button then blurs a few thousand pixels, not the whole
//! parent target. Without a clip, or when the parent cannot be copied from,
//! the layer falls back to blurring the whole parent.

use jian_gpu::{wgpu, GpuContext, TransientTexture};

use crate::error::RenderError;
use crate::flush::PendingDraw;
use crate::render_pass_graph::{blit_layer_over_target, run_dual_kawase_blur, BlitMode};
use crate::renderer::{ActiveLayer, ActiveLayerKind, GpuRenderer, StencilClipEntry};
use crate::renderer_layers::DirtyState;
use crate::types::{Affine2D, CornerRadii, PathSeg, RectF};

/// Pixel rect `(x, y, w, h)` inside a target.
type PxRect = (u32, u32, u32, u32);

/// How far the Dual-Kawase blur reaches, in pixels, for `sigma`: the source
/// needs this much margin around the region so its edges blur exactly as
/// they would in a whole-target blur.
pub(crate) fn backdrop_blur_reach(sigma: f32) -> u32 {
    let passes: u32 = if sigma <= 2.0 {
        1
    } else if sigma <= 6.0 {
        2
    } else if sigma <= 16.0 {
        3
    } else {
        4
    };
    ((sigma * 3.0).ceil() as u32).max(3 << passes) + 2
}

fn grow(bounds: &mut Option<[f32; 4]>, [x, y]: [f32; 2]) {
    let b = bounds.get_or_insert([x, y, x, y]);
    b[0] = b[0].min(x);
    b[1] = b[1].min(y);
    b[2] = b[2].max(x);
    b[3] = b[3].max(y);
}

fn intersect(a: Option<[f32; 4]>, b: [f32; 4]) -> [f32; 4] {
    match a {
        None => b,
        Some(a) => [
            a[0].max(b[0]),
            a[1].max(b[1]),
            a[2].min(b[2]),
            a[3].min(b[3]),
        ],
    }
}

/// Pixel bounds of the active clip in a `target`-sized space: the analytic
/// clip and every stencil entry intersected, each entry bounded by its
/// transformed control points (conservative for curves). `None` when nothing
/// clips.
pub(crate) fn clip_pixel_bounds(
    analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
    stencil_stack: &[StencilClipEntry],
    target: (u32, u32),
) -> Option<PxRect> {
    let mut clip: Option<[f32; 4]> = None;
    if let Some((xf, r, _)) = analytic_clip {
        let mut b = None;
        for (x, y) in [
            (r.x, r.y),
            (r.x + r.w, r.y),
            (r.x, r.y + r.h),
            (r.x + r.w, r.y + r.h),
        ] {
            grow(&mut b, xf.transform_point(x, y));
        }
        clip = b.map(|b| intersect(clip, b));
    }
    for entry in stencil_stack {
        let mut b = None;
        for seg in &entry.segments {
            let points: &[[f32; 2]] = match seg {
                PathSeg::MoveTo(p) | PathSeg::LineTo(p) => std::slice::from_ref(p),
                PathSeg::QuadTo(a, b) => &[*a, *b][..],
                PathSeg::CubicTo(a, b, c) => &[*a, *b, *c][..],
                PathSeg::Close => &[],
            };
            for p in points {
                grow(&mut b, entry.transform.transform_point(p[0], p[1]));
            }
        }
        if let Some(b) = b {
            clip = Some(intersect(clip, b));
        }
    }
    let [x0, y0, x1, y1] = clip?;
    let (tw, th) = (target.0 as f32, target.1 as f32);
    let x0 = x0.floor().clamp(0.0, tw);
    let y0 = y0.floor().clamp(0.0, th);
    let x1 = x1.ceil().clamp(0.0, tw);
    let y1 = y1.ceil().clamp(0.0, th);
    Some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// `region` grown by `pad` on every side, clamped to `target`.
fn padded(region: PxRect, pad: u32, target: (u32, u32)) -> PxRect {
    let (x, y, w, h) = region;
    let x0 = x.saturating_sub(pad);
    let y0 = y.saturating_sub(pad);
    let x1 = (x + w + pad).min(target.0);
    let y1 = (y + h + pad).min(target.1);
    (x0, y0, x1 - x0, y1 - y0)
}

impl GpuRenderer {
    /// Flush the active target and push a `BackdropBlur` layer initialised
    /// with the Dual-Kawase blurred parent backdrop under the active clip.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_backdrop_blur_layer(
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
        root_color_view: &wgpu::TextureView,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        root_viewport: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        sigma: f32,
    ) -> Result<(), RenderError> {
        let (vw, vh) = root_viewport;
        self.flush_current(
            ctx,
            encoder,
            pending,
            layer_stack,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            (vw, vh),
            format,
            sample_count,
        )?;
        dirty.clear();
        let (src_texture, src_view, src_bucket, parent_bbox) = match layer_stack.last() {
            Some(p) => (
                &p.texture.color_texture,
                &p.texture.color_view,
                (p.texture.bucket.width, p.texture.bucket.height),
                p.bbox,
            ),
            None => (
                root_color_texture,
                root_color_view,
                (vw, vh),
                (0, 0, vw, vh),
            ),
        };
        let parent_size = (parent_bbox.2, parent_bbox.3);

        // Region the layer covers, in parent pixels, and the source rect it blurs.
        let region = clip_pixel_bounds(*analytic_clip, stencil_stack, parent_size)
            .filter(|r| (r.2, r.3) != parent_size);
        let copyable = src_texture.usage().contains(wgpu::TextureUsages::COPY_SRC)
            && src_texture.sample_count() == 1;
        let region = region.filter(|_| copyable);
        let (layer_rect, source) = match region {
            Some(r) if r.2 == 0 || r.3 == 0 => (r, None),
            Some(r) => (r, Some(padded(r, backdrop_blur_reach(sigma), parent_size))),
            None => ((0, 0, parent_size.0, parent_size.1), None),
        };
        let (lx, ly, lw, lh) = layer_rect;

        let pipelines = self
            .pipelines
            .get(&(format, sample_count))
            .expect("pipeline");
        let blurred: Option<(TransientTexture, (u32, u32))> = if lw == 0 || lh == 0 {
            None
        } else if let Some((sx, sy, sw, sh)) = source {
            let copy = self.transient_pool.acquire(ctx, sw, sh, 1, false)?;
            if copy.color_texture.format() != src_texture.format() {
                // Formats differ (e.g. an sRGB swapchain): blur through a
                // sampled draw of the whole parent instead.
                self.transient_pool.release(copy);
                None
            } else {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: src_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: sx, y: sy, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &copy.color_texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: sw,
                        height: sh,
                        depth_or_array_layers: 1,
                    },
                );
                let out = run_dual_kawase_blur(
                    ctx,
                    encoder,
                    pipelines,
                    &mut self.frame_arena,
                    &mut self.transient_pool,
                    &self.linear_sampler,
                    &copy.color_view,
                    (copy.bucket.width, copy.bucket.height),
                    (sw, sh),
                    sigma,
                )?;
                self.transient_pool.release(copy);
                Some((out, (lx - sx, ly - sy)))
            }
        } else {
            None
        };
        // Fallback: blur the whole parent and keep only the layer's rect.
        let (blurred, src_origin) = match blurred {
            Some(b) => b,
            None => {
                let out = run_dual_kawase_blur(
                    ctx,
                    encoder,
                    pipelines,
                    &mut self.frame_arena,
                    &mut self.transient_pool,
                    &self.linear_sampler,
                    src_view,
                    src_bucket,
                    parent_size,
                    sigma,
                )?;
                (out, (lx, ly))
            }
        };

        let tex = self
            .transient_pool
            .acquire(ctx, lw.max(1), lh.max(1), sample_count, true)?;
        let (bw, bh) = (blurred.bucket.width as f32, blurred.bucket.height as f32);
        blit_layer_over_target(
            ctx,
            encoder,
            pipelines,
            &mut self.frame_arena,
            &self.linear_sampler,
            &blurred.color_view,
            [src_origin.0 as f32 / bw, src_origin.1 as f32 / bh],
            [lw as f32 / bw, lh as f32 / bh],
            &self.transparent_view,
            tex.render_view(),
            tex.resolve_target(),
            tex.depth_stencil_view.as_ref(),
            (0, 0, lw, lh),
            1.0,
            BlitMode::Normal,
            true,
        );
        self.transient_pool.release(blurred);
        let saved_transform = *cur_transform;
        *cur_transform = Affine2D::translation(-(lx as f32), -(ly as f32)).concat(saved_transform);
        layer_stack.push(ActiveLayer {
            kind: ActiveLayerKind::BackdropBlur,
            texture: tex,
            bbox: (parent_bbox.0 + lx, parent_bbox.1 + ly, lw, lh),
            needs_clear: false,
            saved_transform,
            saved_stencil_stack: std::mem::take(stencil_stack),
            saved_analytic_clip: analytic_clip.take(),
            saved_pending: std::mem::take(pending),
            saved_dirty: std::mem::take(dirty),
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_bounds_intersect_analytic_and_stencil_clips() {
        let analytic = Some((
            Affine2D::translation(10.0, 0.0),
            RectF::new(0.0, 0.0, 50.0, 40.0),
            CornerRadii::ZERO,
        ));
        let stencil = [StencilClipEntry {
            segments: vec![
                PathSeg::MoveTo([30.0, 20.0]),
                PathSeg::LineTo([200.0, 20.0]),
                PathSeg::LineTo([200.0, 90.0]),
                PathSeg::Close,
            ],
            fill_rule: crate::types::FillRule::NonZero,
            transform: Affine2D::IDENTITY,
        }];
        assert_eq!(
            clip_pixel_bounds(analytic, &stencil, (100, 100)),
            Some((30, 20, 30, 20))
        );
        assert_eq!(
            clip_pixel_bounds(None, &stencil, (100, 100)),
            Some((30, 20, 70, 70))
        );
        assert_eq!(clip_pixel_bounds(None, &[], (100, 100)), None);
    }

    #[test]
    fn padded_region_is_clamped_to_the_target() {
        assert_eq!(padded((10, 10, 20, 20), 16, (100, 40)), (0, 0, 46, 40));
        assert!(backdrop_blur_reach(10.0) >= 30);
    }
}
