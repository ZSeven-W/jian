//! Transparency is sorted per object, or per explicitly grouped layer.
//! A layer can be split into selectable objects with no change to blending.
use jian_widgets::scene3d::{Mat4, Mesh3d, Object3d, Vec3};
use std::collections::HashMap;

fn point(mesh: &Mesh3d, index: usize) -> Vec3 {
    let p = Vec3::from(mesh.positions()[index]);
    if let Some((weights, palette)) = mesh.joints() {
        if let Ok(m) = weights[index].weighted(palette) {
            return m.transform_point3(p);
        }
    }
    p
}

// Geometry can move inside its bind frame. Use a centroid that commutes
// with rotation, unlike a refitted axis-aligned box. A fixed set of up to
// 127 surface samples bounds work for long hair and GPU-skinned meshes.
// Evaluate the same indexed samples whether the camera or the actor turns.
pub(super) fn blend_depth(mesh: &Mesh3d, frame: Mat4, forward: Vec3) -> f32 {
    let len = mesh.positions().len();
    sampled_depth(len, frame, forward, |i| point(mesh, i))
}

fn sampled_depth(
    len: usize,
    frame: Mat4,
    forward: Vec3,
    mut sample: impl FnMut(usize) -> Vec3,
) -> f32 {
    let count = len.min(127);
    let mut sum = [0_f64; 3];
    for j in 0..count {
        let p = sample((2 * j + 1) * len / (2 * count));
        for (v, x) in sum.iter_mut().zip(p.to_array()) {
            *v += f64::from(x);
        }
    }
    let center = Vec3::from_array(sum.map(|x| (x / count.max(1) as f64) as f32));
    let depth = forward.dot(frame.transform_point3(center));
    if depth.is_finite() {
        depth
    } else {
        forward.dot(frame.w_axis.truncate())
    }
}

fn layer_depth(pieces: &[&Object3d], forward: Vec3) -> f32 {
    // Traverse the virtual concatenation in author order. Taking 127
    // samples of each piece would overweight short wisps vs. long locks.
    let len = pieces.iter().map(|o| o.mesh.positions().len()).sum();
    let frame = pieces[0].transform;
    let common = pieces.iter().all(|o| o.transform == frame);
    let mut offset = 0;
    let mut objects = pieces.iter();
    let mut object = objects.next().expect("nonempty layer");
    sampled_depth(
        len,
        if common { frame } else { Mat4::IDENTITY },
        forward,
        |i| {
            while i >= offset + object.mesh.positions().len() {
                offset += object.mesh.positions().len();
                object = objects.next().expect("sample within layer");
            }
            let p = point(&object.mesh, i - offset);
            if common {
                p
            } else {
                object.transform.transform_point3(p)
            }
        },
    )
}

pub(super) fn visible_objects(
    objects: &[Object3d],
    forward: Vec3,
) -> Vec<(&Object3d, Option<f32>)> {
    let mut groups: HashMap<u64, Vec<&Object3d>> = HashMap::new();
    let mut visible = Vec::with_capacity(objects.len());
    for object in objects
        .iter()
        .filter(|o| o.is_affine() && o.mesh.opacity() > 0.)
    {
        let depth = if object.mesh.opacity() < 1. {
            if let Some(id) = object.blend_group {
                groups.entry(id).or_default().push(object);
                None
            } else {
                Some(blend_depth(&object.mesh, object.transform, forward))
            }
        } else {
            None
        };
        visible.push((object, depth));
    }
    if !groups.is_empty() {
        let depths: HashMap<_, _> = groups
            .iter()
            .map(|(&id, v)| (id, layer_depth(v, forward)))
            .collect();
        for (obj, depth) in &mut visible {
            if obj.mesh.opacity() < 1. {
                if let Some(id) = obj.blend_group {
                    *depth = depths.get(&id).copied();
                }
            }
        }
    }
    visible
}

/// Opaque coverage must be drawn first, regardless of author layer order.
/// Use the same geometry, skinning, and cutout shader as a solid surface.
/// The normal blend pass then fails the strict Less test on that same
/// core, yet covers fractional alpha and the fine edges around it.
pub(super) fn draw_order<'a>(
    visible: &'a [(&'a Object3d, Option<f32>)],
) -> impl Iterator<Item = (&'a Object3d, f32)> + 'a {
    let core = visible.iter().filter_map(|&(o, _)| {
        (o.mesh.alpha_core()
            && o.mesh.opacity() < 1.
            && o.mesh.texture().is_some_and(|t| t.cutoff > 0.))
        .then_some((o, 1.))
    });
    core.chain(visible.iter().map(|&(o, _)| (o, o.mesh.opacity())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_widgets::{scene3d::Finish3d, Color};
    fn finish(opacity: f32) -> Finish3d {
        Finish3d {
            opacity,
            metallic: 0.,
            roughness: 0.4,
            emission: 0.,
            normal_scale: 0.,
            normal_map: None,
        }
    }

    fn piece(points: Vec<[f32; 3]>, id: u64, frame: Mat4) -> Object3d {
        let mesh = Mesh3d::new(points, vec![0, 1, 2])
            .unwrap()
            .with_finish(finish(0.5))
            .unwrap();
        let mut o = Object3d::new(id, mesh, frame, Color::rgb_u8(128, 128, 128));
        o.blend_group = Some(18);
        o
    }

    #[test]
    fn split_and_whole_share_the_same_samples_from_both_sides() {
        let positions: Vec<_> = (0..316)
            .map(|i| {
                let x = i as f32;
                [x, x.sin(), (x * 0.173).cos() + x * 0.09]
            })
            .collect();
        let frame = Mat4::from_rotation_y(0.49);
        let parts = [
            piece(positions[..35].to_vec(), 0, frame),
            piece(positions[35..].to_vec(), 1, frame),
        ];
        let whole = piece(positions, 2, frame);
        for fwd in [Vec3::X, Vec3::NEG_Z, Vec3::Z] {
            let entries = visible_objects(&parts, fwd);
            let expected = blend_depth(&whole.mesh, frame, fwd);
            assert_eq!(entries[0].1, Some(expected));
            assert_eq!(entries[1].1, Some(expected));
        }
    }

    #[test]
    fn grouped_depth_respects_individual_transforms_and_skips_hidden_objects() {
        let pos = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let mut parts = [
            piece(pos.clone(), 0, Mat4::IDENTITY),
            piece(pos.clone(), 1, Mat4::from_translation(Vec3::Z * 8.)),
            piece(pos, 2, Mat4::from_translation(Vec3::Z * 99.)),
        ];
        parts[2].mesh = parts[2].mesh.clone().with_finish(finish(0.)).unwrap();
        let entries = visible_objects(&parts, Vec3::Z);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].1, Some(4.));
        assert_eq!(entries[1].1, Some(4.));
    }

    #[test]
    fn cutout_core_precedes_all_layers_and_keeps_one_pick_target() {
        use jian_widgets::scene3d::Texture3d;
        let base = piece(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            0,
            Mat4::IDENTITY,
        );
        let mut texture =
            Texture3d::from_rgba8(2, 1, vec![128, 64, 32, 255, 10, 20, 32, 64]).unwrap();
        texture.cutoff = 0.81;
        let mut first = base.clone();
        first.mesh = base
            .mesh
            .clone()
            .with_uvs(vec![[0., 0.], [1., 0.], [0., 1.]])
            .unwrap()
            .with_texture(texture.clone())
            .unwrap()
            .with_alpha_core(true);
        let mut second = first.clone();
        second.id = 1;
        second.mesh = second.mesh.with_alpha_core(false);
        let mut third = first.clone();
        third.id = 2;
        third.mesh = third.mesh.with_finish(finish(1.)).unwrap();
        let mut ignored = first.clone();
        ignored.id = 3;
        texture.cutoff = 0.;
        ignored.mesh = ignored.mesh.with_texture(texture).unwrap();
        let parts = [first, second, third, ignored];
        let visible = visible_objects(&parts, Vec3::Z);
        let acts: Vec<_> = draw_order(&visible).map(|(o, a)| (o.id, a)).collect();
        assert_eq!(acts, vec![(0, 1.), (0, 0.5), (1, 0.5), (2, 1.), (3, 0.5)]);
        assert_eq!(visible.len(), 4);
    }
}
