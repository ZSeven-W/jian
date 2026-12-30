//! Volume-preserving skinning in a common Euclidean bind frame. An object's
//! nonuniform local sizing must not turn a rigid joint into a shear.
use super::{Mat3, Mat4, Mesh3d, Quat, Vec3, Vec4, VertexWeights};

#[derive(Clone, Copy)]
struct Dual {
    real: Quat,
    dual: Quat,
}

impl Dual {
    fn rigid(m: Mat4) -> Option<Self> {
        let r = Mat3::from_mat4(m);
        if !(r.transpose() * r).abs_diff_eq(Mat3::IDENTITY, 1e-5)
            || (r.determinant() - 1.).abs() > 1e-5
        {
            return None;
        }
        let real = Quat::from_mat3(&r).normalize();
        let t = m.w_axis.truncate();
        let dual = Quat::from_xyzw(t.x, t.y, t.z, 0.) * real * 0.5;
        Some(Self { real, dual })
    }

    fn blend(w: &VertexWeights, joints: &[Option<Self>]) -> Result<Option<Self>, &'static str> {
        let mut real = Quat::IDENTITY * 0.;
        let mut dual = real;
        let mut reference: Option<Quat> = None;
        let mut sum = 0.;
        for (&idx, &weight) in w.ids.iter().zip(&w.weights) {
            if !(0. ..=1.).contains(&weight) {
                return Err("invalid skin weight");
            }
            if weight == 0. {
                continue;
            }
            let Some(q) = joints.get(idx as usize).ok_or("unknown joint")? else {
                // Only a nonzero influence requires the affine path. The
                // fallback validates the complete binding before applying it.
                return Ok(None);
            };
            let axis = reference.get_or_insert(q.real);
            // Antipodal quaternions describe the same orientation. Flip both
            // halves together so a twist through 180 degrees stays continuous.
            let signed = if axis.dot(q.real) < 0. {
                -weight
            } else {
                weight
            };
            real = real + q.real * signed;
            dual = dual + q.dual * signed;
            sum += weight;
        }
        if (sum - 1.).abs() > 1e-4 {
            return Err("skin weights must sum to one");
        }
        let len = real.length();
        if !len.is_finite() || len < 1e-7 {
            return Err("degenerate rotation blend");
        }
        // The component parallel to real only changes the discarded scalar
        // of dual * conjugate(real), so it need not be projected out.
        Ok(Some(Self {
            real: real / len,
            dual: dual / len,
        }))
    }

    fn point(self, p: Vec3) -> Vec3 {
        let t = self.dual * self.real.conjugate();
        self.real * p + Vec3::new(t.x, t.y, t.z) * 2.
    }
}

impl Mesh3d {
    /// Blend rigid joint transformations using dual quaternions. The matrix
    /// maps mesh-local vertices into the space of the supplied joint palette.
    /// A vertex influenced by scale, reflection or shear uses the ordinary
    /// affine path. Other vertices retain their rigid blend, even on a mixed rig.
    pub fn skinned_preserving_volume(
        &self,
        bindings: &[VertexWeights],
        palette: &[Mat4],
        mesh_to_bind: Mat4,
    ) -> Result<Self, &'static str> {
        if bindings.len() != self.positions().len() {
            return Err("expected one skin binding per vertex");
        }
        let affine = |m: &Mat4| m.is_finite() && m.row(3).abs_diff_eq(Vec4::W, 1e-4);
        if !affine(&mesh_to_bind) || !palette.iter().all(affine) || mesh_to_bind.determinant() == 0.
        {
            return Err("invalid bind frame or joint transforms");
        }
        let inv = mesh_to_bind.inverse();
        if !inv.is_finite() {
            return Err("invalid inverse bind frame");
        }
        let joints: Vec<_> = palette.iter().copied().map(Dual::rigid).collect();
        let mut local = None;
        let to_bind = Mat3::from_mat4(inv).transpose();
        let to_mesh = Mat3::from_mat4(mesh_to_bind).transpose();
        let mut out = Vec::with_capacity(bindings.len());
        let mut turned = self.normals().map(|_| Vec::with_capacity(bindings.len()));
        for (i, (&p, w)) in self.positions().iter().zip(bindings).enumerate() {
            let Some(pose) = Dual::blend(w, &joints)? else {
                // Do not switch the entire character to linear blending just
                // because an unrelated eyelid or finger has a scale track.
                let affine = local.get_or_insert_with(|| {
                    palette
                        .iter()
                        .map(|m| inv * *m * mesh_to_bind)
                        .collect::<Vec<_>>()
                });
                let m = w.weighted(affine)?;
                let v = m.transform_point3(p.into());
                if !v.is_finite() {
                    return Err("invalid deformed positions");
                }
                out.push(v.to_array());
                if let (Some(ns), Some(n)) = (self.normals(), &mut turned) {
                    let m = Mat3::from_mat4(m);
                    let co = Mat3::from_cols(
                        m.y_axis.cross(m.z_axis),
                        m.z_axis.cross(m.x_axis),
                        m.x_axis.cross(m.y_axis),
                    );
                    let src = Vec3::from(ns[i]);
                    n.push((co * src).try_normalize().unwrap_or(src).to_array());
                }
                continue;
            };
            let v = inv.transform_point3(pose.point(mesh_to_bind.transform_point3(p.into())));
            if !v.is_finite() {
                return Err("invalid deformed positions");
            }
            out.push(v.to_array());
            if let (Some(ns), Some(n)) = (self.normals(), &mut turned) {
                let source = Vec3::from(ns[i]);
                n.push(
                    (to_mesh * (pose.real * (to_bind * source)))
                        .try_normalize()
                        .unwrap_or(source)
                        .to_array(),
                );
            }
        }
        Ok(Self {
            bounds: super::bounds::local(&out),
            positions: out.into(),
            normals: turned.map(Into::into),
            ..self.clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn triangle() -> Mesh3d {
        Mesh3d::new(
            vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            vec![0, 1, 2],
        )
        .unwrap()
        .with_normals(vec![[1., 0., 0.]; 3])
        .unwrap()
    }
    fn split() -> [VertexWeights; 3] {
        let mut w = VertexWeights::single(0);
        w.push(1, 0.5);
        [w; 3]
    }
    #[test]
    fn elbow_retains_radius_in_nonuniform_mesh_frame() {
        let view = Mat4::from_scale(Vec3::new(4., 2., 1.));
        let m = triangle();
        let q = [Mat4::IDENTITY, Mat4::from_rotation_z(120f32.to_radians())];
        let local = q.map(|j| view.inverse() * j * view);
        let linear = m.skinned(&split(), &local).unwrap();
        let bent = m.skinned_preserving_volume(&split(), &q, view).unwrap();
        let pt = |x: &Mesh3d| view.transform_point3(x.positions()[0].into());
        assert!((pt(&linear).length() - 2.).abs() < 1e-5);
        assert!((pt(&bent).length() - 4.).abs() < 1e-5);
        let n = view
            .inverse()
            .transpose()
            .transform_vector3(bent.normals().unwrap()[0].into());
        assert!(n.normalize().distance(pt(&bent).normalize()) < 1e-5);
    }
    #[test]
    fn opposed_representations_and_translation() {
        let m = triangle();
        let q = [179f32, -179.]
            .map(|r| Mat4::from_translation(Vec3::Y * 4.) * Mat4::from_rotation_z(r.to_radians()));
        let x = m
            .skinned_preserving_volume(&split(), &q, Mat4::IDENTITY)
            .unwrap();
        assert!(Vec3::from(x.positions()[0]).distance(Vec3::new(-1., 4., 0.)) < 1e-5);
    }
    #[test]
    fn scale_on_another_joint_does_not_collapse_a_twist() {
        let m = triangle();
        let frame = Mat4::from_scale(Vec3::new(1.3, 0.53, 2.16));
        let mut q = [
            Mat4::from_rotation_z(-1.32),
            Mat4::from_rotation_z(1.32),
            Mat4::IDENTITY,
        ];
        let mut bindings = split();
        bindings[1] = VertexWeights::single(2);
        bindings[2].ids[3] = 2; // an unused slot must not affect the blend
        let neutral = m.skinned_preserving_volume(&bindings, &q, frame).unwrap();
        q[2] = Mat4::from_rotation_z(0.12) * Mat4::from_scale(Vec3::new(1.1, 0.12, 1.));
        let posed = m.skinned_preserving_volume(&bindings, &q, frame).unwrap();
        for i in [0, 2] {
            assert_eq!(posed.positions()[i], neutral.positions()[i]);
            assert_eq!(posed.normals().unwrap()[i], neutral.normals().unwrap()[i]);
        }
        let local = q.map(|x| frame.inverse() * x * frame);
        let affine = m.skinned(&bindings, &local).unwrap();
        assert!(Vec3::from(posed.positions()[1]).abs_diff_eq(affine.positions()[1].into(), 1e-6));
        assert!(Vec3::from(posed.normals().unwrap()[1])
            .abs_diff_eq(affine.normals().unwrap()[1].into(), 1e-6));
        assert!((posed.positions()[0][0] - affine.positions()[0][0]).abs() > 0.4);
        bindings[1].weights[0] = 0.2;
        assert!(m.skinned_preserving_volume(&bindings, &q, frame).is_err());
    }

    #[test]
    fn affine_fallback_and_bad_input() {
        let m = triangle();
        let q = [Mat4::IDENTITY, Mat4::from_scale(Vec3::new(2., 1., 1.))];
        assert_eq!(
            m.skinned_preserving_volume(&split(), &q, Mat4::IDENTITY)
                .unwrap()
                .positions(),
            m.skinned(&split(), &q).unwrap().positions()
        );
        assert!(m
            .skinned_preserving_volume(&split(), &[], Mat4::IDENTITY)
            .is_err());
        assert!(m
            .skinned_preserving_volume(&split(), &q, Mat4::ZERO)
            .is_err());
        assert!(m
            .skinned_preserving_volume(&split()[..2], &q, Mat4::IDENTITY)
            .is_err());
    }
}
