//! Directional shadow placement for orbiting editors and moving cameras.
use super::{Camera3d, Vec3};

/// Fit a directional shadow square to a sphere, rounding the center on the
/// light's transverse axes only. One texel of padding covers the largest
/// possible shift when rounded to multiples of two texels.
pub fn stable_shadow_volume(
    center: Vec3,
    radius: f32,
    light: Vec3,
    texture_edge: u32,
) -> Option<(Vec3, f32)> {
    if !center.is_finite() || !radius.is_finite() || radius <= 0. || texture_edge < 4 {
        return None;
    }
    let light = light.try_normalize()?;
    let up = if light.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let x = up.cross(light).normalize();
    let y = light.cross(x);
    let edge = texture_edge as f32;
    let extent = radius * edge / (edge - 2.);
    let step = 4. * extent / edge;
    let shift = |v: f32| (v / step).round() * step - v;
    let snapped = center + x * shift(center.dot(x)) + y * shift(center.dot(y));
    (snapped.is_finite() && extent.is_finite()).then_some((snapped, extent))
}

impl Camera3d {
    /// Shadow bounds for the view frustum truncated at `distance` world units.
    /// The standard renderer uses a 2048-pixel depth texture.
    pub fn fitted_shadow(
        &self,
        aspect: f32,
        light: Vec3,
        distance: f32,
        texture_edge: u32,
    ) -> Option<(Vec3, f32)> {
        self.view_projection(aspect)?;
        if !distance.is_finite() || distance <= self.near {
            return None;
        }
        let far = distance.min(self.far);
        let far_y = far * (self.fov_y * 0.5).tan();
        let half_z = (far - self.near) * 0.5;
        let radius = Vec3::new(far_y * aspect, far_y, half_z).length();
        let center = self.eye + (self.target - self.eye).normalize() * ((far + self.near) * 0.5);
        stable_shadow_volume(center, radius, light, texture_edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frustum_fit_is_stable_and_contains_the_corners() {
        let cam = Camera3d::default();
        let (p, r) = cam.fitted_shadow(1.5, Vec3::Z, 20., 2048).unwrap();
        let delta = Vec3::X * (r / 2048.);
        let moved = Camera3d {
            eye: cam.eye + delta,
            target: cam.target + delta,
            ..cam
        };
        let (other, _) = moved.fitted_shadow(1.5, Vec3::Z, 20., 2048).unwrap();
        assert!(p.abs_diff_eq(other, 1e-5));
        for d in [cam.near, 20.] {
            let y = d * (cam.fov_y / 2.).tan();
            let corner = moved.eye + Vec3::new(1.5 * y, y, -d);
            assert!((corner - p).length() <= r);
        }
        assert!(cam.fitted_shadow(1., Vec3::Y, 20., 2048).is_some());
        assert!(cam.fitted_shadow(0., Vec3::Y, 20., 2048).is_none());
        assert!(cam.fitted_shadow(1., Vec3::ZERO, 20., 2048).is_none());
        assert!(cam.fitted_shadow(1., Vec3::Y, cam.near, 2048).is_none());
        assert!(stable_shadow_volume(Vec3::ZERO, 1., Vec3::Z, 2).is_none());
    }
}
