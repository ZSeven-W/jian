use jian_ui::prelude::*;
use jian_ui::WgpuWindowHost;
use std::sync::Arc;

struct Labels;
const CAPTION: &str = "อัตโนมัติ · Tự động · 自动";

impl Render for Labels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_center()
            .child(text(CAPTION).id("caption").size(14.).weight(550).measured())
    }
}

#[test]
fn label_layout_reuses_the_window_font_cache_at_both_scales() {
    let mut host = WgpuWindowHost::new_scene_only(900, 160, 1.);
    let entity = host.new_entity(|_| Labels);
    host.mount_root_view(&entity);
    let metrics = Arc::clone(host.window().text_engine());
    let expected = metrics
        .measure_text_family_styled(CAPTION, 14., "sans-serif", 550, false)
        .ceil();
    assert!(expected > 0.);
    for scale in [1., 2.] {
        let hits = metrics.measure_cache_hits();
        host.resize((900. * scale) as u32, (160. * scale) as u32, scale)
            .unwrap();
        host.render_scene().unwrap();
        let b = host.window().element_bounds(&"caption".into()).unwrap();
        assert!((b.size.x - expected).abs() <= 1.);
        assert!(metrics.measure_cache_hits() > hits);
        assert!(Arc::ptr_eq(host.window().text_engine(), &metrics));
    }
}
