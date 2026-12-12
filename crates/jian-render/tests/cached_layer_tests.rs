//! Retained cached layers: recorded once through `PainterSceneAdapter`,
//! then drawn on later frames from the renderer's resident texture alone.

use jian_gpu::{GpuConfig, GpuContext, OffscreenTarget};
use jian_render::{GpuRenderer, PainterSceneAdapter, RenderScene};
use jian_widgets::{Color, Painter, Point2D, Rect};

const DPI: f32 = 2.0;
const LOGICAL: u32 = 100;
const KEY: u64 = 0x5157;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        origin: Point2D::new(x, y),
        size: Point2D::new(w, h),
    }
}

fn render(
    ctx: &GpuContext,
    target: &OffscreenTarget,
    renderer: &mut GpuRenderer,
    paint: impl FnOnce(&mut PainterSceneAdapter),
) -> Vec<u8> {
    let mut adapter = PainterSceneAdapter::new(LOGICAL, LOGICAL, DPI);
    adapter.set_resident_cached_layers(renderer.cached_layer_keys());
    adapter.set_clear_color(Color::BLACK);
    Painter::begin_frame(&mut adapter);
    paint(&mut adapter);
    Painter::end_frame(&mut adapter);
    let scene: RenderScene = adapter.take_scene().into_dpi_scaled(DPI);
    renderer
        .render_to_offscreen(ctx, target, &scene)
        .expect("render");
    target.readback_rgba8(ctx).expect("readback")
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 40 && p[2] < 40
}

fn is_black(p: [u8; 4]) -> bool {
    p[0] < 20 && p[1] < 20 && p[2] < 20
}

#[test]
fn layer_records_once_and_redraws_from_the_resident_texture() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let side = (LOGICAL as f32 * DPI) as u32;
    let target = OffscreenTarget::new(&ctx, side, side).expect("target");
    let mut renderer = GpuRenderer::new(&ctx);
    let px = |pixels: &[u8], x: f32, y: f32| {
        OffscreenTarget::sample_pixel(pixels, side, (x * DPI) as u32, (y * DPI) as u32)
    };

    // Frame 1: record. Content overflowing the layer bounds is cut to them.
    let first = render(&ctx, &target, &mut renderer, |p| {
        assert!(p.supports_cached_layers());
        assert!(!p.draw_cached_layer(KEY, rect(10.0, 10.0, 40.0, 40.0)));
        assert!(p.begin_cached_layer(KEY, rect(10.0, 10.0, 40.0, 40.0)));
        p.fill_rect(rect(0.0, 0.0, 100.0, 100.0), Color::rgb_u8(255, 0, 0));
        p.end_cached_layer();
        assert!(p.draw_cached_layer(KEY, rect(10.0, 10.0, 40.0, 40.0)));
    });
    assert!(is_red(px(&first, 30.0, 30.0)));
    assert!(is_black(px(&first, 5.0, 5.0)));
    assert!(is_black(px(&first, 70.0, 70.0)));
    assert_eq!(renderer.cached_layer_keys(), vec![KEY]);

    // Frame 2: nothing re-recorded; the same pixels land at a new offset.
    let second = render(&ctx, &target, &mut renderer, |p| {
        assert!(p.draw_cached_layer(KEY, rect(50.0, 50.0, 40.0, 40.0)));
        assert!(!p.draw_cached_layer(KEY + 1, rect(0.0, 0.0, 10.0, 10.0)));
    });
    assert!(is_red(px(&second, 70.0, 70.0)));
    assert!(is_black(px(&second, 30.0, 30.0)));

    renderer.release_cached_layers();
    assert!(renderer.cached_layer_keys().is_empty());
}

#[test]
fn oversized_layers_are_refused_so_callers_paint_directly() {
    let mut adapter = PainterSceneAdapter::new(LOGICAL, LOGICAL, DPI);
    let edge = jian_render::MAX_CACHED_LAYER_EDGE_PX as f32 / DPI + 1.0;
    assert!(!adapter.begin_cached_layer(KEY, rect(0.0, 0.0, edge, 10.0)));
    assert!(adapter.begin_cached_layer(KEY, rect(0.0, 0.0, 10.0, 10.0)));
    // A second layer cannot nest inside the one recording.
    assert!(!adapter.begin_cached_layer(KEY + 1, rect(0.0, 0.0, 10.0, 10.0)));
    adapter.end_cached_layer();
}

#[test]
fn a_layer_can_start_from_the_previous_layer_and_repaint_only_a_strip() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let side = (LOGICAL as f32 * DPI) as u32;
    let target = OffscreenTarget::new(&ctx, side, side).expect("target");
    let mut renderer = GpuRenderer::new(&ctx);
    let px = |pixels: &[u8], x: f32, y: f32| {
        OffscreenTarget::sample_pixel(pixels, side, (x * DPI) as u32, (y * DPI) as u32)
    };
    let (old, new) = (KEY, KEY + 1);

    // Layer A: red over its whole extent.
    render(&ctx, &target, &mut renderer, |p| {
        assert!(p.begin_cached_layer(old, rect(0.0, 0.0, 60.0, 60.0)));
        p.fill_rect(rect(0.0, 0.0, 60.0, 60.0), Color::rgb_u8(255, 0, 0));
        p.end_cached_layer();
        assert!(p.draw_cached_layer(old, rect(0.0, 0.0, 60.0, 60.0)));
    });

    // Layer B, 20 px further right: A's pixels shifted in, plus a fresh
    // green strip only where A does not reach.
    let frame = render(&ctx, &target, &mut renderer, |p| {
        assert!(p.begin_cached_layer(new, rect(20.0, 0.0, 60.0, 60.0)));
        assert!(!p.draw_cached_layer(new, rect(20.0, 0.0, 60.0, 60.0)));
        assert!(p.draw_cached_layer(old, rect(0.0, 0.0, 60.0, 60.0)));
        p.save();
        p.clip_rect(rect(60.0, 0.0, 20.0, 60.0));
        p.fill_rect(rect(0.0, 0.0, 100.0, 100.0), Color::rgb_u8(0, 255, 0));
        p.restore();
        p.end_cached_layer();
        assert!(p.draw_cached_layer(new, rect(20.0, 0.0, 60.0, 60.0)));
    });
    assert!(is_black(px(&frame, 10.0, 30.0)));
    assert!(is_red(px(&frame, 30.0, 30.0)));
    assert!(is_red(px(&frame, 59.0, 30.0)));
    let green = px(&frame, 70.0, 30.0);
    assert!(green[1] > 200 && green[0] < 40, "{green:?}");
    assert!(is_black(px(&frame, 90.0, 30.0)));
}

#[test]
fn the_edge_cap_follows_what_the_host_reports() {
    let mut adapter = PainterSceneAdapter::new(LOGICAL, LOGICAL, DPI);
    let wide = rect(0.0, 0.0, 3000.0, 10.0);
    assert!(!adapter.begin_cached_layer(KEY, wide));
    adapter.set_max_cached_layer_edge_px(8192);
    assert!(adapter.begin_cached_layer(KEY, wide));
    adapter.end_cached_layer();
}
