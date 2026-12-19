#![cfg(not(target_arch = "wasm32"))]
use jian_gallery::mochi::Mochi;
use jian_ui::{Modifiers, MouseButton, Point2D, WgpuWindowHost};

#[test]
fn explore_rotate_zoom_and_resume_after_dressing() {
    let mut host = WgpuWindowHost::new_offscreen(1344, 888, 1.2).unwrap();
    let view = host.new_entity(|_| Mochi::default());
    host.mount_root_view(&view);
    let shot = |host: &mut WgpuWindowHost, label: &str| {
        let (_, pixels) = host.render_offscreen_rgba8().unwrap();
        if let Ok(folder) = std::env::var("JIAN_MOCHI_FRAMES") {
            image::save_buffer(
                format!("{folder}/{label}.png"),
                &pixels,
                1344,
                888,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        pixels
    };
    let click = |host: &mut WgpuWindowHost, id: jian_ui::ElementId| {
        let b = host.window().element_bounds(&id).unwrap();
        assert!(host.click(b.origin + b.size * 0.5));
    };
    let mut time = 0.;
    let mut tick = |host: &mut WgpuWindowHost, n: usize| {
        for _ in 0..n {
            time += 1. / 60.;
            host.update_entity(&view, |v, cx| {
                v.tick(time);
                cx.notify();
            });
        }
    };
    tick(&mut host, 25);
    let start = shot(&mut host, "courtyard");
    let p = Point2D::new(688., 401.);
    assert!(host.mouse_down(p, MouseButton::Left, Modifiers::empty(), 1));
    assert!(host.mouse_move(Point2D::new(345., 471.), Modifiers::empty()));
    assert!(host.mouse_up(p, MouseButton::Left, Modifiers::empty()));
    assert!(host.scroll_wheel(p, 0., 280., Modifiers::empty()));
    let side = shot(&mut host, "orbit");
    assert_ne!(start, side);
    let angle = host.read_entity(&view, |g| g.game.as_ref().unwrap().yaw);
    assert!(angle > 2.);
    click(&mut host, "home".into());
    let old = shot(&mut host, "closet");
    click(&mut host, ("swatch", 1).into());
    assert_ne!(old, shot(&mut host, "mint"));
    click(&mut host, "turn".into());
    tick(&mut host, 24);
    shot(&mut host, "turn");
    click(&mut host, "play".into());
    assert_eq!(
        host.read_entity(&view, |g| g.game.as_ref().unwrap().yaw),
        angle
    );
    shot(&mut host, "resume");
    click(&mut host, "restart".into());
    host.update_entity(&view, |v, _| v.key("w", true));
    tick(&mut host, 31);
    host.update_entity(&view, |v, _| v.key("space", true));
    tick(&mut host, 22);
    shot(&mut host, "airborne");
    assert!(host.read_entity(&view, |g| g.game.as_ref().unwrap().feet().y > 1.3));
}
