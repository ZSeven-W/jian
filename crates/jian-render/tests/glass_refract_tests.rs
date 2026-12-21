//! Liquid-glass refraction: the backdrop under a glass shape is resampled
//! through a lens that bends it near the rim and leaves the middle alone.

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    ClipShape, Color4, CornerRadii, GlassParams, GpuRenderer, QuadFill, RectF, RenderScene,
    SdfQuadPrimitive,
};

const W: u32 = 128;

fn render(scene: &RenderScene) -> Vec<u8> {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let target = OffscreenTarget::new(&ctx, W, W).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);
    renderer.render_to_offscreen(&ctx, &target, scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();
    if let Some(err) = ctx.last_error() {
        panic!("uncaptured wgpu error: {err}");
    }
    pixels
}

fn px(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
    OffscreenTarget::sample_pixel(pixels, W, x, y)
}

/// 4 px white stripes every 8 px on black: white where `x % 8 < 4`.
fn stripes(scene: &mut RenderScene) {
    for i in 0..(W / 8) {
        scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::new(i as f32 * 8.0, 0.0, 4.0, W as f32),
            radii: CornerRadii::ZERO,
            fill: QuadFill::Solid(Color4::from_rgba_u8(255, 255, 255, 255)),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
    }
}

const PILL: (f32, f32, f32, f32, f32) = (36.0, 40.0, 56.0, 48.0, 24.0);

fn glass_scene(strength: f32, dispersion: f32) -> RenderScene {
    let (x, y, w, h, r) = PILL;
    let mut scene = RenderScene::new(Color4::BLACK);
    stripes(&mut scene);
    scene.save();
    scene.push_clip(ClipShape::RoundRect {
        rect: RectF::new(x, y, w, h),
        radii: CornerRadii([r; 4]),
    });
    scene.push_glass_layer(
        0.0,
        GlassParams {
            rect: RectF::new(x, y, w, h),
            radii: CornerRadii([r; 4]),
            strength,
            width: 16.0,
            dispersion,
            merge: None,
        },
    );
    scene.pop_layer();
    scene.restore();
    scene
}

#[test]
fn glass_bends_the_rim_and_leaves_the_middle_and_outside_alone() {
    let flat = glass_scene(0.0, 0.0);
    let bent = glass_scene(12.0, 0.0);
    let (flat, bent) = (render(&flat), render(&bent));

    // Deeper than the 16 px band: no displacement.
    for x in 60..68 {
        assert_eq!(px(&flat, x, 64), px(&bent, x, 64), "middle x={x}");
    }
    // Outside the glass: untouched stripes.
    for (x, y) in [(10, 64), (120, 64), (64, 20), (64, 110)] {
        assert_eq!(px(&flat, x, y), px(&bent, x, y), "outside ({x},{y})");
    }
    // In the rim band the stripes are pulled inwards, so the pattern shifts.
    let changed = (37..52)
        .filter(|&x| px(&flat, x, 64)[0].abs_diff(px(&bent, x, 64)[0]) > 100)
        .count();
    assert!(changed >= 3, "rim band barely changed: {changed} px");
}

#[test]
fn glass_dispersion_splits_red_from_blue_at_the_rim() {
    let pixels = render(&glass_scene(12.0, 0.6));
    let fringed = (37..52)
        .map(|x| px(&pixels, x, 64))
        .filter(|p| p[0].abs_diff(p[2]) > 60)
        .count();
    assert!(fringed >= 1, "no chromatic fringe in the rim band");
    // Away from the rim colour stays neutral.
    let mid = px(&pixels, 64, 64);
    assert!(mid[0].abs_diff(mid[2]) < 8, "middle tinted: {mid:?}");
}

#[test]
fn glass_with_a_frost_radius_blurs_then_refracts() {
    // sigma > 0 blurs first, then refracts: the middle is grey, not stripes.
    let (x, y, w, h, r) = PILL;
    let mut scene = RenderScene::new(Color4::BLACK);
    stripes(&mut scene);
    scene.save();
    scene.push_clip(ClipShape::RoundRect {
        rect: RectF::new(x, y, w, h),
        radii: CornerRadii([r; 4]),
    });
    scene.push_glass_layer(
        6.0,
        GlassParams {
            rect: RectF::new(x, y, w, h),
            radii: CornerRadii([r; 4]),
            strength: 12.0,
            width: 16.0,
            dispersion: 0.0,
            merge: None,
        },
    );
    scene.pop_layer();
    scene.restore();
    let pixels = render(&scene);
    for x in 60..68 {
        let p = px(&pixels, x, 64);
        assert!(p[0] > 50 && p[0] < 205, "x={x} not frosted: {p:?}");
    }
}

/// A swapchain-like root: `Bgra8UnormSrgb` storage behind a `Bgra8Unorm`
/// view, copyable but not sampleable (`COPY_SRC | RENDER_ATTACHMENT`), as
/// macOS surfaces are. Every layer drawn into it must match its format.
#[test]
fn frosted_glass_on_an_unsampleable_swapchain_root_raises_no_gpu_error() {
    use jian_gpu::wgpu;
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let device = ctx.device();
    let size = wgpu::Extent3d {
        width: W,
        height: W,
        depth_or_array_layers: 1,
    };
    let color = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fake-swapchain"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[wgpu::TextureFormat::Bgra8Unorm],
    });
    let view = color.create_view(&wgpu::TextureViewDescriptor {
        format: Some(wgpu::TextureFormat::Bgra8Unorm),
        ..Default::default()
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fake-swapchain-depth"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

    let (x, y, w, h, r) = PILL;
    let mut scene = RenderScene::new(Color4::BLACK);
    stripes(&mut scene);
    // Frosted glass with and without a clip (the unclipped one copies the
    // whole root), plus a plain backdrop blur.
    for clipped in [true, false] {
        scene.save();
        if clipped {
            scene.push_clip(ClipShape::RoundRect {
                rect: RectF::new(x, y, w, h),
                radii: CornerRadii([r; 4]),
            });
        }
        scene.push_glass_layer(
            6.0,
            GlassParams {
                rect: RectF::new(x, y, w, h),
                radii: CornerRadii([r; 4]),
                strength: 12.0,
                width: 16.0,
                dispersion: 0.3,
                merge: None,
            },
        );
        scene.pop_layer();
        scene.restore();
    }
    scene.push_backdrop_blur_layer(6.0);
    scene.pop_layer();
    // An opacity group, nested in another, also lives in pooled layers.
    scene.push_composite_layer(None, 0.8, jian_render::BlendMode::Normal);
    scene.push_composite_layer(None, 0.5, jian_render::BlendMode::Multiply);
    stripes(&mut scene);
    scene.pop_layer();
    scene.pop_layer();

    let mut renderer = GpuRenderer::new(&ctx);
    renderer
        .render_to_views(
            &ctx,
            &color,
            &view,
            &view,
            None,
            &depth_view,
            (W, W),
            wgpu::TextureFormat::Bgra8Unorm,
            1,
            &scene,
        )
        .unwrap();
    let _ = ctx.device().poll(wgpu::PollType::wait_indefinitely());
    assert_eq!(ctx.last_error(), None);
}
