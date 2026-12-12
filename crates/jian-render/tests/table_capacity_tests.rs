//! One frame may push far more than 2048 transforms and clip scopes. Every
//! cell below has its own translation and its own clip; when the tables
//! capped at 2048 entries, every later cell reused the last entry and the
//! bottom of the grid stayed empty.

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{
    Affine2D, ClipShape, Color4, CornerRadii, GpuRenderer, QuadFill, RectF, RenderScene,
    SdfQuadPrimitive,
};

const SIZE: u32 = 128;
const CELL: u32 = 2;

#[test]
fn thousands_of_clipped_cells_each_keep_their_own_clip_and_transform() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let target = OffscreenTarget::new(&ctx, SIZE, SIZE).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);
    let mut scene = RenderScene::new(Color4::BLACK);
    let per_edge = SIZE / CELL;
    for cy in 0..per_edge {
        for cx in 0..per_edge {
            scene.save();
            scene.concat_transform(Affine2D::translation(
                (cx * CELL) as f32,
                (cy * CELL) as f32,
            ));
            scene.push_clip(ClipShape::Rect(RectF::new(
                0.0,
                0.0,
                CELL as f32,
                CELL as f32,
            )));
            // Oversized quad: only the clip keeps it inside its cell.
            scene.push_sdf_quad(SdfQuadPrimitive {
                rect: RectF::new(-4.0, -4.0, 10.0, 10.0),
                radii: CornerRadii([0.0; 4]),
                fill: QuadFill::Solid(Color4::from_rgba_u8(
                    (cx * 4) as u8,
                    200,
                    (cy * 4) as u8,
                    255,
                )),
                stroke_color: Color4::TRANSPARENT,
                stroke_width: 0.0,
                opacity: 1.0,
            });
            scene.restore();
        }
    }
    renderer
        .render_to_offscreen(&ctx, &target, &scene)
        .expect("render");
    let pixels = target.readback_rgba8(&ctx).expect("readback");
    for cy in 0..per_edge {
        for cx in 0..per_edge {
            let p = OffscreenTarget::sample_pixel(&pixels, SIZE, cx * CELL, cy * CELL);
            assert!(
                p[1] > 150
                    && (p[0] as i32 - (cx * 4) as i32).abs() <= 2
                    && (p[2] as i32 - (cy * 4) as i32).abs() <= 2,
                "cell ({cx}, {cy}) painted {p:?}"
            );
        }
    }
}
