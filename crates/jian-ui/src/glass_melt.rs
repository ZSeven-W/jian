//! Liquid glass that melts into a second shape (`GlassStyle::melt_into`).
//!
//! The silhouette is the smooth union of the element's rounded rect and a
//! second rounded rect: the same distance field the refraction shader bends
//! along, so outline and lens agree. The outline is traced with marching
//! squares into an SVG path in absolute coordinates.

use std::collections::HashMap;

use jian_widgets::{Point2D, Rect};

/// A second rounded rect the glass melts into, relative to the element's
/// top-left corner, with the smooth-union radius of the bridge (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassMelt {
    pub rect: Rect,
    pub radii: [f32; 4],
    /// How far apart the two rims start to bridge; 0 = a plain union.
    pub smooth: f32,
}

/// Signed distance to a rounded rect (negative inside).
fn sd_rrect(p: Point2D, r: Rect, radii: [f32; 4]) -> f32 {
    let (hx, hy) = (r.size.x * 0.5, r.size.y * 0.5);
    let (rx, ry) = (p.x - (r.origin.x + hx), p.y - (r.origin.y + hy));
    let rad = match (rx > 0.0, ry > 0.0) {
        (false, false) => radii[0],
        (true, false) => radii[1],
        (true, true) => radii[2],
        (false, true) => radii[3],
    }
    .clamp(0.0, hx.min(hy));
    let (qx, qy) = (rx.abs() - hx + rad, ry.abs() - hy + rad);
    (qx.max(0.0)).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

/// Polynomial smooth minimum, matching `glass_refract.wgsl`.
fn smin(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-3 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Distance to the melted shape of `a` and `b`.
pub(crate) fn sd_melt(p: Point2D, a: Rect, ra: [f32; 4], b: Rect, rb: [f32; 4], k: f32) -> f32 {
    smin(sd_rrect(p, a, ra), sd_rrect(p, b, rb), k)
}

/// The melted outline as an SVG path plus its bounding box, both in the
/// coordinates of `a` and `b`. `None` if the shape is empty.
pub(crate) fn melt_outline(
    a: Rect,
    ra: [f32; 4],
    b: Rect,
    rb: [f32; 4],
    k: f32,
) -> Option<(String, Rect)> {
    const STEP: f32 = 1.5;
    let x0 = a.origin.x.min(b.origin.x) - 3.0 * STEP;
    let y0 = a.origin.y.min(b.origin.y) - 3.0 * STEP;
    let x1 = (a.origin.x + a.size.x).max(b.origin.x + b.size.x) + 3.0 * STEP;
    let y1 = (a.origin.y + a.size.y).max(b.origin.y + b.size.y) + 3.0 * STEP;
    let nx = ((x1 - x0) / STEP).ceil() as usize;
    let ny = ((y1 - y0) / STEP).ceil() as usize;
    if nx == 0 || ny == 0 || nx * ny > 400_000 {
        return None;
    }
    let at = |i: usize, j: usize| Point2D::new(x0 + i as f32 * STEP, y0 + j as f32 * STEP);
    let mut field = vec![0.0f32; (nx + 1) * (ny + 1)];
    for j in 0..=ny {
        for i in 0..=nx {
            field[j * (nx + 1) + i] = sd_melt(at(i, j), a, ra, b, rb, k);
        }
    }
    let v = |i: usize, j: usize| field[j * (nx + 1) + i];
    // Edge ids: horizontal edge from (i, j) is 2 * idx, vertical is 2 * idx + 1.
    let h_edge = |i: usize, j: usize| 2 * (j * (nx + 1) + i);
    let v_edge = |i: usize, j: usize| 2 * (j * (nx + 1) + i) + 1;
    let point_on = |edge: usize| -> Point2D {
        let idx = edge / 2;
        let (i, j) = (idx % (nx + 1), idx / (nx + 1));
        let (i2, j2) = if edge.is_multiple_of(2) {
            (i + 1, j)
        } else {
            (i, j + 1)
        };
        let (d0, d1) = (v(i, j), v(i2, j2));
        let t = if (d0 - d1).abs() > 1e-6 {
            (d0 / (d0 - d1)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let (p0, p1) = (at(i, j), at(i2, j2));
        Point2D::new(p0.x + (p1.x - p0.x) * t, p0.y + (p1.y - p0.y) * t)
    };
    // Directed segments (inside kept on the left), keyed by their start edge.
    let mut next: HashMap<usize, usize> = HashMap::new();
    for j in 0..ny {
        for i in 0..nx {
            let inside = [
                v(i, j) < 0.0,
                v(i + 1, j) < 0.0,
                v(i + 1, j + 1) < 0.0,
                v(i, j + 1) < 0.0,
            ];
            let case = inside
                .iter()
                .enumerate()
                .fold(0, |c, (n, &b)| c | (usize::from(b) << n));
            let (top, right, bottom, left) = (
                h_edge(i, j),
                v_edge(i + 1, j),
                h_edge(i, j + 1),
                v_edge(i, j),
            );
            let centre_in = (v(i, j) + v(i + 1, j) + v(i + 1, j + 1) + v(i, j + 1)) < 0.0;
            let segs: &[(usize, usize)] = match case {
                1 => &[(left, top)],
                2 => &[(top, right)],
                3 => &[(left, right)],
                4 => &[(right, bottom)],
                5 if centre_in => &[(left, bottom), (right, top)],
                5 => &[(left, top), (right, bottom)],
                6 => &[(top, bottom)],
                7 => &[(left, bottom)],
                8 => &[(bottom, left)],
                9 => &[(bottom, top)],
                10 if centre_in => &[(top, left), (bottom, right)],
                10 => &[(top, right), (bottom, left)],
                11 => &[(bottom, right)],
                12 => &[(right, left)],
                13 => &[(right, top)],
                14 => &[(top, left)],
                _ => &[],
            };
            for &(s, e) in segs {
                next.insert(s, e);
            }
        }
    }
    let mut d = String::new();
    let (mut lo, mut hi) = (
        Point2D::new(f32::MAX, f32::MAX),
        Point2D::new(f32::MIN, f32::MIN),
    );
    while let Some(&start) = next.keys().next() {
        let mut edge = start;
        let mut first = true;
        while let Some(to) = next.remove(&edge) {
            let p = point_on(edge);
            lo = Point2D::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point2D::new(hi.x.max(p.x), hi.y.max(p.y));
            d.push_str(if first { "M" } else { "L" });
            d.push_str(&format!("{:.2} {:.2}", p.x, p.y));
            first = false;
            edge = to;
        }
        d.push('Z');
    }
    (hi.x > lo.x && hi.y > lo.y).then(|| (d, Rect::xywh(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_apart_shapes_trace_two_loops_and_close_ones_one() {
        let a = Rect::xywh(0.0, 0.0, 40.0, 40.0);
        let r = [20.0; 4];
        let far = Rect::xywh(100.0, 0.0, 40.0, 40.0);
        let (d, bb) = melt_outline(a, r, far, r, 8.0).unwrap();
        assert_eq!(d.matches('M').count(), 2, "{d}");
        assert!((bb.size.x - 140.0).abs() < 1.0 && (bb.size.y - 40.0).abs() < 1.0);
        let near = Rect::xywh(50.0, 0.0, 40.0, 40.0);
        let (d, _) = melt_outline(a, r, near, r, 30.0).unwrap();
        assert_eq!(d.matches('M').count(), 1, "bridge did not join: {d}");
    }

    #[test]
    fn the_bridge_lies_inside_the_melted_shape() {
        let a = Rect::xywh(0.0, 0.0, 40.0, 40.0);
        let b = Rect::xywh(50.0, 0.0, 40.0, 40.0);
        let mid = Point2D::new(45.0, 20.0);
        assert!(sd_melt(mid, a, [20.0; 4], b, [20.0; 4], 0.0) > 0.0);
        assert!(sd_melt(mid, a, [20.0; 4], b, [20.0; 4], 30.0) < 0.0);
    }
}
