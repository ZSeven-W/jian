use jian_ui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Point2D, TestAppContext, TouchPhase,
};

pub fn drag(
    cx: &mut TestAppContext,
    id: &str,
    dx: f32,
    dy: f32,
    steps: u32,
    touch: bool,
) -> Result<(), String> {
    let start = cx
        .pointer_target(id.to_owned())
        .map_err(|e| e.to_string())?;
    let delta = Point2D::new(dx, dy);
    let end = start + delta;
    if !cx.window.viewport_bounds().contains(end) {
        return Err("drag leaves the viewport".into());
    }
    let mut handled = if touch {
        cx.window
            .dispatch_touch(TouchPhase::Began, start, &mut cx.app)
    } else {
        cx.window.dispatch_mouse_down(
            MouseDownEvent {
                position: start,
                button: MouseButton::Left,
                modifiers: Modifiers::empty(),
                click_count: 1,
            },
            &mut cx.app,
        )
    };
    for i in 1..=steps {
        let point = start + delta * (i as f32 / steps as f32);
        handled |= if touch {
            cx.window
                .dispatch_touch(TouchPhase::Moved, point, &mut cx.app)
        } else {
            cx.mouse_move(point.x, point.y)
        };
    }
    handled |= if touch {
        cx.window
            .dispatch_touch(TouchPhase::Ended, end, &mut cx.app)
    } else {
        cx.window.dispatch_mouse_up(
            MouseUpEvent {
                position: end,
                button: MouseButton::Left,
                modifiers: Modifiers::empty(),
            },
            &mut cx.app,
        )
    };
    if handled {
        Ok(())
    } else {
        Err(format!("unhandled gesture on {id}"))
    }
}
