//! Integration tests for the 11 additional `jian-kit` atomic primitives
//! (`Switch`, `Checkbox`, `RadioGroup`, `Slider`, `SegmentedControl`, `Badge`,
//! `Toolbar`, `StatusBar`, `Avatar`, `Progress`, `Separator`) and the
//! `paint_bridge` (`paint_element_into`, `paint_element_with_app`, `paint_view_into`).

use std::cell::RefCell;
use std::rc::Rc;

use jian_a11y::accesskit::Role;
use jian_kit::prelude::*;
use jian_ui::prelude::*;
use jian_ui::{Modifiers, Painter, TestAppContext};
use jian_widgets::TextLayout;

fn center_of(r: Rect) -> (f32, f32) {
    (r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5)
}

#[test]
fn extra_controls_interact_respect_touch_density_and_emit_a11y_roles() {
    struct ExtraDemo {
        theme: Theme,
        switch_on: bool,
        checkbox_on: bool,
        radio_idx: usize,
        segment_idx: usize,
        slider: Entity<SliderState>,
    }

    impl Render for ExtraDemo {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let e_sw = cx.entity();
            let e_cb = cx.entity();
            let e_rd = cx.entity();
            let e_sg = cx.entity();
            let theme = self.theme;

            v_flex()
                .id("extra-root")
                .size_full()
                .p(12.0)
                .gap(8.0)
                .bg(theme.background)
                .child(
                    Toolbar::new("extra-toolbar", "Editor Actions")
                        .theme(theme)
                        .child(Avatar::new("extra-avatar", "OP", "OpenPencil User").theme(theme))
                        .child(Separator::vertical("extra-sep-v").theme(theme))
                        .child(
                            Badge::new("extra-badge", "Beta")
                                .variant(BadgeVariant::Accent)
                                .theme(theme),
                        )
                        .child(
                            SegmentedControl::new(
                                "extra-seg",
                                "Viewport Mode",
                                vec![
                                    SegmentItem::new("design", "Design"),
                                    SegmentItem::new("proto", "Prototype"),
                                ],
                                self.segment_idx,
                            )
                            .theme(theme)
                            .on_change(move |idx, _, app| {
                                e_sg.update(app, |this, tcx| {
                                    this.segment_idx = idx;
                                    tcx.notify();
                                });
                            }),
                        ),
                )
                .child(Separator::horizontal("extra-sep-h").theme(theme))
                .child(
                    Switch::new("extra-switch", "Snap Grid", self.switch_on)
                        .theme(theme)
                        .on_change(move |next, _, app| {
                            e_sw.update(app, |this, tcx| {
                                this.switch_on = next;
                                tcx.notify();
                            });
                        }),
                )
                .child(
                    Checkbox::new("extra-checkbox", "Clip Content", self.checkbox_on)
                        .theme(theme)
                        .on_change(move |next, _, app| {
                            e_cb.update(app, |this, tcx| {
                                this.checkbox_on = next;
                                tcx.notify();
                            });
                        }),
                )
                .child(
                    RadioGroup::new(
                        "extra-radio",
                        "Export Scale",
                        vec![RadioOption::new("1x", "1x"), RadioOption::new("2x", "2x")],
                        self.radio_idx,
                    )
                    .horizontal(true)
                    .theme(theme)
                    .on_change(move |idx, _, app| {
                        e_rd.update(app, |this, tcx| {
                            this.radio_idx = idx;
                            tcx.notify();
                        });
                    }),
                )
                .child(
                    Slider::new("extra-slider", "Corner Radius", self.slider.clone())
                        .width(200.0)
                        .theme(theme),
                )
                .child(
                    Progress::new("extra-progress", 0.65)
                        .label("Export Progress")
                        .theme(theme),
                )
                .child(
                    StatusBar::new("extra-status")
                        .theme(theme)
                        .left(text("Ready").size(12.0).color(theme.text_secondary))
                        .right(Badge::new("extra-status-badge", "wgpu").theme(theme)),
                )
        }
    }

    let mut cx = TestAppContext::new(720.0, 560.0);
    let slider = cx.new_entity(|_| SliderState::new(10.0, 0.0, 100.0).with_step(5.0));
    let view = cx.new_entity({
        let slider = slider.clone();
        move |_| ExtraDemo {
            theme: Theme::high_contrast_dark(Density::Touch),
            switch_on: false,
            checkbox_on: false,
            radio_idx: 0,
            segment_idx: 0,
            slider,
        }
    });
    cx.mount_root_view(&view);

    let snap = cx.render_frame().expect("render extra controls");

    // Touch density enforces >= 44px hit targets on interactive controls.
    assert!(snap.bounds("extra-switch").unwrap().size.y >= 44.0);
    assert!(snap.bounds("extra-checkbox").unwrap().size.y >= 44.0);
    assert!(snap.bounds("extra-slider").unwrap().size.y >= 44.0);

    // Click Switch, Checkbox, and Slider (at 75% width -> ~75.0).
    let (sx, sy) = center_of(snap.bounds("extra-switch").unwrap());
    assert!(cx.click(sx, sy));
    let (cx_pt, cy_pt) = center_of(snap.bounds("extra-checkbox").unwrap());
    assert!(cx.click(cx_pt, cy_pt));
    let sl_rect = snap.bounds("extra-slider").unwrap();
    assert!(cx.click(
        sl_rect.origin.x + sl_rect.size.x * 0.75,
        sl_rect.origin.y + sl_rect.size.y * 0.5
    ));

    assert!(cx.read_entity(&view, |v| v.switch_on));
    assert!(cx.read_entity(&view, |v| v.checkbox_on));
    let slider_val = cx.read_entity(&slider, |s| s.value());
    assert!(
        (slider_val - 75.0).abs() <= 5.0,
        "got slider_val={slider_val}"
    );

    // Keyboard ArrowRight steps Slider by `step` (5.0).
    let slider_fh = cx.read_entity(&slider, |s| s.focus_handle().clone());
    cx.window.focus(&slider_fh);
    assert!(cx.key_down("arrowright", Modifiers::empty()));
    assert!((cx.read_entity(&slider, |s| s.value()) - (slider_val + 5.0)).abs() < 0.01);

    // AccessKit roles present for every new primitive.
    let roles: Vec<Role> = snap.a11y_tree.nodes.iter().map(|(_, n)| n.role()).collect();
    for expected in [
        Role::Toolbar,
        Role::Switch,
        Role::CheckBox,
        Role::RadioGroup,
        Role::RadioButton,
        Role::Slider,
        Role::Status,
        Role::Image,
        Role::ProgressIndicator,
        Role::Splitter,
    ] {
        assert!(
            roles.contains(&expected),
            "missing AccessKit role {expected:?} in extra controls"
        );
    }
}

#[derive(Default)]
struct RecordingPainter {
    begins: usize,
    ends: usize,
    fills: usize,
    texts: Vec<String>,
}

impl Painter for RecordingPainter {
    fn begin_frame(&mut self) {
        self.begins += 1;
    }
    fn end_frame(&mut self) {
        self.ends += 1;
    }
    fn fill_rect(&mut self, _rect: Rect, _color: Color) {
        self.fills += 1;
    }
    fn stroke_rect(&mut self, _rect: Rect, _color: Color, _width: f32) {}
    fn draw_text(&mut self, layout: &TextLayout, _origin: Point2D) {
        if let Some(run) = layout.runs().first() {
            self.texts.push(run.content.clone());
        }
    }
    fn clip_rect(&mut self, _rect: Rect) {}
    fn stroke_line(&mut self, _from: Point2D, _to: Point2D, _color: Color, _width: f32) {}
    fn fill_round_rect(&mut self, _rect: Rect, _radius: f32, _color: Color) {
        self.fills += 1;
    }
    fn stroke_round_rect(&mut self, _rect: Rect, _radius: f32, _color: Color, _width: f32) {}
    fn stroke_svg_path(
        &mut self,
        _d: &str,
        _top_left: Point2D,
        _size: f32,
        _color: Color,
        _w: f32,
    ) {
    }
    fn save(&mut self) {}
    fn restore(&mut self) {}
    fn translate(&mut self, _offset: Point2D) {}
    fn resize(&mut self, _width: u32, _height: u32) {}
    fn dpi_scale(&self) -> f32 {
        1.0
    }
}

#[test]
fn paint_bridge_paints_element_and_view_into_active_painter_preserving_frame() {
    let theme = Theme::dark(Density::Default);
    let mut painter = RecordingPainter::default();
    painter.begin_frame();
    // Caller paints a background quad BEFORE calling `paint_element_into`.
    painter.fill_rect(
        Rect::xywh(0.0, 0.0, 320.0, 200.0),
        Color::rgb_u8(12, 16, 24),
    );
    let before_fills = painter.fills;

    let out = paint_element_into(
        &mut painter,
        Rect::xywh(40.0, 30.0, 200.0, 44.0),
        &theme,
        Button::new("bridge-btn", "Bridge Action")
            .primary()
            .theme(theme),
    )
    .expect("paint_element_into succeeds");

    // Frame must NOT have been reset or ended by `paint_element_into`.
    assert_eq!(painter.begins, 1);
    assert_eq!(painter.ends, 0);
    assert!(painter.fills > before_fills);
    assert!(painter.texts.iter().any(|t| t.contains("Bridge Action")));
    let btn_rect = out
        .element_bounds
        .get(&ElementId::name("bridge-btn"))
        .copied()
        .unwrap();
    assert!((btn_rect.origin.x - 40.0).abs() < 0.5);
    assert!((btn_rect.origin.y - 30.0).abs() < 0.5);
    assert!(out
        .a11y_tree
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Bridge Action")));

    // Stateful `paint_view_into` inside the SAME active painter frame!
    struct MiniView(Rc<RefCell<u32>>);
    impl Render for MiniView {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            *self.0.borrow_mut() += 1;
            Badge::new("mini-badge", "Live View")
                .variant(BadgeVariant::Success)
                .theme(Theme::dark(Density::Default))
        }
    }
    let renders = Rc::new(RefCell::new(0u32));
    let mut app = App::new();
    let mini = app.new_entity({
        let renders = Rc::clone(&renders);
        move |_| MiniView(renders)
    });
    let view_out = paint_view_into(
        &mut painter,
        Rect::xywh(40.0, 90.0, 140.0, 32.0),
        &theme,
        &mut app,
        &mini,
    )
    .expect("paint_view_into succeeds");
    assert_eq!(*renders.borrow(), 1);
    assert_eq!(painter.begins, 1);
    assert_eq!(painter.ends, 0);
    assert!(view_out
        .element_bounds
        .contains_key(&ElementId::name("mini-badge")));
    assert!(painter.texts.iter().any(|t| t.contains("Live View")));

    painter.end_frame();
    assert_eq!(painter.ends, 1);
}
