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
                color_format: root.format().to_wgpu(),
                sample_count: root.sample_count(),
                clear_color: wgpu::Color::TRANSPARENT,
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fused_3d_with_2d_hud_and_backdrop_blur_matches_offscreen_parity() {
    use crate::{Color4, GpuRenderer, QuadFill, RenderScene, SceneOp, SdfQuadPrimitive};
    use jian_widgets::scene3d::{Camera3d, Finish3d, Object3d};
    use std::sync::Arc;

    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let (w, h) = (128u32, 128u32);
    let target = OffscreenTarget::new(&ctx, w, h).expect("offscreen");
    let mut scene3d = Scene3d {
        camera: Camera3d {
            eye: Vec3::new(2.2, 1.8, 3.2),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 0.9,
            orthographic_height: None,
            near: 0.1,
            far: 50.0,
        },
        light_direction: Vec3::new(0.4, 0.8, 0.4).normalize(),
        ambient: 0.3,
        shadow: Some((Vec3::ZERO, 3.0)),
        ..Default::default()
    };
    scene3d.objects.push(Object3d::new(
        1,
        Mesh3d::cube(),
        Mat4::IDENTITY,
        jian_widgets::Color {
            r: 0.25,
            g: 0.55,
            b: 0.85,
            a: 1.0,
        },
    ));
    let glass_cube = Mesh3d::cube()
        .with_finish(Finish3d {
            opacity: 0.45,
            metallic: 0.0,
            roughness: 0.3,
            emission: 0.0,
            normal_scale: 0.0,
            normal_map: None,
        })
        .unwrap();
    scene3d.objects.push(Object3d::new(
        2,
        glass_cube,
        Mat4::from_translation(Vec3::new(0.6, 0.2, 0.7)),
        jian_widgets::Color {
            r: 0.95,
            g: 0.35,
            b: 0.20,
            a: 1.0,
        },
    ));
    let shared_3d = Arc::new(scene3d);
    let hud_quad = SdfQuadPrimitive {
        rect: RectF::new(12.0, 88.0, 104.0, 28.0),
        radii: CornerRadii::uniform(6.0),
        fill: QuadFill::Solid(Color4::new(0.08, 0.12, 0.18, 0.75)),
        stroke_color: Color4::new(1.0, 1.0, 1.0, 0.5),
        stroke_width: 1.5,
        opacity: 1.0,
    };

    for clear in [Color4::TRANSPARENT, Color4::new(0.12, 0.16, 0.22, 1.0)] {
        for with_blur in [false, true] {
            let mut fused_scene = RenderScene::new(clear);
            fused_scene.push(SceneOp::Viewport3d(
                RectF::new(0.0, 0.0, w as f32, h as f32),
                shared_3d.clone(),
            ));
            if with_blur {
                fused_scene.push(SceneOp::PushBackdropBlurLayer {
                    sigma: 4.0,
                    glass: None,
                });
                fused_scene.push(SceneOp::SdfQuad(hud_quad.clone()));
                fused_scene.push(SceneOp::PopLayer);
            } else {
                fused_scene.push(SceneOp::SdfQuad(hud_quad.clone()));
            }

            // Wrapping Viewport3d in Save/Restore forces the legacy offscreen+blit path.
            let mut ref_scene = RenderScene::new(clear);
            ref_scene.push(SceneOp::Save);
            ref_scene.push(SceneOp::Viewport3d(
                RectF::new(0.0, 0.0, w as f32, h as f32),
                shared_3d.clone(),
            ));
            ref_scene.push(SceneOp::Restore);
            if with_blur {
                ref_scene.push(SceneOp::PushBackdropBlurLayer {
                    sigma: 4.0,
                    glass: None,
                });
                ref_scene.push(SceneOp::SdfQuad(hud_quad.clone()));
                ref_scene.push(SceneOp::PopLayer);
            } else {
                ref_scene.push(SceneOp::SdfQuad(hud_quad.clone()));
            }

            let mut fused_renderer = GpuRenderer::new(&ctx);
            let fused_px = fused_renderer
                .capture_offscreen(&ctx, &target, &fused_scene)
                .expect("fused capture");
            assert!(
                fused_renderer.viewports.targets[0].frame.is_none(),
                "fused 3D+HUD path must not allocate a duplicate offscreen target"
            );

            let mut ref_renderer = GpuRenderer::new(&ctx);
            let ref_px = ref_renderer
                .capture_offscreen(&ctx, &target, &ref_scene)
                .expect("offscreen reference capture");

            assert_eq!(fused_px.len(), ref_px.len());
            let mut max_diff = 0u8;
            let mut diff_px = 0usize;
            for (a, b) in fused_px
                .as_chunks::<4>()
                .0
                .iter()
                .zip(ref_px.as_chunks::<4>().0)
            {
                let d = a
                    .iter()
                    .zip(b)
                    .map(|(&x, &y)| x.abs_diff(y))
                    .max()
                    .unwrap_or(0);
                if d > 1 {
                    diff_px += 1;
                }
                max_diff = max_diff.max(d);
            }
            assert!(
                max_diff <= 2 && diff_px <= 16,
                "clear={clear:?} blur={with_blur}: max_diff={max_diff}, diff_px={diff_px}"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn fused_3d_with_2d_hud_supports_bgra8_unorm_root_target() {
    use crate::{Color4, GpuRenderer, QuadFill, RenderScene, SceneOp, SdfQuadPrimitive};
    use jian_widgets::scene3d::{Camera3d, Object3d};
    use std::sync::Arc;

    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let (w, h) = (64u32, 64u32);
    let msaa = ctx.capabilities().msaa_sample_count;
    let device = ctx.device();
    let sz = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bgra-root-color"),
        size: sz,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&Default::default());
    let msaa_tex = (msaa > 1).then(|| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bgra-root-msaa"),
            size: sz,
            mip_level_count: 1,
            sample_count: msaa,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
    });
    let msaa_view = msaa_tex
        .as_ref()
        .map(|t| t.create_view(&Default::default()));
    let ds_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bgra-root-ds"),
        size: sz,
        mip_level_count: 1,
        sample_count: msaa,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let ds_view = ds_tex.create_view(&Default::default());

    let mut scene3d = Scene3d {
        camera: Camera3d {
            eye: Vec3::new(2.0, 1.5, 3.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 0.9,
            orthographic_height: None,
            near: 0.1,
            far: 50.0,
        },
        light_direction: Vec3::new(0.4, 0.8, 0.4).normalize(),
        ambient: 0.35,
        ..Default::default()
    };
    scene3d.objects.push(Object3d::new(
        1,
        Mesh3d::cube(),
        Mat4::IDENTITY,
        jian_widgets::Color {
            r: 0.9,
            g: 0.2,
            b: 0.1,
            a: 1.0,
        },
    ));
    let mut rscene = RenderScene::new(Color4::TRANSPARENT);
    rscene.push(SceneOp::Viewport3d(
        RectF::new(0.0, 0.0, w as f32, h as f32),
        Arc::new(scene3d),
    ));
    rscene.push(SceneOp::SdfQuad(SdfQuadPrimitive {
        rect: RectF::new(4.0, 44.0, 56.0, 16.0),
        radii: CornerRadii::uniform(4.0),
        fill: QuadFill::Solid(Color4::new(0.1, 0.3, 0.9, 0.85)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    }));

    let mut bgra_renderer = GpuRenderer::new(&ctx);
    bgra_renderer
        .render_to_views(
            &ctx,
            &color_tex,
            &color_view,
            msaa_view.as_ref().unwrap_or(&color_view),
            msaa_view.as_ref().map(|_| &color_view),
            &ds_view,
            (w, h),
            wgpu::TextureFormat::Bgra8Unorm,
            msaa,
            &rscene,
        )
        .expect("bgra fused render");
    assert!(bgra_renderer.viewports.targets[0].frame.is_none());

    // Read back BGRA pixels and verify swizzled RGBA matches Rgba8Unorm capture.
    let padded_bpr =
        (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bgra-readback"),
        size: u64::from(padded_bpr) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        color_tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        sz,
    );
    let sub = ctx.queue().submit(Some(enc.finish()));
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: Some(sub),
        timeout: None,
    });
    let mapped = slice.get_mapped_range();
    let mut bgra_as_rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h as usize {
        let start = row * padded_bpr as usize;
        for &px in mapped[start..start + (w * 4) as usize].as_chunks::<4>().0 {
            bgra_as_rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    drop(mapped);
    staging.unmap();

    let rgba_target = OffscreenTarget::new(&ctx, w, h).expect("rgba target");
    let mut rgba_renderer = GpuRenderer::new(&ctx);
    let rgba_px = rgba_renderer
        .capture_offscreen(&ctx, &rgba_target, &rscene)
        .expect("rgba fused capture");

    let max_diff = bgra_as_rgba
        .iter()
        .zip(rgba_px.iter())
        .map(|(&a, &b)| a.abs_diff(b))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 1,
        "Bgra8Unorm vs Rgba8Unorm max_diff={max_diff}"
    );
}
