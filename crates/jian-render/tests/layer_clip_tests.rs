//! Offscreen layers must stay inside the clip they were pushed under: an
//! opacity layer inside a clipping frame, and a backdrop-blur layer clipped to
//! its node's silhouette, may only change pixels inside that clip.

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    BlendMode, ClipShape, Color4, CornerRadii, GpuRenderer, QuadFill, RectF, RenderScene,
    SdfQuadPrimitive,
};

const W: u32 = 128;

fn headless_env() -> (GpuContext, OffscreenTarget, GpuRenderer) {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let target = OffscreenTarget::new(&ctx, W, W).expect("offscreen target");
    let renderer = GpuRenderer::new(&ctx);
    (ctx, target, renderer)
}

fn render(scene: &RenderScene) -> Vec<u8> {
    let (ctx, target, mut renderer) = headless_env();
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

fn fill(scene: &mut RenderScene, rect: RectF, color: Color4) {
    scene.push_sdf_quad(SdfQuadPrimitive {
        rect,
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(color),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.0,
        opacity: 1.0,
    });
}

fn round_clip(x: f32, y: f32, w: f32, h: f32, r: f32) -> ClipShape {
    ClipShape::RoundRect {
        rect: RectF::new(x, y, w, h),
        radii: CornerRadii([r; 4]),
    }
}

fn is_black(p: [u8; 4]) -> bool {
    p[0] < 12 && p[1] < 12 && p[2] < 12
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 40 && p[2] < 40
}

/// A full-canvas red bar drawn in an opacity layer under `clips`.
fn opacity_layer_scene(clips: &[ClipShape], nested_in_layer: bool) -> RenderScene {
    let mut scene = RenderScene::new(Color4::BLACK);
    if nested_in_layer {
        scene.push_composite_layer(None, 1.0, BlendMode::Normal);
    }
    scene.save();
    for clip in clips {
        scene.push_clip(clip.clone());
    }
    scene.push_composite_layer(None, 0.9, BlendMode::Normal);
    fill(
        &mut scene,
        RectF::new(0.0, 0.0, W as f32, W as f32),
        Color4::from_rgba_u8(255, 0, 0, 255),
    );
    scene.pop_layer();
    scene.restore();
    if nested_in_layer {
        scene.pop_layer();
    }
    scene
}

#[test]
fn top_level_opacity_layer_stays_inside_rounded_clip() {
    let pixels = render(&opacity_layer_scene(
        &[round_clip(32.0, 32.0, 64.0, 64.0, 8.0)],
        false,
    ));
    assert!(
        is_red(px(&pixels, 64, 64)),
        "inside={:?}",
        px(&pixels, 64, 64)
    );
    assert!(
        is_black(px(&pixels, 8, 64)),
        "left={:?}",
        px(&pixels, 8, 64)
    );
    assert!(
        is_black(px(&pixels, 120, 120)),
        "corner={:?}",
        px(&pixels, 120, 120)
    );
    // The rounded corner of the clip is cut, not just its bounding box.
    assert!(
        is_black(px(&pixels, 33, 33)),
        "rounded corner={:?}",
        px(&pixels, 33, 33)
    );
}

#[test]
fn nested_opacity_layer_stays_inside_stencil_clip_intersection() {
    // Two rounded clips promote to the stencil stack; the layer must keep only
    // their intersection (x 48..96, y 32..96).
    let clips = [
        round_clip(16.0, 32.0, 80.0, 64.0, 10.0),
        round_clip(48.0, 16.0, 64.0, 96.0, 10.0),
    ];
    for nested in [false, true] {
        let pixels = render(&opacity_layer_scene(&clips, nested));
        assert!(
            is_red(px(&pixels, 72, 64)),
            "nested={nested} inside={:?}",
            px(&pixels, 72, 64)
        );
        assert!(
            is_black(px(&pixels, 30, 64)),
            "nested={nested} only clip 1={:?}",
            px(&pixels, 30, 64)
        );
        assert!(
            is_black(px(&pixels, 104, 64)),
            "nested={nested} only clip 2={:?}",
            px(&pixels, 104, 64)
        );
        assert!(
            is_black(px(&pixels, 72, 8)),
            "nested={nested} above={:?}",
            px(&pixels, 72, 8)
        );
    }
}

#[test]
fn backdrop_blur_only_changes_pixels_under_its_clip() {
    // White left half, black right half: a sharp edge at x = 64 the whole way down.
    let mut scene = RenderScene::new(Color4::BLACK);
    fill(
        &mut scene,
        RectF::new(0.0, 0.0, 64.0, W as f32),
        Color4::from_rgba_u8(255, 255, 255, 255),
    );
    // A small frosted pill across the edge near the top.
    scene.save();
    scene.push_clip(round_clip(40.0, 8.0, 48.0, 32.0, 16.0));
    scene.push_backdrop_blur_layer(8.0);
    scene.pop_layer();
    scene.restore();
    let pixels = render(&scene);

    // Under the pill the edge is blurred into grey.
    let blurred = px(&pixels, 64, 24);
    assert!(
        blurred[0] > 30 && blurred[0] < 225,
        "edge under the pill should be blurred: {blurred:?}"
    );
    // Away from the pill the edge stays sharp.
    let left = px(&pixels, 62, 100);
    let right = px(&pixels, 65, 100);
    assert!(left[0] > 245, "left of edge below the pill={left:?}");
    assert!(is_black(right), "right of edge below the pill={right:?}");
}
