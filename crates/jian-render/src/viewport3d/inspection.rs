//! One draw for an isolated, painted surface made of small contiguous pieces.
//! Preserve original object IDs in Scene3d for editing, picking and export.
//! A single index stream also keeps primitive order stable at split edges.
use jian_widgets::scene3d::{Mesh3d, Object3d, SurfaceOptics, Texture3d};

// On Metal, removing discard from the fragment program can change sample
// shading at a split primitive. Keep the same coverage path when hiding
// cutout hair above a vertex-painted surface in an orthographic inspection.
// Plain geometry and perspective views retain the opaque specialization.
pub(super) fn needs_alpha_test(mesh: &Mesh3d, orthographic: bool) -> bool {
    mesh.texture().is_some_and(|tex| tex.cutoff > 0.) || (orthographic && mesh.colors().is_some())
}

#[cfg(test)]
pub(super) fn fast_opaque(objects: &[Object3d], orthographic: bool) -> bool {
    objects
        .iter()
        .all(|obj| !needs_alpha_test(&obj.mesh, orthographic))
}

fn same_image(a: Option<&Texture3d>, b: Option<&Texture3d>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.allocation_id() == y.allocation_id()
                && x.is_streamed() == y.is_streamed()
                && x.size() == y.size()
                && x.wrap == y.wrap
                && x.nearest == y.nearest
                && x.unlit == y.unlit
                && x.cutoff == 0.
                && y.cutoff == 0.
        }
        _ => false,
    }
}
fn compatible(a: &Object3d, b: &Object3d) -> bool {
    let x = &a.mesh;
    let y = &b.mesh;
    b.is_affine()
        && a.transform == b.transform
        && a.color == b.color
        && b.blend_group.is_none()
        && y.joints().is_none()
        && !y.has_strands()
        && y.opacity() == 1.
        && y.optics() == SurfaceOptics::Standard
        && y.normals().is_some()
        && y.colors().is_some()
        && x.uvs().is_some() == y.uvs().is_some()
        && x.occlusion().is_some() == y.occlusion().is_some()
        && x.radiance().is_some() == y.radiance().is_some()
        && x.radiance_views().map(|v| v.blend()) == y.radiance_views().map(|v| v.blend())
        && x.radiance_gain() == y.radiance_gain()
        && x.reflectance() == y.reflectance()
        && x.diffusion() == y.diffusion()
        && same_image(x.texture(), y.texture())
        && same_image(
            x.finish().and_then(|s| s.normal_map.as_ref()),
            y.finish().and_then(|s| s.normal_map.as_ref()),
        )
        && x.finish() == y.finish()
}

// Avoid allocations for ordinary scenes, repeated instances and non-identical
// materials. Only group small, already posed surfaces sharing one bind frame.
pub(super) fn surface(objects: &[Object3d]) -> Option<Object3d> {
    if !(2..=64).contains(&objects.len()) {
        return None;
    }
    let first = &objects[0];
    if std::ptr::eq(first.mesh.positions(), objects[1].mesh.positions()) {
        return None;
    }
    let mut nv = 0;
    let mut ni = 0;
    for o in objects {
        nv += o.mesh.positions().len();
        ni += o.mesh.indices().len();
        if nv > 16_384 || ni > 98_304 || !compatible(first, o) {
            return None;
        }
    }
    let base = &first.mesh;
    let mut p = Vec::with_capacity(nv);
    let mut f = Vec::with_capacity(ni);
    let mut normal = Vec::with_capacity(nv);
    let mut tint = Vec::with_capacity(nv);
    let mut uv = Vec::new();
    let mut ao = Vec::new();
    let mut light = Vec::new();
    let mut ring = [Vec::new(), Vec::new()];
    for obj in objects {
        let m = &obj.mesh;
        let offset = p.len() as u32;
        p.extend_from_slice(m.positions());
        f.extend(m.indices().iter().map(|i| i + offset));
        normal.extend_from_slice(m.normals()?);
        tint.extend_from_slice(m.colors()?);
        uv.extend_from_slice(m.uvs().unwrap_or_default());
        ao.extend_from_slice(m.occlusion().unwrap_or_default());
        light.extend_from_slice(m.radiance().unwrap_or_default());
        if let Some(v) = m.radiance_views() {
            for (column, off) in ring.iter_mut().zip(v.offsets()) {
                let start = off as usize;
                column.extend_from_slice(v.samples().get(start..start + 4 * m.positions().len())?);
            }
        }
    }
    let mut out = Mesh3d::new(p, f)
        .ok()?
        .with_normals(normal)
        .ok()?
        .with_colors(tint)
        .ok()?;
    if !uv.is_empty() {
        out = out.with_uvs(uv).ok()?;
    }
    if let Some(t) = base.texture() {
        out = out.with_texture(t.clone()).ok()?;
    }
    if let Some(f) = base.finish() {
        out = out.with_finish(f.clone()).ok()?;
    }
    if !ao.is_empty() {
        out = out.with_occlusion(ao).ok()?;
    }
    if !light.is_empty() {
        out = out.with_radiance(light).ok()?;
    }
    if let Some(v) = base.radiance_views() {
        let [fraction, weight] = v.blend();
        let [mut a, b] = ring;
        a.extend_from_slice(&b);
        out = out
            .with_radiance_views(a.into(), 0, fraction, weight)
            .ok()?;
    }
    out = out
        .with_radiance_gain(base.radiance_gain())
        .with_diffusion(base.diffusion())
        .ok()?
        .with_reflectance(base.reflectance())
        .ok()?;
    Some(Object3d {
        mesh: out,
        ..first.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_widgets::{
        scene3d::{Finish3d, Mat4},
        Color,
    };
    fn piece(z: f32, shade: u8) -> Object3d {
        let m = Mesh3d::new(vec![[1., 0., z], [0., 1., z], [0., 0., z]], vec![2, 0, 1])
            .unwrap()
            .with_normals(vec![[0., 0., 1.]; 3])
            .unwrap()
            .with_colors(vec![[shade, 11, 45, 0]; 3])
            .unwrap()
            .with_uvs(vec![[0., 0.], [0., 1.], [1., 0.]])
            .unwrap()
            .with_occlusion(vec![1., 0.92, 1.])
            .unwrap()
            .with_diffusion(0.96)
            .unwrap()
            .with_radiance_views(
                [shade, shade + 1, shade + 2]
                    .into_iter()
                    .flat_map(|k| [k; 12])
                    .collect::<Vec<u8>>()
                    .into(),
                2,
                0.52,
                0.89,
            )
            .unwrap()
            .with_radiance_gain(true);
        Object3d::new(
            shade as u64,
            m,
            Mat4::IDENTITY,
            Color::rgb_u8(128, 128, 128),
        )
    }
    #[test]
    fn orthographic_paint_keeps_coverage_when_isolated_or_split() {
        let pieces = [piece(0., 17), piece(0.2, 24)];
        let joined = surface(&pieces).unwrap();
        assert!(!fast_opaque(&pieces, true));
        assert!(!fast_opaque(&[joined], true));
        assert!(!fast_opaque(&pieces[..1], true));
        assert!(fast_opaque(&pieces, false));
    }

    #[test]
    fn plain_geometry_has_no_painted_edge_penalty() {
        let mut shape = piece(0., 22);
        shape.mesh = Mesh3d::new(
            vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 0.]],
            vec![2, 0, 1],
        )
        .unwrap();
        assert!(fast_opaque(std::slice::from_ref(&shape), true));
        assert!(fast_opaque(&[shape], false));
    }

    #[test]
    fn keeps_primitive_order_and_active_wrapped_views() {
        let objects = [piece(0., 11), piece(1., 33)];
        let grouped = surface(&objects).unwrap();
        let m = &grouped.mesh;
        assert_eq!(m.indices(), &[2, 0, 1, 5, 3, 4]);
        assert_eq!(m.positions()[5], [0., 0., 1.]);
        assert_eq!(m.uvs().unwrap()[5], [1., 0.]);
        assert_eq!(m.occlusion().unwrap()[4], 0.92);
        assert_eq!(m.colors().unwrap()[4], [33, 11, 45, 0]);
        assert_eq!(m.diffusion(), 0.96);
        assert!(m.radiance_gain());
        let views = m.radiance_views().unwrap();
        assert_eq!(views.blend(), [0.52, 0.89]);
        assert_eq!(
            views.samples(),
            [[13; 12], [35; 12], [11; 12], [33; 12]].concat()
        );
        assert_eq!(objects[1].id, 33);
        assert_eq!(objects[0].mesh.positions().len(), 3);
    }
    #[test]
    fn independent_or_translucent_layers_stay_separate() {
        let a = piece(0., 1);
        let b = piece(1., 2);
        assert!(surface(&[a.clone(), a.clone()]).is_none());
        let mut fur = b.clone();
        fur.mesh = fur.mesh.with_colors(vec![[22, 11, 45, 255]; 3]).unwrap();
        assert!(surface(&[a.clone(), fur]).is_none());
        let mut shifted = b.clone();
        shifted.transform = Mat4::from_scale(jian_widgets::scene3d::Vec3::splat(0.76));
        assert!(surface(&[a.clone(), shifted]).is_none());
        let mut layered = b.clone();
        layered.blend_group = Some(5);
        assert!(surface(&[a.clone(), layered]).is_none());
        let mut light = b.clone();
        light.mesh = light.mesh.with_diffusion(0.42).unwrap();
        assert!(surface(&[a.clone(), light]).is_none());
        let translucent = |mut obj: Object3d| {
            obj.mesh = obj
                .mesh
                .with_finish(Finish3d {
                    opacity: 0.73,
                    metallic: 0.,
                    roughness: 0.3,
                    emission: 0.,
                    normal_scale: 0.,
                    normal_map: None,
                })
                .unwrap();
            obj
        };
        assert!(surface(&[translucent(a), translucent(b)]).is_none());
    }
    #[test]
    fn refuses_different_atlases_even_with_the_same_appearance() {
        let mut a = piece(0., 1);
        let mut b = piece(1., 2);
        let tex = Texture3d::from_rgba8(1, 1, vec![255; 4]).unwrap();
        a.mesh = a.mesh.with_texture(tex.clone()).unwrap();
        b.mesh = b
            .mesh
            .with_texture(Texture3d::from_rgba8(1, 1, vec![255; 4]).unwrap())
            .unwrap();
        assert!(surface(&[a.clone(), b.clone()]).is_none());
        b.mesh = b.mesh.with_texture(tex).unwrap();
        assert!(surface(&[a, b]).is_some());
    }
}
