use jian_host_ohos::{Input, PcWindow};
use jian_ui::{prelude::*, MouseButton};

const COUNTER: &str = r#"{
  "formatVersion":"1.2","version":"1.2","id":"sample",
  "app":{"id":"app.counter","name":"Counter","version":"1","capabilities":[]},
  "state":{"count":{"type":"int","default":0}},
  "children":[{"type":"rectangle","id":"press","x":80,"y":32,"width":100,"height":40,
    "semantics":{"role":"button","label":"Increment"},"events":{"onTap":[{"set":{"$app.count":"$app.count + 1"}}]}}]
}"#;
const INPUT: &str = r#"{
  "formatVersion":"1.2","version":"1.2","id":"entry",
  "app":{"id":"app.entry","name":"Input","version":"1","capabilities":[]},
  "state":{"name":{"type":"string","default":""}},
  "children":[{"type":"text_input","id":"name","x":10,"y":5,"width":200,"height":44,
    "bindings":{"bind:value":"$app.name"},"semantics":{"label":"Name"}}]
}"#;

fn click(host: &mut PcWindow, x: f32, y: f32) {
    for down in [true, false] {
        assert!(host.input(Input::Button(
            Point2D::new(x, y),
            MouseButton::Left,
            down,
            Modifiers::empty()
        )));
    }
}
#[test]
fn physical_size_logical_input_and_resume() {
    let mut host = PcWindow::scene_only(1600, 1000, 2.).unwrap();
    let view = host.load(COUNTER).unwrap();
    let report = host.frame().unwrap().unwrap();
    assert_eq!(report.physical_size.width, 1600);
    assert_eq!(host.ui().window().viewport_size(), (800., 500.));
    assert!(!host.accessibility().find_by_text("Increment").is_empty());
    click(&mut host, 100., 48.);
    host.resize(0, 0, 2.).unwrap();
    assert!(host.frame().unwrap().is_none());
    assert!(!host.input(Input::Commit("never")));
    host.resize(1500, 900, 1.5).unwrap();
    assert_eq!(host.ui().window().viewport_size(), (1000., 600.));
    assert!(host.load("{bad").is_err());
    host.frame().unwrap();
    assert_eq!(
        view.read(host.ui().app())
            .runtime()
            .state
            .app_get("count")
            .unwrap()
            .as_f64(),
        Some(1.)
    );
    for phase in [TouchPhase::Began, TouchPhase::Ended] {
        host.input(Input::Touch(Point2D::new(100., 48.), phase));
    }
    host.frame().unwrap();
    assert_eq!(
        view.read(host.ui().app())
            .runtime()
            .state
            .app_get("count")
            .unwrap()
            .as_f64(),
        Some(2.)
    );
}
#[test]
fn chinese_composition_and_focus_are_per_window() {
    let mut host = PcWindow::scene_only(1200, 800, 1.).unwrap();
    let mut second = PcWindow::scene_only(800, 600, 1.).unwrap();
    let field = host.load(INPUT).unwrap();
    second.load(INPUT).unwrap();
    second.frame().unwrap();
    host.frame().unwrap();
    click(&mut host, 40., 15.);
    assert!(host.wants_text());
    assert!(!second.wants_text());
    assert!(host.input(Input::Preedit("jian")));
    assert_eq!(host.ui().ime_preedit(), Some("jian"));
    assert_eq!(
        field
            .read(host.ui().app())
            .runtime()
            .state
            .app_get("name")
            .unwrap()
            .as_str(),
        Some("")
    );
    assert!(host.input(Input::Commit("简笔")));
    assert_eq!(
        field
            .read(host.ui().app())
            .runtime()
            .state
            .app_get("name")
            .unwrap()
            .as_str(),
        Some("简笔")
    );
    host.input(Input::Blur);
    assert!(!host.wants_text());
    assert!(!host.input(Input::Commit("stale")));
}
#[test]
fn keyboard_pointer_wheel_route_to_a_native_view() {
    #[derive(Default)]
    struct Inspector {
        focus: FocusHandle,
        wheel: f32,
        shortcut: bool,
    }
    impl Render for Inspector {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let field = self.focus.clone();
            let wheel = cx.entity();
            let keys = cx.entity();
            div()
                .id("inspector")
                .track_focus(&self.focus)
                .size_full()
                .on_click(move |_, w, _| w.focus(&field))
                .on_key_down(move |e, _, app| {
                    keys.update(app, |v, _| {
                        v.shortcut = e.keystroke.key == "s"
                            && e.keystroke.modifiers.contains(Modifiers::CONTROL);
                        v.shortcut
                    })
                })
                .on_scroll_wheel(move |e, _, app| {
                    wheel.update(app, |v, _| {
                        v.wheel += e.delta_y;
                        true
                    })
                })
        }
    }
    let mut host = PcWindow::scene_only(1200, 800, 2.).unwrap();
    let v = host.ui_mut().new_entity(|_| Inspector::default());
    host.ui_mut().mount_root_view(&v);
    host.frame().unwrap();
    let p = Point2D::new(50., 25.);
    host.input(Input::Move(p, Modifiers::empty()));
    assert_eq!(host.ui().window().mouse_position(), p);
    host.input(Input::Button(
        p,
        MouseButton::Left,
        true,
        Modifiers::empty(),
    ));
    host.input(Input::Button(
        p,
        MouseButton::Left,
        false,
        Modifiers::empty(),
    ));
    assert!(host.input(Input::Key("s", Modifiers::CONTROL, false)));
    assert!(host.input(Input::Scroll(p, Point2D::new(0., -24.), Modifiers::empty())));
    assert_eq!(
        host.ui().read_entity(&v, |s| (s.shortcut, s.wheel)),
        (true, -24.)
    );
}
#[test]
fn invalid_surfaces_fail_before_gpu_initialization() {
    assert!(PcWindow::scene_only(0, 100, 1.).is_err());
    assert!(PcWindow::scene_only(100, 200, f32::NAN).is_err());
    // SAFETY: the explicit null guard must reject before creating a surface.
    assert!(unsafe { PcWindow::from_native_window(std::ptr::null_mut(), 640, 480, 1.) }.is_err());
}

#[test]
fn native_bitmap_validates_size_resumes_and_copies_unaligned_rows() {
    let mut pc = PcWindow::offscreen(321, 145, 1.).unwrap();
    pc.load(COUNTER).unwrap();
    let mut pixels = vec![0; 321 * 145 * 4];
    assert!(pc.draw_into(&mut pixels[..16]).is_err());
    assert!(pc.draw_into(&mut pixels).unwrap().is_some());
    assert!(pixels.iter().any(|&v| v != 0));
    assert!(!pc.accessibility().find_by_text("Increment").is_empty());
    pc.resize(0, 0, 1.).unwrap();
    assert!(pc.draw_into(&mut pixels).unwrap().is_none());
    pc.resize(640, 320, 2.).unwrap();
    assert!(pc.draw_into(&mut pixels).is_err());
    pixels.resize(640 * 320 * 4, 0);
    assert!(pc.draw_into(&mut pixels).unwrap().is_some());
    assert_eq!(pc.ui().window().viewport_size(), (320., 160.));
}

#[test]
#[ignore = "local GPU timing, no portable threshold"]
fn bitmap_transfer_cost() {
    use std::{hint::black_box, time::Instant};
    let mut pc = PcWindow::offscreen(1920, 1080, 2.).unwrap();
    pc.load(COUNTER).unwrap();
    let mut dest = vec![0; 1920 * 1080 * 4];
    let mut read = Vec::new();
    let mut copy = Vec::new();
    for i in 0..33 {
        let start = Instant::now();
        let (_, frame) = pc.ui_mut().render_offscreen_frame().unwrap();
        let drawn = Instant::now();
        black_box(&mut dest).copy_from_slice(&frame);
        let copied = Instant::now();
        if i >= 3 {
            read.push((drawn - start).as_micros());
            copy.push((copied - drawn).as_micros());
        }
    }
    read.sort_unstable();
    copy.sort_unstable();
    println!(
        "{:?}, 1920x1080, 30 frames, median render+readback {} us, bitmap copy {} us",
        pc.ui().graphics_backend(),
        read[15],
        copy[15]
    );
}
