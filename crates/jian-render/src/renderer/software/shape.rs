//! Analytic coverage in physical pixel space. Follow sdf_quad.wgsl including
//! the centered stroke and the single clip applied after fill/stroke blending.
use super::{channels, fill, over, pack, Affine2D, Area, FlatFrame, QuadFill, RectF, State};
use crate::types::{Color4, CornerRadii, LinePrimitive, SdfQuadPrimitive, ShadowPrimitive};

#[derive(Clone, Copy)]
pub(super) struct Shape {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    radii: [f32; 4],
}

fn uniform_scale(xf: Affine2D) -> Option<f32> {
    let [sx, xy, yx, sy, _, _] = xf.0;
    (xy == 0. && yx == 0. && sx == sy && (0.25..=8.).contains(&sx)).then_some(sx)
}

fn coverage(distance: f32) -> f32 {
    let t = (0.5 - distance).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Shape {
    fn new(r: RectF, radii: CornerRadii, xf: Affine2D) -> Option<Self> {
        let scale = uniform_scale(xf)?;
        let [x, y] = xf.transform_point(r.x, r.y);
        let hx = r.w * scale * 0.5;
        let hy = r.h * scale * 0.5;
        if hx < 0.
            || hy < 0.
            || ![x, y, hx, hy].iter().all(|v| v.abs() <= 65536.)
            || !radii.0.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let radii = radii.0.map(|v| (v * scale).clamp(0., hx.min(hy)));
        Some(Self {
            cx: x + hx,
            cy: y + hy,
            hx,
            hy,
            radii,
        })
    }

    fn bounds(&self, pad: f32) -> Area {
        Area {
            left: (self.cx - self.hx - pad).floor() as i32,
            top: (self.cy - self.hy - pad).floor() as i32,
            right: (self.cx + self.hx + pad).ceil() as i32,
            bottom: (self.cy + self.hy + pad).ceil() as i32,
        }
    }

    #[inline]
    fn distance(&self, x: i32, y: i32) -> f32 {
        let dx = x as f32 + 0.5 - self.cx;
        let dy = y as f32 + 0.5 - self.cy;
        let r = self.radii[match (dx < 0., dy < 0.) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        }];
        let qx = dx.abs() - self.hx + r;
        let qy = dy.abs() - self.hy + r;
        if qx <= 0. || qy <= 0. {
            qx.max(qy) - r
        } else {
            (qx * qx + qy * qy).sqrt() - r
        }
    }
    #[inline]
    pub(super) fn mask(&self, x: i32, y: i32) -> f32 {
        coverage(self.distance(x, y))
    }
}

impl State {
    pub(super) fn clip_to(&mut self, rect: RectF, radii: CornerRadii) -> Option<()> {
        if radii.is_zero() {
            if let Some(area) = Area::from_rect(rect, self.xf) {
                self.clip = self.clip.intersect(area);
                return Some(());
            }
        }
        // Keep stencil-dependent combinations on the general renderer.
        let shape = Shape::new(rect, radii, self.xf)?;
        if let Some(parent) = self.mask {
            // A rectangular ancestor that entirely contains every sample
            // affected by this clip adds no coverage factor.
            let region = self.clip.intersect(shape.bounds(0.));
            if region.left >= region.right || region.top >= region.bottom {
                self.clip = region;
                return Some(());
            }
            if [region.left, region.right - 1].into_iter().any(|x| {
                [region.top, region.bottom - 1]
                    .into_iter()
                    .any(|y| parent.mask(x, y) < 1.)
            }) {
                return None;
            }
        }
        self.clip = self.clip.intersect(shape.bounds(0.));
        self.mask = Some(shape);
        Some(())
    }
}

impl FlatFrame {
    pub(super) fn draw_quad(
        &mut self,
        stride: usize,
        state: State,
        q: &SdfQuadPrimitive,
        bgra: bool,
    ) -> Option<()> {
        let color = match q.fill {
            QuadFill::Solid(c) => c,
            QuadFill::None => Color4::TRANSPARENT,
            _ => return None,
        };
        let mut rgba = channels(color, bgra)?;
        rgba[3] *= q.opacity;
        if state.mask.is_none() && rgba[3] == 1. && q.stroke_width == 0. {
            if let Some(rect) = Area::from_rect(q.rect, state.xf) {
                let area = rect.intersect(state.clip);
                if area.left >= area.right || area.top >= area.bottom {
                    return Some(());
                }
                let scale = state.xf.0[0];
                if !q.radii.is_zero() && scale != state.xf.0[3] {
                    return None;
                }
                let limit = (rect.right - rect.left).min(rect.bottom - rect.top) as f32 * 0.5;
                let radii = q.radii.0.map(|r| (r * scale).clamp(0., limit));
                fill(&mut self.pixels, stride, rect, area, radii, rgba);
                return Some(());
            }
        }
        let shape = Shape::new(q.rect, q.radii, state.xf)?;
        let mut stroke = channels(q.stroke_color, bgra)?;
        stroke[3] *= q.opacity;
        let half = 0.5 * q.stroke_width * state.xf.0[0];
        let bounds = shape.bounds(half).intersect(state.clip);
        if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
            return Some(());
        }
        let full = pack(rgba);
        let radius = shape.radii.into_iter().fold(0., f32::max);
        // Entirely interior pixels need neither a distance calculation nor
        // a visit at all for outlines. Preserve subpixel antialiasing at edges.
        let margin = radius.max(half + 0.5);
        let inner_l = (shape.cx - shape.hx + margin).ceil() as i32;
        let inner_r = (shape.cx + shape.hx - margin).floor() as i32;
        let x0 = inner_l.clamp(bounds.left, bounds.right);
        let x1 = inner_r.clamp(x0, bounds.right);
        for y in bounds.top..bounds.bottom {
            let row = &mut self.pixels[y as usize * stride..][..stride];
            let bulk = state.mask.is_none()
                && (rgba[3] == 0. || rgba[3] == 1.)
                && (y as f32 + 0.5 - shape.cy).abs() <= shape.hy - margin;
            let (left, right) = if bulk {
                (x0, x1)
            } else {
                (bounds.right, bounds.right)
            };
            if bulk && rgba[3] == 1. {
                row[left as usize..right as usize].fill(full);
            }
            for x in (bounds.left..left).chain(right..bounds.right) {
                let d = shape.distance(x, y);
                let sa = if half > 0. {
                    stroke[3] * coverage(d.abs() - half)
                } else {
                    0.
                };
                let fa = rgba[3] * coverage(d) * (1. - sa);
                let mask = state.mask.map_or(1., |m| m.mask(x, y));
                let alpha = (sa + fa) * mask;
                if alpha <= 1e-4 {
                    continue;
                }
                let pixel = &mut row[x as usize];
                let mut dst = pixel.to_ne_bytes();
                for i in 0..4 {
                    let src = if i == 3 {
                        alpha
                    } else {
                        (stroke[i] * sa + rgba[i] * fa) * mask
                    };
                    dst[i] = (src * 255. + dst[i] as f32 * (1. - alpha)).round() as u8;
                }
                *pixel = u32::from_ne_bytes(dst);
            }
        }
        Some(())
    }
}

// Straight separators are specified in physical pixels by crisp_line.wgsl.
// Leave dashes and arbitrary slopes to the full pipeline.
impl FlatFrame {
    pub(super) fn separator(
        &mut self,
        stride: usize,
        state: State,
        line: &LinePrimitive,
        bgra: bool,
    ) -> Option<()> {
        let [x, y] = state.xf.transform_point(line.from[0], line.from[1]);
        let [u, v] = state.xf.transform_point(line.to[0], line.to[1]);
        if ![x, y, u, v, line.width].iter().all(|n| n.abs() <= 65536.) || (x != u && y != v) {
            return None;
        }
        if x == u && y == v {
            return Some(());
        }
        let half = (line.width * 0.5).max(0.5);
        let (hx, hy) = if y == v {
            ((x - u).abs() * 0.5, half)
        } else {
            (half, (y - v).abs() * 0.5)
        };
        let line_box = Shape {
            cx: (x + u) * 0.5,
            cy: (y + v) * 0.5,
            hx,
            hy,
            radii: [0.; 4],
        };
        let area = line_box.bounds(0.).intersect(state.clip);
        let color = channels(line.color, bgra)?;
        for j in area.top..area.bottom {
            for i in area.left..area.right {
                let along = (i as f32 + 0.5 - line_box.cx).abs() - hx;
                let perp = (j as f32 + 0.5 - line_box.cy).abs() - hy;
                let alpha = coverage(along.max(perp)) * state.mask.map_or(1., |m| m.mask(i, j));
                over(
                    &mut self.pixels[j as usize * stride + i as usize],
                    color,
                    alpha,
                );
            }
        }
        Some(())
    }

    pub(super) fn drop_shadow(
        &mut self,
        stride: usize,
        state: State,
        s: &ShadowPrimitive,
        bgra: bool,
    ) -> Option<()> {
        let scale = uniform_scale(state.xf)?;
        let host = Shape::new(s.rect, s.radii, state.xf)?;
        let [ox, oy] = s.offset;
        if ![ox, oy, s.blur_sigma, s.spread]
            .iter()
            .all(|v| v.abs() <= 65536.)
        {
            return None;
        }
        let sigma = s.blur_sigma.max(0.);
        let extra = 3. * sigma + s.spread.max(0.) + ox.abs().max(oy.abs()) + 2.;
        let area = host.bounds(extra * scale).intersect(state.clip);
        let color = channels(s.color, bgra)?;
        let hx = (s.rect.w * 0.5 + s.spread).max(0.5);
        let hy = (s.rect.h * 0.5 + s.spread).max(0.5);
        let radius = (s.radii.0.iter().sum::<f32>() * 0.25 + s.spread).max(0.);
        let inset = radius.min(hx.min(hy));
        let weight = 0.75 * inset / hx.min(hy).max(1.);
        let inv = std::f32::consts::FRAC_1_SQRT_2 / sigma.max(0.01);
        let integral = |p: f32, h: f32| {
            let b = (h - inset * 0.25).max(0.);
            0.5 * (erf((p + b) * inv) - erf((p - b) * inv))
        };
        for j in area.top..area.bottom {
            let py = (j as f32 + 0.5 - host.cy) / scale - oy;
            let iy = integral(py, hy);
            for i in area.left..area.right {
                let px = (i as f32 + 0.5 - host.cx) / scale - ox;
                let r = if sigma <= 0.01 { radius } else { inset };
                let qx = px.abs() - hx + r;
                let qy = py.abs() - hy + r;
                let dist = if qx <= 0. || qy <= 0. {
                    qx.max(qy) - r
                } else {
                    (qx * qx + qy * qy).sqrt() - r
                };
                let alpha = if sigma <= 0.01 {
                    coverage(dist)
                } else {
                    let rect = (integral(px, hx) * iy).clamp(0., 1.);
                    let corner = 0.5 * (1. - erf(dist * inv));
                    rect + (corner - rect) * weight
                };
                let clip = state.mask.map_or(1., |m| m.mask(i, j));
                over(
                    &mut self.pixels[j as usize * stride + i as usize],
                    color,
                    alpha * clip,
                );
            }
        }
        Some(())
    }
}

// Match the error-function approximation used in analytic_shadow.wgsl.
fn erf(x: f32) -> f32 {
    let a = x.abs();
    let y = 1. + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let y2 = y * y;
    x.signum() * (1. - 1. / (y2 * y2))
}
