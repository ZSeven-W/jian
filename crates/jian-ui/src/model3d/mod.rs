//! Asset data is immutable. A pose is evaluated independently for each instance.
//! CPU skinning lets picking and rendering share the exact same triangles.
use crate::scene3d::{Mat3, Mat4, Mesh3d, Object3d, Quat, Vec3, Vec4};
use crate::Color;
use gltf::animation::Interpolation;
mod import;

#[derive(Clone, Copy)]
struct Local {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}
struct Node {
    name: String,
    parent: Option<usize>,
    local: Local,
}
struct Skin {
    joints: Vec<(usize, Mat4)>,
}
struct Binding {
    skin: usize,
    weights: Vec<[f32; 4]>,
    joints: Vec<[u16; 4]>,
}
struct Part {
    name: String,
    node: usize,
    color: Color,
    mesh: Mesh3d,
    binding: Option<Binding>,
}

#[derive(PartialEq, Clone, Copy)]
enum Property {
    Translation,
    Rotation,
    Scale,
}
struct Track {
    node: usize,
    property: Property,
    interpolation: Interpolation,
    times: Vec<f32>,
    keys: Vec<Vec4>,
}

/// Named animation in seconds, including TRS tracks for non-joint nodes.
pub struct Clip3d {
    pub name: String,
    pub duration: f32,
    tracks: Vec<Track>,
}
#[derive(Clone, Copy, Debug)]
pub enum Playback3d {
    Once,
    Loop,
}

/// A glTF 2.0 scene. Read the file once, then sample any number of independent poses.
pub struct Model3d {
    nodes: Vec<Node>,
    order: Vec<usize>,
    parts: Vec<Part>,
    clips: Vec<Clip3d>,
    skins: Vec<Skin>,
}

impl Track {
    fn sample(&self, t: f32) -> Vec4 {
        let cubic = self.interpolation == Interpolation::CubicSpline;
        let key = |i: usize| self.keys[if cubic { 3 * i + 1 } else { i }];
        let next = self.times.partition_point(|&v| v <= t);
        if next == 0 {
            return key(0);
        }
        let i = next - 1;
        if next == self.times.len() || self.interpolation == Interpolation::Step {
            return key(i);
        }
        let span = self.times[next] - self.times[i];
        let u = (t - self.times[i]) / span;
        let a = key(i);
        let b = key(next);
        if cubic {
            let u2 = u * u;
            let u3 = u2 * u;
            a * (2. * u3 - 3. * u2 + 1.)
                + self.keys[3 * i + 2] * span * (u3 - 2. * u2 + u)
                + b * (3. * u2 - 2. * u3)
                + self.keys[3 * next] * span * (u3 - u2)
        } else if self.property == Property::Rotation {
            let qa = Quat::from_array(a.to_array()).normalize();
            let qb = Quat::from_array(b.to_array()).normalize();
            Vec4::from_array(qa.slerp(qb, u).to_array())
        } else {
            a.lerp(b, u)
        }
    }
}

impl Model3d {
    pub fn clips(&self) -> &[Clip3d] {
        &self.clips
    }
    /// Material name (or mesh name) for each returned object in pose order.
    pub fn part_names(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map(|p| p.name.as_str())
    }
    pub fn node_names(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().map(|n| n.name.as_str())
    }
    pub fn joint_count(&self) -> usize {
        self.skins.iter().map(|s| s.joints.len()).sum()
    }
    pub fn primitive_count(&self) -> usize {
        self.parts.len()
    }

    /// Return objects with consecutive IDs starting at first_id. Pass None for the rest pose.
    pub fn pose(
        &self,
        first_id: u64,
        transform: Mat4,
        clip: Option<usize>,
        seconds: f32,
        playback: Playback3d,
    ) -> Result<Vec<Object3d>, String> {
        if !seconds.is_finite() || !transform.is_finite() {
            return Err("non-finite pose".into());
        }
        let mut locals: Vec<_> = self.nodes.iter().map(|n| n.local).collect();
        if let Some(i) = clip {
            let clip = self.clips.get(i).ok_or("animation index out of range")?;
            let t = match playback {
                Playback3d::Loop if clip.duration > 0. => seconds.rem_euclid(clip.duration),
                _ => seconds.clamp(0., clip.duration),
            };
            for track in &clip.tracks {
                let val = track.sample(t);
                let local = &mut locals[track.node];
                match track.property {
                    Property::Translation => local.translation = val.truncate(),
                    Property::Scale => local.scale = val.truncate(),
                    Property::Rotation => {
                        local.rotation = Quat::from_array(
                            val.try_normalize()
                                .ok_or("degenerate quaternion")?
                                .to_array(),
                        )
                    }
                }
            }
        }
        let mut worlds = vec![Mat4::IDENTITY; self.nodes.len()];
        for &i in &self.order {
            let l = locals[i];
            let local = Mat4::from_scale_rotation_translation(l.scale, l.rotation, l.translation);
            let parent = self.nodes[i].parent.map_or(Mat4::IDENTITY, |p| worlds[p]);
            worlds[i] = parent * local;
            if !worlds[i].is_finite() {
                return Err("invalid global transform".into());
            }
        }
        // Joint globals already map the bind mesh to world space. Do not
        // multiply by the skinned mesh node again.
        let palettes: Vec<Vec<_>> = self
            .skins
            .iter()
            .map(|skin| {
                skin.joints
                    .iter()
                    .map(|&(j, ibm)| worlds[j] * ibm)
                    .collect()
            })
            .collect();
        self.parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                let id = first_id.checked_add(i as u64).ok_or("object ID overflow")?;
                let (mesh, matrix) = if let Some(binding) = &part.binding {
                    (
                        binding.deform(&part.mesh, &palettes[binding.skin])?,
                        transform,
                    )
                } else {
                    (part.mesh.clone(), transform * worlds[part.node])
                };
                Ok(Object3d::new(id, mesh, matrix, part.color))
            })
            .collect()
    }
}

impl Binding {
    fn deform(&self, mesh: &Mesh3d, palette: &[Mat4]) -> Result<Mesh3d, String> {
        let mut positions = Vec::with_capacity(self.weights.len());
        let mut normals = Vec::new();
        for (i, (&weights, &joints)) in self.weights.iter().zip(&self.joints).enumerate() {
            let mut matrix = Mat4::ZERO;
            for k in 0..4 {
                if weights[k] > 0. {
                    matrix += palette[joints[k] as usize] * weights[k];
                }
            }
            positions.push(
                (matrix * Vec3::from(mesh.positions()[i]).extend(1.))
                    .truncate()
                    .to_array(),
            );
            if let Some(ns) = mesh.normals() {
                let basis = Mat3::from_mat4(matrix);
                let n = if basis.determinant().abs() > 1e-10 {
                    (basis.inverse().transpose() * Vec3::from(ns[i])).normalize_or_zero()
                } else {
                    Vec3::ZERO
                };
                normals.push(n.to_array());
            }
        }
        let result = mesh.clone().with_positions(positions)?;
        if normals.is_empty() {
            Ok(result)
        } else {
            Ok(result.with_normals(normals)?)
        }
    }
}
