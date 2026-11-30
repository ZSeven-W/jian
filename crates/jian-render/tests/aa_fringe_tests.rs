//! Unit and headless `wgpu` pixel-comparison tests for the spec §4.2.2
//! `lyon` outer-edge `1px` screen-space analytical AA Fringe fallback.
//!
//! Verifies that:
//! 1. `AaFringePolicy::AutoWhenNoMsaa` automatically engages on `sample_count == 1`
//!    (WebGL2/GLES3 fallback) while leaving `4x MSAA` completely untouched.
//! 2. `1x` + AA Fringe measurably improves anti-aliasing (lower RMSE, higher SSIM
//!    against `4x MSAA` reference, smooth intermediate edge pixels) on rotated,
//!    diagonal, and curved filled AND stroked paths compared to un-feathered `1x`.
//! 3. Translucent fills (`opacity = 0.5`) exhibit ZERO core/fringe double-blend seams.

use std::f32::consts::PI;

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    oval_segments, polygon_segments, AaFringePolicy, Affine2D, Color4, FillRule, GpuRenderer,
    OffscreenConfig, OffscreenRenderer, PathMeshCache, PathSeg, QuadFill, RectF, RenderScene,
    StrokeCap, StrokeJoin, StrokeStyle, VectorPathPrimitive,
};

// Serialize headless wgpu device creation/teardown within this test binary so
// Linux software Vulkan (Mesa Lavapipe) never races concurrent VkDevices.
static GPU_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn star_segments(cx: f32, cy: f32, r_outer: f32, r_inner: f32, points: usize) -> Vec<PathSeg> {
    let mut pts = Vec::with_capacity(points * 2);
    for i in 0..(points * 2) {
        let angle = (i as f32) * PI / (points as f32) - PI * 0.5;
        let r = if i.is_multiple_of(2) {
            r_outer
        } else {
            r_inner
        };
        pts.push([cx + angle.cos() * r, cy + angle.sin() * r]);
    }
    polygon_segments(&pts)
}

fn fill_benchmark_scene() -> RenderScene {
    let mut scene = RenderScene::new(Color4::WHITE);

    // 1. 23-degree rotated square (sharp diagonal edges).
    scene.save();
    scene.concat_transform(Affine2D::translation(72.0, 76.0));
    scene.concat_transform(Affine2D::rotation(23.0_f32.to_radians()));
    scene.push_path(VectorPathPrimitive {
        segments: polygon_segments(&[[-40.0, -40.0], [40.0, -40.0], [40.0, 40.0], [-40.0, 40.0]]),
        fill: QuadFill::Solid(Color4::from_rgba_u8(24, 78, 196, 255)),
        fill_rule: FillRule::NonZero,
        stroke: None,
        opacity: 1.0,
        gradient_bounds: None,
    });
    scene.restore();

    // 2. Curved Bezier circle.
    scene.push_path(VectorPathPrimitive {
        segments: oval_segments(RectF::new(140.0, 26.0, 92.0, 92.0)),
        fill: QuadFill::Solid(Color4::from_rgba_u8(18, 148, 96, 255)),
        fill_rule: FillRule::NonZero,
        stroke: None,
        opacity: 1.0,
        gradient_bounds: None,
    });

    // 3. Concave 5-pointed star (EvenOdd fill rule + sharp acute tips).
    scene.push_path(VectorPathPrimitive {
        segments: star_segments(128.0, 186.0, 52.0, 21.0, 5),
        fill: QuadFill::Solid(Color4::from_rgba_u8(204, 42, 68, 255)),
        fill_rule: FillRule::EvenOdd,
        stroke: None,
        opacity: 1.0,
        gradient_bounds: None,
    });

    scene
}

fn stroke_benchmark_scene() -> RenderScene {
    let mut scene = RenderScene::new(Color4::WHITE);

    // 1. Cubic Bezier S-curve stroke with round caps and joins.
    scene.push_path(VectorPathPrimitive {
        segments: vec![
            PathSeg::MoveTo([28.0, 54.0]),
            PathSeg::CubicTo([96.0, 8.0], [160.0, 128.0], [228.0, 62.0]),
            PathSeg::CubicTo([186.0, 144.0], [72.0, 108.0], [34.0, 214.0]),
        ],
        fill: QuadFill::None,
        fill_rule: FillRule::NonZero,
        stroke: Some(StrokeStyle {
            color: Color4::from_rgba_u8(32, 48, 176, 255),
            width: 4.5,
            cap: StrokeCap::Round,
            join: StrokeJoin::Round,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
        }),
        opacity: 1.0,
        gradient_bounds: None,
    });

    // 2. Rotated diagonal triangle outline stroke.
    scene.save();
    scene.concat_transform(Affine2D::translation(182.0, 182.0));
    scene.concat_transform(Affine2D::rotation(19.0_f32.to_radians()));
    scene.push_path(VectorPathPrimitive {
        segments: polygon_segments(&[[0.0, -44.0], [42.0, 34.0], [-42.0, 34.0]]),
        fill: QuadFill::None,
        fill_rule: FillRule::NonZero,
        stroke: Some(StrokeStyle {
            color: Color4::from_rgba_u8(192, 64, 24, 255),
            width: 3.0,
            cap: StrokeCap::Butt,
            join: StrokeJoin::Miter,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
        }),
        opacity: 1.0,
        gradient_bounds: None,
    });
    scene.restore();

    scene
}

fn count_antialiased_edge_pixels(rgba: &[u8], solid_colors: &[[u8; 3]]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|px| {
            let is_white = px[0] >= 252 && px[1] >= 252 && px[2] >= 252;
            let is_solid = solid_colors.iter().any(|c| {
                (i16::from(px[0]) - i16::from(c[0])).abs() <= 3
                    && (i16::from(px[1]) - i16::from(c[1])).abs() <= 3
                    && (i16::from(px[2]) - i16::from(c[2])).abs() <= 3
            });
            !is_white && !is_solid
        })
        .count()
}

fn rgb_rmse(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mut sum_sq = 0.0_f64;
    let mut count = 0usize;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        for ch in 0..3 {
            let d = f64::from(pa[ch]) - f64::from(pb[ch]);
            sum_sq += d * d;
            count += 1;
        }
    }
    (sum_sq / count.max(1) as f64).sqrt()
}

fn luma_ssim(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let n = (a.len() / 4).max(1) as f64;
    let to_luma = |px: &[u8; 4]| -> f64 {
        0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])
    };
    let mut mean_a = 0.0;
    let mut mean_b = 0.0;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        mean_a += to_luma(pa);
        mean_b += to_luma(pb);
    }
    mean_a /= n;
    mean_b /= n;

    let mut var_a = 0.0;
    let mut var_b = 0.0;
    let mut cov = 0.0;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let da = to_luma(pa) - mean_a;
        let db = to_luma(pb) - mean_b;
        var_a += da * da;
        var_b += db * db;
        cov += da * db;
    }
    var_a /= n;
    var_b /= n;
    cov /= n;

    let c1 = (0.01_f64 * 255.0).powi(2);
    let c2 = (0.03_f64 * 255.0).powi(2);
    ((2.0 * mean_a * mean_b + c1) * (2.0 * cov + c2))
        / ((mean_a * mean_a + mean_b * mean_b + c1) * (var_a + var_b + c2))
}

#[test]
fn aa_fringe_policy_and_mesh_invariants() {
    assert!(AaFringePolicy::AutoWhenNoMsaa.should_use_fringe(1));
    assert!(!AaFringePolicy::AutoWhenNoMsaa.should_use_fringe(2));
    assert!(!AaFringePolicy::AutoWhenNoMsaa.should_use_fringe(4));
    assert!(AaFringePolicy::Always.should_use_fringe(4));
    assert!(!AaFringePolicy::Disabled.should_use_fringe(1));

    let mut cache = PathMeshCache::new();
    cache.begin_frame();

    let shapes: Vec<(&str, Vec<PathSeg>, FillRule)> = vec![
        (
            "diamond",
            polygon_segments(&[[50.0, 0.0], [100.0, 50.0], [50.0, 100.0], [0.0, 50.0]]),
            FillRule::NonZero,
        ),
        (
            "star_evenodd",
            star_segments(64.0, 64.0, 48.0, 18.0, 5),
            FillRule::EvenOdd,
        ),
        (
            "bezier_oval",
            oval_segments(RectF::new(10.0, 10.0, 80.0, 60.0)),
            FillRule::NonZero,
        ),
        (
            "subpixel_sliver",
            polygon_segments(&[[0.0, 0.0], [40.0, 0.0], [40.0, 0.4], [0.0, 0.4]]),
            FillRule::NonZero,
        ),
    ];

    for (name, segs, rule) in &shapes {
        let plain = cache
            .get_or_tessellate_fill_with_aa(segs, *rule, 1.0, false)
            .expect("plain tessellation");
        assert!(!plain.has_aa_fringe, "{name}");
        assert!(plain
            .gpu_vertices
            .iter()
            .all(|v| v.aa_data == [0.0, 0.0, 0.0, 1.0]));
        let plain_idx_count = plain.indices.len();

        let fringed = cache
            .get_or_tessellate_fill_with_aa(segs, *rule, 1.0, true)
            .expect("fringed tessellation");
        assert!(fringed.has_aa_fringe, "{name}");
        assert!(
            fringed.indices.len() > plain_idx_count,
            "{name} expected fringe strip triangles"
        );
        let core_verts = fringed
            .gpu_vertices
            .iter()
            .filter(|v| (v.aa_data[3] - 1.0).abs() < 1e-4)
            .count();
        let outer_verts = fringed
            .gpu_vertices
            .iter()
            .filter(|v| v.aa_data[3].abs() < 1e-4)
            .count();
        assert!(core_verts > 0 && outer_verts > 0, "{name}");
        for v in &fringed.gpu_vertices {
            assert!(
                v.pos.iter().all(|f| f.is_finite()) && v.aa_data.iter().all(|f| f.is_finite()),
                "{name} produced non-finite vertex {v:?}"
            );
        }
    }

    // Verify repeat lookup hits cache cleanly for AA-fringed variant.
    let hits_before = cache.hits();
    let _ = cache
        .get_or_tessellate_fill_with_aa(&shapes[0].1, FillRule::NonZero, 1.0, true)
        .unwrap();
    assert_eq!(cache.hits(), hits_before + 1);

    // Verify stroke AA fringe also generates outer coverage=0 vertices cleanly.
    let stroke_segs = vec![
        PathSeg::MoveTo([10.0, 10.0]),
        PathSeg::CubicTo([40.0, 5.0], [60.0, 75.0], [90.0, 60.0]),
    ];
    let stroke_style = StrokeStyle {
        color: Color4::BLACK,
        width: 4.0,
        cap: StrokeCap::Round,
        join: StrokeJoin::Round,
        miter_limit: 4.0,
        dashes: Vec::new(),
        dash_offset: 0.0,
    };
    let stroke_mesh = cache
        .get_or_tessellate_stroke_with_aa(&stroke_segs, &stroke_style, 1.0, true)
        .expect("fringed stroke");
    assert!(stroke_mesh.has_aa_fringe);
    assert!(stroke_mesh
        .gpu_vertices
        .iter()
        .any(|v| v.aa_data[3].abs() < 1e-4));
}

#[test]
fn aa_fringe_1x_improves_rotated_diagonal_and_curved_fills_over_unfeathered_1x() {
    let _guard = lock_gpu();
    let mut offscreen = OffscreenRenderer::new_headless().expect("headless renderer");
    assert_eq!(offscreen.aa_fringe_policy(), AaFringePolicy::AutoWhenNoMsaa);
    let scene = fill_benchmark_scene();

    // 1. Hardware 4x MSAA reference (AA Fringe stays inactive).
    let cfg_4x = OffscreenConfig::new(256, 256)
        .with_clear_color(Color4::WHITE)
        .with_sample_count(4);
    let ref_4x = offscreen.render_scene(&cfg_4x, &scene).expect("4x render");

    // 2. 1x un-feathered baseline (AA Fringe explicitly disabled).
    offscreen.set_aa_fringe_policy(AaFringePolicy::Disabled);
    let cfg_1x = OffscreenConfig::new(256, 256)
        .with_clear_color(Color4::WHITE)
        .with_sample_count(1);
    let aliased_1x = offscreen
        .render_scene(&cfg_1x, &scene)
        .expect("1x disabled render");

    // 3. 1x with automatic WebGL2/GLES3 AA Fringe fallback (`AutoWhenNoMsaa`).
    offscreen.set_aa_fringe_policy(AaFringePolicy::AutoWhenNoMsaa);
    let fringe_1x = offscreen
        .render_scene(&cfg_1x, &scene)
        .expect("1x aa fringe render");

    let solid_fills = [[24, 78, 196], [18, 148, 96], [204, 42, 68]];
    let aliased_edge_px = count_antialiased_edge_pixels(&aliased_1x.rgba8, &solid_fills);
    let fringe_edge_px = count_antialiased_edge_pixels(&fringe_1x.rgba8, &solid_fills);
    let rmse_aliased = rgb_rmse(&aliased_1x.rgba8, &ref_4x.rgba8);
    let rmse_fringe = rgb_rmse(&fringe_1x.rgba8, &ref_4x.rgba8);
    let ssim_aliased = luma_ssim(&aliased_1x.rgba8, &ref_4x.rgba8);
    let ssim_fringe = luma_ssim(&fringe_1x.rgba8, &ref_4x.rgba8);

    eprintln!(
        "[AA Fringe Fill 256x256] aliased_edge_px={aliased_edge_px} fringe_edge_px={fringe_edge_px} \
         | rmse: {rmse_aliased:.3} -> {rmse_fringe:.3} | ssim: {ssim_aliased:.5} -> {ssim_fringe:.5}"
    );

    assert_eq!(
        aliased_edge_px, 0,
        "un-feathered 1x fill should have 0 intermediate AA edge pixels"
    );
    assert!(
        fringe_edge_px > 250,
        "1x AA Fringe must generate smooth intermediate edge pixels, got {fringe_edge_px}"
    );
    assert!(
        rmse_fringe < rmse_aliased * 0.70,
        "expected >=30% RMSE reduction vs 4x MSAA reference: aliased={rmse_aliased:.3} fringe={rmse_fringe:.3}"
    );
    assert!(
        ssim_fringe > ssim_aliased && ssim_fringe > 0.992,
        "expected higher SSIM vs 4x MSAA reference: aliased={ssim_aliased:.5} fringe={ssim_fringe:.5}"
    );
}

#[test]
fn aa_fringe_1x_improves_diagonal_and_curved_strokes_over_unfeathered_1x() {
    let _guard = lock_gpu();
    let mut offscreen = OffscreenRenderer::new_headless().expect("headless renderer");
    let scene = stroke_benchmark_scene();

    let cfg_4x = OffscreenConfig::new(256, 256)
        .with_clear_color(Color4::WHITE)
        .with_sample_count(4);
    let ref_4x = offscreen
        .render_scene(&cfg_4x, &scene)
        .expect("4x stroke render");

    let cfg_1x = OffscreenConfig::new(256, 256)
        .with_clear_color(Color4::WHITE)
        .with_sample_count(1);
    offscreen.set_aa_fringe_policy(AaFringePolicy::Disabled);
    let aliased_1x = offscreen
        .render_scene(&cfg_1x, &scene)
        .expect("1x disabled stroke render");

    offscreen.set_aa_fringe_policy(AaFringePolicy::AutoWhenNoMsaa);
    let fringe_1x = offscreen
        .render_scene(&cfg_1x, &scene)
        .expect("1x aa fringe stroke render");

    let solid_strokes = [[32, 48, 176], [192, 64, 24]];
    let aliased_edge_px = count_antialiased_edge_pixels(&aliased_1x.rgba8, &solid_strokes);
    let fringe_edge_px = count_antialiased_edge_pixels(&fringe_1x.rgba8, &solid_strokes);
    let rmse_aliased = rgb_rmse(&aliased_1x.rgba8, &ref_4x.rgba8);
    let rmse_fringe = rgb_rmse(&fringe_1x.rgba8, &ref_4x.rgba8);
    let ssim_aliased = luma_ssim(&aliased_1x.rgba8, &ref_4x.rgba8);
    let ssim_fringe = luma_ssim(&fringe_1x.rgba8, &ref_4x.rgba8);

    eprintln!(
        "[AA Fringe Stroke 256x256] aliased_edge_px={aliased_edge_px} fringe_edge_px={fringe_edge_px} \
         | rmse: {rmse_aliased:.3} -> {rmse_fringe:.3} | ssim: {ssim_aliased:.5} -> {ssim_fringe:.5}"
    );

    assert_eq!(
        aliased_edge_px, 0,
        "un-feathered 1x stroke should have 0 intermediate AA edge pixels"
    );
    assert!(
        fringe_edge_px > 200,
        "1x AA Fringe stroke must generate smooth intermediate edge pixels, got {fringe_edge_px}"
    );
    assert!(
        rmse_fringe < rmse_aliased * 0.70,
        "expected >=30% stroke RMSE reduction: aliased={rmse_aliased:.3} fringe={rmse_fringe:.3}"
    );
    assert!(
        ssim_fringe > ssim_aliased && ssim_fringe > 0.992,
        "expected higher stroke SSIM: aliased={ssim_aliased:.5} fringe={ssim_fringe:.5}"
    );
}

#[test]
fn aa_fringe_translucent_fill_has_zero_double_blend_seam() {
    let _guard = lock_gpu();
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let target = OffscreenTarget::with_sample_count(&ctx, 128, 128, 1).expect("1x target");
    assert_eq!(target.sample_count(), 1);
    let mut renderer = GpuRenderer::new(&ctx);

    let mut scene = RenderScene::new(Color4::TRANSPARENT);
    scene.save();
    scene.concat_transform(Affine2D::translation(64.0, 64.0));
    scene.concat_transform(Affine2D::rotation(31.0_f32.to_radians()));
    scene.push_path(VectorPathPrimitive {
        segments: polygon_segments(&[[-34.0, -34.0], [34.0, -34.0], [34.0, 34.0], [-34.0, 34.0]]),
        fill: QuadFill::Solid(Color4::new(0.2, 0.5, 0.95, 1.0)),
        fill_rule: FillRule::NonZero,
        stroke: None,
        opacity: 0.5,
        gradient_bounds: None,
    });
    scene.restore();

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    let center = OffscreenTarget::sample_pixel(&pixels, 128, 64, 64);
    assert!(
        (125..=130).contains(&center[3]),
        "expected ~50% alpha in interior, got {center:?}"
    );

    let max_alpha = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .max()
        .unwrap_or(0);
    assert!(
        max_alpha <= 130,
        "core/fringe overlap seam detected: max_alpha={max_alpha} (50% opacity should never exceed 130)"
    );

    let feathered_edge_px = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] >= 5 && p[3] <= 120)
        .count();
    assert!(
        feathered_edge_px > 60,
        "expected smooth feathered edge pixels on translucent polygon, got {feathered_edge_px}"
    );
}
