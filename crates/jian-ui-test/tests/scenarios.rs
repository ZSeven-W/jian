//! These tests deliberately use no OS window, timers, sleeps or GPU device.
use jian_gallery::{Gallery2App, GalleryTab, GALLERY_DENSITIES, GALLERY_THEME_MODES};
use jian_ui::{Entity, TestAppContext};
use jian_ui_test::Scenario;

fn gallery() -> (TestAppContext, Entity<Gallery2App>) {
    let mut cx = TestAppContext::new(1180., 820.);
    let view = cx.new_entity(|ctx| Gallery2App::new(ctx).unwrap());
    cx.mount_root_view(&view);
    (cx, view)
}

#[test]
fn replay_gallery_with_keyboard_unicode_and_resize() {
    let (mut cx, view) = gallery();
    let plan = Scenario::parse(include_str!("../scenarios/forms.json")).unwrap();
    let report = plan.run(&mut cx);
    assert!(report.ok, "{report:?}");
    assert_eq!(report.passed_steps, 12);
    let state = &view.read(&cx.app).forms.input;
    assert_eq!(state.read(&cx.app).value(), "设计稿 A");
}

#[test]
fn all_gallery_header_controls_remain_in_the_viewport() {
    let (mut cx, view) = gallery();
    let plan = Scenario::parse(include_str!("../scenarios/narrow.json")).unwrap();
    let report = plan.run(&mut cx);
    assert!(report.ok, "{report:?}");
    assert_eq!(view.read(&cx.app).active_tab, GalleryTab::Controls);
    for width in [360., 390., 599., 600., 759., 760., 820., 959., 960., 1180.] {
        cx.window.resize(width, 844., 1.);
        for (_, density, _) in GALLERY_DENSITIES {
            let frame = cx.click_on(density).unwrap();
            for id in GALLERY_DENSITIES
                .iter()
                .map(|i| i.1)
                .chain(GALLERY_THEME_MODES.iter().map(|i| i.1))
                .chain(GalleryTab::ALL.iter().map(|tab| tab.id()))
            {
                let r = frame.bounds(id).unwrap();
                assert!(
                    r.origin.x >= 0.
                        && r.origin.x + r.size.x <= width
                        && r.origin.y >= 0.
                        && r.origin.y + r.size.y <= 844.
                        && r.size.x > 0.
                        && r.size.y > 0.,
                    "{id} at {width}px ({density}): {r:?}"
                );
            }
        }
    }
}

#[test]
fn failure_stops_before_the_next_click_and_does_not_echo_input() {
    let (mut cx, view) = gallery();
    let plan = Scenario::parse(
        r#"{"steps":[
        {"op":"expect","role":"button","label":"Disabled","disabled":true},
        {"op":"click_role","role":"button","label":"Disabled"},
        {"op":"click","id":"kit-btn-primary"}
    ]}"#,
    )
    .unwrap();
    let report = plan.run(&mut cx);
    assert!(!report.ok);
    assert_eq!(report.passed_steps, 1);
    let failure = report.failure.unwrap();
    assert_eq!((failure.step, failure.op), (2, "click_role"));
    assert!(failure.message.contains("disabled"));
    assert_eq!(view.read(&cx.app).controls.primary_clicks, 0);

    let mismatch = Scenario::parse(
        r#"{"steps":[
        {"op":"click","id":"tab-forms"},
        {"op":"click","id":"kit-input-name"},
        {"op":"text","text":"sensitive"},
        {"op":"expect","role":"textInput","label":"Layer Name","value":"expected-value"}
    ]}"#,
    )
    .unwrap()
    .run(&mut cx);
    assert_eq!(mismatch.failure.as_ref().unwrap().step, 4);
    let data = serde_json::to_string(&mismatch).unwrap();
    assert!(!data.contains("sensitive") && !data.contains("expected-value"));
}

#[test]
fn malformed_plans_are_rejected_before_dispatch() {
    for invalid in [
        r#"{"steps":[]}"#,
        r#"{"steps":[{"op":"click","id":"btn","typo":true}]}"#,
        r#"{"steps":[{"op":"resize","width":0,"height":15}]}"#,
        r#"{"steps":[{"op":"key","key":"oops-xy"}]}"#,
        r#"{"steps":[{"op":"expect","role":"notARole","label":"Hi"}]}"#,
        r#"{"steps":[{"op":"eval","code":"any"}]}"#,
    ] {
        assert!(Scenario::parse(invalid).is_err(), "{invalid}");
    }
}
