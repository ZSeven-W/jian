use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{test_harness::TargetError, TestAppContext};

#[derive(Default)]
struct Panel {
    hits: Vec<&'static str>,
    overlay: bool,
    disabled: bool,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |name: &'static str, label: &'static str| {
            let entity = cx.entity();
            div()
                .w(80.)
                .h(36.)
                .a11y_role(Role::Button)
                .a11y_label(label)
                .on_click(move |_, _, app| {
                    entity.update(app, |view, cx| {
                        view.hits.push(name);
                        cx.notify();
                    });
                })
        };
        div()
            .relative()
            .size_full()
            .child(
                button("save", "Save")
                    .id("save")
                    .absolute()
                    .left(20.)
                    .top(10.)
                    .a11y_disabled(self.disabled)
                    .child(div().id("decoration").size_full()),
            )
            .child(button("anonymous", "No ID").absolute().left(110.).top(10.))
            .child(
                button("one", "Repeated")
                    .id("dup")
                    .absolute()
                    .left(10.)
                    .top(60.),
            )
            .child(
                button("two", "Repeated")
                    .id("dup")
                    .absolute()
                    .left(110.)
                    .top(60.),
            )
            .child(
                button("offscreen", "Far")
                    .id("far")
                    .absolute()
                    .left(280.)
                    .top(60.),
            )
            .child(
                div()
                    .absolute()
                    .left(0.)
                    .top(110.)
                    .w(24.)
                    .h(40.)
                    .overflow_hidden()
                    .child(button("clipped", "Clip").id("clip").absolute().left(10.)),
            )
            .child(
                button("below", "Below")
                    .id("below")
                    .absolute()
                    .left(120.)
                    .top(110.),
            )
            .child(
                button("above", "Above")
                    .id("above")
                    .absolute()
                    .left(120.)
                    .top(110.),
            )
            .when(self.overlay, |root| {
                root.child(
                    deferred(div().id("shade").w(100.).h(50.).block_mouse())
                        .with_priority(5)
                        .with_bounds(Rect::xywh(0., 0., 100., 50.)),
                )
            })
    }
}

#[test]
fn strict_clicks_reject_wrong_targets_before_dispatch() {
    let mut cx = TestAppContext::new(250., 170.);
    let view = cx.new_entity(|_| Panel::default());
    cx.mount_root_view(&view);
    assert!(matches!(
        cx.click_on("missing"),
        Err(TargetError::Missing(_))
    ));
    assert!(matches!(cx.click_on("dup"), Err(TargetError::Ambiguous(_))));
    assert!(matches!(
        cx.click_by_role(Role::Button, "Repeated"),
        Err(TargetError::Ambiguous(_))
    ));
    assert!(matches!(
        cx.click_on("decoration"),
        Err(TargetError::NotClickable(_))
    ));
    assert!(matches!(
        cx.click_on("far"),
        Err(TargetError::NotVisible(_))
    ));
    assert!(
        matches!(cx.click_on("below"), Err(TargetError::Blocked { blocker, .. }) if blocker == "id=above")
    );
    cx.update_entity(&view, |v, _| v.overlay = true);
    assert!(
        matches!(cx.click_on("save"), Err(TargetError::Blocked { blocker, .. }) if blocker == "id=shade")
    );
    cx.update_entity(&view, |v, _| {
        v.overlay = false;
        v.disabled = true;
    });
    assert!(matches!(
        cx.click_by_role(Role::Button, "Save"),
        Err(TargetError::Disabled(_))
    ));
    assert!(matches!(cx.click_on("save"), Err(TargetError::Disabled(_))));
    assert!(cx.read_entity(&view, |v| v.hits.is_empty()));
}

#[test]
fn fresh_layout_respects_clipping_and_decoration_and_can_target_anonymous_controls() {
    let mut cx = TestAppContext::new(250., 170.);
    let view = cx.new_entity(|_| Panel::default());
    cx.mount_root_view(&view);
    let frame = cx.click_on("save").unwrap();
    assert!(frame.by_role(Role::Button, "Save").is_ok());
    cx.click_by_role(Role::Button, "No ID").unwrap();
    cx.click_on("clip").unwrap();
    assert!(cx.window.mouse_position().x < 24.);
    cx.window.resize(300., 170., 2.);
    cx.click_on("far").unwrap();
    assert!(cx.window.mouse_position().x < 300.);
    assert_eq!(
        cx.read_entity(&view, |v| v.hits.clone()),
        ["save", "anonymous", "clipped", "offscreen"]
    );
}
