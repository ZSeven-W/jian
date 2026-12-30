//! Integration tests for `jian_render::offscreen` (Wave 3a export helper API)
//! and fixed-function / dirty-rect-elided blend-mode accuracy.

use jian_core::geometry::{point, rect};
use jian_core::render::{
    BorderRadii, DrawOp, GradientStop, LinearGradient, Paint, TextAlign, TextRun,
};
use jian_core::scene::Color as JianColor;
use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    render_draw_ops_rgba8, render_painter_rgba8, BlendMode, ClipShape, Color4, CornerRadii,
    GpuRenderer, OffscreenConfig, OffscreenRenderError, OffscreenRenderer, QuadFill, RectF,
    RenderScene, SdfQuadPrimitive,
};
use jian_widgets::{Color as WColor, Painter, Rect as WRect};

// Serialize headless wgpu device creation/teardown within this test binary so
// Linux software Vulkan (Mesa Lavapipe) never races concurrent VkDevices.
static GPU_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn solid_quad(rect: RectF, color: Color4) -> SdfQuadPrimitive {
    SdfQuadPrimitive {
        rect,
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(color),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    }
}

#[test]
fn offscreen_renderer_painter_and_dpr_scaling() {
    let _guard = lock_gpu();
    let mut renderer = OffscreenRenderer::new_headless().expect("init OffscreenRenderer");

    // 1x render
    let cfg_1x = OffscreenConfig::new(80, 60).with_clear_color(Color4::WHITE);
    let frame_1x = renderer
        .render_painter(&cfg_1x, |p| {
            p.fill_rect(
                WRect::xywh(10.0, 10.0, 40.0, 30.0),
                WColor::rgb_u8(220, 40, 60),
            );
        })
        .expect("1x render_painter");
    assert_eq!(frame_1x.width, 80);
    assert_eq!(frame_1x.height, 60);
    assert_eq!(frame_1x.rgba8.len(), 80 * 60 * 4);
    assert_eq!(frame_1x.pixel(2, 2), [255, 255, 255, 255]);
    let inside_1x = frame_1x.pixel(25, 25);
    assert!(inside_1x[0] > 210 && inside_1x[1] < 50 && inside_1x[2] < 70);

    // 2x HiDPI export on the same reusable OffscreenRenderer
    let cfg_2x = OffscreenConfig::new(80, 60)
        .with_dpr(2.0)
        .with_clear_color(Color4::TRANSPARENT);
    let frame_2x = renderer
        .render_painter(&cfg_2x, |p| {
            p.fill_round_rect(
                WRect::xywh(10.0, 10.0, 40.0, 30.0),
                6.0,
                WColor::rgb_u8(30, 140, 240),
            );
        })
        .expect("2x render_painter");
    assert_eq!(frame_2x.width, 160);
    assert_eq!(frame_2x.height, 120);
    assert_eq!(frame_2x.pixel(2, 2), [0, 0, 0, 0]);
    let inside_2x = frame_2x.pixel(50, 50);
    assert!(inside_2x[2] > 230 && inside_2x[3] == 255);

    // Convenience one-shot helper
    let oneshot_cfg = OffscreenConfig::new(40, 40).with_clear_color(Color4::BLACK);
    let oneshot = render_painter_rgba8(&oneshot_cfg, |p| {
        p.fill_rect(
            WRect::xywh(5.0, 5.0, 30.0, 30.0),
            WColor::rgb_u8(40, 220, 80),
        );
    })
    .expect("render_painter_rgba8");
    assert_eq!(oneshot.pixel(0, 0), [0, 0, 0, 255]);
    assert!(oneshot.pixel(20, 20)[1] > 210);
}

#[test]
fn offscreen_renderer_draw_ops_and_validation() {
    let _guard = lock_gpu();
    let ops = vec![
        DrawOp::Rect {
            rect: rect(8.0, 8.0, 64.0, 44.0),
            paint: Paint::solid(JianColor::rgb(25, 110, 220)),
        },
        DrawOp::LinearGradientRect {
            rect: rect(80.0, 8.0, 64.0, 44.0),
            radii: BorderRadii::uniform(6.0),
            gradient: LinearGradient {
                // Canonical `.op` angle: 90° runs left → right.
                angle_deg: 90.0,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: JianColor::rgb(255, 40, 40),
                    },
                    GradientStop {
                        offset: 1.0,
                        color: JianColor::rgb(40, 40, 255),
                    },
                ],
                opacity: 1.0,
            },
            stroke: None,
        },
        DrawOp::Text(TextRun {
            content: "OK".to_string(),
            font_family: "Helvetica".to_string(),
            font_size: 16.0,
            font_weight: 600,
            color: JianColor::rgb(255, 255, 255),
            origin: point(16.0, 20.0),
            max_width: 0.0,
            line_height: 0.0,
            align: TextAlign::Start,
        }),
    ];

    let cfg = OffscreenConfig::new(160, 64).with_clear_color(Color4::WHITE);
    let frame = render_draw_ops_rgba8(&cfg, &ops).expect("render_draw_ops_rgba8");
    assert_eq!(frame.width, 160);
    assert_eq!(frame.height, 64);
    let blue = frame.pixel(60, 40);
    assert!(blue[2] > 200 && blue[0] < 40);
    let grad_l = frame.pixel(86, 30);
    let grad_r = frame.pixel(138, 30);
    assert!(grad_l[0] > 200 && grad_r[2] > 200);

    // Invalid dimension / DPR validation
    let mut renderer = OffscreenRenderer::new_headless().expect("init OffscreenRenderer");
    assert!(matches!(
        renderer.render_draw_ops(&OffscreenConfig::new(0, 64), &[]),
        Err(OffscreenRenderError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        renderer.render_draw_ops(&OffscreenConfig::new(64, 64).with_dpr(0.0), &[]),
        Err(OffscreenRenderError::InvalidDimensions { .. })
    ));
}

#[test]
fn fixed_function_screen_multiply_and_overlapping_shader_blends_match_w3c() {
    let _guard = lock_gpu();
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless ctx");
    let mut renderer = GpuRenderer::new(&ctx);
    let target = OffscreenTarget::new(&ctx, 200, 120).expect("target");

    // 1) Opaque backdrop (0.8, 0.4, 0.2, 1.0):
    //    - Left rect: Screen with (0.5, 0.5, 0.5, 1.0) -> (0.9, 0.7, 0.6)
    //    - Middle rect: Multiply fast-path with (0.5, 0.5, 0.5, 1.0) -> (0.4, 0.2, 0.1)
    //    - Right: TWO overlapping Difference layers -> verifies dirty-rect flush!
    let mut scene = RenderScene::new(Color4::new(0.8, 0.4, 0.2, 1.0));

    // Screen (fixed-function fast path)
    scene.push_composite_layer(
        Some(RectF::new(10.0, 20.0, 40.0, 40.0)),
        1.0,
        BlendMode::Screen,
    );
    scene.push_sdf_quad(solid_quad(
        RectF::new(10.0, 20.0, 40.0, 40.0),
        Color4::new(0.5, 0.5, 0.5, 1.0),
    ));
    scene.pop_layer();

    // Multiply on opaque backdrop (fixed-function fast path)
    scene.push_composite_layer(
        Some(RectF::new(70.0, 20.0, 40.0, 40.0)),
        1.0,
        BlendMode::Multiply,
    );
    scene.push_sdf_quad(solid_quad(
        RectF::new(70.0, 20.0, 40.0, 40.0),
        Color4::new(0.5, 0.5, 0.5, 1.0),
    ));
    scene.pop_layer();

    // Overlapping Difference layers:
    // Base (0.8, 0.4, 0.2) Difference (0.2, 0.4, 0.6) = (0.6, 0.0, 0.4)
    // Then overlapping Difference (0.1, 0.2, 0.1) = (0.5, 0.2, 0.3)
    scene.push_composite_layer(
        Some(RectF::new(130.0, 20.0, 50.0, 50.0)),
        1.0,
        BlendMode::Difference,
    );
    scene.push_sdf_quad(solid_quad(
        RectF::new(130.0, 20.0, 50.0, 50.0),
        Color4::new(0.2, 0.4, 0.6, 1.0),
    ));
    scene.pop_layer();

    scene.push_composite_layer(
        Some(RectF::new(145.0, 35.0, 40.0, 40.0)),
        1.0,
        BlendMode::Difference,
    );
    scene.push_sdf_quad(solid_quad(
        RectF::new(145.0, 35.0, 40.0, 40.0),
        Color4::new(0.1, 0.2, 0.1, 1.0),
    ));
    scene.pop_layer();

    renderer
        .render_to_offscreen(&ctx, &target, &scene)
        .expect("render blends");
    let px = target.readback_rgba8(&ctx).expect("readback");

    let screen_px = OffscreenTarget::sample_pixel(&px, 200, 30, 40);
    assert!(
        (screen_px[0] as i32 - 230).abs() <= 4,
        "screen={screen_px:?}"
    );
    assert!(
        (screen_px[1] as i32 - 179).abs() <= 4,
        "screen={screen_px:?}"
    );
    assert!(
        (screen_px[2] as i32 - 153).abs() <= 4,
        "screen={screen_px:?}"
    );

    let mult_px = OffscreenTarget::sample_pixel(&px, 200, 90, 40);
    assert!((mult_px[0] as i32 - 102).abs() <= 4, "mult={mult_px:?}");
    assert!((mult_px[1] as i32 - 51).abs() <= 4, "mult={mult_px:?}");
    assert!((mult_px[2] as i32 - 26).abs() <= 4, "mult={mult_px:?}");

    let diff1_px = OffscreenTarget::sample_pixel(&px, 200, 136, 26);
    assert!((diff1_px[0] as i32 - 153).abs() <= 4, "diff1={diff1_px:?}");
    assert!(diff1_px[1] <= 4, "diff1={diff1_px:?}");
    assert!((diff1_px[2] as i32 - 102).abs() <= 4, "diff1={diff1_px:?}");

    let diff2_px = OffscreenTarget::sample_pixel(&px, 200, 160, 50);
    assert!((diff2_px[0] as i32 - 128).abs() <= 4, "diff2={diff2_px:?}");
    assert!((diff2_px[1] as i32 - 51).abs() <= 4, "diff2={diff2_px:?}");
    assert!((diff2_px[2] as i32 - 77).abs() <= 4, "diff2={diff2_px:?}");

    // 2) Translucent backdrop Multiply MUST fall back to shader path:
    //    backdrop = (0, 0, 0, 0), src = (1.0, 0.2, 0.0, 1.0) -> out = (1.0, 0.2, 0.0, 1.0)
    //    (Fixed-function Dst*Src would wrongly output 0 on transparent backdrop!)
    let mut trans_scene = RenderScene::new(Color4::TRANSPARENT);
    trans_scene.push_composite_layer(
        Some(RectF::new(10.0, 10.0, 40.0, 40.0)),
        1.0,
        BlendMode::Multiply,
    );
    trans_scene.push_sdf_quad(solid_quad(
        RectF::new(10.0, 10.0, 40.0, 40.0),
        Color4::new(1.0, 0.2, 0.0, 1.0),
    ));
    trans_scene.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &trans_scene)
        .expect("render translucent multiply");
    let tpx = target.readback_rgba8(&ctx).expect("readback translucent");
    let tm = OffscreenTarget::sample_pixel(&tpx, 200, 30, 30);
    assert!(
        tm[0] > 245 && tm[3] > 245,
        "translucent multiply must preserve src over transparent: {tm:?}"
    );
}

#[test]
fn fullscreen_opaque_rect_and_clip_have_full_alpha_at_bottom_right_corners() {
    let _guard = lock_gpu();
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let mut renderer = GpuRenderer::new(&ctx);
    let target = OffscreenTarget::new(&ctx, 160, 128).expect("offscreen 160x128");

    let mut scene = RenderScene::new(Color4::TRANSPARENT);
    scene.save();
    scene.push_clip(ClipShape::Rect(RectF::new(0.0, 0.0, 160.0, 128.0)));
    scene.push_sdf_quad(solid_quad(
        RectF::new(0.0, 0.0, 160.0, 128.0),
        Color4::new(1.0, 0.0, 0.0, 1.0),
    ));
    scene.restore();

    renderer
        .render_to_offscreen(&ctx, &target, &scene)
        .expect("render fullscreen clipped rect");
    let px = target.readback_rgba8(&ctx).expect("readback");

    for (x, y) in [(159, 126), (158, 127), (159, 127), (0, 0), (80, 64)] {
        let sample = OffscreenTarget::sample_pixel(&px, 160, x, y);
        assert_eq!(
            sample,
            [255, 0, 0, 255],
            "corner/edge pixel ({x}, {y}) must be fully opaque red without coarse-derivative AA darkening"
        );
    }
    let opaque_count = px.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
    assert_eq!(opaque_count, 160 * 128);
}

#[test]
fn baseline_text_origin_shifts_glyphs_up_by_first_baseline() {
    use jian_render::{PainterSceneAdapter, SceneOp};
    use jian_widgets::{Point2D, TextBaselineRequest, TextLayout};

    let layout = TextLayout::single_run(
        "Hg",
        "",
        16.0,
        JianColor::rgba(255, 255, 255, 255),
        Point2D::ZERO,
    );
    let origin = Point2D::new(10.0, 40.0);

    let mut top_adapter = PainterSceneAdapter::new(200, 100, 1.0);
    assert!(!top_adapter.text_origin_is_baseline());
    assert!(!top_adapter.baseline_text_origin());
    let first_baseline = top_adapter.text_first_baseline(&TextBaselineRequest {
        text: "Hg",
        font_family: "",
        font_size: 16.0,
        font_weight: 400,
        italic: false,
        line_height: 0.0,
    });
    assert!(
        first_baseline > 8.0,
        "expected positive baseline, got {first_baseline}"
    );
    top_adapter.draw_text(&layout, origin);

    let mut base_adapter = PainterSceneAdapter::new(200, 100, 1.0).with_baseline_text_origin(true);
    assert!(base_adapter.text_origin_is_baseline());
    assert!(base_adapter.baseline_text_origin());
    base_adapter.draw_text(&layout, origin);

    let sprite_y_bounds = |adapter: &PainterSceneAdapter| -> (f32, f32) {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for op in &adapter.scene().ops {
            if let SceneOp::AtlasSprite(sprite) = op {
                min_y = min_y.min(sprite.rect.y);
                max_y = max_y.max(sprite.rect.y + sprite.rect.h);
            }
        }
        assert!(min_y.is_finite() && max_y.is_finite(), "expected glyphs");
        (min_y, max_y)
    };

    let (top_min_y, _top_max_y) = sprite_y_bounds(&top_adapter);
    let (base_min_y, base_max_y) = sprite_y_bounds(&base_adapter);

    assert!(
        top_min_y >= 39.0,
        "top-left origin should place glyphs below y=40, got min_y={top_min_y}"
    );
    assert!(
        base_min_y < 34.0 && base_max_y >= 38.0,
        "baseline origin should place glyphs around baseline y=40, got [{base_min_y}, {base_max_y}]"
    );
    let shift = top_min_y - base_min_y;
    assert!(
        (shift - first_baseline).abs() <= 1.0,
        "vertical shift {shift} must match first_baseline {first_baseline} within 1.0px"
    );
}

#[test]
fn retina_2x_dpi_scale_rasterizes_2x_glyph_bitmaps_at_same_logical_size() {
    use jian_render::{PainterSceneAdapter, SceneOp};
    use jian_widgets::{Point2D, TextLayout};

    let layout = TextLayout::single_run(
        "Hg",
        "",
        16.0,
        JianColor::rgba(255, 255, 255, 255),
        Point2D::ZERO,
    );
    let origin = Point2D::new(10.0, 40.0);

    let mut adapter_1x = PainterSceneAdapter::new(200, 100, 1.0);
    adapter_1x.draw_text(&layout, origin);

    let mut adapter_2x = PainterSceneAdapter::new(200, 100, 2.0);
    adapter_2x.draw_text(&layout, origin);

    let inspect = |adapter: &PainterSceneAdapter| -> (u32, u32, f32, f32) {
        let mut total_upload_w = 0u32;
        let mut max_upload_h = 0u32;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for op in &adapter.scene().ops {
            if let SceneOp::AtlasSprite(sprite) = op {
                let up = sprite.upload.as_ref().expect("glyph upload");
                total_upload_w += up.width;
                max_upload_h = max_upload_h.max(up.height);
                min_x = min_x.min(sprite.rect.x);
                max_x = max_x.max(sprite.rect.x + sprite.rect.w);
                min_y = min_y.min(sprite.rect.y);
                max_y = max_y.max(sprite.rect.y + sprite.rect.h);
            }
        }
        assert!(total_upload_w > 0 && max_upload_h > 0, "expected glyphs");
        (total_upload_w, max_upload_h, max_x - min_x, max_y - min_y)
    };

    let (w1, h1, lw1, lh1) = inspect(&adapter_1x);
    let (w2, h2, lw2, lh2) = inspect(&adapter_2x);

    let w_ratio = w2 as f32 / w1 as f32;
    let h_ratio = h2 as f32 / h1 as f32;
    assert!(
        (1.7..=2.3).contains(&w_ratio),
        "2x glyph upload width should scale ~2x: w1={w1}, w2={w2} (ratio={w_ratio})"
    );
    assert!(
        (1.7..=2.3).contains(&h_ratio),
        "2x glyph upload height should scale ~2x: h1={h1}, h2={h2} (ratio={h_ratio})"
    );
    assert!(
        (lw2 - lw1).abs() <= 2.0,
        "logical glyph span width must stay invariant: lw1={lw1}, lw2={lw2}"
    );
    assert!(
        (lh2 - lh1).abs() <= 2.0,
        "logical glyph span height must stay invariant: lh1={lh1}, lh2={lh2}"
    );
}

#[test]
fn text_engine_shape_and_measure_caches_hit_warm_and_invalidate_on_font_register() {
    use jian_render::JianTextEngine;
    use jian_widgets::TextBaselineRequest;

    let engine = JianTextEngine::new();
    let run = TextRun {
        content: "CachePerf".to_owned(),
        font_family: String::new(),
        font_size: 14.0,
        font_weight: 500,
        color: JianColor::rgba(255, 255, 255, 255),
        origin: point(0.0, 0.0),
        max_width: 0.0,
        align: TextAlign::Start,
        line_height: 0.0,
    };

    let s1 = engine.rasterize_text_run(&run, [10.0, 20.0], false);
    let s2 = engine.rasterize_text_run(&run, [40.0, 60.0], false);
    assert_eq!(s1.len(), s2.len());
    assert!(
        engine.shape_cache_hits() >= 1,
        "expected warm shape cache hit across origins"
    );
    assert!(engine.shape_cache_len() >= 1);

    let w1 = engine.measure_text_family_styled("CachePerf", 14.0, "", 500, false);
    let w2 = engine.measure_text_family_styled("CachePerf", 14.0, "", 500, false);
    assert_eq!(w1, w2);

    let m1 = engine.measure_text_metrics("CachePerf", 14.0, "", 500, false);
    let m2 = engine.measure_text_metrics("CachePerf", 14.0, "", 500, false);
    assert_eq!(m1, m2);

    let req = TextBaselineRequest {
        text: "CachePerf",
        font_family: "",
        font_size: 14.0,
        font_weight: 500,
        italic: false,
        line_height: 0.0,
    };
    let b1 = engine.text_first_baseline(&req);
    let b2 = engine.text_first_baseline(&req);
    assert_eq!(b1, b2);
    assert!(
        engine.measure_cache_hits() >= 3,
        "expected warm hits on width/metrics/baseline caches, got {}",
        engine.measure_cache_hits()
    );
    assert!(engine.measure_cache_len() >= 3);

    engine.register_font_bytes(Vec::new());
    assert_eq!(engine.shape_cache_len(), 0);
    assert_eq!(engine.measure_cache_len(), 0);
}

#[test]
fn svg_icons_at_different_positions_reuse_path_mesh_cache() {
    let _guard = lock_gpu();
    use jian_render::PainterSceneAdapter;
    use jian_widgets::Point2D;

    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let mut renderer = GpuRenderer::new(&ctx);
    let target = OffscreenTarget::new(&ctx, 160, 96).expect("offscreen 160x96");

    let mut adapter = PainterSceneAdapter::new(160, 96, 1.0);
    adapter.set_clear_color(WColor::rgba_u8(0, 0, 0, 0.0));
    adapter.begin_frame();
    let icon_d = "M4 12 L20 12 M12 4 L12 20";
    let fill_d = "M4 4 L20 4 L20 20 L4 20 Z";
    adapter.stroke_svg_path(icon_d, Point2D::new(8.0, 8.0), 24.0, WColor::WHITE, 2.0);
    adapter.stroke_svg_path(icon_d, Point2D::new(64.0, 24.0), 24.0, WColor::WHITE, 2.0);
    adapter.fill_svg_path(
        fill_d,
        Point2D::new(10.0, 52.0),
        20.0,
        24.0,
        WColor::rgb_u8(255, 64, 64),
    );
    adapter.fill_svg_path(
        fill_d,
        Point2D::new(90.0, 52.0),
        20.0,
        24.0,
        WColor::rgb_u8(64, 255, 64),
    );
    adapter.end_frame();

    let scene = adapter.take_scene();
    renderer
        .render_to_offscreen(&ctx, &target, &scene)
        .expect("render svg icons");

    assert!(
        renderer.path_cache().hits() >= 2,
        "expected >= 2 PathMeshCache hits across identical icons at different positions, got hits={} misses={}",
        renderer.path_cache().hits(),
        renderer.path_cache().misses(),
    );

    let px = target.readback_rgba8(&ctx).expect("readback");
    let first_fill = OffscreenTarget::sample_pixel(&px, 160, 20, 62);
    let second_fill = OffscreenTarget::sample_pixel(&px, 160, 100, 62);
    assert!(
        first_fill[0] > 200 && first_fill[3] > 200,
        "first translated fill icon missing: {first_fill:?}"
    );
    assert!(
        second_fill[1] > 200 && second_fill[3] > 200,
        "second translated fill icon missing: {second_fill:?}"
    );
}

#[test]
fn painter_adapter_with_shared_text_engine_reuses_exact_arc() {
    use jian_render::{JianTextEngine, PainterSceneAdapter};
    use std::sync::Arc;

    let shared = Arc::new(JianTextEngine::bundled_only());
    let adapter = PainterSceneAdapter::with_shared_text_engine(128, 64, 2.0, Arc::clone(&shared));
    assert!(Arc::ptr_eq(&shared, adapter.text_engine()));
}

#[test]
fn solid_runs_preserve_order_clips_and_readback() {
    let _guard = lock_gpu();
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("gpu");
    let mut renderer = GpuRenderer::new(&ctx);
    let mut scene = jian_render::PainterSceneAdapter::new(128, 96, 1.);
    let items = [
        (WRect::xywh(2., 3., 49., 27.), 4.),
        (WRect::xywh(14., 8., 52., 57.), 10.),
        (WRect::xywh(6., 5., 25., 40.), 0.),
    ];
    let paint = |p: &mut jian_render::PainterSceneAdapter, batch: bool| {
        let ink = WColor::rgba_u8(250, 50, 20, 0.55);
        p.set_clear_color(WColor::BLACK);
        p.begin_frame();
        p.fill_rect(WRect::xywh(2., 3., 45., 40.), WColor::WHITE);
        p.save();
        p.translate(jian_widgets::Point2D::new(14., 10.));
        p.clip_round_rect(WRect::xywh(8., 7., 52., 48.), 6.);
        if batch {
            p.fill_round_rects(&[], ink);
            p.fill_round_rects(&items, ink);
        } else {
            for (rect, radius) in items {
                p.fill_round_rect(rect, radius, ink);
            }
        }
        p.restore();
        p.fill_round_rects(&[(WRect::xywh(20., 20., 6., 6.), 1.)], WColor::BLACK);
        p.end_frame();
        p.take_scene()
    };
    let plain = paint(&mut scene, false);
    let grouped = paint(&mut scene, true);
    assert!(grouped.ops().len() < plain.ops().len());
    for width in [128, 129] {
        let target = OffscreenTarget::new(&ctx, width, 96).unwrap();
        renderer.render_to_offscreen(&ctx, &target, &plain).unwrap();
        let expected = target.readback_rgba8(&ctx).unwrap();
        let frame = renderer.capture_offscreen(&ctx, &target, &grouped).unwrap();
        assert!(frame[..] == expected[..]);
        let next = renderer
            .capture_offscreen(&ctx, &target, &RenderScene::new(Color4::WHITE))
            .unwrap();
        assert!(next[..] != frame[..]);
        assert!(frame[..] == expected[..], "a live capture was overwritten");
    }
}

#[test]
fn initial_solid_fill_respects_clipping_transparency_and_draw_order() {
    let _guard = lock_gpu();
    let mut renderer = OffscreenRenderer::new_headless().expect("gpu");
    let cfg = OffscreenConfig::new(64, 64);
    let full = WRect::xywh(0., 0., 64., 64.);
    let red = WColor::rgb_u8(255, 0, 0);
    let green = WColor::rgb_u8(0, 255, 0);
    let frame = renderer
        .render_painter(&cfg, |p| {
            p.save();
            p.clip_rect(full);
            p.fill_rect(full, red);
            p.restore();
            p.save();
            p.clip_rect(WRect::xywh(32., 0., 32., 64.));
            p.fill_rect(full, green);
            p.restore();
        })
        .unwrap();
    assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(frame.pixel(63, 63), [0, 255, 0, 255]);
    let frame = renderer
        .render_painter(&cfg, |p| {
            p.fill_rect(full, WColor::rgba_u8(255, 0, 0, 0.5));
            p.fill_round_rect(full, 15., green);
        })
        .unwrap();
    assert!(frame.pixel(0, 0)[3].abs_diff(128) <= 1);
    assert_eq!(frame.pixel(25, 25), [0, 255, 0, 255]);
}

#[test]
fn retained_damage_matches_full_redraw_after_move_removal_and_target_change() {
    let _guard = lock_gpu();
    let ctx = GpuContext::new_headless(GpuConfig::headless()).unwrap();
    let mut retained = GpuRenderer::new(&ctx);
    let mut reference = GpuRenderer::new(&ctx);
    for samples in [1, 4] {
        for dpi in [1., 1.5, 2.] {
            let target = OffscreenTarget::with_sample_count(&ctx, 320, 200, samples).unwrap();
            let other = OffscreenTarget::with_sample_count(&ctx, 320, 200, samples).unwrap();
            for (i, x) in [Some(42.), Some(46.5), None, Some(36.), Some(0.)]
                .into_iter()
                .enumerate()
            {
                let mut s = RenderScene::new(Color4::new(0.2, 0.3, 0.4, 1.));
                s.push_sdf_quad(solid_quad(RectF::new(120., 55., 24., 18.), Color4::WHITE));
                s.save();
                s.push_clip(ClipShape::Rect(RectF::new(0., 0., 58., 98.)));
                if let Some(x) = x {
                    let mut q = solid_quad(
                        RectF::new(x, 24., 18., 16.),
                        Color4::new(0.4, 0.2, 0.1, 0.65),
                    );
                    q.stroke_width = 2.;
                    q.stroke_color = Color4::BLACK;
                    s.push_sdf_quad(q);
                }
                s.restore();
                s.push_sdf_quad(solid_quad(
                    RectF::new(45., 32., 40., 20.),
                    Color4::new(0.8, 0.3, 0.2, 0.4),
                ));
                let scene = s.into_dpi_scaled(dpi);
                let expected = reference.capture_offscreen(&ctx, &other, &scene).unwrap();
                let actual = retained.capture_ui(&ctx, &target, scene).unwrap();
                assert_eq!(retained.last_damage().is_some(), (1..4).contains(&i));
                assert!(
                    actual.iter().eq(expected.iter()),
                    "samples={samples} dpi={dpi} frame={i}"
                );
            }
        }
    }
}
