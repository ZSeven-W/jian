use super::*;
use jian_ui::scene3d::Mesh3d;
use std::f32::consts::{PI, TAU};

#[derive(Default)]
pub struct Geometry {
    pub positions: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub normals: Vec<[f32; 3]>,
}

impl Geometry {
    pub fn new(p: &Part) -> Result<Self, String> {
        let mut g = Self::default();
        let n = p.segments;
        if !(6..=64).contains(&n) {
            return Err("segments must be in 6..64".into());
        }
        match p.kind {
            Shape::Group => return Err("a group has no geometry".into()),
            Shape::Box => {
                let cube = Mesh3d::cube();
                g.positions = cube.positions().to_vec();
                g.indices = cube.indices().to_vec();
                g.uv = cube.uvs().unwrap().to_vec();
            }
            Shape::Mesh => {
                let m = Mesh3d::new(p.vertices.clone(), p.indices.clone())?;
                g.positions = m.positions().to_vec();
                g.indices = m.indices().to_vec();
                if p.uv.is_empty() {
                    g.uv = g
                        .positions
                        .iter()
                        .map(|&[x, y, _]| [x + 0.5, 0.5 - y])
                        .collect();
                } else {
                    g.uv = m.with_uvs(p.uv.clone())?.uvs().unwrap().to_vec();
                }
            }
            _ => {
                let profile: Vec<[f32; 2]> = match p.kind {
                    Shape::Lathe => p.profile.clone(),
                    Shape::Cone => vec![[0., -0.5], [0.5, -0.5], [0., 0.5]],
                    Shape::Cylinder => vec![[0., -0.5], [0.5, -0.5], [0.5, 0.5], [0., 0.5]],
                    Shape::Sphere => (0..=n / 2)
                        .map(|j| {
                            let (s, c) = (PI * (j as f32 / (n / 2) as f32 - 0.5)).sin_cos();
                            [0.5 * c.max(0.), 0.5 * s]
                        })
                        .collect(),
                    Shape::Torus => (0..=n)
                        .map(|j| {
                            let (s, c) = (TAU * j as f32 / n as f32).sin_cos();
                            [0.36 + 0.14 * c, 0.5 * s]
                        })
                        .collect(),
                    _ => unreachable!(),
                };
                if !(2..=128).contains(&profile.len())
                    || profile
                        .iter()
                        .any(|v| v[0] < 0. || v.iter().any(|c| !c.is_finite() || c.abs() > 1e4))
                {
                    return Err("invalid lathe profile".into());
                }
                for (j, &[r, y]) in profile.iter().enumerate() {
                    let v = j as f32 / (profile.len() - 1) as f32;
                    for i in 0..=n {
                        let u = i as f32 / n as f32;
                        let (s, c) = ((u - 0.5) * TAU).sin_cos();
                        g.positions.push([r * s, y, r * c]);
                        g.uv.push([u, 1. - v]);
                        if p.kind == Shape::Sphere {
                            g.normals.push([r * s, y, r * c]);
                        }
                        if p.kind == Shape::Torus {
                            g.normals
                                .push([(r - 0.36) * s / 0.14, y * 2., (r - 0.36) * c / 0.14]);
                        }
                        if i < n && j + 1 < profile.len() {
                            let a = (j * (n + 1) + i) as u32;
                            let b = a + (n as u32) + 1;
                            if r > 0. {
                                g.indices.extend([a, a + 1, b]);
                            }
                            if profile[j + 1][0] > 0. {
                                g.indices.extend([a + 1, b + 1, b]);
                            }
                        }
                    }
                }
            }
        }
        if g.indices.is_empty() {
            return Err("empty geometry".into());
        }
        let size = Vec3::from(p.size);
        for pos in &mut g.positions {
            *pos = (Vec3::from(*pos) * size + Vec3::from(p.offset)).to_array();
        }
        for normal in &mut g.normals {
            *normal = (Vec3::from(*normal) / size).normalize_or_zero().to_array();
        }
        Ok(g)
    }
}
