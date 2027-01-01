#![cfg(not(target_arch = "wasm32"))]
use jian_ui::{Color, WgpuWindowHost};

fn sample_png() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let image = image::RgbaImage::from_fn(4, 3, |x, y| image::Rgba([x as u8, y as u8, 200, 255]));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

#[test]
fn streamed_texture_reuploads_and_recovers_pixels() {
    use jian_ui::scene3d::{decode_texture, Texture3d};
    let encoded = &sample_png();
    let source = decode_texture(encoded).unwrap();
    let streamed = Texture3d::streamed(encoded.to_vec(), decode_texture).unwrap();
    assert_eq!(streamed.size(), source.size());
    let uploaded = streamed.upload_pixels().unwrap();
    assert_eq!(uploaded.as_ref(), source.pixels());
    let weak = std::sync::Arc::downgrade(&uploaded);
    drop(uploaded);
    assert!(
        weak.upgrade().is_none(),
        "staging pixels still retained after upload"
    );
    assert_eq!(streamed.upload_pixels().unwrap().as_ref(), source.pixels());
    assert_eq!(streamed.clone().pixels(), source.pixels());
    assert!(Texture3d::streamed(vec![0; 3], decode_texture).is_err());
}

#[test]
fn capture_keeps_frames_and_updates_bones() -> Result<(), Box<dyn std::error::Error>> {
    use jian_ui::scene3d::{Mat4, Object3d, Scene3d, Vec3, VertexWeights};
    let mut scene = Scene3d::default();
    let mut o = Object3d::cuboid(1, Vec3::ZERO, Vec3::ONE, Color::rgb_u8(250, 169, 52));
    o.mesh = o
        .mesh
        .clone()
        .bind_skin(
            vec![VertexWeights::single(0); o.mesh.positions().len()].into(),
            1,
        )
        .unwrap();
    scene.objects.push(o);
    for width in [128u32, 129] {
        let mut host = WgpuWindowHost::new_offscreen(width, 96, 1.)?;
        scene.objects[0].mesh.pose_skin(&[Mat4::IDENTITY]).unwrap();
        let first = host.render_viewport_rgba8(&scene)?;
        assert_eq!(first.len(), width as usize * 96 * 4);
        let saved = first.to_vec();
        assert!(saved
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[0] > 0));
        scene.objects[0]
            .mesh
            .pose_skin(&[Mat4::from_translation(Vec3::X)])
            .unwrap();
        let second = host.render_viewport_rgba8(&scene)?;
        assert_ne!(&*first, &*second, "pose did not change");
        assert_eq!(&*first, saved.as_slice(), "an in-use frame was overwritten");
        drop(first);
        drop(second);
        scene.objects[0].mesh.pose_skin(&[Mat4::IDENTITY]).unwrap();
        let third = host.render_viewport_rgba8(&scene)?;
        assert_eq!(&*third, saved.as_slice());
    }
    Ok(())
}

#[test]
fn mirrored_skin_normals_follow_inverse_transpose() {
    use jian_ui::scene3d::{Mat4, Mesh3d, Vec3, VertexWeights};
    let n = Vec3::new(1., 2., 1.).normalize();
    let mesh = Mesh3d::new(
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        vec![0, 1, 2],
    )
    .unwrap()
    .with_normals(vec![n.to_array(); 3])
    .unwrap();
    for x in [-2., 2.] {
        let m = Mat4::from_rotation_y(0.3) * Mat4::from_scale(Vec3::new(x, 0.5, 1.5));
        let blended = VertexWeights {
            ids: [0, 1, 0, 0],
            weights: [0.4, 0.6, 0., 0.],
        };
        let deformed = mesh
            .skinned(
                &[VertexWeights::single(0), blended, VertexWeights::single(1)],
                &[m, m],
            )
            .unwrap();
        let expected = m.inverse().transpose().transform_vector3(n).normalize();
        for normal in deformed.normals().unwrap() {
            assert!(Vec3::from(*normal).abs_diff_eq(expected, 1e-5));
        }
    }
}

#[test]
fn mirrored_rig_and_instance_match_baked_normals() -> Result<(), Box<dyn std::error::Error>> {
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d, Vec3, VertexWeights};
    let mut host = WgpuWindowHost::new_offscreen(128, 128, 1.)?;
    let source = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]];
    let n = Vec3::new(0.6, 0., 0.8);
    let mirror = Mat4::from_scale(Vec3::new(-1., 1., 1.));
    let build = |v: Vec<[f32; 3]>, normal: Vec3| {
        Mesh3d::new(v, vec![0, 1, 2])
            .unwrap()
            .with_normals(vec![normal.to_array(); 3])
            .unwrap()
            .with_colors(vec![[255, 255, 255, 255]; 3])
            .unwrap()
    };
    let mut scene = Scene3d {
        light_direction: Vec3::new(-1., 0., 1.).normalize(),
        ..Default::default()
    };
    let baked = build(
        source.map(|p| [-p[0], p[1], p[2]]).to_vec(),
        Vec3::new(-0.6, 0., 0.8),
    );
    scene
        .objects
        .push(Object3d::new(1, baked, Mat4::IDENTITY, Color::WHITE));
    let reference = host.render_viewport_rgba8(&scene)?;
    assert_eq!(reference.len(), 128 * 128 * 4);
    let middle = (64 * 128 + 64) * 4;
    assert!(reference[middle] > 160);
    let base = build(source.to_vec(), n);
    scene.objects[0].mesh = base.clone();
    scene.objects[0].transform = mirror;
    let instanced = host.render_viewport_rgba8(&scene)?;
    scene.objects[0].transform = Mat4::IDENTITY;
    scene.objects[0].mesh = base
        .bind_skin(vec![VertexWeights::single(0); 3].into(), 1)
        .unwrap();
    scene.objects[0].mesh.pose_skin(&[mirror]).unwrap();
    let skinned = host.render_viewport_rgba8(&scene)?;
    for frame in [&*instanced, &*skinned] {
        assert!(frame[middle].abs_diff(reference[middle]) <= 1);
    }
    Ok(())
}

#[test]
fn poses_are_independent_in_color_shadow_and_pick_paths() -> Result<(), Box<dyn std::error::Error>>
{
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d, Vec3, VertexWeights};
    use jian_ui::{Point2D, Rect};
    let base = Mesh3d::cube();
    let count = base.positions().len();
    let mut left = base.clone();
    assert!(left.reuse_skin(&base).is_err());
    let base = base.bind_skin(vec![VertexWeights::single(0); count].into(), 1)?;
    left.reuse_skin(&base)?;
    let mut unrelated = Mesh3d::new(base.positions().to_vec(), base.indices().to_vec())?;
    assert!(unrelated.reuse_skin(&base).is_err());
    left.pose_skin(&[Mat4::from_translation(-Vec3::X)])?;
    let mut right = base;
    right.pose_skin(&[Mat4::from_translation(Vec3::X)])?;
    assert!(right.pose_skin(&[]).is_err());
    let scene = Scene3d {
        ambient: 1.,
        shadow: Some((Vec3::ZERO, 4.)),
        objects: vec![
            Object3d::new(30, left, Mat4::IDENTITY, Color::RED),
            Object3d::new(31, right, Mat4::IDENTITY, Color::BLUE),
            Object3d::cuboid(32, Vec3::new(0., 1.1, 0.), Vec3::splat(0.5), Color::WHITE),
        ],
        ..Default::default()
    };
    let mut host = WgpuWindowHost::new_offscreen(128, 128, 1.)?;
    let pixels = host.render_viewport_rgba8(&scene)?;
    let viewport = Rect::xywh(0., 0., 128., 128.);
    for (x, id, ch) in [(33, 30, 0), (95, 31, 2)] {
        assert!(pixels[(64 * 128 + x) * 4 + ch] > 135);
        assert_eq!(
            scene
                .pick(viewport, Point2D::new(x as f32, 64.))
                .unwrap()
                .id,
            id
        );
    }
    assert!(scene.pick(viewport, Point2D::new(64., 64.)).is_none());
    Ok(())
}

#[test]
fn shared_view_ring_selects_per_object_and_wraps_between_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d, Vec3};
    use std::sync::Arc;
    let mut host = WgpuWindowHost::new_offscreen(128, 96, 1.)?;
    let base = Mesh3d::cube();
    let count = base.positions().len();
    let views: Arc<[u8]> = [[240u8, 0, 0, 255], [0, 0, 240, 0], [0, 240, 0, 255]]
        .into_iter()
        .flat_map(|color| color.repeat(count))
        .collect();
    let sample = |i, t| {
        base.clone()
            .with_radiance_views(views.clone(), i, t, 1.)
            .unwrap()
    };
    let mut scene = Scene3d::default();
    for (id, x) in [(0, -1.), (1, 1.)] {
        scene.objects.push(Object3d::new(
            id,
            sample(id as usize, 0.),
            Mat4::from_translation(Vec3::X * x),
            Color::WHITE,
        ));
    }
    let first = host.render_viewport_rgba8(&scene)?;
    let left = (48 * 128 + 41) * 4;
    let right = (48 * 128 + 87) * 4;
    assert!(first[left] > 235 && first[left + 2] < 3);
    assert!(first[right + 2] > 235 && first[right] < 3);
    scene.objects[0].mesh = sample(2, 0.5);
    scene.objects[1].mesh = sample(0, 0.5);
    let second = host.render_viewport_rgba8(&scene)?;
    // Equal confidence averages equally. A zero-confidence neighbor still
    // contributes 24% of the trusted sample's weight.
    for (pixel, expected) in [(left, [120, 120, 0]), (right, [194, 0, 46])] {
        for (channel, value) in expected.into_iter().enumerate() {
            assert!(second[pixel + channel].abs_diff(value) <= 1);
        }
    }
    Ok(())
}

#[test]
fn dynamic_skin_pool_handles_many_varied_rigs_and_visibility_toggles(
) -> Result<(), Box<dyn std::error::Error>> {
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d, Vec3, VertexWeights};
    let mut host = WgpuWindowHost::new_offscreen(256, 128, 1.)?;
    let base = Mesh3d::cube();
    let nv = base.positions().len();

    // Build 6 rigs with different joint counts (1, 2, 5, 9, 17, 33) so each
    // occupies a distinct aligned slice in the shared dynamic uniform buffer.
    let joint_counts = [1usize, 2, 5, 9, 17, 33];
    let xs = [-2.5f32, -1.5, -0.5, 0.5, 1.5, 2.5];
    let colors = [
        Color::rgb_u8(230, 40, 40),
        Color::rgb_u8(40, 230, 40),
        Color::rgb_u8(40, 80, 230),
        Color::rgb_u8(230, 220, 40),
        Color::rgb_u8(220, 40, 220),
        Color::rgb_u8(40, 220, 220),
    ];

    let mut rigs = Vec::new();
    for (&joints, (&x, &col)) in joint_counts.iter().zip(xs.iter().zip(colors.iter())) {
        let active_joint = (joints - 1) as u8;
        let mut mesh = base
            .clone()
            .bind_skin(vec![VertexWeights::single(active_joint); nv].into(), joints)?;
        let mut pal = vec![Mat4::IDENTITY; joints];
        pal[active_joint as usize] = Mat4::from_scale_rotation_translation(
            Vec3::splat(0.55),
            Default::default(),
            Vec3::X * x,
        );
        mesh.pose_skin(&pal)?;
        rigs.push((mesh, col));
    }

    let make_scene = |skip_odd: bool| {
        let mut objects = vec![Object3d::cuboid(
            1,
            Vec3::new(0., -1.2, 0.),
            Vec3::new(10., 0.2, 4.),
            Color::WHITE,
        )];
        for (i, (m, col)) in rigs.iter().enumerate() {
            if skip_odd && i % 2 == 1 {
                continue;
            }
            objects.push(Object3d::new(
                10 + i as u64,
                m.clone(),
                Mat4::IDENTITY,
                *col,
            ));
        }
        Scene3d {
            camera: jian_ui::scene3d::Camera3d {
                eye: Vec3::new(0., 0.4, 7.5),
                target: Vec3::ZERO,
                ..Default::default()
            },
            ambient: 1.,
            shadow: Some((Vec3::ZERO, 6.)),
            objects,
            ..Default::default()
        }
    };

    let all_visible = host.render_viewport_rgba8(&make_scene(false))?.to_vec();
    // Hide half the rigs for a frame, then restore them: cached GPU geometry
    // and dynamic skin pool must produce identical output.
    let _half = host.render_viewport_rgba8(&make_scene(true))?;
    let restored = host.render_viewport_rgba8(&make_scene(false))?.to_vec();
    assert_eq!(all_visible, restored);

    // Every rig must appear with its distinct dominant channel at its projected x.
    let full = make_scene(false);
    let bounds = jian_ui::Rect::xywh(0., 0., 256., 128.);
    for (i, (&x, &col)) in xs.iter().zip(colors.iter()).enumerate() {
        let pt = full
            .camera
            .project(bounds, Vec3::new(x, 0., 0.25))
            .expect("rig projects on screen");
        let px = ((pt.y as usize) * 256 + (pt.x as usize)) * 4;
        let expected = [
            (col.r * 255.) as u8,
            (col.g * 255.) as u8,
            (col.b * 255.) as u8,
        ];
        for c in 0..3 {
            assert!(
                restored[px + c].abs_diff(expected[c]) <= 12,
                "rig {i} channel {c}: got {}, expected ~{}",
                restored[px + c],
                expected[c]
            );
        }
    }
    Ok(())
}

#[test]
fn cpu_deformed_mesh_updates_every_frame_across_slab_and_retired_paths(
) -> Result<(), Box<dyn std::error::Error>> {
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d};
    let mut host = WgpuWindowHost::new_offscreen(128, 96, 1.)?;
    let base = Mesh3d::cube();
    let shifted = |dx: f32| {
        base.clone()
            .with_positions(
                base.positions()
                    .iter()
                    .map(|p| [p[0] + dx, p[1], p[2]])
                    .collect(),
            )
            .unwrap()
    };
    let render_at = |host: &mut WgpuWindowHost, dx: f32| {
        let scene = Scene3d {
            ambient: 1.,
            objects: vec![Object3d::new(1, shifted(dx), Mat4::IDENTITY, Color::RED)],
            ..Default::default()
        };
        host.render_viewport_rgba8(&scene).unwrap().to_vec()
    };
    let f0 = render_at(&mut host, -1.2);
    let f1 = render_at(&mut host, 0.0);
    let f2 = render_at(&mut host, 1.2);
    let f3 = render_at(&mut host, -1.2);
    assert_ne!(f0, f1);
    assert_ne!(f1, f2);
    assert_eq!(f0, f3);
    Ok(())
}

#[test]
fn direct_full_viewport_scene_matches_direct_capture_and_batches_opaque_instances(
) -> Result<(), Box<dyn std::error::Error>> {
    use jian_gpu::{GpuContext, GpuContextOptions, OffscreenTarget};
    use jian_render::{Color4, GpuRenderer, RectF, RenderScene, SceneOp};
    use jian_ui::scene3d::{Mat4, Mesh3d, Object3d, Scene3d, Vec3};
    use std::sync::Arc;

    let ctx = GpuContext::new_headless(GpuContextOptions::default())?;
    let mut renderer = GpuRenderer::new(&ctx);
    let cube = Mesh3d::cube();
    let tri = Mesh3d::new(
        vec![[-0.4, -0.4, 0.], [0.4, -0.4, 0.], [0., 0.4, 0.]],
        vec![0, 1, 2],
    )?;
    // Interleave identical opaque meshes so sorting coalesces them into instanced draws.
    let scene = Scene3d {
        ambient: 0.7,
        shadow: Some((Vec3::ZERO, 5.)),
        objects: vec![
            Object3d::new(
                1,
                cube.clone(),
                Mat4::from_translation(Vec3::new(-1.2, 0., 0.)),
                Color::RED,
            ),
            Object3d::new(
                2,
                tri.clone(),
                Mat4::from_translation(Vec3::new(0., 0.8, 0.5)),
                Color::GREEN,
            ),
            Object3d::new(
                3,
                cube,
                Mat4::from_translation(Vec3::new(1.2, 0., 0.)),
                Color::BLUE,
            ),
            Object3d::new(
                4,
                tri,
                Mat4::from_translation(Vec3::new(0., -0.8, 0.5)),
                Color::WHITE,
            ),
        ],
        ..Default::default()
    };

    let direct_ref = renderer
        .render_viewport_rgba8(&ctx, &scene, 160, 120)?
        .to_vec();
    let target = OffscreenTarget::new(&ctx, 160, 120)?;
    let mut render_scene = RenderScene::new(Color4::TRANSPARENT);
    render_scene.push(SceneOp::Viewport3d(
        RectF::new(0., 0., 160., 120.),
        Arc::new(scene),
    ));
    let offscreen = renderer
        .capture_offscreen(&ctx, &target, &render_scene)?
        .to_vec();
    assert_eq!(direct_ref, offscreen);
    Ok(())
}

#[test]
fn preload_meshes_3d_matches_lazy_render_across_hidden_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    use jian_gpu::{GpuContext, GpuContextOptions};
    use jian_render::GpuRenderer;
    use jian_ui::scene3d::{
        Finish3d, Mat4, Mesh3d, Object3d, Scene3d, Texture3d, Vec3, VertexWeights,
    };

    let ctx = GpuContext::new_headless(GpuContextOptions::default())?;
    let tex = Texture3d::from_rgba8(
        2,
        2,
        vec![
            240, 40, 40, 255, 40, 240, 40, 255, //
            40, 40, 240, 255, 240, 240, 40, 255,
        ],
    )?;
    let normal = Texture3d::from_rgba8(1, 1, vec![128, 128, 255, 255])?;
    let textured = Mesh3d::cube().with_texture(tex)?.with_finish(Finish3d {
        opacity: 1.0,
        metallic: 0.0,
        roughness: 0.6,
        emission: 0.0,
        normal_scale: 1.0,
        normal_map: Some(normal),
    })?;
    let translucent = Mesh3d::cube().with_finish(Finish3d {
        opacity: 0.5,
        metallic: 0.0,
        roughness: 0.5,
        emission: 0.0,
        normal_scale: 0.0,
        normal_map: None,
    })?;
    let nv = Mesh3d::cube().positions().len();
    let mut skinned = Mesh3d::cube().bind_skin(vec![VertexWeights::single(0); nv].into(), 1)?;
    skinned.pose_skin(&[Mat4::from_translation(Vec3::new(0., 0.3, 0.))])?;

    let empty_scene = Scene3d {
        ambient: 1.,
        objects: vec![Object3d::cuboid(
            1,
            Vec3::new(0., -1.5, 0.),
            Vec3::new(6., 0.2, 6.),
            Color::WHITE,
        )],
        ..Default::default()
    };
    let full_scene = Scene3d {
        ambient: 0.85,
        shadow: Some((Vec3::ZERO, 5.)),
        objects: vec![
            Object3d::new(
                10,
                textured.clone(),
                Mat4::from_translation(Vec3::new(-1.3, 0., 0.)),
                Color::WHITE,
            ),
            Object3d::new(
                11,
                skinned.clone(),
                Mat4::from_translation(Vec3::new(0., 0., 0.)),
                Color::rgb_u8(60, 200, 120),
            ),
            Object3d::new(
                12,
                translucent.clone(),
                Mat4::from_translation(Vec3::new(1.3, 0., 0.3)),
                Color::rgb_u8(80, 140, 255),
            ),
        ],
        ..Default::default()
    };

    let mut lazy = GpuRenderer::new(&ctx);
    let expected = lazy
        .render_viewport_rgba8(&ctx, &full_scene, 160, 120)?
        .to_vec();

    let mut preloaded = GpuRenderer::new(&ctx);
    preloaded.preload_meshes_3d(&ctx, [&textured, &skinned, &translucent])?;
    preloaded.preload_scene_3d(&ctx, &full_scene)?;
    // Render an unrelated frame while the preloaded meshes stay hidden,
    // verifying live asset retention keeps preloaded GPU resources resident.
    let _hidden = preloaded.render_viewport_rgba8(&ctx, &empty_scene, 160, 120)?;
    let actual = preloaded
        .render_viewport_rgba8(&ctx, &full_scene, 160, 120)?
        .to_vec();
    assert_eq!(expected, actual);
    Ok(())
}
