use jian_ui::{accesskit::Role, prelude::*, TestAppContext};
#[derive(Default)]
struct Items {
    extra: bool,
    wide: bool,
    chosen: String,
}
impl Render for Items {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = v_flex().size_full().id("root");
        if self.extra {
            root = root.child(h_flex().h(20.).id("extra").child(text("First")));
        }
        for name in ["first", "last"] {
            let e = cx.entity();
            root = root.child(
                h_flex().id(name).h(45.).child(
                    div()
                        .id(format!("action-{name}"))
                        .w(if self.wide { 140. } else { 80. })
                        .h(30.)
                        .a11y_label("Open")
                        .a11y_role(Role::Button)
                        .on_click(move |_, _, app| {
                            e.update(app, |s, c| {
                                s.chosen = name.to_owned();
                                c.notify()
                            })
                        }),
                ),
            );
        }
        root
    }
}

#[test]
fn scoped_roles_survive_topology_style_and_viewport_changes() {
    let mut cx = TestAppContext::new(400., 240.);
    let view = cx.new_entity(|_| Items::default());
    cx.mount_root_view(&view);
    cx.window.set_incremental_layout(true);
    cx.window.set_profiling(true);
    let first = cx
        .inspect()
        .unwrap()
        .find(Role::Button, "Open", Some("last"))
        .unwrap()
        .key;
    assert!(cx.click_by_role(Role::Button, "Open").is_err());
    for i in 0..16 {
        cx.update_entity(&view, |v, c| {
            v.extra = i % 3 == 1;
            v.wide = i % 2 == 1;
            c.notify()
        });
        cx.window.resize(300. + i as f32, 225., 1.);
        let tree = cx.inspect().unwrap();
        let last = tree.find(Role::Button, "Open", Some("last")).unwrap();
        assert_eq!(last.key, first);
        assert_eq!(last.bounds.origin.y, if i % 3 == 1 { 65. } else { 45. });
        assert_eq!(last.bounds.size.x, if i % 2 == 1 { 140. } else { 80. });
        cx.click_by_role_in(Role::Button, "Open", Some("last"))
            .unwrap();
        assert_eq!(view.read(&cx.app).chosen, "last");
        let cached = cx.render_frame().unwrap();
        let stats = cx.window.frame_metrics().unwrap();
        assert_eq!(stats.layout_nodes, stats.reused_nodes);
        cx.window.set_incremental_layout(false);
        assert_eq!(
            cached.element_bounds,
            cx.render_frame().unwrap().element_bounds
        );
        cx.window.set_incremental_layout(true);
    }
}
#[test]
fn virtual_clock_runs_nested_deadlines_in_order_and_is_window_local() {
    use std::{cell::RefCell, rc::Rc};
    let mut a = TestAppContext::new(100., 50.);
    let mut b = TestAppContext::new(100., 50.);
    b.window.use_virtual_time();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let first = seen.clone();
    a.window.schedule_after(20, "first", move |w, _| {
        first.borrow_mut().push(w.virtual_time_ms().unwrap());
        w.schedule_after(7, "second", move |w, _| {
            first.borrow_mut().push(w.virtual_time_ms().unwrap())
        });
    });
    let skipped = a.window.schedule_after(30, "cancelled", |_, _| panic!());
    a.window.cancel_scheduled(skipped);
    a.window.advance_time(530, &mut a.app).unwrap();
    assert_eq!(*seen.borrow(), vec![20, 27]);
    assert!(a.window.pending_work().is_empty());
    assert!(!a.window.caret_visible() && b.window.caret_visible());
    assert_eq!(b.window.virtual_time_ms(), Some(0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn partial_repaint_reuses_only_unchanged_layers() {
    struct Canvas(u64);
    impl Render for Canvas {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let square = |id, x, color, revision| {
                div()
                    .id(id)
                    .absolute()
                    .left(x)
                    .top(4.)
                    .w(48.)
                    .h(48.)
                    .bg(color)
                    .cache_paint(id, revision)
            };
            div()
                .size_full()
                .bg(Color::BLACK)
                .child(square(10_u64, 4., Color::RED, 0))
                .child(square(
                    11_u64,
                    64.,
                    if self.0 == 0 {
                        Color::GREEN
                    } else {
                        Color::BLUE
                    },
                    self.0,
                ))
        }
    }
    let mut cx = TestAppContext::new(120., 60.);
    let view = cx.new_entity(|_| Canvas(0));
    cx.mount_root_view(&view);
    cx.window.set_profiling(true);
    let mut renderer = jian_render::OffscreenRenderer::new_headless().unwrap();
    for i in [0, 1, 1] {
        cx.update_entity(&view, |v, _| v.0 = i);
        let (_, pixels) = cx
            .render_wgpu_rgba8_with(&mut renderer, Color::BLACK)
            .unwrap();
        assert!(pixels.pixel(20, 20)[0] > 220);
        assert!(pixels.pixel(88, 20)[if i == 0 { 1 } else { 2 }] > 220);
        let m = cx.window.frame_metrics().unwrap();
        assert_eq!(m.cached_paints + m.painted_layers, 2);
        if i == 1 {
            assert!(m.cached_paints >= 1);
        }
    }
    assert_eq!(cx.window.frame_metrics().unwrap().cached_paints, 2);
}
