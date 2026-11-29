//! Unit tests for `run.rs` helpers and backend-generation tracking.

use crate::run::{build_debug_overlay, fullscreen_for_config};
use crate::DesktopHost;
use jian_core::render::DrawOp;
use jian_core::Runtime;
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
fn backend_recreation_bumps_generation() {
    let mut host = DesktopHost::new(Runtime::new(), "generation");
    assert_eq!(host.backend_generation, 0);

    host.recreate_backend_after_context_loss();
    assert_eq!(host.backend_generation, 1);
}
