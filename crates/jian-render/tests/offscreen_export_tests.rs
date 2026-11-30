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
    let ops = vec![
        DrawOp::Rect {
            rect: rect(8.0, 8.0, 64.0, 44.0),
            paint: Paint::solid(JianColor::rgb(25, 110, 220)),
        },
        DrawOp::LinearGradientRect {
            rect: rect(80.0, 8.0, 64.0, 44.0),
            radii: BorderRadii::uniform(6.0),
            gradient: LinearGradient {
                angle_deg: 0.0,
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
