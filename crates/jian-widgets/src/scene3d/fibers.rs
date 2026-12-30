//! Procedural, deterministic tapered fiber ribbons attached to a mesh.
//! The resulting triangles are ordinary mesh geometry for rendering,
//! ray picking, deformation and export. No screen-space hair overlay.
use super::{Mesh3d, Vec3};
#[derive(Clone, Copy, Debug)]
pub struct FiberCoat {
    /// Count over the entire surface. Roots are sampled by triangle area.
    pub count: usize,
    /// World-space strand length and root half-width.
    pub length: f32,
    pub width: f32,
    /// Instance scale taken into account when distributing and shaping fibers.
    pub scale: [f32; 3],
    /// Sweep along increasing V where available, otherwise towards negative Y.
    pub comb: f32,
    pub seed: u32,
}
impl Default for FiberCoat {
    fn default() -> Self {
        Self {
            count: 6000,
            length: 0.045,
            width: 0.0016,
            scale: [1.; 3],
            comb: 0.65,
            seed: 17,
        }
    }
}
impl Mesh3d {
    pub fn with_fibers(&self, coat: FiberCoat) -> Result<Self, &'static str> {
        let scale = Vec3::from(coat.scale);
        if !scale.is_finite()
            || scale.min_element() <= 0.
            || !coat.length.is_finite()
            || coat.length < 0.
            || !coat.width.is_finite()
            || coat.width <= 0.
            || !(0.0..=1.).contains(&coat.comb)
            || coat.count > 65536
        {
            return Err("invalid fiber dimensions or count");
        }
        if coat.count == 0 || coat.length == 0. {
            return Ok(self.clone());
        }
        let ns = self.normals().ok_or("fiber roots require vertex normals")?;
        let points = self.positions();
        let mut area = 0.;
        let mut cdf = Vec::with_capacity(self.indices().len() / 3);
        for tri in self.indices().as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| Vec3::from(points[i as usize]) * scale);
            area += (b - a).cross(c - a).length();
            cdf.push(area);
        }
        if !area.is_finite() || area <= 0. {
            return Err("zero or invalid surface area");
        }
        let mut pos = points.to_vec();
        let mut normal = ns.to_vec();
        let mut idx = self.indices().to_vec();
        let mut ao = self
            .occlusion()
            .map_or_else(|| vec![1.; points.len()], |v| v.to_vec());
        let mut uv = self.uvs().map(|v| v.to_vec());
        let mut colors = self.colors().map(|v| v.to_vec());
        let mut seed = coat.seed.max(1);
        let mut random = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / 16777216.
        };
        for i in 0..coat.count {
            let sample = area * ((i as f32 + random()) / coat.count as f32);
            let j = cdf.partition_point(|&t| t <= sample).min(cdf.len() - 1);
            let ids = self.indices().as_chunks::<3>().0[j].map(|v| v as usize);
            let [a, b, c] = ids.map(|i| Vec3::from(points[i]) * scale);
            let r = random().sqrt();
            let u = random() * r;
            let weights = [1. - r, r - u, u];
            let root = a * weights[0] + b * weights[1] + c * weights[2];
            let mix = |v: [Vec3; 3]| v[0] * weights[0] + v[1] * weights[1] + v[2] * weights[2];
            let Some(n) = (mix(ids.map(|k| ns[k].into())) / scale).try_normalize() else {
                continue;
            };
            let mut direction = -Vec3::Y;
            if let Some(tex) = self.uvs() {
                let [[x, y], [p, q], [s, t]] = ids.map(|k| tex[k]);
                let determinant = (p - x) * (t - y) - (q - y) * (s - x);
                if determinant.abs() > 1e-10 {
                    direction = ((c - a) * (p - x) - (b - a) * (s - x)) * determinant.signum();
                }
            }
            let tangent = (direction - n * direction.dot(n))
                .try_normalize()
                .unwrap_or_else(|| n.any_orthonormal_vector());
            let cross = n.cross(tangent);
            let lean = coat.comb;
            let sweep = (tangent + cross * ((random() - 0.5) * 0.58)).normalize();
            let (sn, cs) = (random() * std::f32::consts::TAU).sin_cos();
            let axis = (sweep * lean + n * (1. - lean * 0.74)).normalize();
            let wide = (cross * sn + axis.cross(cross) * cs).normalize_or_zero();
            let len = coat.length * (0.49 + random() * 0.86);
            let width = wide * coat.width * (0.6 + random() * 0.68);
            let p0 = root - n * coat.width * 0.6;
            let mid = root + (axis * 0.44 + n * 0.091) * len;
            let tip = root + (axis + sweep * 0.074 + cross * ((random() - 0.5) * 0.12)) * len;
            let tint = (0.60 + random() * 0.52)
                * ids
                    .iter()
                    .enumerate()
                    .map(|(j, &id)| ao[id] * weights[j])
                    .sum::<f32>();
            let start = pos.len() as u32;
            for (k, v) in [
                p0 - width,
                p0 + width,
                mid - width * 0.67,
                mid + width * 0.67,
                tip,
            ]
            .into_iter()
            .enumerate()
            {
                pos.push((v / scale).to_array());
                normal.push(
                    ((n + wide * (if k % 2 == 0 { 0.29 } else { -0.29 })) * scale)
                        .normalize()
                        .to_array(),
                );
                ao.push((tint * [0.75, 0.75, 0.99, 0.99, 1.13][k]).clamp(0., 1.));
            }
            if let Some(tex) = uv.as_mut() {
                let value =
                    std::array::from_fn(|k| (0..3).map(|j| tex[ids[j]][k] * weights[j]).sum());
                tex.extend([value; 5]);
            }
            if let Some(rgb) = colors.as_mut() {
                let mut root = [255; 4];
                for (k, v) in root.iter_mut().take(3).enumerate() {
                    let mix: f32 = (0..3).map(|j| f32::from(rgb[ids[j]][k]) * weights[j]).sum();
                    *v = mix.round() as u8;
                }
                rgb.extend([root; 5]);
            }
            idx.extend([0, 1, 2, 2, 1, 3, 2, 3, 4].map(|k| start + k));
        }
        let mut hair = Self::new(pos, idx)?
            .with_normals(normal)?
            .with_occlusion(ao)?;
        if let Some(uv) = uv {
            hair = hair.with_uvs(uv)?;
        }
        if let Some(rgb) = colors {
            hair = hair.with_colors(rgb)?;
        }
        if let Some(tex) = self.texture() {
            hair = hair.with_texture(tex.clone())?;
        }
        if let Some(f) = self.finish() {
            hair = hair.with_finish(f.clone())?;
        }
        hair.with_optics(self.optics())
            .with_diffusion(self.diffusion())?
            .with_reflectance(self.reflectance())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fibers_take_the_color_of_their_roots() {
        let red = Mesh3d::cube()
            .with_normals(vec![[0., 1., 0.]; 24])
            .unwrap()
            .with_colors(vec![[200, 30, 10, 0]; 24])
            .unwrap();
        let coat = red.with_fibers(FiberCoat {
            count: 3,
            ..Default::default()
        });
        let grown = coat.unwrap();
        assert_eq!(grown.colors().unwrap().len(), grown.positions().len());
        assert_eq!(grown.colors().unwrap()[0], [200, 30, 10, 0]);
        assert_eq!(grown.colors().unwrap()[24], [200, 30, 10, 255]);
        assert!(red.with_colors(vec![[0; 4]; 3]).is_err());
    }
    #[test]
    fn fibers_are_repeatable_and_keep_surface_data() {
        let m = Mesh3d::cube().with_normals(vec![[0., 1., 0.]; 24]).unwrap();
        let spec = FiberCoat {
            count: 42,
            scale: [2., 3., 4.],
            ..Default::default()
        };
        let fur = m.with_fibers(spec).unwrap();
        assert_eq!(m.with_fibers(spec).unwrap(), fur);
        assert_eq!(&fur.positions()[..24], m.positions());
        assert_eq!(fur.uvs().unwrap().len(), 24 + 42 * 5);
        assert_eq!(fur.indices().len(), 36 + 42 * 9);
        assert!(m
            .with_fibers(FiberCoat {
                count: 65537,
                ..spec
            })
            .is_err());
        assert!(m
            .with_fibers(FiberCoat {
                length: f32::NAN,
                ..spec
            })
            .is_err());
    }
}
