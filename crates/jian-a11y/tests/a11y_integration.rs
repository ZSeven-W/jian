//! Integration tests for `jian-a11y`: runtime projection, preferences,
//! live announcements, desktop/mobile/OHOS/web bridges.

use accesskit::{Action, ActionData, ActionRequest, Live, Role, TreeId};
use jian_a11y::{
    project_runtime_tree, project_runtime_tree_with_context, stable_node_id, A11yActionIntent,
    A11yPreferences, AndroidNodeProviderSeam, AriaDiffOp, DesktopBridge, IosUIAccessibilitySeam,
    LiveAnnounceQueue, LivePoliteness, MobileA11yBridge, OhosA11yEventKind,
    OhosArkUiAccessibilityProvider, SpatialAriaMirror, LIVE_ASSERTIVE_NODE_ID, LIVE_POLITE_NODE_ID,
    ROOT_NODE_ID,
};
use jian_core::geometry::rect;
use jian_core::Runtime;

const SAMPLE_OP: &str = r#"{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "a11y-demo",
  "app": {
    "name": "A11y Demo",
    "version": "1.0.0",
    "id": "com.example.a11y",
    "entry": "/"
  },
  "state": {
    "locked": { "type": "bool", "default": true }
  },
  "children": [
    {
      "type": "frame",
      "id": "root-container",
      "width": 400,
      "height": 600,
      "layout": "vertical",
      "gap": 8,
      "children": [
        {
          "type": "text",
          "id": "heading",
          "content": "Welcome",
          "semantics": { "role": "heading", "label": "Welcome Heading" }
        },
        {
          "type": "frame",
          "id": "tap-btn",
          "width": 120,
          "height": 44,
          "events": { "onTap": [{ "toast": "Clicked" }] },
          "semantics": { "role": "button", "label": "Submit", "hint": "Submits form" }
        },
        {
          "type": "frame",
          "id": "nav-link",
          "width": 120,
          "height": 36,
          "route": { "push": "/settings" },
          "semantics": { "label": "Open Settings" }
        },
        {
          "type": "frame",
          "id": "scroll-feed",
          "width": 360,
          "height": 200,
          "events": { "onScroll": [{ "toast": "Scrolled" }] },
          "semantics": { "label": "Activity Feed" }
        },
        {
          "type": "text_input",
          "id": "email-input",
          "width": 240,
          "height": 40,
          "placeholder": "you@example.com",
          "semantics": { "label": "Email Address", "disabled": "$state.locked" }
        },
        {
          "type": "frame",
          "id": "hidden-node",
          "visible": false,
          "semantics": { "role": "button", "label": "Hidden" }
        }
      ]
    }
  ]
}"#;

fn build_demo_runtime() -> Runtime {
    let mut rt = Runtime::new();
    rt.load_str(SAMPLE_OP).expect("load sample .op");
    rt.build_layout((400.0, 600.0)).expect("build layout");
    rt
}

#[test]
fn projects_op_semantics_and_interactive_nodes_into_accesskit() {
    let rt = build_demo_runtime();
    let viewport = rect(0.0, 0.0, 400.0, 600.0);

    let update = project_runtime_tree(&rt, viewport);
    assert_eq!(update.tree.as_ref().unwrap().root, ROOT_NODE_ID);
    assert_eq!(update.focus, ROOT_NODE_ID);

    let find = |schema_id: &str| {
        let ak_id = stable_node_id(schema_id);
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == ak_id)
            .map(|(_, node)| node)
    };

    let heading = find("heading").expect("heading projected");
    assert_eq!(heading.role(), Role::Heading);
    assert_eq!(heading.label(), Some("Welcome Heading"));

    let btn = find("tap-btn").expect("tap button projected");
    assert_eq!(btn.role(), Role::Button);
    assert_eq!(btn.label(), Some("Submit"));
    assert_eq!(btn.description(), Some("Submits form"));
    assert!(btn.supports_action(Action::Click));
    assert!(btn.supports_action(Action::Focus));
    assert!(btn.bounds().is_some());

    let link = find("nav-link").expect("route node projected as Link");
    assert_eq!(link.role(), Role::Link);
    assert!(link.supports_action(Action::Click));

    let scroll = find("scroll-feed").expect("onScroll node projected");
    assert_eq!(scroll.role(), Role::ScrollView);
    assert!(scroll.supports_action(Action::ScrollDown));
    assert!(scroll.supports_action(Action::ScrollIntoView));

    let input = find("email-input").expect("text_input projected");
    assert_eq!(input.role(), Role::TextInput);
    assert_eq!(input.label(), Some("Email Address"));
    assert!(input.supports_action(Action::SetValue));
    assert!(
        input.is_disabled(),
        "disabled expression $state.locked should evaluate true"
    );

    assert!(
        find("hidden-node").is_none(),
        "invisible nodes must be pruned"
    );
}

#[test]
fn desktop_bridge_routes_actions_and_live_announcements() {
    let rt = build_demo_runtime();
    let prefs = A11yPreferences::new(true, true, 1.25).expect("prefs");
    let mut live = LiveAnnounceQueue::new();
    live.announce_polite("Form loaded");
    live.announce_assertive("Email is locked");

    let projected =
        project_runtime_tree_with_context(&rt, rect(0.0, 0.0, 400.0, 600.0), &prefs, Some(&live));

    assert!(projected
        .update
        .nodes
        .iter()
        .any(|(id, n)| *id == LIVE_POLITE_NODE_ID && n.live() == Some(Live::Polite)));
    assert!(projected
        .update
        .nodes
        .iter()
        .any(|(id, n)| *id == LIVE_ASSERTIVE_NODE_ID && n.live() == Some(Live::Assertive)));

    let mut desktop = DesktopBridge::new();
    desktop.publish_update(projected.update, projected.id_map);
    assert!(desktop.request_initial_tree().is_some());
    assert!(desktop.is_active());

    let btn_id = stable_node_id("tap-btn");
    let input_id = stable_node_id("email-input");

    desktop
        .enqueue_action(&ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: btn_id,
            data: None,
        })
        .expect("click action");
    desktop
        .enqueue_action(&ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: input_id,
            data: Some(ActionData::Value("alice@example.com".into())),
        })
        .expect("set value action");

    let intents = desktop.drain_intents();
    assert_eq!(
        intents,
        vec![
            A11yActionIntent::Click {
                schema_id: "tap-btn".into()
            },
            A11yActionIntent::SetValue {
                schema_id: "email-input".into(),
                value: "alice@example.com".into()
            },
        ]
    );
}

#[test]
fn mobile_ohos_and_web_spatial_mirror_bridges_work_end_to_end() {
    let rt = build_demo_runtime();
    let update = project_runtime_tree(&rt, rect(0.0, 0.0, 400.0, 600.0));

    let mut live = LiveAnnounceQueue::new();
    live.announce_polite("Ready");
    let announcements = live.drain();

    // iOS & Android seams
    let mut ios = IosUIAccessibilitySeam::new();
    let mut android = AndroidNodeProviderSeam::new();
    ios.apply_tree_update(&update).expect("ios update");
    android.apply_tree_update(&update).expect("android update");
    ios.announce(&announcements[0]).expect("ios announce");
    android
        .announce(&announcements[0])
        .expect("android announce");
    assert!(ios.snapshot().unwrap().nodes.len() >= 5);
    assert_eq!(ios.take_announcements().len(), 1);
    assert_eq!(android.take_announcements().len(), 1);

    // OHOS ArkUI_AccessibilityProvider seam
    let mut ohos = OhosArkUiAccessibilityProvider::new();
    ohos.apply_tree_update(&update);
    ohos.announce(&announcements[0]);
    assert!(
        ohos.find_by_id(-1).is_some(),
        "-1 must resolve to OHOS root"
    );
    let submit_hits = ohos.find_by_text("submit");
    assert_eq!(submit_hits.len(), 1);
    assert_eq!(submit_hits[0].component_type, "Button");
    let events = ohos.drain_async_events();
    assert!(events
        .iter()
        .any(|e| e.kind == OhosA11yEventKind::PageStateUpdate));
    assert!(events
        .iter()
        .any(|e| e.kind == OhosA11yEventKind::AnnounceForAccessibility));

    // Web SpatialAriaMirror incremental diff & Explore-by-Touch
    let mut mirror = SpatialAriaMirror::new();
    let initial_ops = mirror.apply_tree_update(&update);
    assert!(initial_ops
        .iter()
        .any(|op| matches!(op, AriaDiffOp::Insert(_))));
    assert!(initial_ops
        .iter()
        .any(|op| matches!(op, AriaDiffOp::SetFocus(_))));

    // Re-applying an identical tree must emit ZERO diff ops (no full DOM wipe).
    let noop_ops = mirror.apply_tree_update(&update);
    assert!(
        noop_ops.is_empty(),
        "unchanged tree must produce zero DOM mutations, got {noop_ops:?}"
    );

    // Explore-by-Touch spatial hit-test on Submit button bounds.
    let btn_id = stable_node_id("tap-btn");
    let btn_bounds = mirror.node(btn_id).expect("mirror btn").bounds;
    let cx = (btn_bounds.x0 + btn_bounds.x1) * 0.5;
    let cy = (btn_bounds.y0 + btn_bounds.y1) * 0.5;
    assert_eq!(mirror.hit_test(cx, cy), Some(btn_id));

    let announce_op = SpatialAriaMirror::announce_op(&announcements[0]);
    assert_eq!(
        announce_op,
        AriaDiffOp::Announce {
            politeness: LivePoliteness::Polite,
            message: "Ready".into(),
        }
    );
}
