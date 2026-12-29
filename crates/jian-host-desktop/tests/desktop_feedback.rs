//! Desktop overlay, confirmation cleanup, focus/blur, and keyboard boundary.

use jian_core::action::services::FeedbackLevel;
use jian_core::action::{default_registry, execute_list_async};
use jian_core::geometry::point;
use jian_core::gesture::{PointerEvent, PointerPhase};
use jian_core::Runtime;
use jian_host_desktop::confirm_overlay::ConfirmOverlay;
use jian_host_desktop::DesktopHost;
use jian_ops_schema::document::PenDocument;
use serde_json::json;

#[test]
fn f01_toast_is_non_blocking_and_expires() {
    let overlay = ConfirmOverlay::default();
    assert!(overlay.toast_ops_at(800.0, 600.0, 1000).is_empty());
    overlay.show_toast_at("Saved", FeedbackLevel::Success, 500, 1000);
    assert_eq!(overlay.toast_deadline_ms(), Some(1500));
    assert!(!overlay.toast_ops_at(800.0, 600.0, 1200).is_empty());
    assert!(!overlay.tick_toast_at(1499));
    assert!(!overlay.toast_ops_at(800.0, 600.0, 1499).is_empty());
    assert!(overlay.tick_toast_at(1500));
    assert!(overlay.toast_ops_at(800.0, 600.0, 1500).is_empty());
    assert_eq!(overlay.toast_deadline_ms(), None);
}

#[test]
fn f02_alert_is_closable_by_key_and_click() {
    let overlay = ConfirmOverlay::default();
    overlay.show_alert("Title", "Message");
    assert!(overlay.is_alert_active());
    assert!(!overlay.draw_ops(800.0, 600.0).is_empty());
    assert!(overlay.handle_key("Enter"));
    assert!(!overlay.is_alert_active());
    assert!(overlay.draw_ops(800.0, 600.0).is_empty());
    overlay.show_alert("Title", "Message");
    assert!(overlay.handle_click(400.0, 300.0, 800.0, 600.0));
    assert!(!overlay.is_alert_active());
}

#[test]
fn f03_confirm_returns_once_and_cleanup_ignores_late_input() {
    let overlay = ConfirmOverlay::default();
    let (future, _) = overlay.present("Delete?", "Sure?");
    overlay.confirm();
    overlay.cancel();
    overlay.confirm();
    assert!(futures::executor::block_on(future), "first choice wins");
    assert!(!overlay.is_active());

    let (pending, _) = overlay.present("Pending", "Reload");
    overlay.cancel_active();
    assert!(!overlay.is_active());
    assert!(!overlay.handle_key("Enter"), "no late input is accepted");
    let (_new_future, _) = overlay.present("New", "Page");
    assert!(overlay.is_active());
    drop(pending);
    assert!(
        overlay.is_active(),
        "dropping an older future cannot clear the new dialog"
    );
}

fn runtime_doc() -> Runtime {
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"focus.demo",
        "app":{"id":"focus.demo","name":"Focus","version":"1","capabilities":[]},
        "children":[
            {"type":"text_input","id":"field","width":120,"height":30},
            {"type":"rectangle","id":"button","width":40,"height":40}
        ]
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    rt
}

fn run_actions(runtime: &Runtime, list: serde_json::Value) {
    let reg = default_registry();
    let registry = reg.borrow();
    let ctx = runtime.make_action_ctx();
    let out = futures::executor::block_on(execute_list_async(&registry, &list, &ctx));
    assert!(out.result.is_ok(), "{:?}", out.result);
}

#[test]
fn f04_focus_blur_and_dismiss_keyboard_boundary_are_observable() {
    let mut host = DesktopHost::new(runtime_doc(), "Focus");
    assert!(host.desktop_effect_sink_installed());
    run_actions(&host.runtime, json!([{"focus": {"nodeId": "field"}}]));
    assert!(host.drain_desktop_effects());
    assert_eq!(host.runtime.focused_widget_id().as_deref(), Some("field"));

    run_actions(&host.runtime, json!([{"blur": {}}]));
    assert!(host.drain_desktop_effects());
    assert_eq!(host.runtime.focused_widget_id(), None);

    run_actions(&host.runtime, json!([{"dismiss_keyboard": {}}]));
    assert!(host.drain_desktop_effects());
    assert!(host
        .runtime
        .load_warnings()
        .iter()
        .any(|warning| warning.contains("no software keyboard")));

    // Unknown focus target reports a diagnostic and never panics.
    run_actions(
        &host.runtime,
        json!([{"focus": {"nodeId": "missing-node"}}]),
    );
    assert!(host.drain_desktop_effects());
    assert!(host
        .runtime
        .load_warnings()
        .iter()
        .any(|warning| warning.contains("target node not found")));
}

#[test]
fn f06_close_cleanup_dismisses_pending_confirm_alert_and_effects_once() {
    let mut host = DesktopHost::new(runtime_doc(), "Close");
    let (pending, _) = host.confirm_overlay.present("Close?", "Pending");
    host.confirm_overlay.show_alert("Alert", "Still open");
    run_actions(&host.runtime, json!([{"focus": {"nodeId": "field"}}]));
    assert!(host.desktop_effect_sink_installed());
    host.dismiss_feedback_for_close();
    assert!(!host.confirm_overlay.is_active());
    assert!(!host.confirm_overlay.is_alert_active());
    assert!(!futures::executor::block_on(pending));
    assert!(!host.confirm_overlay.handle_key("Enter"));
    assert!(!host.drain_desktop_effects(), "queued effects are cleared");
    host.dismiss_feedback_for_close();
    assert!(!host.confirm_overlay.is_active());
}

#[cfg(feature = "feedback")]
#[test]
fn f05_delayed_confirm_shows_and_signals_repaint_without_new_input() {
    let schema: PenDocument = serde_json::from_value(json!({
        "version":"1.2","formatVersion":"1.2","id":"confirm.demo",
        "app":{"id":"confirm.demo","name":"Confirm","version":"1","capabilities":[]},
        "children":[{
            "type":"rectangle","id":"ask","x":0,"y":0,"width":100,"height":40,
            "events":{"onTap":[
                {"delay":{"ms":60000}},
                {"confirm":{"title":"'a'","message":"'b'"}}
            ]}
        }]
    }))
    .unwrap();
    let mut rt = Runtime::new_from_document(schema).unwrap();
    rt.build_layout((200.0, 100.0)).unwrap();
    rt.rebuild_spatial();
    let mut host = DesktopHost::new(rt, "Confirm");
    let initial_revision = host.confirm_overlay.revision();
    for phase in [PointerPhase::Down, PointerPhase::Up] {
        host.runtime
            .dispatch_pointer(PointerEvent::simple(1, phase, point(10.0, 10.0)));
    }
    host.runtime.pump(1);
    host.runtime.frame_presented();
    assert!(!host.confirm_overlay.is_active());

    host.runtime.pump(60_001);
    assert!(
        host.confirm_overlay.is_active(),
        "delayed confirm appears without new input"
    );
    assert!(!host.confirm_overlay.draw_ops(200.0, 100.0).is_empty());
    assert_ne!(
        host.confirm_overlay.revision(),
        initial_revision,
        "overlay display emits a repaint notification"
    );
    host.runtime.frame_presented();
    let settled = host.confirm_overlay.revision();
    let idle = host.runtime.pump(60_002);
    assert_eq!(
        host.confirm_overlay.revision(),
        settled,
        "idle event-loop turns must not keep repainting"
    );
    assert!(
        !idle.needs_paint,
        "runtime stays idle while waiting for input"
    );

    assert!(host.confirm_overlay.handle_key("Enter"));
    host.runtime.pump(60_003);
    assert!(!host.confirm_overlay.is_active());
    let after_confirm = host.confirm_overlay.revision();
    assert_ne!(
        after_confirm, settled,
        "closing the confirmation emits a repaint notification"
    );
    assert!(!host.confirm_overlay.handle_key("Escape"));
    assert_eq!(
        host.confirm_overlay.revision(),
        after_confirm,
        "late input after closing is ignored without repaint"
    );
}
