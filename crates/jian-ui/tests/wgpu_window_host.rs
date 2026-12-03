//! Integration tests for `jian_ui::WgpuWindowHost`:
//! offscreen `wgpu` rendering, resize & DPI scale factor updates, pointer/key
//! dispatch, `DeviceLost` recovery (`device_epoch` bump + pixel readback),
//! `OpDslView` hosting, and `accesskit::TreeUpdate` emission.

#![cfg(not(target_arch = "wasm32"))]

use jian_a11y::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{Modifiers, WgpuHostError, WgpuWindowHost};

const HOST_OP_DOC: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "host-op-demo",
  "app": {
    "name": "Host Op Demo",
    "version": "1.0.0",
    "id": "dev.jian.host.op",
    "entry": "/"
  },
  "state": {
    "count": { "type": "number", "default": 0 }
  },
  "children": [
    {
      "type": "frame",
      "id": "op-root",
      "width": 240,
      "height": 140,
      "fill": [{ "type": "solid", "color": "#101828" }],
      "children": [
        {
          "type": "rectangle",
          "id": "op-btn",
          "x": 20,
          "y": 20,
          "width": 120,
          "height": 56,
          "cornerRadius": 8,
          "fill": [{ "type": "solid", "color": "#3b82f6" }],
          "events": {
            "onTap": [{ "set": { "$app.count": "$app.count + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Host Op Button"
          }
        }
      ]
    }
  ]
}"##;

struct CounterBanner {
    clicks: usize,
    last_key: Option<String>,
    focus: FocusHandle,
}

impl Render for CounterBanner {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let entity_key = entity.clone();
        v_flex()
            .id("banner-root")
            .size_full()
            .p(16.0)
            .gap(12.0)
            .bg(Color::rgb_u8(18, 24, 36))
            .track_focus(&self.focus)
            .on_key_down(move |ev, _, app| {
                let k = ev.keystroke.key.clone();
                entity_key.update(app, |this, tcx| {
                    this.last_key = Some(k);
                    tcx.notify();
                });
                true
            })
            .child(
                div()
                    .id("banner-btn")
                    .w(160.0)
                    .h(48.0)
                    .rounded(8.0)
                    .bg(if self.clicks > 0 {
                        Color::rgb_u8(16, 185, 129)
                    } else {
                        Color::rgb_u8(59, 130, 246)
                    })
                    .a11y_role(Role::Button)
                    .a11y_label(format!("Clicks: {}", self.clicks))
                    .on_click(move |_, _, app| {
                        entity.update(app, |this, tcx| {
                            this.clicks += 1;
                            tcx.notify();
                        });
                    })
                    .child(text("Tap Me").color(Color::WHITE).size(14.0)),
            )
    }
}

#[test]
fn wgpu_window_host_renders_offscreen_handles_resize_input_and_device_lost_recovery() {
    let mut host = WgpuWindowHost::new_offscreen(320, 200, 1.0).expect("init offscreen host");
    assert!(host.is_gpu_ready());
    assert_eq!(host.device_epoch(), 1);
    assert!(!host.is_surface_attached());

    // Presenting without an attached swapchain returns structured `SurfaceNotAttached`.
    let err = host.present_surface_frame(|| {}).unwrap_err();
    assert!(matches!(err, WgpuHostError::SurfaceNotAttached));

    let view = host.new_entity(|_| CounterBanner {
        clicks: 0,
        last_key: None,
        focus: FocusHandle::new(),
    });
    host.mount_root_view(&view);

    // 1. Initial offscreen render: blue button at (16..176, 16..64).
    let (report1, rgba1) = host.render_offscreen_rgba8().expect("frame 1");
    assert_eq!(report1.frame_index, 1);
    assert_eq!(report1.device_epoch, 1);
    assert!(!report1.recovered_device);
    assert_eq!(rgba1.len(), 320 * 200 * 4);
    assert!(report1
        .a11y_tree
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Clicks: 0")));

    // 2. Dispatch pointer click & key event through `WgpuWindowHost`.
    assert!(host.click(Point2D::new(80.0, 40.0)));
    assert_eq!(host.read_entity(&view, |v| v.clicks), 1);

    let focus_handle = host.read_entity(&view, |v| v.focus.clone());
    host.window_mut().focus(&focus_handle);
    assert!(host.key_down("enter", Modifiers::empty(), false));
    assert_eq!(
        host.read_entity(&view, |v| v.last_key.clone()),
        Some("enter".to_owned())
    );

    // 3. Resize + DPI scale change (2x HiDPI).
    host.resize(400, 240, 2.0).expect("resize to 400x240 @ 2x");
    assert_eq!(host.window().viewport_size(), (200.0, 120.0));
    assert_eq!(host.scale_factor(), 2.0);

    // 4. Simulate `DeviceLost` and verify automatic recovery on next render!
    host.mark_device_lost("simulated GPU reset");
    assert!(host.is_device_lost());
    let (report2, rgba2) = host.render_offscreen_rgba8().expect("recovered frame 2");
    assert!(report2.recovered_device);
    assert_eq!(report2.device_epoch, 2);
    assert_eq!(host.device_recovery_count(), 1);
    assert!(!host.is_device_lost());
    assert_eq!(rgba2.len(), 400 * 240 * 4);
    // A logical point (150, 75) is part of the banner background. At
    // 2x it must paint at physical (300, 150) instead of leaving a margin clear.
    let background = (150 * 400 + 300) * 4;
    assert_eq!(&rgba2[background..background + 4], &[18, 24, 36, 255]);
    assert!(rgba2
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[1] > 140 && px[0] < 80));
}

#[test]
fn wgpu_window_host_drives_op_dsl_view_and_projects_a11y() {
    let mut host = WgpuWindowHost::new_offscreen(240, 140, 1.0).expect("init offscreen host");
    let op_view = host.new_entity(|_| OpDslView::from_source(HOST_OP_DOC).expect("load .op"));
    host.mount_root_view(&op_view);

    let (report, rgba) = host.render_offscreen_rgba8().expect("render OpDslView");
    assert_eq!(rgba.len(), 240 * 140 * 4);
    assert!(report
        .a11y_tree
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("Host Op Button")));

    assert!(host.click(Point2D::new(80.0, 48.0)));
    let count = host.read_entity(&op_view, |v| {
        v.runtime()
            .state
            .app_snapshot()
            .get("count")
            .and_then(|val| val.as_f64())
    });
    assert_eq!(count, Some(1.0));
}
