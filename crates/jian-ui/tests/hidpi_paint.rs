//! A HiDPI host paints logical px at `scale_factor` times their size, so what
//! is drawn lines up with where clicks (in logical px) land.

use jian_ui::prelude::*;
use jian_ui::WgpuWindowHost;

struct Probe;

impl Render for Probe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(Color::rgb_u8(0, 0, 0)).child(
            div()
                .id("probe")
                .absolute()
                .top(100.0)
                .left(100.0)
                .w(100.0)
                .h(100.0)
                .bg(Color::rgb_u8(255, 0, 0)),
        )
    }
}

fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn retina_host_paints_logical_px_at_twice_the_size() {
    let (pw, ph) = (600u32, 400u32);
    let mut host = WgpuWindowHost::new_offscreen(pw, ph, 2.0).expect("headless host");
    let probe = host.new_entity(|_| Probe);
    host.mount_root_view(&probe);
    let (_, rgba) = host.render_offscreen_rgba8().expect("frame");
    // Logical (100..200, 100..200) covers physical (200..400, 200..400).
    assert!(
        px(&rgba, pw, 300, 300)[0] > 200,
        "inside: {:?}",
        px(&rgba, pw, 300, 300)
    );
    assert!(
        px(&rgba, pw, 390, 390)[0] > 200,
        "far corner: {:?}",
        px(&rgba, pw, 390, 390)
    );
    assert!(
        px(&rgba, pw, 150, 150)[0] < 40,
        "outside: {:?}",
        px(&rgba, pw, 150, 150)
    );
}

#[test]
fn reused_capture_tracks_resizes_and_dpr_without_stale_pixels() {
    let mut cx = jian_ui::TestAppContext::new(300., 200.);
    let probe = cx.new_entity(|_| Probe);
    cx.mount_root_view(&probe);
    let mut renderer = jian_render::OffscreenRenderer::new_headless().unwrap();
    let clear = Color::rgb_u8(12, 34, 56);
    for (w, h, dpr) in [(300, 200, 1), (310, 210, 2), (300, 200, 1)] {
        cx.window.resize(w as f32, h as f32, dpr as f32);
        let (layout, frame) = cx.render_wgpu_rgba8_with(&mut renderer, clear).unwrap();
        assert_eq!(
            layout.bounds("probe"),
            Some(Rect::xywh(100., 100., 100., 100.))
        );
        assert_eq!((frame.width, frame.height), (w * dpr, h * dpr));
        assert!(frame.pixel(150 * dpr, 150 * dpr)[0] > 200);
        assert!(frame.pixel(50 * dpr, 50 * dpr)[0] < 40);
    }
}
