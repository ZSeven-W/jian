//! Four-influence skinning for immutable scene meshes. A palette contains
//! animated joint globals times inverse binds, in the mesh's own space.
use super::{Mat3, Mat4, Mesh3d, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexWeights {
    pub ids: [u8; 4],
    pub weights: [f32; 4],
}
impl VertexWeights {
    pub fn single(id: u8) -> Self {
        Self {
            ids: [id, 0, 0, 0],
            weights: [1., 0., 0., 0.],
        }
    }

    /// Blend towards a joint. Duplicate indices are coalesced; after a fifth
    /// influence retain the four strongest and re-normalize the result.
    pub fn push(&mut self, id: u8, strength: f32) {
        if !strength.is_finite() || strength <= 0. {
            return;
        }
        if strength >= 1. {
            *self = Self::single(id);
            return;
        }
        let mut slot = 0;
        for i in 0..4 {
            self.weights[i] *= 1. - strength;
            if self.weights[i] < self.weights[slot] {
                slot = i;
            }
        }
        if let Some(i) = self.ids.iter().position(|&j| j == id) {
            self.weights[i] += strength;
        } else if self.weights[slot] < strength {
            self.ids[slot] = id;
            self.weights[slot] = strength;
        }
        let sum = self.weights.iter().sum::<f32>();
        for w in &mut self.weights {
            *w /= sum;
        }
    }
    pub fn weighted(&self, palette: &[Mat4]) -> Result<Mat4, &'static str> {
        let mut sum = 0.;
        let mut m = Mat4::ZERO;
        for (&id, &w) in self.ids.iter().zip(&self.weights) {
            if !(0.0..=1.).contains(&w) {
                return Err("invalid skin weight");
            }
            if w > 0. {
                m += *palette.get(id as usize).ok_or("unknown joint")? * w;
                sum += w;
            }
        }
        if (sum - 1.).abs() > 1e-4 {
            return Err("skin weights must sum to one");
        }
        Ok(m * (1. / sum))
    }
}
impl Mesh3d {
    /// Produce a deformed copy, sharing indices, UVs, occlusion and material.
    /// The cofactor normal also supports non-uniformly scaled joint poses.
    pub fn skinned(
        &self,
        bindings: &[VertexWeights],
        palette: &[Mat4],
    ) -> Result<Self, &'static str> {
        if bindings.len() != self.positions().len() {
            return Err("expected one skin binding per vertex");
        }
        if palette
            .iter()
            .any(|m| !m.is_finite() || !m.row(3).abs_diff_eq(super::Vec4::W, 1e-4))
        {
            return Err("expected finite affine joint transforms");
        }
        let mut v = Vec::with_capacity(bindings.len());
        let mut ns = self.normals().map(|_| Vec::with_capacity(bindings.len()));
        for (i, binding) in bindings.iter().enumerate() {
            let m = binding.weighted(palette)?;
            let j = Mat3::from_mat4(m);
            v.push((j * Vec3::from(self.positions()[i]) + m.w_axis.truncate()).to_array());
            if let (Some(old), Some(dst)) = (self.normals(), &mut ns) {
                let n = Vec3::from(old[i]);
                let co = j.y_axis.cross(j.z_axis) * n.x
                    + j.z_axis.cross(j.x_axis) * n.y
                    + j.x_axis.cross(j.y_axis) * n.z;
                dst.push(co.try_normalize().unwrap_or(n).to_array());
            }
        }
        let mesh = self.clone().with_positions(v)?;
        match ns {
            Some(n) => mesh.with_normals(n),
            None => Ok(mesh),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn tri() -> Mesh3d {
        Mesh3d::new(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap()
        .with_normals(vec![[1., 1., 0.]; 3])
        .unwrap()
        .with_uvs(vec![[0., 0.]; 3])
        .unwrap()
        .with_occlusion(vec![0.7; 3])
        .unwrap()
    }
    #[test]
    fn skin_blends_and_shares_only_unchanged_buffers() {
        let mut w = VertexWeights::single(0);
        w.push(1, 0.5);
        let source = tri();
        let result = source
            .skinned(
                &[w; 3],
                &[Mat4::IDENTITY, Mat4::from_translation(4. * Vec3::X)],
            )
            .unwrap();
        assert_eq!(result.positions()[1], [3., 0., 0.]);
        assert_eq!(source.positions()[1], [1., 0., 0.]);
        assert_eq!(source.indices().as_ptr(), result.indices().as_ptr());
        assert_eq!(source.uvs(), result.uvs());
        assert_eq!(source.occlusion(), result.occlusion());
        let scaled = source
            .skinned(
                &[VertexWeights::single(0); 3],
                &[Mat4::from_scale(Vec3::new(2., 1., 1.))],
            )
            .unwrap();
        assert!(
            Vec3::from(scaled.normals().unwrap()[0]).distance(Vec3::new(1., 2., 0.).normalize())
                < 1e-5
        );
    }
    #[test]
    fn skin_rejects_malformed_inputs() {
        let m = tri();
        let a = VertexWeights::single(0);
        assert!(m.skinned(&[a; 2], &[Mat4::IDENTITY]).is_err());
        assert!(m.skinned(&[a; 3], &[]).is_err());
        assert!(m.skinned(&[a; 3], &[Mat4::ZERO]).is_err());
        for v in [f32::NAN, -1., 0.5] {
            let bad = VertexWeights {
                weights: [v, 0., 0., 0.],
                ..a
            };
            assert!(m.skinned(&[bad; 3], &[Mat4::IDENTITY]).is_err());
        }
    }
    #[test]
    fn skin_prunes_and_coalesces() {
        let mut w = VertexWeights::single(1);
        w.push(1, 0.4);
        assert_eq!(w.weights, [1., 0., 0., 0.]);
        for i in 2..9 {
            w.push(i, 0.41);
        }
        assert!(w.ids.contains(&8));
        assert!(!w.ids.contains(&1));
        assert!((w.weights.iter().sum::<f32>() - 1.).abs() < 1e-5);
        w.push(0, 1.);
        assert_eq!(w, VertexWeights::single(0));
    }
}
