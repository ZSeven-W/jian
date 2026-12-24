//! Conservative rejection before testing individual triangles. Only positions
//! affect these bounds. A posed mesh must never use its rest-pose bounds.
use super::{Mat4, Vec3};

pub(super) fn local(points: &[[f32; 3]]) -> (Vec3, Vec3) {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &point in points {
        let p = Vec3::from_array(point);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (lo * 0.5 + hi * 0.5, hi * 0.5 - lo * 0.5)
}

pub(super) fn intersects(
    (center, extent): (Vec3, Vec3),
    transform: Mat4,
    origin: Vec3,
    ray: Vec3,
    limit: f32,
) -> bool {
    // Transform the box, not the ray. Singular, mirrored and sheared
    // instances are all legal, and parallel rays need no reciprocal.
    let center = transform.transform_point3(center);
    let mut extent = transform.x_axis.truncate().abs() * extent.x
        + transform.y_axis.truncate().abs() * extent.y
        + transform.z_axis.truncate().abs() * extent.z;
    if !center.is_finite() || !extent.is_finite() {
        return true;
    }
    extent += (center.abs() + origin.abs() + extent + Vec3::ONE) * (16. * f32::EPSILON);
    let mut enter = 0_f32;
    let mut exit = limit;
    for i in 0..3 {
        let d = center[i] - origin[i];
        if ray[i] == 0. {
            if d.abs() > extent[i] {
                return false;
            }
        } else {
            let a = (d - extent[i]) / ray[i];
            let b = (d + extent[i]) / ray[i];
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
            if enter > exit {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene3d::Mesh3d;

    #[test]
    fn moved_vertices_and_parallel_rays_use_the_new_bounds() {
        let mesh = Mesh3d::cube();
        let points = mesh
            .positions()
            .iter()
            .map(|p| [p[0] + 8., p[1], p[2]])
            .collect();
        let moved = mesh.with_positions(points).unwrap();
        let mirror = Mat4::from_scale(Vec3::new(-2., 1., 0.));
        let hit = |x, limit| {
            intersects(
                moved.local_bounds(),
                mirror,
                Vec3::new(x, 0., 4.),
                Vec3::NEG_Z,
                limit,
            )
        };
        assert!(hit(-16., 5.));
        assert!(!hit(0., 5.));
        assert!(!hit(-16., 2.));
    }
}
