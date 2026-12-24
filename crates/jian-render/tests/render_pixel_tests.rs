//! Comprehensive headless `wgpu` offscreen pixel-readback integration tests for
//! `jian-render` Tier-1 & Tier-2 pipelines, `GpuRenderBackend`, and `PainterSceneAdapter`.

use std::sync::Arc;

use jian_core::geometry::{point, rect, size};
use jian_core::render::{BorderRadii, DrawOp, Paint, PathCommand, RenderBackend};
use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    compile_legacy_sksl_to_wgsl, validate_and_audit_wgsl, Affine2D, AtlasSpritePrimitive,
    AtlasUpload, BlendMode, ClipShape, Color4, CornerRadii, CustomShaderPrimitive,
    CustomShaderSource, FillRule, GpuRenderBackend, GpuRenderer, GradientStopF,
    ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, LinePrimitive, LinearGradientDef,
    MaskMode, MeshGradientPrimitive, PainterSceneAdapter, PathSeg, QuadFill, RadialGradientDef,
    RectF, RenderScene, SdfQuadPrimitive, ShaderUniformBinding, ShadowKind, ShadowPrimitive,
    SpriteFormat, StrokeCap, StrokeStyle, VectorPathPrimitive,
};
use jian_widgets::{Color as WColor, ImageBlendMode, Painter, Point2D, Rect as WRect, TextLayout};

fn headless_env(w: u32, h: u32) -> (GpuContext, OffscreenTarget, GpuRenderer) {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let target = OffscreenTarget::new(&ctx, w, h).expect("offscreen target");
    let renderer = GpuRenderer::new(&ctx);
    (ctx, target, renderer)
}

fn px(pixels: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    OffscreenTarget::sample_pixel(pixels, w, x, y)
}

fn render_and_readback(
    ctx: &GpuContext,
    target: &OffscreenTarget,
    renderer: &mut GpuRenderer,
    scene: &RenderScene,
) -> Vec<u8> {
    renderer.render_to_offscreen(ctx, target, scene).unwrap();
    let pixels = target.readback_rgba8(ctx).unwrap();
    if let Some(err) = ctx.last_error() {
        panic!("uncaptured wgpu error: {err}");
    }
    pixels
}

#[test]
fn sdf_rounded_rect_per_corner_and_stroke_readback() {
    let (ctx, target, mut renderer) = headless_env(128, 128);
    let mut scene = RenderScene::new(Color4::BLACK);
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(16.0, 16.0, 96.0, 96.0),
        radii: CornerRadii([24.0, 0.0, 24.0, 0.0]),
        fill: QuadFill::Solid(Color4::from_rgba_u8(240, 40, 40, 255)),
        stroke_color: Color4::from_rgba_u8(20, 240, 40, 255),
        stroke_width: 4.0,
        opacity: 1.0,
    });

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Center is solid red
    let center = px(&pixels, 128, 64, 64);
    assert!(
        center[0] > 230 && center[1] < 50 && center[2] < 50,
        "center={center:?}"
    );

    // Top-left corner (17, 17) is rounded off by tl=24 -> remains black background
    let tl_outer = px(&pixels, 128, 17, 17);
    assert!(
        tl_outer[0] < 15 && tl_outer[1] < 15,
        "tl_outer={tl_outer:?}"
    );

    // Top-right corner (108, 20) has tr=0 -> inside rect (red/green stroke)
    let tr_inner = px(&pixels, 128, 108, 20);
    assert!(
        tr_inner[0] > 180 || tr_inner[1] > 180,
        "tr_inner={tr_inner:?}"
    );

    // Top edge at (64, 16) hits green stroke
    let top_edge = px(&pixels, 128, 64, 16);
    assert!(top_edge[1] > 180, "top_edge={top_edge:?}");
}

#[test]
fn linear_and_radial_gradients_and_atlas_overflow_flush() {
    let (ctx, target, mut renderer) = headless_env(128, 64);
    let mut scene = RenderScene::new(Color4::BLACK);
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::LinearGradient(LinearGradientDef {
            angle_deg: 0.0,
            stops: vec![
                GradientStopF {
                    offset: 0.0,
                    color: Color4::new(1.0, 0.0, 0.0, 1.0),
                },
                GradientStopF {
                    offset: 1.0,
                    color: Color4::new(0.0, 0.0, 1.0, 1.0),
                },
            ],
            opacity: 1.0,
        }),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(64.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::RadialGradient(RadialGradientDef {
            cx: 0.5,
            cy: 0.5,
            radius: 0.5,
            stops: vec![
                GradientStopF {
                    offset: 0.0,
                    color: Color4::new(0.0, 1.0, 0.0, 1.0),
                },
                GradientStopF {
                    offset: 1.0,
                    color: Color4::new(0.0, 0.0, 0.0, 1.0),
                },
            ],
            opacity: 1.0,
        }),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Linear gradient: left is red, middle is purple, right is blue
    let left = px(&pixels, 128, 4, 32);
    let mid = px(&pixels, 128, 32, 32);
    let right = px(&pixels, 128, 60, 32);
    assert!(left[0] > 200 && left[2] < 40, "left={left:?}");
    assert!(mid[0] > 90 && mid[2] > 90, "mid={mid:?}");
    assert!(right[2] > 200 && right[0] < 40, "right={right:?}");

    // Radial gradient: center (96, 32) is green, outer corner (66, 2) is dark
    let rad_c = px(&pixels, 128, 96, 32);
    let rad_edge = px(&pixels, 128, 66, 2);
    assert!(rad_c[1] > 220, "rad_c={rad_c:?}");
    assert!(rad_edge[1] < 25, "rad_edge={rad_edge:?}");

    // Verify >512 unique gradients trigger an automatic batch flush without losing rows!
    let mut overflow_scene = RenderScene::new(Color4::BLACK);
    for i in 0..520u32 {
        let g = (i as f32) / 520.0;
        overflow_scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::new(0.0, 0.0, 128.0, 64.0),
            radii: CornerRadii::ZERO,
            fill: QuadFill::LinearGradient(LinearGradientDef {
                angle_deg: 0.0,
                stops: vec![
                    GradientStopF {
                        offset: 0.0,
                        color: Color4::new(0.0, g, 0.0, 1.0),
                    },
                    GradientStopF {
                        offset: 1.0,
                        color: Color4::new(1.0, g, 0.0, 1.0),
                    },
                ],
                opacity: 1.0,
            }),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
    }
    renderer
        .render_to_offscreen(&ctx, &target, &overflow_scene)
        .unwrap();
    assert!(renderer.gradient_atlas().flush_count() >= 1);
}

#[test]
fn analytic_drop_and_inner_shadow_readback() {
    let (ctx, target, mut renderer) = headless_env(128, 128);
    let mut scene = RenderScene::new(Color4::WHITE);
    // Drop shadow offset downward by +12px with sigma 8px
    scene.push_shadow(ShadowPrimitive {
        rect: RectF::new(32.0, 24.0, 64.0, 48.0),
        radii: CornerRadii::uniform(8.0),
        color: Color4::new(0.0, 0.0, 0.0, 0.8),
        offset: [0.0, 12.0],
        blur_sigma: 8.0,
        spread: 0.0,
        kind: ShadowKind::Drop,
    });
    // White card on top
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(32.0, 24.0, 64.0, 48.0),
        radii: CornerRadii::uniform(8.0),
        fill: QuadFill::Solid(Color4::WHITE),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    // Inner shadow along top inside card
    scene.push_shadow(ShadowPrimitive {
        rect: RectF::new(32.0, 24.0, 64.0, 48.0),
        radii: CornerRadii::uniform(8.0),
        color: Color4::new(0.0, 0.0, 1.0, 0.7),
        offset: [0.0, 10.0],
        blur_sigma: 4.0,
        spread: 0.0,
        kind: ShadowKind::Inner,
    });

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Far top-left (4, 4) stays white
    let bg = px(&pixels, 128, 4, 4);
    assert!(bg[0] > 250 && bg[1] > 250 && bg[2] > 250, "bg={bg:?}");

    // Below the card at (64, 80) has soft dark drop shadow (darker than white, lighter than black)
    let below = px(&pixels, 128, 64, 80);
    assert!(below[0] < 220 && below[0] > 20, "below={below:?}");

    // Top inner edge of card at (64, 26) is tinted blue by inner shadow
    let inner_top = px(&pixels, 128, 64, 26);
    assert!(inner_top[2] > inner_top[0] + 20, "inner_top={inner_top:?}");
}

#[test]
fn rotated_lyon_path_with_4x_msaa_and_evenodd_hole() {
    let (ctx, target, mut renderer) = headless_env(128, 128);
    assert!(target.sample_count() >= 1);

    let mut scene = RenderScene::new(Color4::BLACK);
    // Rotate around center (64, 64) by 30 degrees
    let rot = Affine2D::translation(64.0, 64.0)
        .concat(Affine2D::rotation(30.0f32.to_radians()))
        .concat(Affine2D::translation(-64.0, -64.0));
    scene.save();
    scene.concat_transform(rot);
    // Concentric squares with EvenOdd fill rule -> hollow frame!
    let segments = vec![
        PathSeg::MoveTo([24.0, 24.0]),
        PathSeg::LineTo([104.0, 24.0]),
        PathSeg::LineTo([104.0, 104.0]),
        PathSeg::LineTo([24.0, 104.0]),
        PathSeg::Close,
        PathSeg::MoveTo([44.0, 44.0]),
        PathSeg::LineTo([84.0, 44.0]),
        PathSeg::LineTo([84.0, 84.0]),
        PathSeg::LineTo([44.0, 84.0]),
        PathSeg::Close,
    ];
    scene.push_path(VectorPathPrimitive {
        segments,
        fill: QuadFill::Solid(Color4::new(1.0, 0.5, 0.0, 1.0)),
        fill_rule: FillRule::EvenOdd,
        stroke: Some(StrokeStyle {
            color: Color4::WHITE,
            width: 2.0,
            cap: StrokeCap::Round,
            join: jian_render::StrokeJoin::Round,
            miter_limit: 4.0,
            dashes: vec![6.0, 4.0],
            dash_offset: 0.0,
        }),
        opacity: 1.0,
        gradient_bounds: None,
    });
    scene.restore();

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Center (64, 64) must be hollow (black background) due to EvenOdd!
    let hole = px(&pixels, 128, 64, 64);
    assert!(
        hole[0] < 10 && hole[1] < 10 && hole[2] < 10,
        "hole={hole:?}"
    );

    // Ring at (64, 34) is filled orange
    let ring = px(&pixels, 128, 64, 34);
    assert!(
        ring[0] > 200 && ring[1] > 90 && ring[2] < 40,
        "ring={ring:?}"
    );

    // Re-rendering the same path hits PathMeshCache!
    let prev_hits = renderer.path_cache().hits();
    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    assert!(renderer.path_cache().hits() > prev_hits);
}

#[test]
fn nested_differently_rotated_rounded_rect_clips_use_gpu_stencil_stack() {
    let (ctx, target, mut renderer) = headless_env(128, 128);
    let mut scene = RenderScene::new(Color4::BLACK);

    scene.save();
    // Clip 1: rotated +25 deg rounded rect
    let rot1 = Affine2D::translation(64.0, 64.0)
        .concat(Affine2D::rotation(25.0f32.to_radians()))
        .concat(Affine2D::translation(-64.0, -64.0));
    scene.concat_transform(rot1);
    scene.push_clip(ClipShape::RoundRect {
        rect: RectF::new(24.0, 34.0, 80.0, 60.0),
        radii: CornerRadii::uniform(10.0),
    });

    // Clip 2: rotated -50 deg relative -> total -25 deg (differently rotated!)
    // Triggers automatic Tier-1 -> Tier-2 8-bit GPU Stencil promotion!
    let rot2 = Affine2D::translation(64.0, 64.0)
        .concat(Affine2D::rotation((-50.0f32).to_radians()))
        .concat(Affine2D::translation(-64.0, -64.0));
    scene.concat_transform(rot2);
    scene.push_clip(ClipShape::RoundRect {
        rect: RectF::new(24.0, 34.0, 80.0, 60.0),
        radii: CornerRadii::uniform(10.0),
    });

    // Draw full-canvas cyan quad — should only survive inside intersection of BOTH clips!
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(-64.0, -64.0, 256.0, 256.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(0.0, 1.0, 1.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    scene.restore();

    // Draw a small red square in top-left AFTER restore — proves stencil was cleanly popped back to 0!
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(4.0, 4.0, 16.0, 16.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(1.0, 0.0, 0.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });

    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Intersection center (64, 64) is cyan
    let center = px(&pixels, 128, 64, 64);
    assert!(
        center[1] > 230 && center[2] > 230 && center[0] < 20,
        "center={center:?}"
    );

    // Outside intersection (64, 10) is clipped (black)
    let outside = px(&pixels, 128, 64, 10);
    assert!(
        outside[0] < 10 && outside[1] < 10 && outside[2] < 10,
        "outside={outside:?}"
    );

    // Post-restore red square at (12, 12) renders unclipped!
    let post = px(&pixels, 128, 12, 12);
    assert!(post[0] > 230 && post[1] < 20, "post={post:?}");
}

#[test]
fn blend_modes_and_alpha_luminance_pixel_masks() {
    let (ctx, target, mut renderer) = headless_env(64, 64);

    // 1. Multiply: backdrop (200, 100, 50) * src (128, 255, 255) ~= (100, 100, 50)
    let mut scene = RenderScene::new(Color4::from_rgba_u8(200, 100, 50, 255));
    scene.push_composite_layer(None, 1.0, BlendMode::Multiply);
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::from_rgba_u8(128, 255, 255, 255)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    scene.pop_layer();
    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let mult_px = px(&target.readback_rgba8(&ctx).unwrap(), 64, 32, 32);
    assert!((i16::from(mult_px[0]) - 100).abs() <= 4, "mult={mult_px:?}");
    assert!((i16::from(mult_px[1]) - 100).abs() <= 4, "mult={mult_px:?}");
    assert!((i16::from(mult_px[2]) - 50).abs() <= 4, "mult={mult_px:?}");

    // 2. Difference: backdrop (200, 100, 50) diff src (50, 200, 50) == (150, 100, 0)
    let mut diff_scene = RenderScene::new(Color4::from_rgba_u8(200, 100, 50, 255));
    diff_scene.push_composite_layer(None, 1.0, BlendMode::Difference);
    diff_scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::from_rgba_u8(50, 200, 50, 255)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    diff_scene.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &diff_scene)
        .unwrap();
    let diff_px = px(&target.readback_rgba8(&ctx).unwrap(), 64, 32, 32);
    assert!((i16::from(diff_px[0]) - 150).abs() <= 4, "diff={diff_px:?}");
    assert!((i16::from(diff_px[1]) - 100).abs() <= 4, "diff={diff_px:?}");
    assert!(diff_px[2] <= 4, "diff={diff_px:?}");

    // 3. Smoke-verify every one of the 16 BlendModes executes cleanly
    let all_modes = [
        BlendMode::Normal,
        BlendMode::Darken,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Lighten,
        BlendMode::Difference,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
        BlendMode::SoftLight,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::Exclusion,
    ];
    for mode in all_modes {
        let mut s = RenderScene::new(Color4::new(0.4, 0.6, 0.8, 1.0));
        s.push_composite_layer(None, 0.9, mode);
        s.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::new(0.0, 0.0, 64.0, 64.0),
            radii: CornerRadii::ZERO,
            fill: QuadFill::Solid(Color4::new(0.8, 0.3, 0.5, 1.0)),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
        s.pop_layer();
        renderer.render_to_offscreen(&ctx, &target, &s).unwrap();
    }

    // 4. DstIn Alpha mask: full red content masked by left-half opaque rect
    let mut alpha_mask = RenderScene::new(Color4::TRANSPARENT);
    alpha_mask.push_composite_layer(None, 1.0, BlendMode::Normal);
    alpha_mask.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(1.0, 0.0, 0.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    alpha_mask.push_mask_source_layer(MaskMode::Alpha);
    alpha_mask.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 32.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::WHITE),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    alpha_mask.pop_layer();
    alpha_mask.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &alpha_mask)
        .unwrap();
    let am_pixels = target.readback_rgba8(&ctx).unwrap();
    assert!(px(&am_pixels, 64, 16, 32)[0] > 230);
    assert!(px(&am_pixels, 64, 48, 32)[3] < 5);

    // 5. DstIn Luminance mask: white left half keeps red, black right half hides red!
    let mut luma_mask = RenderScene::new(Color4::TRANSPARENT);
    luma_mask.push_composite_layer(None, 1.0, BlendMode::Normal);
    luma_mask.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(1.0, 0.0, 0.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    luma_mask.push_mask_source_layer(MaskMode::Luminance);
    luma_mask.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 32.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::WHITE),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    luma_mask.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(32.0, 0.0, 32.0, 64.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::BLACK),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    luma_mask.pop_layer();
    luma_mask.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &luma_mask)
        .unwrap();
    let lm_pixels = target.readback_rgba8(&ctx).unwrap();
    assert!(
        px(&lm_pixels, 64, 16, 32)[0] > 230,
        "luma left={:?}",
        px(&lm_pixels, 64, 16, 32)
    );
    assert!(
        px(&lm_pixels, 64, 48, 32)[3] < 5,
        "luma right={:?}",
        px(&lm_pixels, 64, 48, 32)
    );
}

#[test]
fn dual_kawase_blur_and_backdrop_blur() {
    let (ctx, target, mut renderer) = headless_env(128, 128);

    // 1. Layer blur on a sharp white square should bleed soft light into surrounding black pixels
    let mut blur_scene = RenderScene::new(Color4::BLACK);
    blur_scene.push_blur_layer(None, 8.0);
    blur_scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(40.0, 40.0, 48.0, 48.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::WHITE),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    blur_scene.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &blur_scene)
        .unwrap();
    let bpx = target.readback_rgba8(&ctx).unwrap();
    let halo = px(&bpx, 128, 35, 64);
    assert!(
        halo[0] > 10 && halo[0] < 245,
        "expected blurred halo, got {halo:?}"
    );

    // 2. BackdropBlur over a sharp red/blue split blends colors across the boundary
    let mut bd_scene = RenderScene::new(Color4::BLACK);
    bd_scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 128.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(1.0, 0.0, 0.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    bd_scene.push_sdf_quad(SdfQuadPrimitive {
        rect: RectF::new(64.0, 0.0, 64.0, 128.0),
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(Color4::new(0.0, 0.0, 1.0, 1.0)),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
    bd_scene.push_backdrop_blur_layer(10.0);
    bd_scene.pop_layer();
    renderer
        .render_to_offscreen(&ctx, &target, &bd_scene)
        .unwrap();
    let bdpx = target.readback_rgba8(&ctx).unwrap();
    let seam = px(&bdpx, 128, 64, 64);
    assert!(
        seam[0] > 40 && seam[2] > 40,
        "expected mixed red+blue at backdrop seam, got {seam:?}"
    );
}

#[test]
fn turbulence_legacy_sksl_and_infinite_loop_shader_guard() {
    // 1. Static guard unit assertions: reject infinite loop, >64 loop, recursion, compute shader
    let infinite_sksl = r#"
        half4 main(float2 fragCoord) {
            float x = 0.0;
            while (true) { x += 1.0; }
            return half4(x, 0.0, 0.0, 1.0);
        }
    "#;
    assert!(compile_legacy_sksl_to_wgsl(infinite_sksl).is_err());

    let over_64_sksl = r#"
        half4 main(float2 fragCoord) {
            float acc = 0.0;
            for (int i = 0; i < 100; i = i + 1) { acc += 0.01; }
            return half4(acc, 0.0, 0.0, 1.0);
        }
    "#;
    assert!(compile_legacy_sksl_to_wgsl(over_64_sksl).is_err());

    let bounded_sksl = r#"
        uniform float4 uTint;
        half4 main(float2 fragCoord) {
            float acc = 0.0;
            for (int i = 0; i < 4; i = i + 1) {
                acc += 0.25;
            }
            return half4(uTint.r * acc, uTint.g * acc, uTint.b * acc, 1.0);
        }
    "#;
    let (_, slots, stats) =
        compile_legacy_sksl_to_wgsl(bounded_sksl).expect("bounded SkSL should pass");
    assert_eq!(slots.len(), 1);
    assert_eq!(stats.max_loop_bound, 4);

    let compute_wgsl = "@compute @workgroup_size(1) fn main() {}";
    assert!(validate_and_audit_wgsl(compute_wgsl).is_err());

    // 2. GPU readback for turbulence + valid legacy SkSL + rejected infinite SkSL fallback!
    let (ctx, target, mut renderer) = headless_env(192, 64);
    let mut scene = RenderScene::new(Color4::BLACK);

    // Left panel [0..64]: built-in turbulence WGSL
    scene.push_custom_shader(CustomShaderPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        source: CustomShaderSource::PresetTurbulence,
        uniforms: vec![
            ShaderUniformBinding {
                name: "baseFrequency".into(),
                values: vec![0.12, 0.12],
            },
            ShaderUniformBinding {
                name: "octaves".into(),
                values: vec![4.0],
            },
            ShaderUniformBinding {
                name: "colorA".into(),
                values: vec![0.1, 0.1, 0.2, 1.0],
            },
            ShaderUniformBinding {
                name: "colorB".into(),
                values: vec![0.9, 0.8, 0.3, 1.0],
            },
        ],
        opacity: 1.0,
        fallback: Color4::new(1.0, 0.0, 1.0, 1.0),
    });

    // Middle panel [64..128]: valid bounded legacy SkSL tinted green
    scene.push_custom_shader(CustomShaderPrimitive {
        rect: RectF::new(64.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        source: CustomShaderSource::LegacySksl(bounded_sksl.to_string()),
        uniforms: vec![ShaderUniformBinding {
            name: "uTint".into(),
            values: vec![0.1, 0.9, 0.2, 1.0],
        }],
        opacity: 1.0,
        fallback: Color4::new(1.0, 0.0, 0.0, 1.0),
    });

    // Right panel [128..192]: infinite-loop SkSL -> MUST safely degrade to blue fallback!
    scene.push_custom_shader(CustomShaderPrimitive {
        rect: RectF::new(128.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        source: CustomShaderSource::LegacySksl(infinite_sksl.to_string()),
        uniforms: Vec::new(),
        opacity: 1.0,
        fallback: Color4::from_rgba_u8(20, 40, 240, 255),
    });

    let pixels = render_and_readback(&ctx, &target, &mut renderer, &scene);

    // Turbulence produces non-constant variation across left panel
    let mut min_r = 255u8;
    let mut max_r = 0u8;
    for y in 8..56 {
        for x in 8..56 {
            let r = px(&pixels, 192, x, y)[0];
            min_r = min_r.min(r);
            max_r = max_r.max(r);
        }
    }
    assert!(
        max_r - min_r > 20,
        "turbulence should vary: min={min_r}, max={max_r}"
    );

    // Valid SkSL panel renders green (~26, 230, 51)
    let sksl_px = px(&pixels, 192, 96, 32);
    assert!(sksl_px[1] > 200 && sksl_px[0] < 50, "sksl_px={sksl_px:?}");

    // Infinite-loop SkSL safely degraded to solid blue fallback
    let fb_px = px(&pixels, 192, 160, 32);
    assert!(fb_px[2] > 220 && fb_px[0] < 40, "fallback_px={fb_px:?}");
    assert!(renderer.custom_shaders().rejected_count() >= 1);
}

#[test]
fn atlas_sprite_image_quad_crisp_line_and_mesh_gradient() {
    let (ctx, target, mut renderer) = headless_env(128, 128);

    // Encode a small 4x4 PNG in memory using `image`
    let mut png_bytes = Vec::new();
    {
        let mut img = image::RgbaImage::new(4, 4);
        for p in img.pixels_mut() {
            *p = image::Rgba([120, 120, 120, 255]);
        }
        let mut cur = std::io::Cursor::new(&mut png_bytes);
        img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
    }

    let mut scene = RenderScene::new(Color4::BLACK);
    // 1. Mesh gradient 2x2 in top-left [0..64, 0..64]
    scene.push_mesh_gradient(MeshGradientPrimitive {
        rect: RectF::new(0.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::uniform(4.0),
        rows: 2,
        cols: 2,
        colors: vec![
            Color4::new(1.0, 0.0, 0.0, 1.0),
            Color4::new(0.0, 1.0, 0.0, 1.0),
            Color4::new(0.0, 0.0, 1.0, 1.0),
            Color4::WHITE,
        ],
        opacity: 1.0,
    });
    // 2. ImageQuad with +50 exposure boost in top-right [64..128, 0..64]
    scene.push_image(ImageQuadPrimitive {
        cache_key: "test-gray-4x4".into(),
        encoded_bytes: Some(Arc::new(png_bytes)),
        frame: None,
        rect: RectF::new(64.0, 0.0, 64.0, 64.0),
        radii: CornerRadii::ZERO,
        mode: ImageFitMode::Fill,
        uv_transform: None,
        tile_scale: 1.0,
        adjustments: ImageColorAdjustments {
            exposure: 50.0,
            ..Default::default()
        },
        opacity: 1.0,
    });
    // 3. R8Unorm AtlasSprite in bottom-left [8..40, 72..104]
    scene.push_sprite(AtlasSpritePrimitive {
        key: 999,
        rect: RectF::new(8.0, 72.0, 32.0, 32.0),
        color: Color4::new(1.0, 1.0, 0.0, 1.0),
        format: SpriteFormat::AlphaR8,
        upload: Some(AtlasUpload {
            width: 8,
            height: 8,
            pixels: Arc::new(vec![255u8; 64]),
        }),
    });
    // 4. Dashed CrispLine in bottom-right [68..124, 96]
    scene.push_line(LinePrimitive {
        from: [68.0, 96.0],
        to: [124.0, 96.0],
        color: Color4::WHITE,
        width: 4.0,
        cap: StrokeCap::Butt,
        dash_len: 10.0,
        gap_len: 10.0,
        dash_offset: 0.0,
    });

    let pixels = render_and_readback(&ctx, &target, &mut renderer, &scene);

    // Mesh 2x2 Gouraud verification: corners are Red/Green/Blue/White, diagonal center blends Green+Blue
    let mesh_tl = px(&pixels, 128, 8, 8);
    let mesh_tr = px(&pixels, 128, 56, 8);
    let mesh_bl = px(&pixels, 128, 8, 56);
    let mesh_br = px(&pixels, 128, 56, 56);
    let mesh_c = px(&pixels, 128, 32, 32);
    assert!(mesh_tl[0] > 170, "mesh_tl={mesh_tl:?}");
    assert!(mesh_tr[1] > 170, "mesh_tr={mesh_tr:?}");
    assert!(mesh_bl[2] > 170, "mesh_bl={mesh_bl:?}");
    assert!(
        mesh_br[0] > 170 && mesh_br[1] > 170 && mesh_br[2] > 170,
        "mesh_br={mesh_br:?}"
    );
    assert!(mesh_c[1] > 90 && mesh_c[2] > 90, "mesh_c={mesh_c:?}");

    // Exposed gray image (120 * 2^1 = 240)
    let img_c = px(&pixels, 128, 96, 32);
    assert!(img_c[0] > 200, "expected brightened image, got {img_c:?}");

    // Yellow R8Unorm sprite
    let spr_c = px(&pixels, 128, 24, 88);
    assert!(
        spr_c[0] > 230 && spr_c[1] > 230 && spr_c[2] < 20,
        "spr_c={spr_c:?}"
    );

    // Dashed line: x=73 (offset 5, inside first dash) is white; x=83 (offset 15, inside gap) is black
    assert!(px(&pixels, 128, 73, 96)[0] > 220);
    assert!(px(&pixels, 128, 83, 96)[0] < 20);
}

#[test]
fn painter_scene_adapter_and_gpu_render_backend_smoke() {
    // 1. PainterSceneAdapter smoke (OpenPencil & Zode widget contract)
    let (ctx, target, mut renderer) = headless_env(128, 128);
    let mut painter = PainterSceneAdapter::new(128, 128, 1.0);
    painter.set_clear_color(WColor::BLACK);
    painter.begin_frame();
    assert!(painter.supports_pixel_masks());
    painter.fill_round_rect(WRect::xywh(10.0, 10.0, 108.0, 40.0), 8.0, WColor::RED);
    painter.stroke_line(
        Point2D::new(10.0, 64.0),
        Point2D::new(118.0, 64.0),
        WColor::WHITE,
        2.0,
    );
    let text = TextLayout::single_run(
        "Hi",
        "Inter",
        16.0,
        jian_core::scene::Color::rgb(255, 255, 255),
        Point2D::ZERO,
    );
    painter.draw_text(&text, Point2D::new(16.0, 76.0));
    painter.push_blend_layer(ImageBlendMode::Screen);
    painter.fill_oval(WRect::xywh(70.0, 70.0, 40.0, 40.0), WColor::BLUE);
    painter.restore();
    painter.end_frame();

    let scene = painter.take_scene();
    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();
    assert!(px(&pixels, 128, 64, 30)[0] > 230); // red round rect
    assert!(px(&pixels, 128, 90, 90)[2] > 220); // blue oval via Screen layer

    // 2. GpuRenderBackend (`jian_core::render::RenderBackend`) smoke
    let mut backend = GpuRenderBackend::new_headless().expect("headless GpuRenderBackend");
    let mut surface = backend.new_surface(size(96.0, 96.0));
    backend.begin_frame(&mut surface, 0xff00_0000);
    backend.draw(&DrawOp::RoundedRect {
        rect: rect(8.0, 8.0, 80.0, 80.0),
        radii: BorderRadii::uniform(6.0),
        paint: Paint::solid(jian_core::scene::Color::rgb(30, 136, 229)),
    });
    backend.draw(&DrawOp::Path {
        commands: vec![
            PathCommand::MoveTo(point(24.0, 24.0)),
            PathCommand::LineTo(point(72.0, 24.0)),
            PathCommand::LineTo(point(48.0, 72.0)),
            PathCommand::Close,
        ],
        paint: Paint::solid(jian_core::scene::Color::rgb(255, 255, 255)),
    });
    backend.end_frame(&mut surface);
    assert!(
        backend.last_error().is_none(),
        "err={:?}",
        backend.last_error()
    );
    assert!(surface.sample_pixel(48, 40)[0] > 230); // white triangle center
    assert!(surface.sample_pixel(16, 48)[2] > 200); // blue rounded rect background
}
