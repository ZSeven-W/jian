//! Headless `wgpu` pixel-readback tests for a styled `div()` tree (with Portal overlay)
//! and a live `OpDslView` (`.op` render, single-direction Signal -> `cx.notify()` bridge,
//! hot-reload state preservation, and `.op` `semantics` -> `jian-a11y` projection).

#![cfg(not(target_arch = "wasm32"))]

use std::cell::RefCell;
use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::TestAppContext;

const OP_COUNTER_V1: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "op-counter-demo",
  "app": {
    "name": "Counter Demo",
    "version": "1.0.0",
    "id": "com.example.counter",
    "entry": "/"
  },
  "state": {
    "taps": { "type": "number", "default": 0 }
  },
  "children": [
    {
      "type": "frame",
      "id": "op-root",
      "width": 240,
      "height": 160,
      "fill": [{ "type": "solid", "color": "#182030" }],
      "children": [
        {
          "type": "rectangle",
          "id": "tap-button",
          "x": 20,
          "y": 20,
          "width": 120,
          "height": 60,
          "cornerRadius": 8,
          "fill": [{ "type": "solid", "color": "#e04030" }],
          "events": {
            "onTap": [{ "set": { "$app.taps": "$app.taps + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Increment Counter"
          }
        },
        {
          "type": "text",
          "id": "counter-label",
          "x": 20,
          "y": 100,
          "content": "Taps: 0",
          "bindings": { "content": "'Taps: ' + $app.taps" },
          "fill": [{ "type": "solid", "color": "#ffffff" }],
          "semantics": {
            "role": "heading",
            "label": "Counter Status"
          }
        }
      ]
    }
  ]
}"##;

const OP_COUNTER_V2_HOT_RELOAD: &str = r##"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "op-counter-demo",
  "app": {
    "name": "Counter Demo",
    "version": "1.0.0",
    "id": "com.example.counter",
    "entry": "/"
  },
  "state": {
    "taps": { "type": "number", "default": 0 }
  },
  "children": [
    {
      "type": "frame",
      "id": "op-root",
      "width": 240,
      "height": 160,
      "fill": [{ "type": "solid", "color": "#182030" }],
      "children": [
        {
          "type": "rectangle",
          "id": "tap-button",
          "x": 20,
          "y": 20,
          "width": 120,
          "height": 60,
          "cornerRadius": 8,
          "fill": [{ "type": "solid", "color": "#20b868" }],
          "events": {
            "onTap": [{ "set": { "$app.taps": "$app.taps + 1" } }]
          },
          "semantics": {
            "role": "button",
            "label": "Increment Counter V2"
          }
        }
      ]
    }
  ]
}"##;

#[test]
fn headless_wgpu_paints_styled_div_tree_and_portal_overlay() {
    struct StyledCardView;

    impl Render for StyledCardView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .id("canvas")
                .size_full()
                .p(16.0)
                .gap(12.0)
                .bg(Color::rgb_u8(20, 24, 34))
                .child(
                    h_flex()
                        .id("card")
                        .w(200.0)
                        .h(80.0)
                        .p(12.0)
                        .rounded(12.0)
                        .bg(Color::rgb_u8(40, 120, 230))
                        .border_width(2.0)
                        .border_color(Color::rgb_u8(240, 244, 255))
                        .shadow_md()
                        .child(text("Hello Jian UI").color(Color::WHITE).size(16.0)),
                )
                .child(
                    deferred(
                        div()
                            .id("portal-badge")
                            .w(60.0)
                            .h(40.0)
                            .rounded(6.0)
                            .bg(Color::rgb_u8(240, 180, 30)),
                    )
                    .with_priority(20)
                    .with_bounds(Rect::xywh(160.0, 20.0, 60.0, 40.0)),
                )
        }
    }

    let mut cx = TestAppContext::new(256.0, 160.0);
    let view = cx.new_entity(|_| StyledCardView);
    cx.mount_root_view(&view);

    let (snap, frame) = cx
        .render_wgpu_rgba8(Color::rgb_u8(0, 0, 0))
        .expect("headless wgpu div render succeeds");

    assert_eq!(frame.width, 256);
    assert_eq!(frame.height, 160);
    assert_eq!(snap.deferred_portal_count, 1);

    // Background pixel outside card `(6, 6)` -> dark slate `(20, 24, 34)`
    let bg_px = frame.pixel(6, 6);
    assert!(
        bg_px[0] <= 30 && bg_px[1] <= 34 && bg_px[2] >= 24 && bg_px[3] == 255,
        "unexpected background pixel: {bg_px:?}"
    );

    // Card interior `(60, 56)` -> bright blue `(40, 120, 230)`
    let card_px = frame.pixel(60, 56);
    assert!(
        card_px[2] > 180 && card_px[0] < 90,
        "expected blue card pixel at (60, 56), got {card_px:?}"
    );

    // Portal overlay interior `(190, 40)` painted ON TOP of card -> amber `(240, 180, 30)`
    let portal_px = frame.pixel(190, 40);
    assert!(
        portal_px[0] > 200 && portal_px[1] > 140 && portal_px[2] < 80,
        "expected amber portal pixel at (190, 40), got {portal_px:?}"
    );
}

#[test]
fn op_dsl_view_renders_wgpu_bridges_signal_to_notify_hot_reloads_and_projects_a11y() {
    struct HostShell {
        op_view: Entity<OpDslView>,
    }

    impl Render for HostShell {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .id("host-shell")
                .size_full()
                .child(self.op_view.clone())
        }
    }

    let mut cx = TestAppContext::new(240.0, 160.0);
    let op_view =
        cx.new_entity(|_| OpDslView::from_source(OP_COUNTER_V1).expect("load valid .op source"));

    // Observe one-way notifications bridged from `.op` signals into `Entity<OpDslView>`.
    let notify_hits = Rc::new(RefCell::new(0usize));
    let _observer = cx.new_entity({
        let op_view = op_view.clone();
        let notify_hits = Rc::clone(&notify_hits);
        move |ctx| {
            ctx.observe(&op_view, move |_, _, _| {
                *notify_hits.borrow_mut() += 1;
            })
            .detach();
        }
    });

    let shell = cx.new_entity({
        let op_view = op_view.clone();
        move |_| HostShell { op_view }
    });
    cx.mount_root_view(&shell);

    // 1. Initial headless wgpu render: coral-red `.op` button at `(20..140, 20..80)`.
    let (snap1, frame1) = cx
        .render_wgpu_rgba8(Color::rgb_u8(0, 0, 0))
        .expect("initial OpDslView wgpu render succeeds");

    let btn_px1 = frame1.pixel(80, 50);
    assert!(
        btn_px1[0] > 190 && btn_px1[1] < 100 && btn_px1[2] < 90,
        "expected coral-red .op button pixel at (80, 50), got {btn_px1:?}"
    );

    // 2. `.op` semantics projected into `jian-a11y` `accesskit::TreeUpdate`.
    let has_increment_btn =
        snap1.a11y_tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Button && node.label() == Some("Increment Counter")
        });
    assert!(
        has_increment_btn,
        "expected projected .op button semantics in TreeUpdate"
    );

    // 3. Click the `.op` button through `jian-ui` `Window` -> `.op` Signal dirty -> `cx.notify()`.
    let gen_before = cx.read_entity(&op_view, |v| v.notify_generation());
    assert!(cx.click(80.0, 50.0));
    let gen_after = cx.read_entity(&op_view, |v| v.notify_generation());
    assert!(
        gen_after > gen_before,
        "expected .op tap to bridge dirty signal -> OpDslView cx.notify()"
    );
    assert!(
        *notify_hits.borrow() >= 1,
        "expected Entity<OpDslView> observer to receive one-way cx.notify()"
    );

    let taps_val = cx.read_entity(&op_view, |v| {
        v.runtime()
            .state
            .app_snapshot()
            .get("taps")
            .and_then(|val| val.as_f64())
    });
    assert_eq!(taps_val, Some(1.0));

    // 4. Hot-reload updated `.op` source: `$app.taps` MUST survive, button turns emerald-green!
    cx.update_entity(&op_view, |v, vcx| {
        v.hot_reload_str(OP_COUNTER_V2_HOT_RELOAD, vcx)
            .expect("hot reload .op succeeds");
    });

    let taps_after_reload = cx.read_entity(&op_view, |v| {
        v.runtime()
            .state
            .app_snapshot()
            .get("taps")
            .and_then(|val| val.as_f64())
    });
    assert_eq!(
        taps_after_reload,
        Some(1.0),
        "StateGraph $app.taps must survive hot-reload"
    );

    let (snap2, frame2) = cx
        .render_wgpu_rgba8(Color::rgb_u8(0, 0, 0))
        .expect("post hot-reload wgpu render succeeds");

    let btn_px2 = frame2.pixel(80, 50);
    assert!(
        btn_px2[1] > 150 && btn_px2[0] < 80,
        "expected emerald-green hot-reloaded .op button pixel at (80, 50), got {btn_px2:?}"
    );

    let has_v2_label = snap2.a11y_tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Button && node.label() == Some("Increment Counter V2")
    });
    assert!(
        has_v2_label,
        "expected updated V2 .op semantics label after hot-reload"
    );
}
