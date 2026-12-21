//! Merged glass blobs: a second lobe smoothly unions with the lens, so the
//! rim between two nearby shapes bridges into one liquid outline.

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    ClipShape, Color4, CornerRadii, GlassLobe, GlassParams, GpuRenderer, QuadFill, RectF,
    RenderScene, SdfQuadPrimitive,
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

/// Two 32 px discs, 16 px apart, refracting 4 px vertical stripes.
fn blob_scene(merge: bool) -> RenderScene {
    let a = RectF::new(24.0, 48.0, 32.0, 32.0);
    let b = RectF::new(72.0, 48.0, 32.0, 32.0);
    let mut scene = RenderScene::new(Color4::BLACK);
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
    scene.save();
    scene.push_clip(ClipShape::RoundRect {
        rect: RectF::new(24.0, 48.0, 80.0, 32.0),
        radii: CornerRadii::ZERO,
    });
    scene.push_glass_layer(
        0.0,
        GlassParams {
            rect: a,
            radii: CornerRadii([16.0; 4]),
            strength: 10.0,
            width: 12.0,
            dispersion: 0.0,
            merge: merge.then_some(GlassLobe {
                rect: b,
                radii: CornerRadii([16.0; 4]),
                smooth: 48.0,
            }),
        },
    );
    scene.pop_layer();
    scene.restore();
    scene
}

#[test]
fn a_merged_lobe_reshapes_the_lens_between_the_shapes_only() {
    let (single, merged) = (render(&blob_scene(false)), render(&blob_scene(true)));
    let px = |p: &[u8], x: u32| OffscreenTarget::sample_pixel(p, W, x, 64);
    // The main disc's far rim is out of the bridge's reach: unchanged.
    for x in 25..32 {
        assert_eq!(px(&single, x), px(&merged, x), "far rim x={x}");
    }
    // Between and into the second disc the lens now follows the blob.
    let changed = (56..90)
        .filter(|&x| px(&single, x)[0].abs_diff(px(&merged, x)[0]) > 100)
        .count();
    assert!(
        changed >= 4,
        "merge barely changed the bridge: {changed} px"
    );
}
