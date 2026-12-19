#![cfg(not(target_arch = "wasm32"))]
use jian_gallery::{mochi::Mochi, mochi_game::STEPS};
use jian_ui::{Modifiers, MouseButton, Point2D, WgpuWindowHost};

#[test]
fn dress_turn_play_jump_and_retry() {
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
    let mut tick = |host: &mut WgpuWindowHost| {
        time += 1. / 60.;
        host.update_entity(&view, |v, cx| {
            v.tick(time);
            cx.notify();
        });
    };
    for _ in 0..30 {
        tick(&mut host);
    }
    let original = shot(&mut host, "closet");
    click(&mut host, ("swatch", 1).into());
    let dressed = shot(&mut host, "mint");
    assert_ne!(original, dressed);
    click(&mut host, "turn".into());
    for _ in 0..22 {
        tick(&mut host);
    }
    shot(&mut host, "turn");
    click(&mut host, "play".into());
    shot(&mut host, "start");
    let cursor = Point2D::new(440., 430.);
    for i in 1..STEPS.len() {
        assert!(host.mouse_down(cursor, MouseButton::Left, Modifiers::empty(), 1));
        for _ in 0..75 {
            tick(&mut host);
            if host.read_entity(&view, |v| {
                v.game.as_ref().unwrap().charge() >= v.game.as_ref().unwrap().goal()
            }) {
                break;
            }
        }
        if i == 1 {
            shot(&mut host, "aim");
        }
        assert!(host.mouse_up(cursor, MouseButton::Left, Modifiers::empty()));
        for f in 0..85 {
            tick(&mut host);
            if i == 1 && f == 22 {
                shot(&mut host, "jump");
            }
        }
        assert_eq!(
            host.read_entity(&view, |v| v.game.as_ref().unwrap().score),
            i
        );
    }
    shot(&mut host, "clear");
    click(&mut host, "restart".into());
    assert_eq!(
        host.read_entity(&view, |v| v.game.as_ref().unwrap().score),
        0
    );
    click(&mut host, "home".into());
    assert!(host.read_entity(&view, |v| v.game.is_none()));
}
