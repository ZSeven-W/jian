//! Local A/B probe. Time device creation and readback, excluding tab selection.
#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("This comparison requires a native wgpu adapter.");
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use jian_gallery::{Gallery2App, GalleryTab};
    use jian_render::OffscreenRenderer;
    use jian_ui::{Color, TestAppContext};
    use std::time::Instant;
    let mut cx = TestAppContext::new(1180., 820.);
    let view = cx.new_entity(|ctx| Gallery2App::new(ctx).unwrap());
    cx.mount_root_view(&view);
    let mut samples = vec![];
    let mut pairs = 0;
    for pass in 0..4 {
        let mut renderer = None;
        let mut elapsed = [0u128; 2];
        for tab in GalleryTab::ALL {
            cx.click_on(tab.id()).unwrap();
            assert_eq!(view.read(&cx.app).active_tab, tab);
            let mut pair = Vec::new();
            for mode in [pass % 2, 1 - pass % 2] {
                let start = Instant::now();
                let bg = Color::rgb_u8(0, 0, 0);
                let (_, frame) = if mode == 0 {
                    cx.render_wgpu_rgba8(bg).unwrap()
                } else {
                    let r =
                        renderer.get_or_insert_with(|| OffscreenRenderer::new_headless().unwrap());
                    cx.render_wgpu_rgba8_with(r, bg).unwrap()
                };
                elapsed[mode] += start.elapsed().as_micros();
                pair.push(frame.rgba8);
            }
            let mismatches = pair[0].iter().zip(&pair[1]).filter(|(a, b)| a != b).count();
            assert_eq!(pair[0].len(), 1180 * 820 * 4);
            assert_eq!(pair[0].len(), pair[1].len());
            assert_eq!(mismatches, 0, "{tab:?} different RGBA bytes");
            pairs += 1;
        }
        samples.push(elapsed);
    }
    println!(
        "{}",
        serde_json::json!({"us_per_six_tabs":samples,"pairs":pairs,"different_bytes":0})
    );
}
