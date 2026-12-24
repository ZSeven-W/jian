//! Four-influence skinning for immutable scene meshes. A palette contains
//! animated joint globals times inverse binds, in the mesh's own space.
use super::{Mat4, Mesh3d};
use glam::{Mat3A, Vec3A, Vec4};
use std::sync::Arc;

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
        let mut m = Mat4::ZERO;
        let weights = Vec4::from(self.weights);
        if !(weights.cmpge(Vec4::ZERO) & weights.cmple(Vec4::ONE)).all() {
            return Err("invalid skin weight");
        }
        for (&id, &w) in self.ids.iter().zip(&self.weights) {
            if w > 0. {
                m += *palette.get(id as usize).ok_or("unknown joint")? * w;
            }
        }
        let sum = weights.element_sum();
        if (sum - 1.).abs() > 1e-4 {
            return Err("skin weights must sum to one");
        }
        Ok(m * (1. / sum))
    }
}
impl Mesh3d {
    /// This mesh standing in the pose of `posed`, an earlier [`Self::skinned`]
    /// result for the same vertices. Everything else, material included, is
    /// this mesh's own.
    pub fn in_pose_of(&self, posed: &Self) -> Self {
        Self {
            gpu_pose: None,
            bounds: posed.bounds,
            positions: posed.positions.clone(),
            normals: posed.normals.clone(),
            ..self.clone()
        }
    }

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
            .any(|m| !m.is_finite() || !m.row(3).abs_diff_eq(Vec4::W, 1e-4))
        {
            return Err("expected finite affine joint transforms");
        }
        let joints: Vec<Joint> = palette.iter().map(|m| Joint::new(*m)).collect();
        // Allocated in its final place: these buffers are megabytes per frame.
        let zeroed = || std::iter::repeat_n([0f32; 3], bindings.len()).collect::<Arc<[_]>>();
        let mut positions = zeroed();
        let out = Arc::get_mut(&mut positions).expect("just created");
        let mut finite = true;
        let normals = match self.normals() {
            Some(source) => {
                let mut normals = zeroed();
                let turned = Arc::get_mut(&mut normals).expect("just created");
                for (((binding, p), n), (out, turned)) in bindings
                    .iter()
                    .zip(self.positions())
                    .zip(source)
                    .zip(out.iter_mut().zip(turned))
                {
                    let n = Vec3A::from(*n);
                    let (at, co) = match joints.get(binding.ids[0] as usize) {
                        Some(joint) if binding.weights == SOLID => {
                            (joint.point(*p), joint.cofactor * n)
                        }
                        _ => {
                            let joint = Joint::new(binding.weighted(palette)?);
                            (joint.point(*p), joint.cofactor * n)
                        }
                    };
                    finite &= at.is_finite();
                    *out = at.to_array();
                    *turned = co.try_normalize().unwrap_or(n).to_array();
                }
                Some(normals)
            }
            None => {
                for ((binding, p), out) in bindings.iter().zip(self.positions()).zip(out) {
                    let at = binding.weighted(palette)?.transform_point3a((*p).into());
                    finite &= at.is_finite();
                    *out = at.to_array();
                }
                None
            }
        };
        if !finite {
            return Err("invalid deformed positions");
        }
        Ok(Self {
            gpu_pose: None,
            bounds: super::bounds::local(&positions),
            positions,
            normals,
            ..self.clone()
        })
    }
}

const SOLID: [f32; 4] = [1., 0., 0., 0.];

/// An affine transform with the matrix that carries normals along with it.
struct Joint {
    linear: Mat3A,
    offset: Vec3A,
    cofactor: Mat3A,
}
impl Joint {
    #[inline]
    fn new(m: Mat4) -> Self {
        let linear = Mat3A::from_mat4(m);
        let Mat3A {
            x_axis: x,
            y_axis: y,
            z_axis: z,
        } = linear;
        Self {
            linear,
            offset: Vec3A::from_vec4(m.w_axis),
            // The cofactor is det(M) times the inverse transpose. Normalization
            // removes its magnitude but a mirrored joint still needs the sign.
            cofactor: Mat3A::from_cols(y.cross(z), z.cross(x), x.cross(y))
                * if x.dot(y.cross(z)) < 0. { -1. } else { 1. },
        }
    }
    #[inline]
    fn point(&self, p: [f32; 3]) -> Vec3A {
        self.linear * Vec3A::from(p) + self.offset
    }
}
#[cfg(test)]
mod tests {
    use super::super::Vec3;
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
        let again = source.in_pose_of(&result);
        assert_eq!(again.positions().as_ptr(), result.positions().as_ptr());
        assert_eq!(again.indices().as_ptr(), source.indices().as_ptr());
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
    fn rigid_vertices_match_the_blended_path() {
        let source = tri();
        let pose = Mat4::from_rotation_y(0.7)
            * Mat4::from_scale_rotation_translation(
                Vec3::new(1.5, 0.5, 2.),
                glam::Quat::from_rotation_x(0.3),
                Vec3::new(3., -2., 5.),
            );
        // Two influences on equal joints describe the same rigid motion.
        let split = VertexWeights {
            ids: [0, 1, 0, 0],
            weights: [0.25, 0.75, 0., 0.],
        };
        let near = |a: &[[f32; 3]], b: &[[f32; 3]]| {
            a.iter()
                .zip(b)
                .all(|(a, b)| Vec3::from(*a).distance(Vec3::from(*b)) < 1e-5)
        };
        let rigid = source
            .skinned(&[VertexWeights::single(1); 3], &[pose; 2])
            .unwrap();
        let blended = source.skinned(&[split; 3], &[pose; 2]).unwrap();
        assert!(near(rigid.positions(), blended.positions()));
        assert!(near(rigid.normals().unwrap(), blended.normals().unwrap()));
        assert_eq!(
            rigid.positions()[1],
            pose.transform_point3(Vec3::X).to_array()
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
