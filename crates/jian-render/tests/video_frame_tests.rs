//! A playing video draws raw pictures through [`Painter::draw_video_frame`].

use std::sync::Arc;

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{GpuRenderer, PainterSceneAdapter};
use jian_widgets::{
    ImageAdjustments, ImageBlendMode, ImageDrawMode, Painter, Point2D, Rect, VideoFrame,
    VideoFramePlacement,
};

const EDGE: u32 = 32;

fn frame(id: u64, width: u32, height: u32, color: [u8; 4]) -> VideoFrame {
    VideoFrame {
        width,
        height,
        id,
        rgba: Arc::from(color.repeat((width * height) as usize)),
    }
}

fn center_after(
    ctx: &GpuContext,
    target: &OffscreenTarget,
    renderer: &mut GpuRenderer,
    picture: &VideoFrame,
) -> [u8; 4] {
    let mut painter = PainterSceneAdapter::new(EDGE, EDGE, 1.0);
    let drawn = painter.draw_video_frame(
        7,
        picture,
        VideoFramePlacement {
            rect: Rect {
                origin: Point2D::new(0.0, 0.0),
                size: Point2D::new(EDGE as f32, EDGE as f32),
            },
            mode: ImageDrawMode::Fill,
            adjustments: ImageAdjustments::default(),
            opacity: 1.0,
            corner_radius: 0.0,
            transform: None,
            blend_mode: ImageBlendMode::Normal,
            tile_scale: 1.0,
        },
    );
    assert!(drawn);
    renderer
        .render_to_offscreen(ctx, target, painter.scene())
        .unwrap();
    let pixels = target.readback_rgba8(ctx).unwrap();
    assert!(ctx.last_error().is_none());
    OffscreenTarget::sample_pixel(&pixels, EDGE, EDGE / 2, EDGE / 2)
}

#[test]
fn each_picture_replaces_the_one_before_it() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let target = OffscreenTarget::new(&ctx, EDGE, EDGE).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);
    let mut show = |picture: VideoFrame| center_after(&ctx, &target, &mut renderer, &picture);

    assert_eq!(show(frame(1, 16, 16, [255, 0, 0, 255])), [255, 0, 0, 255]);
    // Same size: written over the earlier texture.
    assert_eq!(show(frame(2, 16, 16, [0, 255, 0, 255])), [0, 255, 0, 255]);
    // Another size: a new texture under the same slot.
    assert_eq!(show(frame(3, 8, 4, [0, 0, 255, 255])), [0, 0, 255, 255]);
}

#[test]
fn a_picture_whose_bytes_do_not_match_its_size_is_not_drawn() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu context");
    let target = OffscreenTarget::new(&ctx, EDGE, EDGE).expect("offscreen target");
    let mut renderer = GpuRenderer::new(&ctx);
    let mut broken = frame(1, 16, 16, [255, 0, 0, 255]);
    broken.height = 32;
    // The placeholder is a neutral grey rather than a stray read of the bytes.
    let [r, g, b, _] = center_after(&ctx, &target, &mut renderer, &broken);
    assert!(r == g && g == b && r > 0);
}
