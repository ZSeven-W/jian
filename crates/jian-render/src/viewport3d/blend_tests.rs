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

#[test]
fn opacity_optics_packing_round_trips_all_surface_optics() {
    let cube = Mesh3d::cube();
    let all_optics = [
        SurfaceOptics::Standard,
        SurfaceOptics::Patent,
        SurfaceOptics::Sheer,
        SurfaceOptics::Hair,
        SurfaceOptics::Nacre,
    ];
    for optics in all_optics {
        for opacity in [0.0_f32, 0.25, 0.5, 0.99, 1.0] {
            let obj = jian_widgets::scene3d::Object3d::new(
                1,
                cube.clone().with_optics(optics),
                Mat4::IDENTITY,
                jian_widgets::Color::WHITE,
            );
            let mut inst_data = Vec::new();
            let row = pack_color_row(&obj, opacity, 300, &mut inst_data);
            assert_eq!(row.inst_id, 300);
            assert_eq!(inst_data.len(), 4);
            let packed = inst_data[3][3];
            let decoded_optics = (packed * 0.5).floor() as u8;
            let decoded_opacity = packed - 2.0 * f32::from(decoded_optics);
            assert_eq!(decoded_optics, optics as u8, "opacity={opacity}");
            assert!(
                (decoded_opacity - opacity).abs() <= 1e-6,
                "optics={optics:?} opacity={opacity} decoded={decoded_opacity}"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn inst_data_table_growth_and_mixed_shader_variants_render_cleanly() {
    use crate::{Color4, GpuRenderer, RenderScene, SceneOp};
    use jian_widgets::scene3d::{Camera3d, Finish3d, Object3d, Texture3d};
    use std::sync::Arc;

    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let (w, h) = (96u32, 96u32);
    let target = OffscreenTarget::new(&ctx, w, h).expect("offscreen");
    let mut renderer = GpuRenderer::new(&ctx);

    let camera = Camera3d {
        eye: Vec3::new(0.0, 0.0, 5.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 0.9,
        orthographic_height: None,
        near: 0.1,
        far: 100.0,
    };

    // Frame 1: mixed pipeline variants in one pass (lite rigid opaque + cutout,
    // full vertex-colored, lite skinned opaque + cutout, optical Patent/Sheer/Hair/Nacre).
    let base_cube = Mesh3d::cube();
    let vcount = base_cube.positions().len();
    let vcol_cube = base_cube
        .clone()
        .with_colors(vec![[255, 220, 120, 255]; vcount])
        .unwrap();
    let mut cutout_tex = Texture3d::from_rgba8(1, 1, vec![255, 255, 255, 255]).unwrap();
    cutout_tex.cutoff = 0.5;
    let cutout_cube = base_cube.clone().with_texture(cutout_tex.clone()).unwrap();
    let mut rig_cube = base_cube
        .clone()
        .bind_skin(vec![VertexWeights::single(0); vcount].into(), 1)
        .unwrap();
    rig_cube.pose_skin(&[Mat4::IDENTITY]).unwrap();
    let mut rig_cutout = cutout_cube
        .clone()
        .bind_skin(vec![VertexWeights::single(0); vcount].into(), 1)
        .unwrap();
    rig_cutout.pose_skin(&[Mat4::IDENTITY]).unwrap();

    let mut mixed_scene = Scene3d {
        camera,
        light_direction: Vec3::new(0.3, 0.8, 0.5).normalize(),
        ambient: 0.35,
        shadow: Some((Vec3::ZERO, 6.0)),
        ..Default::default()
    };
    let variants: Vec<(Mesh3d, Vec3, jian_widgets::Color)> = vec![
        (
            base_cube.clone(),
            Vec3::new(-1.8, 1.0, 0.0),
            jian_widgets::Color::rgb_u8(220, 60, 60),
        ),
        (
            cutout_cube,
            Vec3::new(-0.6, 1.0, 0.0),
            jian_widgets::Color::rgb_u8(60, 200, 80),
        ),
        (
            vcol_cube,
            Vec3::new(0.6, 1.0, 0.0),
            jian_widgets::Color::WHITE,
        ),
        (
            rig_cube.clone(),
            Vec3::new(1.8, 1.0, 0.0),
            jian_widgets::Color::rgb_u8(70, 120, 230),
        ),
        (
            rig_cutout,
            Vec3::new(-1.8, -1.0, 0.0),
            jian_widgets::Color::rgb_u8(210, 140, 50),
        ),
        (
            base_cube
                .clone()
                .with_finish(Finish3d {
                    opacity: 1.0,
                    metallic: 0.0,
                    roughness: 0.25,
                    emission: 0.0,
                    normal_scale: 0.0,
                    normal_map: None,
                })
                .unwrap()
                .with_optics(SurfaceOptics::Patent),
            Vec3::new(-0.6, -1.0, 0.0),
            jian_widgets::Color::rgb_u8(40, 40, 50),
        ),
        (
            base_cube
                .clone()
                .with_finish(Finish3d {
                    opacity: 0.5,
                    metallic: 0.0,
                    roughness: 0.35,
                    emission: 0.0,
                    normal_scale: 0.0,
                    normal_map: None,
                })
                .unwrap()
                .with_optics(SurfaceOptics::Sheer),
            Vec3::new(0.6, -1.0, 0.0),
            jian_widgets::Color::rgb_u8(180, 160, 220),
        ),
        (
            base_cube
                .clone()
                .with_finish(Finish3d {
                    opacity: 1.0,
                    metallic: 0.0,
                    roughness: 0.3,
                    emission: 0.0,
                    normal_scale: 0.0,
                    normal_map: None,
                })
                .unwrap()
                .with_optics(SurfaceOptics::Nacre),
            Vec3::new(1.8, -1.0, 0.0),
            jian_widgets::Color::rgb_u8(230, 225, 220),
        ),
    ];
    for (idx, (mesh, pos, color)) in variants.into_iter().enumerate() {
        mixed_scene.objects.push(Object3d::new(
            idx as u64 + 1,
            mesh,
            Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(0.55)),
            color,
        ));
    }

    let mut r1 = RenderScene::new(Color4::TRANSPARENT);
    r1.push(SceneOp::Viewport3d(
        RectF::new(0.0, 0.0, w as f32, h as f32),
        Arc::new(mixed_scene.clone()),
    ));
    let px1 = renderer
        .capture_offscreen(&ctx, &target, &r1)
        .expect("mixed variants render");
    assert!(
        px1.as_chunks::<4>().0.iter().any(|p| p[3] > 200),
        "mixed variants frame must render visible pixels"
    );
    assert_eq!(renderer.viewports.targets[0].inst_rows, 4);

    // Frame 2: grow past 1,024 color instances (4 initial rows -> 8 rows) with
    // a skinned mesh active so `ensure_inst_capacity` refreshes both rigid and
    // skinned Group 0 bind groups, and put the last instance (`inst_id > 1024`)
    // centered in front of the camera in bright red to prove row >= 4 lookup.
    let mut big_scene = Scene3d {
        camera,
        light_direction: Vec3::new(0.0, 0.0, 1.0),
        ambient: 0.9,
        shadow: Some((Vec3::ZERO, 6.0)),
        ..Default::default()
    };
    for i in 0..1050u64 {
        big_scene.objects.push(Object3d::new(
            i + 1,
            base_cube.clone(),
            Mat4::from_translation(Vec3::new(0.0, 0.0, -8.0)) * Mat4::from_scale(Vec3::splat(0.05)),
            jian_widgets::Color::rgb_u8(20, 40, 220),
        ));
    }
    big_scene.objects.push(Object3d::new(
        2000,
        rig_cube,
        Mat4::from_translation(Vec3::new(0.0, 0.0, 1.0)) * Mat4::from_scale(Vec3::splat(2.0)),
        jian_widgets::Color::rgb_u8(240, 30, 30),
    ));
    let mut r2 = RenderScene::new(Color4::TRANSPARENT);
    r2.push(SceneOp::Viewport3d(
        RectF::new(0.0, 0.0, w as f32, h as f32),
        Arc::new(big_scene),
    ));
    let px2 = renderer
        .capture_offscreen(&ctx, &target, &r2)
        .expect("grown inst_data render");
    assert!(
        renderer.viewports.targets[0].inst_rows >= 8,
        "inst_rows should grow to >= 8, got {}",
        renderer.viewports.targets[0].inst_rows
    );
    let center = ((h / 2) * w + (w / 2)) as usize * 4;
    let [r, g, b, a] = [
        px2[center],
        px2[center + 1],
        px2[center + 2],
        px2[center + 3],
    ];
    assert!(
        a > 240 && r > 150 && g < 90 && b < 90,
        "expected red skinned hero cube from inst_data row >= 4, got rgba=({r},{g},{b},{a})"
    );

    // Frame 3: clay inspection pass sharing the same `Fragment` contract.
    mixed_scene.clay = true;
    let mut r3 = RenderScene::new(Color4::TRANSPARENT);
    r3.push(SceneOp::Viewport3d(
        RectF::new(0.0, 0.0, w as f32, h as f32),
        Arc::new(mixed_scene),
    ));
    let px3 = renderer
        .capture_offscreen(&ctx, &target, &r3)
        .expect("clay pass render");
    assert!(
        px3.as_chunks::<4>().0.iter().any(|p| p[3] > 200),
        "clay pass must render visible pixels"
    );
}

#[test]
fn dynamic_lights_skybox_ibl_and_aces_tonemap_render() {
    use crate::{Color4, GpuRenderer, RenderScene, SceneOp};
    use jian_widgets::scene3d::{Camera3d, Finish3d, Object3d, PointLight3d, Sky3d, Tonemap3d};
    use std::sync::Arc;
    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let (w, h) = (128u32, 128u32);
    let target = OffscreenTarget::with_sample_count(&ctx, w, h, 1).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);

    let camera = Camera3d {
        eye: Vec3::new(0.0, 0.5, 4.5),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 0.9,
        orthographic_height: None,
        near: 0.1,
        far: 50.0,
    };
    let pbr_cube = Mesh3d::cube()
        .with_finish(Finish3d {
            metallic: 0.1,
            roughness: 0.45,
            emission: 0.0,
            opacity: 1.0,
            normal_scale: 0.0,
            normal_map: None,
        })
        .unwrap();

    // 1. Dark scene with no point lights vs bright red point light right in front of cube.
    let dark = Scene3d {
        camera,
        light_direction: Vec3::new(0.0, -1.0, 0.0),
        ambient: 0.02,
        objects: vec![Object3d::new(
            1,
            pbr_cube.clone(),
            Mat4::from_scale(Vec3::splat(1.8)),
            jian_widgets::Color::WHITE,
        )],
        ..Default::default()
    };
    let mut lit = dark.clone();
    lit.point_lights.push(PointLight3d::point(
        Vec3::new(0.0, 0.2, 2.2),
        jian_widgets::Color::rgb_u8(255, 60, 40),
        8.0,
        10.0,
    ));

    let render = |r: &mut GpuRenderer, sc: &Scene3d| {
        let mut rs = RenderScene::new(Color4::TRANSPARENT);
        rs.push(SceneOp::Viewport3d(
            RectF::new(0.0, 0.0, w as f32, h as f32),
            Arc::new(sc.clone()),
        ));
        r.capture_offscreen(&ctx, &target, &rs)
            .expect("viewport render")
    };

    let px_dark = render(&mut renderer, &dark);
    let px_lit = render(&mut renderer, &lit);
    let center = ((h / 2) * w + (w / 2)) as usize * 4;
    assert!(
        px_lit[center] > px_dark[center].saturating_add(40)
            && px_lit[center] > px_lit[center + 2].saturating_add(30),
        "red point light must brighten center red channel: dark={:?} lit={:?}",
        &px_dark[center..center + 4],
        &px_lit[center..center + 4]
    );

    // 2. Spotlight pointing away should not illuminate cube; pointing at cube should illuminate it.
    let mut spot_away = dark.clone();
    spot_away.point_lights.push(PointLight3d::spot(
        Vec3::new(0.0, 0.2, 2.2),
        Vec3::new(0.0, 0.0, 1.0), // pointing away from cube at origin
        jian_widgets::Color::rgb_u8(40, 255, 80),
        10.0,
        10.0,
        0.5,
        0.2,
    ));
    let mut spot_hit = dark.clone();
    spot_hit.point_lights.push(PointLight3d::spot(
        Vec3::new(0.0, 0.2, 2.2),
        Vec3::new(0.0, -0.1, -1.0), // pointing at cube
        jian_widgets::Color::rgb_u8(40, 255, 80),
        10.0,
        10.0,
        0.6,
        0.25,
    ));
    let px_away = render(&mut renderer, &spot_away);
    let px_hit = render(&mut renderer, &spot_hit);
    assert!(
        px_hit[center + 1] > px_away[center + 1].saturating_add(40),
        "spotlight aimed at cube must brighten green channel vs aimed away: away={:?} hit={:?}",
        &px_away[center..center + 4],
        &px_hit[center..center + 4]
    );

    // 3. Procedural Skybox + IBL + ACES Filmic tonemapping renders non-transparent sky behind cube.
    let mut sky_scene = lit.clone();
    sky_scene.sky = Some(Sky3d {
        top: jian_widgets::Color::rgb_u8(20, 80, 210),
        horizon: jian_widgets::Color::rgb_u8(180, 210, 250),
        ground: jian_widgets::Color::rgb_u8(40, 35, 30),
        sun_color: jian_widgets::Color::rgb_u8(255, 240, 190),
        sun_size: 0.02,
        ibl_intensity: 1.4,
    });
    sky_scene.tonemap = Tonemap3d::Aces;
    sky_scene.exposure = 1.25;
    let px_sky = render(&mut renderer, &sky_scene);
    // Top-left corner is empty sky (alpha = 255, blue-dominant sky gradient).
    let corner = (4 * w + 4) as usize * 4;
    assert!(
        px_sky[corner + 3] == 255 && px_sky[corner + 2] > px_sky[corner],
        "procedural skybox must fill background with blue sky: corner={:?}",
        &px_sky[corner..corner + 4]
    );
}

#[test]
fn world_sky_lighting_distinguishes_noon_and_night_and_applies_point_lights() {
    use crate::{Color4, GpuRenderer, RenderScene, SceneOp};
    use jian_widgets::scene3d::{Camera3d, Finish3d, Object3d, PointLight3d, Sky3d, Tonemap3d};
    use std::sync::Arc;
    let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
        return;
    };
    let (w, h) = (96u32, 96u32);
    let target = OffscreenTarget::with_sample_count(&ctx, w, h, 1).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);

    let camera = Camera3d {
        eye: Vec3::new(0.0, 2.2, 4.2),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y: 0.9,
        orthographic_height: None,
        near: 0.1,
        far: 120.0,
    };
    // Exercise both `viewport3d.wgsl` (with vertex colors) and `viewport3d_lite.wgsl` (without).
    let base_cube = Mesh3d::cube();
    let vcolors = vec![[124u8, 178, 76, 0]; base_cube.positions().len()];
    let meadow_cube = base_cube
        .with_colors(vcolors)
        .unwrap()
        .with_finish(Finish3d {
            metallic: 0.0,
            roughness: 0.88,
            emission: 0.0,
            opacity: 1.0,
            normal_scale: 0.0,
            normal_map: None,
        })
        .unwrap();

    let render = |r: &mut GpuRenderer, sc: &Scene3d| {
        let mut rs = RenderScene::new(Color4::TRANSPARENT);
        rs.push(SceneOp::Viewport3d(
            RectF::new(0.0, 0.0, w as f32, h as f32),
            Arc::new(sc.clone()),
        ));
        r.capture_offscreen(&ctx, &target, &rs)
            .expect("world-sky viewport render")
    };

    let noon = Scene3d {
        camera,
        light_direction: Vec3::new(0.45, 0.85, 0.35).normalize(),
        ambient: 0.42,
        softbox: false,
        fog: Some((jian_widgets::Color::rgb_u8(191, 224, 245), 40.0, 185.0)),
        sky: Some(Sky3d {
            top: jian_widgets::Color::rgb_u8(32, 108, 212),
            horizon: jian_widgets::Color::rgb_u8(184, 226, 250),
            ground: jian_widgets::Color::rgb_u8(76, 118, 76),
            sun_color: jian_widgets::Color::rgb_u8(255, 246, 224),
            sun_size: 0.012,
            ibl_intensity: 1.05,
        }),
        tonemap: Tonemap3d::Aces,
        exposure: 1.04,
        time: 12.0,
        objects: vec![Object3d::new(
            1,
            meadow_cube.clone(),
            Mat4::from_scale(Vec3::new(4.0, 1.0, 4.0)),
            jian_widgets::Color::WHITE,
        )],
        ..Default::default()
    };

    let mut night = noon.clone();
    night.ambient = 0.22;
    night.fog = Some((jian_widgets::Color::rgb_u8(31, 58, 102), 40.0, 185.0));
    night.sky = Some(Sky3d {
        top: jian_widgets::Color::rgb_u8(8, 16, 46),
        horizon: jian_widgets::Color::rgb_u8(26, 48, 92),
        ground: jian_widgets::Color::rgb_u8(10, 18, 36),
        sun_color: jian_widgets::Color::rgb_u8(112, 148, 206),
        sun_size: 0.016,
        ibl_intensity: 0.56,
    });
    night.exposure = 0.98;

    let mut night_beacon = night.clone();
    night_beacon.point_lights.push(PointLight3d::point(
        Vec3::new(0.0, 1.6, 0.4),
        jian_widgets::Color::rgb_u8(96, 245, 220),
        6.5,
        14.0,
    ));

    let px_noon = render(&mut renderer, &noon);
    let px_night = render(&mut renderer, &night);
    let px_beacon = render(&mut renderer, &night_beacon);

    let center = ((h / 2) * w + (w / 2)) as usize * 4;
    let luma = |px: &[u8]| -> f32 {
        0.2126 * f32::from(px[center])
            + 0.7152 * f32::from(px[center + 1])
            + 0.0722 * f32::from(px[center + 2])
    };
    assert!(
        luma(&px_night) < luma(&px_noon) * 0.65,
        "world-sky night ground must be substantially darker than noon: noon={:?} night={:?}",
        &px_noon[center..center + 4],
        &px_night[center..center + 4]
    );
    assert!(
        px_beacon[center + 1] > px_night[center + 1].saturating_add(35)
            && px_beacon[center + 2] > px_night[center + 2].saturating_add(35),
        "point light must visibly illuminate non-metallic night ground: night={:?} beacon={:?}",
        &px_night[center..center + 4],
        &px_beacon[center..center + 4]
    );
}
