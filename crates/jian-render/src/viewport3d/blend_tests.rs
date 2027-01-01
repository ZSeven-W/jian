use super::*;
use jian_widgets::scene3d::VertexWeights;

#[test]
fn blend_depth_is_equivariant_for_a_lopsided_layer() {
    let mesh = Mesh3d::new(
        vec![[2., 1., 3.], [4., -3., -1.], [-2., 0., 4.]],
        vec![0, 1, 2],
    )
    .unwrap();
    let a = Mat4::from_rotation_y(0.738);
    let p = mesh
        .positions()
        .iter()
        .map(|p| a.transform_point3(Vec3::from(*p)).to_array())
        .collect();
    let moved = mesh.clone().with_positions(p).unwrap();
    let fwd = Vec3::NEG_Z;
    let d0 = blend_depth(&mesh, Mat4::IDENTITY, a.transpose().transform_vector3(fwd));
    let d1 = blend_depth(&moved, Mat4::IDENTITY, fwd);
    assert!((d0 - d1).abs() < 1.0e-5);
}

#[test]
fn blend_depth_follows_mesh_when_actor_turns_in_a_stationary_frame() {
    let mesh = Mesh3d::cube();
    let frame = Mat4::from_translation(Vec3::Z * 3.) * Mat4::from_scale(Vec3::new(0.7, 2., 4.));
    let shifted = mesh
        .clone()
        .with_positions(
            mesh.positions()
                .iter()
                .map(|p| [p[0], p[1], p[2] - 1.5])
                .collect(),
        )
        .unwrap();
    assert!(
        (blend_depth(&mesh, frame, Vec3::Z) - blend_depth(&shifted, frame, -Vec3::Z)).abs()
            < 1.0e-5
    );
    let mut gpu = mesh
        .clone()
        .bind_skin(
            vec![VertexWeights::single(0); mesh.positions().len()].into(),
            1,
        )
        .unwrap();
    gpu.pose_skin(&[Mat4::from_translation(Vec3::Z * -1.5)])
        .unwrap();
    assert!(
        (blend_depth(&gpu, frame, Vec3::Z) - blend_depth(&shifted, frame, Vec3::Z)).abs() < 1.0e-5
    );
    assert!(blend_depth(&gpu, frame, Vec3::Z) < 0.);
    assert!(blend_depth(&mesh, frame, Vec3::Z) > 0.);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn direct_to_offscreen_transition_lazily_allocates_frame_without_rebuilding_target() {
    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let mut viewports = Viewports::default();
    let mut cache = GpuImageCache::new(ctx.device(), ctx.device_epoch());
    let root = OffscreenTarget::new(&ctx, 64, 64).expect("root offscreen");
    let mut scene = Scene3d::default();
    scene.objects.push(jian_widgets::scene3d::Object3d::new(
        1,
        Mesh3d::cube(),
        Mat4::IDENTITY,
        jian_widgets::Color::WHITE,
    ));
    let rect = RectF::new(0., 0., 64., 64.);

    // Frame 1: direct draw leaves `Target::frame` unallocated.
    viewports.begin_frame();
    let mut enc1 = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    assert!(viewports
        .draw_direct(
            &ctx,
            &mut enc1,
            rect,
            &scene,
            ColorTargetViews {
                render_view: root.render_view(),
                resolve_target: root.resolve_target(),
                depth_stencil_view: root.depth_stencil_view(),
                sample_count: root.sample_count(),
            },
        )
        .unwrap());
    ctx.queue().submit(Some(enc1.finish()));
    viewports.end_frame(&mut cache);
    assert_eq!(viewports.targets.len(), 1);
    assert!(viewports.targets[0].frame.is_none());
    let camera_before = viewports.targets[0].camera.clone();

    // Frame 2: offscreen draw at the same size lazily attaches `frame` and reuses
    // the existing `Target` (camera/shadow/pose/instance allocations stay intact).
    viewports.begin_frame();
    let mut enc2 = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    assert!(viewports
        .draw(&ctx, &mut enc2, &mut cache, rect, Some(1.0), &scene)
        .unwrap()
        .is_some());
    ctx.queue().submit(Some(enc2.finish()));
    viewports.end_frame(&mut cache);
    assert_eq!(viewports.targets.len(), 1);
    assert!(viewports.targets[0].frame.is_some());
    assert_eq!(viewports.targets[0].camera, camera_before);
}
