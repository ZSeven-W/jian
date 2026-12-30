//! Unit tests for `run.rs` helpers and backend-generation tracking.

use crate::confirm_overlay::ConfirmOverlay;
use crate::run::{
    build_debug_overlay, consume_overlay_change, fullscreen_for_config, initial_control_flow,
    next_control_flow,
};
use crate::DesktopHost;
use jian_core::render::DrawOp;
use jian_core::Runtime;
use std::time::{Duration, Instant};
use winit::event_loop::ControlFlow;
use winit::window::Fullscreen;

#[test]
fn fullscreen_off_returns_none() {
    assert!(fullscreen_for_config(false).is_none());
}

#[test]
fn fullscreen_on_returns_borderless_current_monitor() {
    match fullscreen_for_config(true) {
        Some(Fullscreen::Borderless(None)) => {}
        other => panic!("expected Borderless(None), got {other:?}"),
    }
}

#[test]
fn debug_overlay_emits_one_rect_and_one_text_op() {
    let ops = build_debug_overlay(1280, 720, 2.0, 17);
    assert_eq!(ops.len(), 2);
    assert!(matches!(ops[0], DrawOp::Rect { .. }));
    match &ops[1] {
        DrawOp::Text(run) => {
            assert!(run.content.contains("1280×720"));
            assert!(run.content.contains("scale 2.00"));
            assert!(run.content.contains("17 ops"));
        }
        other => panic!("expected text op, got {:?}", other),
    }
}

#[test]
fn debug_overlay_fractional_scale_renders_two_decimal_places() {
    let ops = build_debug_overlay(800, 600, 1.5, 0);
    match &ops[1] {
        DrawOp::Text(run) => assert!(run.content.contains("scale 1.50")),
        other => panic!("expected text op, got {:?}", other),
    }
}

#[test]
fn idle_loop_uses_blocking_wait_and_known_deadlines_use_wait_until() {
    assert!(matches!(initial_control_flow(false), ControlFlow::Wait));
    assert!(matches!(
        initial_control_flow(true),
        ControlFlow::WaitUntil(_)
    ));
    assert!(
        matches!(next_control_flow(None, None), ControlFlow::Wait),
        "an idle window must block instead of polling"
    );
    let now = Instant::now();
    let earliest = now + Duration::from_millis(10);
    let later = now + Duration::from_millis(40);
    match next_control_flow(Some(later), Some(earliest)) {
        ControlFlow::WaitUntil(at) => assert_eq!(at, earliest),
        other => panic!("expected WaitUntil, got {other:?}"),
    }
    match next_control_flow(None, Some(earliest)) {
        ControlFlow::WaitUntil(at) => assert_eq!(at, earliest),
        other => panic!("expected WaitUntil, got {other:?}"),
    }
}

#[test]
fn overlay_change_notification_requests_one_redraw_and_is_quiet_at_rest() {
    let overlay = ConfirmOverlay::default();
    let mut seen = overlay.revision();
    assert!(!consume_overlay_change(&overlay, &mut seen));
    let (_future, _) = overlay.present("Title", "Message");
    assert!(consume_overlay_change(&overlay, &mut seen));
    assert!(
        !consume_overlay_change(&overlay, &mut seen),
        "one visible change requires one repaint"
    );
    assert!(!consume_overlay_change(&overlay, &mut seen));
    overlay.cancel_active();
    assert!(consume_overlay_change(&overlay, &mut seen));
}

#[test]
fn backend_recreation_bumps_generation() {
    let mut host = DesktopHost::new(Runtime::new(), "generation");
    assert_eq!(host.backend_generation, 0);

    host.recreate_backend_after_context_loss();
    assert_eq!(host.backend_generation, 1);
}
