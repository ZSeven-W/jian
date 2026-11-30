//! Tests for `winit 0.30` split mouse/touch and `winit 0.31` unified pointer
//! normalization in `jian_platform::winit_compat`.

use jian_platform::{
    Modifiers, MouseButton, PlatformEvent, PointerKind, PointerPhase, Winit30ElementState,
    Winit30Force, Winit30MouseButton, Winit30PointerEvent, Winit30TouchPhase,
    Winit31PointerEventLike, Winit31PointerPhase, Winit31PointerSource, Winit31Tilt,
    Winit31UnifiedPointer, WinitPointerNormalizer, WINIT_MOUSE_POINTER_ID,
};

#[test]
fn winit30_mouse_and_touch_map_to_unified_platform_pointer() {
    let mut norm = WinitPointerNormalizer::new(2.0);
    assert_eq!(norm.dpr(), 2.0);
    assert!(norm
        .translate_winit30(Winit30PointerEvent::ModifiersChanged(Modifiers {
            shift: true,
            ctrl: false,
            alt: false,
            meta: false,
        }))
        .is_none());

    let Some(PlatformEvent::Pointer(hover)) =
        norm.translate_winit30(Winit30PointerEvent::CursorMoved {
            physical_x: 200.0,
            physical_y: 100.0,
            timestamp_ms: 10.0,
        })
    else {
        panic!("expected hover pointer");
    };
    assert_eq!(hover.pointer_id, WINIT_MOUSE_POINTER_ID);
    assert_eq!(hover.kind, PointerKind::Mouse);
    assert_eq!(hover.phase, PointerPhase::Hover);
    assert_eq!((hover.x, hover.y), (100.0, 50.0));
    assert!(hover.modifiers.shift);

    let Some(PlatformEvent::Pointer(down)) =
        norm.translate_winit30(Winit30PointerEvent::MouseInput {
            state: Winit30ElementState::Pressed,
            button: Winit30MouseButton::Left,
            timestamp_ms: 12.0,
        })
    else {
        panic!("expected mouse down");
    };
    assert_eq!(down.phase, PointerPhase::Down);
    assert_eq!(down.button, Some(MouseButton::Left));
    assert_eq!(down.pressure, 1.0);

    let Some(PlatformEvent::Pointer(drag)) =
        norm.translate_winit30(Winit30PointerEvent::CursorMoved {
            physical_x: 240.0,
            physical_y: 120.0,
            timestamp_ms: 16.0,
        })
    else {
        panic!("expected mouse drag");
    };
    assert_eq!(drag.phase, PointerPhase::Move);
    assert_eq!((drag.x, drag.y), (120.0, 60.0));

    // Touch ID 0 maps to pointer_id 1 so it never collides with mouse ID 0.
    let Some(PlatformEvent::Pointer(touch)) = norm.translate_winit30(Winit30PointerEvent::Touch {
        id: 0,
        phase: Winit30TouchPhase::Started,
        physical_x: 300.0,
        physical_y: 400.0,
        force: Some(Winit30Force::Calibrated {
            force: 2.5,
            max_possible_force: 5.0,
            altitude_angle: None,
        }),
        timestamp_ms: 20.0,
    }) else {
        panic!("expected touch down");
    };
    assert_eq!(touch.pointer_id, 1);
    assert_eq!(touch.kind, PointerKind::Touch);
    assert_eq!(touch.phase, PointerPhase::Down);
    assert!((touch.pressure - 0.5).abs() < 1e-5);
    assert!(touch.is_primary);
}

#[test]
fn winit31_unified_stylus_preserves_kind_pressure_and_tilt() {
    let mut norm = WinitPointerNormalizer::new(2.0);
    let pen_down = Winit31UnifiedPointer {
        source: Winit31PointerSource::TabletTool {
            tool_id: 41,
            is_eraser: false,
        },
        phase: Winit31PointerPhase::ButtonDown,
        physical_x: 640.0,
        physical_y: 360.0,
        pressure: Some(0.72),
        tilt: Some(Winit31Tilt {
            tilt_x_deg: -18.5,
            tilt_y_deg: 24.0,
        }),
        button: Some(MouseButton::Left),
        is_primary: true,
        timestamp_ms: 100.0,
    };
    let Some(PlatformEvent::Pointer(ev)) = norm.translate_winit31(&pen_down) else {
        panic!("expected unified pen down");
    };
    assert_eq!(ev.pointer_id, 42);
    assert_eq!(ev.kind, PointerKind::Pen);
    assert_eq!(ev.phase, PointerPhase::Down);
    assert_eq!((ev.x, ev.y), (320.0, 180.0));
    assert!((ev.pressure - 0.72).abs() < 1e-5);
    assert_eq!(ev.tilt, Some((-18.5, 24.0)));
    assert_eq!(ev.button, Some(MouseButton::Left));

    // Hovering stylus with zero pressure maps to PointerPhase::Hover.
    let pen_hover = Winit31UnifiedPointer {
        phase: Winit31PointerPhase::Moved,
        pressure: Some(0.0),
        button: None,
        ..pen_down
    };
    let Some(PlatformEvent::Pointer(hover)) = norm.translate_winit31(&pen_hover) else {
        panic!("expected unified pen hover");
    };
    assert_eq!(hover.phase, PointerPhase::Hover);
    assert_eq!(hover.pressure, 0.0);
}

#[test]
fn winit31_custom_trait_impl_bridges_casement_pointer_events() {
    struct CustomWinit31Touch(u64, f64, f64);
    impl Winit31PointerEventLike for CustomWinit31Touch {
        fn source(&self) -> Winit31PointerSource {
            Winit31PointerSource::Touch { finger_id: self.0 }
        }
        fn phase(&self) -> Winit31PointerPhase {
            Winit31PointerPhase::ButtonDown
        }
        fn physical_position(&self) -> (f64, f64) {
            (self.1, self.2)
        }
        fn pressure(&self) -> Option<f32> {
            Some(0.85)
        }
        fn tilt(&self) -> Option<Winit31Tilt> {
            None
        }
        fn button(&self) -> Option<MouseButton> {
            None
        }
        fn is_primary(&self) -> bool {
            false
        }
        fn timestamp_ms(&self) -> f64 {
            55.0
        }
    }

    let mut norm = WinitPointerNormalizer::new(1.5);
    let custom = CustomWinit31Touch(7, 150.0, 300.0);
    let Some(PlatformEvent::Pointer(ev)) = norm.translate_winit31(&custom) else {
        panic!("expected custom touch event");
    };
    assert_eq!(ev.pointer_id, 8);
    assert_eq!(ev.kind, PointerKind::Touch);
    assert_eq!((ev.x, ev.y), (100.0, 200.0));
    assert!((ev.pressure - 0.85).abs() < 1e-5);
    assert!(!ev.is_primary);
}
