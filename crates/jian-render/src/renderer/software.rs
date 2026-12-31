//! Direct presentation for flat UI on software Vulkan. Reuse the existing
//! shaped glyph masks and upload the composed UNORM bytes in one submission.
//! No texture writes occur until the entire scene has been validated.
mod shape;
pub mod updates;
use super::{wgpu, Affine2D, Color4, GpuContext, GpuRenderer, RectF, RenderScene, SceneOp};
use crate::types::{ClipShape, QuadFill, SpriteFormat};

#[derive(Default)]
/// Scratch storage for software compositing of pixel-aligned UI content.
/// A host can fall back to the normal renderer if a frame is unsupported.
pub struct FlatFrame {
    pixels: Vec<u32>,
    stack: Vec<State>,
    pub(super) submitted: bool,
    rejected: Option<(usize, &'static str)>,
}

impl GpuRenderer {
    /// Whether the most recent UI presentation used a direct pixel upload.
    pub fn last_present_was_upload(&self) -> bool {
        self.software.submitted
    }
}

#[derive(Clone, Copy)]
struct State {
    clip: Area,
    mask: Option<shape::Shape>,
    xf: Affine2D,
}

#[derive(Clone, Copy)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Area {
    fn intersect(self, clip: Self) -> Self {
        Self {
            left: self.left.max(clip.left),
            top: self.top.max(clip.top),
            right: self.right.min(clip.right),
            bottom: self.bottom.min(clip.bottom),
        }
    }

    // Text is rasterized at device resolution then divided by DPR. A
    // multiply back may be a few ulps off, even for an aligned glyph.
    fn glyph(rect: RectF, xf: Affine2D) -> Option<Self> {
        let [sx, xy, yx, sy, _, _] = xf.0;
        if !(sx > 0. && sy > 0. && xy == 0. && yx == 0.) {
            return None;
        }
        let [x, y] = xf.transform_point(rect.x, rect.y);
        let [w, h] = [sx * rect.w, sy * rect.h];
        let aligned =
            |v: f32| (v - v.round()).abs() <= (4. * f32::EPSILON * v.abs().max(1.)).min(0.001);
        if ![x, y, w, h].into_iter().all(aligned) {
            return None;
        }
        Self::from_rect(
            RectF::new(x.round(), y.round(), w.round(), h.round()),
            Affine2D::IDENTITY,
        )
    }

    fn from_rect(rect: RectF, xf: Affine2D) -> Option<Self> {
        let [sx, xy, yx, sy, _, _] = xf.0;
        if !(sx > 0. && sy > 0. && xy == 0. && yx == 0. && rect.w >= 0. && rect.h >= 0.) {
            return None;
        }
        let [x, y] = xf.transform_point(rect.x, rect.y);
        let [r, b] = xf.transform_point(rect.x + rect.w, rect.y + rect.h);
        // Rotations, fractional edges and subpixel resampling need the shader.
        if ![x, y, r, b]
            .iter()
            .all(|v| v.abs() <= 65536. && v.fract() == 0.)
        {
            return None;
        }
        Some(Self {
            left: x as i32,
            top: y as i32,
            right: r as i32,
            bottom: b as i32,
        })
    }
}

fn channels(color: Color4, bgra: bool) -> Option<[f32; 4]> {
    let mut rgba = color.to_array();
    if !rgba.iter().all(|v| (0.0..=1.).contains(v)) {
        return None;
    }
    if bgra {
        rgba.swap(0, 2);
    }
    Some(rgba)
}

fn pack([r, g, b, a]: [f32; 4]) -> u32 {
    u32::from_ne_bytes([r * a, g * a, b * a, a].map(|v| (v * 255.).round() as u8))
}

fn over(pixel: &mut u32, color: [f32; 4], coverage: f32) {
    let a = color[3] * coverage;
    if a <= 1e-4 {
        return;
    }
    let mut dest = pixel.to_ne_bytes();
    for i in 0..4 {
        let src = if i == 3 { 1. } else { color[i] };
        dest[i] = (src * (a * 255.) + (dest[i] as f32) * (1. - a)).round() as u8;
    }
    *pixel = u32::from_ne_bytes(dest);
}

impl FlatFrame {
    /// Zero-based index of the rejected operation and a stable diagnostic
    /// code. Frame limits and unbalanced saves point to the end of the list.
    pub fn fallback(&self) -> Option<(usize, &'static str)> {
        self.rejected
    }

    /// Compose in premultiplied BGRA8 order for native raster surfaces. The
    /// returned slice contains tightly packed rows until the next draw.
    pub fn bgra8(&mut self, size: (u32, u32), scene: &RenderScene) -> Option<&[u8]> {
        self.compose(size, wgpu::TextureFormat::Bgra8Unorm, scene)?;
        Some(bytemuck::cast_slice(&self.pixels))
    }

    pub(super) fn upload(
        &mut self,
        ctx: &GpuContext,
        target: &wgpu::Texture,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        scene: &RenderScene,
    ) -> bool {
        let queued = self.queue_upload(ctx, target, size, format, scene);
        if queued {
            ctx.queue().submit([]);
        }
        queued
    }

    /// The caller must submit the pending write along with its render pass.
    pub(super) fn queue_upload(
        &mut self,
        ctx: &GpuContext,
        target: &wgpu::Texture,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        scene: &RenderScene,
    ) -> bool {
        if !target.usage().contains(wgpu::TextureUsages::COPY_DST)
            || target.sample_count() != 1
            || (target.width(), target.height()) != size
            || target.format().remove_srgb_suffix() != format
            || self.compose(size, format, scene).is_none()
        {
            return false;
        }
        let (w, h) = size;
        ctx.queue().write_texture(
            target.as_image_copy(),
            bytemuck::cast_slice(&self.pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        true
    }

    fn compose(
        &mut self,
        (w, h): (u32, u32),
        format: wgpu::TextureFormat,
        scene: &RenderScene,
    ) -> Option<()> {
        self.rejected = Some((scene.ops.len(), "frame_limits"));
        let bgra = match format {
            wgpu::TextureFormat::Bgra8Unorm => true,
            wgpu::TextureFormat::Rgba8Unorm => false,
            _ => return None,
        };
        // Bound memory per window and avoid a full-screen fill on unsupported scenes.
        if w == 0
            || h == 0
            || w > 16384
            || h > 16384
            || w * h > 4096 * 2160
            || scene.ops.len() > 32768
        {
            return None;
        }
        if let Some((index, reason)) = scene
            .ops
            .iter()
            .enumerate()
            .find_map(|(i, op)| unsupported(op).map(|why| (i, why)))
        {
            self.rejected = Some((index, reason));
            return None;
        }
        let mut state = State {
            mask: None,
            clip: Area {
                left: 0,
                top: 0,
                right: w as i32,
                bottom: h as i32,
            },
            xf: Affine2D::IDENTITY,
        };
        let stride = w as usize;
        // Fold an opaque full-viewport first fill into the buffer clear, as
        // the GPU path does. A transparent, transformed or clipped fill stays.
        let root = match scene.ops.first() {
            Some(SceneOp::SdfQuad(q)) => {
                crate::renderer_prep::initial_fill(q, (w, h), state.xf, None)
            }
            _ => None,
        };
        let clear = pack(channels(root.unwrap_or(scene.clear_color), bgra)?);
        self.pixels.clear();
        self.pixels.resize(stride * h as usize, clear);
        self.stack.clear();
        let mut last_gamma = 0.;
        let mut mask = [0f32; 256];
        for (index, op) in scene
            .ops
            .iter()
            .enumerate()
            .skip(usize::from(root.is_some()))
        {
            self.rejected = Some((index, "geometry"));
            match op {
                SceneOp::Save => self.stack.push(state),
                SceneOp::Restore => state = self.stack.pop()?,
                SceneOp::ConcatTransform(xf) => state.xf = state.xf.concat(*xf),
                SceneOp::PushClip(ClipShape::Rect(rect)) => {
                    state.clip_to(*rect, crate::types::CornerRadii::ZERO)?;
                }
                SceneOp::PushClip(ClipShape::RoundRect { rect, radii }) => {
                    state.clip_to(*rect, *radii)?;
                }
                SceneOp::SdfQuad(q) => self.draw_quad(stride, state, q, bgra)?,
                SceneOp::AnalyticShadow(shadow) => self.drop_shadow(stride, state, shadow, bgra)?,
                SceneOp::CrispLine(line) => self.separator(stride, state, line, bgra)?,
                SceneOp::AtlasSprite(g) => {
                    self.rejected = Some((index, "glyph_geometry"));
                    let pixels = g.upload.as_ref()?;
                    let rect = Area::glyph(g.rect, state.xf)?;
                    if pixels.width != (rect.right - rect.left) as u32
                        || pixels.height != (rect.bottom - rect.top) as u32
                        || (pixels.width as usize).checked_mul(pixels.height as usize)?
                            != pixels.pixels.len()
                    {
                        return None;
                    }
                    let area = rect.intersect(state.clip);
                    if area.left >= area.right || area.top >= area.bottom {
                        continue;
                    }
                    let rgba = channels(g.color, bgra)?;
                    // Same luminance and grayscale coverage curve as atlas_sprite.wgsl.
                    let luma = g.color.r * 0.2126 + g.color.g * 0.7152 + g.color.b * 0.0722;
                    let gamma = 0.85 + 0.30 * luma.clamp(0., 1.);
                    if last_gamma != gamma {
                        for (i, m) in mask.iter_mut().enumerate() {
                            *m = (i as f32 / 255.).powf(gamma);
                        }
                        last_gamma = gamma;
                    }
                    for y in area.top..area.bottom {
                        let dst = y as usize * stride + area.left as usize;
                        let src = (y - rect.top) as usize * pixels.width as usize
                            + (area.left - rect.left) as usize;
                        let count = (area.right - area.left) as usize;
                        for (offset, (pixel, &cov)) in self.pixels[dst..dst + count]
                            .iter_mut()
                            .zip(&pixels.pixels[src..src + count])
                            .enumerate()
                        {
                            let clip = state
                                .mask
                                .map_or(1., |m| m.mask(area.left + offset as i32, y));
                            over(pixel, rgba, mask[cov as usize] * clip);
                        }
                    }
                }
                _ => return None,
            }
        }
        self.rejected = (!self.stack.is_empty()).then_some((scene.ops.len(), "unbalanced_save"));
        self.stack.is_empty().then_some(())
    }
}

// Use the same signed distance and one-pixel smoothstep as sdf_quad.wgsl.
// Only the two corner strips can be partially covered on a given scanline.
// Keep the middle a bulk fill and evaluate distances against the unclipped box.
fn fill(
    pixels: &mut [u32],
    stride: usize,
    rect: Area,
    area: Area,
    radii: [f32; 4],
    color: [f32; 4],
) {
    let opaque = pack(color);
    let half = (rect.right - rect.left) / 2;
    for y in area.top..area.bottom {
        let top = y - rect.top;
        let bottom = rect.bottom - 1 - y;
        let dy = top.min(bottom) as f32 + 0.5;
        let (left, right) = if top < bottom {
            (radii[0], radii[1])
        } else {
            (radii[3], radii[2])
        };
        let extent = |r: f32| if dy < r { half.min(r.ceil() as i32) } else { 0 };
        let x0 = (rect.left + extent(left)).clamp(area.left, area.right);
        let x1 = (rect.right - extent(right)).clamp(area.left, area.right);
        let row = &mut pixels[y as usize * stride..][..stride];
        row[x0 as usize..x1 as usize].fill(opaque);
        for x in area.left..x0 {
            corner(
                &mut row[x as usize],
                color,
                left,
                (x - rect.left) as f32 + 0.5,
                dy,
            );
        }
        for x in x1..area.right {
            corner(
                &mut row[x as usize],
                color,
                right,
                (rect.right - x) as f32 - 0.5,
                dy,
            );
        }
    }
}

fn corner(pixel: &mut u32, color: [f32; 4], radius: f32, dx: f32, dy: f32) {
    let x = (radius - dx).max(0.);
    let y = (radius - dy).max(0.);
    let t = (radius + 0.5 - (x * x + y * y).sqrt()).clamp(0., 1.);
    over(pixel, color, t * t * (3. - 2. * t));
}

fn unsupported(op: &SceneOp) -> Option<&'static str> {
    match op {
        SceneOp::Save
        | SceneOp::Restore
        | SceneOp::ConcatTransform(_)
        | SceneOp::PushClip(ClipShape::Rect(_) | ClipShape::RoundRect { .. }) => None,
        SceneOp::SdfQuad(q) if !matches!(q.fill, QuadFill::None | QuadFill::Solid(_)) => {
            Some("gradient")
        }
        SceneOp::SdfQuad(q)
            if !(0.0..=1.0).contains(&q.opacity)
                || !(0.0..=65536.).contains(&q.stroke_width)
                || !q.radii.0.iter().all(|v| v.is_finite()) =>
        {
            Some("invalid_quad")
        }
        SceneOp::SdfQuad(_) => None,
        SceneOp::AtlasSprite(g) if g.format == SpriteFormat::AlphaR8 && g.upload.is_some() => None,
        SceneOp::AtlasSprite(_) => Some("atlas_format"),
        SceneOp::PushClip(_) => Some("clip_shape"),
        SceneOp::ImageQuad(_) => Some("image"),
        SceneOp::AnalyticShadow(s) if s.kind == crate::types::ShadowKind::Drop => None,
        SceneOp::AnalyticShadow(_) => Some("inner_shadow"),
        SceneOp::CrispLine(l)
            if l.cap == crate::types::StrokeCap::Butt && (l.dash_len <= 0. || l.gap_len <= 0.) =>
        {
            None
        }
        SceneOp::CrispLine(_) => Some("line"),
        SceneOp::VectorPath(_) => Some("path"),
        SceneOp::Viewport3d(..) => Some("viewport_3d"),
        SceneOp::PushBackdropBlurLayer { .. } | SceneOp::PushBlurLayer { .. } => Some("blur"),
        SceneOp::CustomShader(_) => Some("custom_shader"),
        SceneOp::MeshGradient(_) => Some("mesh_gradient"),
        SceneOp::SolidRects { .. } => Some("solid_batch"),
        _ => Some("layer"),
    }
}

#[cfg(test)]
mod tests;
