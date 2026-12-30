//! Closed mesh from successive elliptical cross sections. Retain independent
//! cap vertices so the ends stay flat while the sides shade continuously.
use super::{Mesh3d, Vec3};

impl Mesh3d {
    /// Build a closed surface along +Z. Each section holds
    /// `[z, x_radius, y_radius, x_offset, y_offset]` in local coordinates.
    /// Radii are positive, Z must increase, and offsets may vary freely.
    pub fn loft_z(sections: &[[f32; 5]], sides: usize) -> Result<Self, &'static str> {
        if !(2..=1024).contains(&sections.len())
            || !(3..=256).contains(&sides)
            || sections
                .iter()
                .any(|s| s.iter().any(|v| !v.is_finite()) || s[1] <= 0. || s[2] <= 0.)
            || sections.windows(2).any(|w| w[0][0] >= w[1][0])
        {
            return Err("expected increasing finite cross sections with positive radii");
        }
        let mut p = Vec::with_capacity((sections.len() + 2) * sides + 2);
        let mut normals = Vec::with_capacity(p.capacity());
        let mut idx = Vec::with_capacity(6 * sections.len() * sides);
        let circle: Vec<_> = (0..sides)
            .map(|i| (std::f32::consts::TAU * i as f32 / sides as f32).sin_cos())
            .collect();
        for (i, s) in sections.iter().enumerate() {
            for (j, &(sn, cs)) in circle.iter().enumerate() {
                let at = |r: &[f32; 5]| Vec3::new(r[3] + cs * r[1], r[4] + sn * r[2], r[0]);
                let along = at(&sections[(i + 1).min(sections.len() - 1)])
                    - at(&sections[i.saturating_sub(1)]);
                let tangent = Vec3::new(-sn * s[1], cs * s[2], 0.);
                let n = tangent
                    .cross(along)
                    .try_normalize()
                    .ok_or("degenerate loft")?;
                p.push(at(s).to_array());
                normals.push(n.to_array());
                if i + 1 < sections.len() {
                    let a = (i * sides + j) as u32;
                    let b = (i * sides + (j + 1) % sides) as u32;
                    let next = sides as u32;
                    idx.extend_from_slice(&[a, b, a + next, b, b + next, a + next]);
                }
            }
        }
        for i in [0, sections.len() - 1] {
            let [z, _, _, x, y] = sections[i];
            let n = if i == 0 { Vec3::NEG_Z } else { Vec3::Z };
            let first = p.len() as u32;
            p.push([x, y, z]);
            normals.push(n.to_array());
            for j in 0..sides {
                p.push(p[i * sides + j]);
                normals.push(n.to_array());
                let a = first + 1 + j as u32;
                let b = first + 1 + ((j + 1) % sides) as u32;
                idx.extend_from_slice(&if i == 0 { [first, b, a] } else { [first, a, b] });
            }
        }
        Self::new(p, idx)?.with_normals(normals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tapered_offset_loft_has_outward_faces_and_flat_caps() {
        let profile = [
            [-1., 0.1, 0.2, 0., 0.],
            [0., 1., 0.7, 0.1, 0.],
            [1., 0.35, 0.3, 0.3, 0.1],
        ];
        let m = Mesh3d::loft_z(&profile, 16).unwrap();
        assert_eq!(m.indices().len(), 3 * 16 * 6);
        let normals = m.normals().unwrap();
        let at = |i: u32| Vec3::from(m.positions()[i as usize]);
        for f in m.indices().as_chunks::<3>().0 {
            let n = (at(f[1]) - at(f[0])).cross(at(f[2]) - at(f[0]));
            let facing = f
                .iter()
                .map(|&i| Vec3::from(normals[i as usize]))
                .sum::<Vec3>();
            assert!(n.dot(facing) > 0.);
        }
        assert_eq!(normals[48], [0., 0., -1.]);
        assert_eq!(normals[65], [0., 0., 1.]);
        assert!(Mesh3d::loft_z(&profile, 2).is_err());
        assert!(Mesh3d::loft_z(&[profile[0]; 2], 16).is_err());
        assert!(Mesh3d::loft_z(&[profile[0], [1., f32::NAN, 1., 0., 0.]], 16).is_err());
    }
}
