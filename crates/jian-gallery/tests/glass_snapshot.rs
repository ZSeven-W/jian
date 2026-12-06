//! Render the Liquid Glass tab to a PNG for eyeballing the material:
//!   JIAN_GALLERY_SNAPSHOT=/tmp/glass.png cargo test -p jian-gallery \
//!     --test glass_snapshot -- --ignored

use jian_gallery::{Gallery2App, GalleryTab};
use jian_ui::{Color, ElementId, Point2D, WgpuWindowHost};

#[test]
#[ignore = "writes a PNG; run on demand with JIAN_GALLERY_SNAPSHOT set"]
fn snapshot_liquid_glass_tab() {
    let Ok(path) = std::env::var("JIAN_GALLERY_SNAPSHOT") else {
        return;
    };
    let scale = 1.0;
    let (w, h) = (1180u32, 820u32);
    let (pw, ph) = ((w as f32 * scale) as u32, (h as f32 * scale) as u32);
    let mut host = WgpuWindowHost::new_offscreen(pw, ph, scale).expect("headless host");
    host.set_clear_color(Color::rgb_u8(8, 10, 14));
    let gallery = host.new_entity(|cx| Gallery2App::new(cx).expect("build Gallery2App"));
    host.mount_root_view(&gallery);
    let _ = host.render_offscreen_rgba8().expect("first frame");
    let tab = host
        .window()
        .element_bounds(&ElementId::from(GalleryTab::LiquidGlass.id().to_owned()))
        .expect("liquid glass tab button");
    assert!(host.click(Point2D::new(
        tab.origin.x + tab.size.x / 2.0,
        tab.origin.y + tab.size.y / 2.0,
    )));
    let (_, rgba) = host.render_offscreen_rgba8().expect("liquid glass frame");
    image::save_buffer(&path, &rgba, pw, ph, image::ExtendedColorType::Rgba8).expect("write png");
}
