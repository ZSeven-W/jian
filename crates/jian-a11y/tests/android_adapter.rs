//! Integration tests for `AndroidAccessibilityAdapter` virtual-view projection,
//! Explore-by-Touch, action dispatch, and incremental `TreeUpdate` diffing.

use jian_a11y::{
    project_canvas_scene_nodes, A11yActionIntent, AndroidA11yDiffKind, AndroidA11yEventType,
    AndroidAccessibilityAdapter, CanvasNodeKind, CanvasProjectionConfig, CanvasSemanticNode,
    ElementBounds, LiveAnnouncement, LivePoliteness, ANDROID_ACTION_ACCESSIBILITY_FOCUS,
    ANDROID_ACTION_CLICK, ANDROID_HOST_VIEW_ID,
};

#[test]
fn android_adapter_projects_virtual_views_explore_by_touch_and_actions() {
    let nodes = vec![
        CanvasSemanticNode::new(
            "artboard-1",
            CanvasNodeKind::Artboard,
            "Landing Page",
            ElementBounds::new(0.0, 0.0, 800.0, 600.0),
        ),
        CanvasSemanticNode::new(
            "cta-btn",
            CanvasNodeKind::Shape,
            "Sign Up CTA",
            ElementBounds::new(100.0, 200.0, 160.0, 48.0),
        )
        .with_parent("artboard-1")
        .with_selected(true),
    ];
    let projected = project_canvas_scene_nodes(&nodes, &CanvasProjectionConfig::default());

    let mut adapter = AndroidAccessibilityAdapter::new();
    adapter.apply_tree_update(&projected.update, Some(&projected.node_id_map));
    assert_eq!(adapter.node_count(), 3);

    let root = adapter
        .create_accessibility_node_info(ANDROID_HOST_VIEW_ID)
        .expect("host root");
    assert_eq!(root.child_virtual_ids.len(), 1);

    // Explore-by-Touch hits the smaller inner CTA button inside the artboard.
    let hit_vid = adapter.hit_test(140.0, 220.0).expect("hit CTA");
    let hit_node = adapter
        .create_accessibility_node_info(hit_vid)
        .expect("hit node info");
    assert_eq!(hit_node.schema_id, "cta-btn");
    assert_eq!(hit_node.content_description.as_deref(), Some("Sign Up CTA"));
    assert!(hit_node.selected);
    assert_ne!(hit_node.actions_bitmask & ANDROID_ACTION_CLICK, 0);

    // TalkBack accessibility focus + click dispatch.
    assert_eq!(
        adapter
            .perform_action(hit_vid, ANDROID_ACTION_ACCESSIBILITY_FOCUS, None)
            .unwrap(),
        None
    );
    assert_eq!(
        adapter.find_focus(true).map(|n| n.virtual_view_id),
        Some(hit_vid)
    );
    let intent = adapter
        .perform_action(hit_vid, ANDROID_ACTION_CLICK, None)
        .unwrap();
    assert_eq!(
        intent,
        Some(A11yActionIntent::Click {
            schema_id: "cta-btn".to_owned()
        })
    );

    adapter.announce(&LiveAnnouncement {
        id: 1,
        politeness: LivePoliteness::Polite,
        message: "Saved design".to_owned(),
    });
    let events = adapter.drain_events();
    assert!(events.iter().any(|e| {
        e.event_type == AndroidA11yEventType::ViewAccessibilityFocused
            && e.virtual_view_id == hit_vid
    }));
    assert!(events.iter().any(|e| {
        e.event_type == AndroidA11yEventType::Announcement
            && e.text.as_deref() == Some("Saved design")
    }));
}

#[test]
fn incremental_diff_emits_granular_events_and_skips_idle_frames() {
    let mut adapter = AndroidAccessibilityAdapter::new();

    // 1. Initial frame adds root + artboard + title.
    let frame1 = vec![
        CanvasSemanticNode::new(
            "artboard-1",
            CanvasNodeKind::Artboard,
            "Hero",
            ElementBounds::new(0.0, 0.0, 400.0, 300.0),
        ),
        CanvasSemanticNode::new(
            "title-1",
            CanvasNodeKind::Text,
            "Heading",
            ElementBounds::new(20.0, 20.0, 200.0, 32.0),
        )
        .with_parent("artboard-1")
        .with_text_content("Hello"),
    ];
    let proj1 = project_canvas_scene_nodes(&frame1, &CanvasProjectionConfig::default());
    let diff1 = adapter.apply_tree_update_diff(&proj1.update, Some(&proj1.node_id_map));
    assert_eq!(diff1.added.len(), 3);
    assert!(diff1.removed.is_empty());
    assert!(diff1.has_structural_changes());
    assert!(diff1.focus_changed.is_some());
    let ev1 = adapter.drain_events();
    assert!(ev1
        .iter()
        .any(|e| e.diff_kind == Some(AndroidA11yDiffKind::NodeAdded)));
    assert!(ev1.iter().all(|e| {
        e.event_type != AndroidA11yEventType::WindowContentChanged || e.content_change_types() != 0
    }));

    // 2. Identical idle frame emits zero events.
    let diff_idle = adapter.apply_tree_update_diff(&proj1.update, Some(&proj1.node_id_map));
    assert!(diff_idle.is_empty());
    assert_eq!(diff_idle.events_emitted, 0);
    assert!(adapter.drain_events().is_empty());

    // 3. Mutate text value + select title + add a badge node.
    let title_vid = adapter
        .virtual_id_for_schema_id("title-1")
        .expect("title virtual id");
    adapter
        .perform_action(title_vid, ANDROID_ACTION_ACCESSIBILITY_FOCUS, None)
        .unwrap();
    let _ = adapter.drain_events();

    let frame2 = vec![
        CanvasSemanticNode::new(
            "artboard-1",
            CanvasNodeKind::Artboard,
            "Hero",
            ElementBounds::new(0.0, 0.0, 400.0, 300.0),
        ),
        CanvasSemanticNode::new(
            "title-1",
            CanvasNodeKind::Text,
            "Heading",
            ElementBounds::new(20.0, 20.0, 220.0, 32.0),
        )
        .with_parent("artboard-1")
        .with_text_content("Updated")
        .with_selected(true),
        CanvasSemanticNode::new(
            "badge-1",
            CanvasNodeKind::Shape,
            "New Badge",
            ElementBounds::new(260.0, 20.0, 60.0, 24.0),
        )
        .with_parent("artboard-1"),
    ];
    let proj2 = project_canvas_scene_nodes(&frame2, &CanvasProjectionConfig::default());
    let diff2 = adapter.apply_tree_update_diff(&proj2.update, Some(&proj2.node_id_map));
    assert_eq!(diff2.added.len(), 1);
    assert!(diff2.updated.contains(&title_vid));
    let ev2 = adapter.drain_events();
    assert!(ev2.iter().any(|e| {
        e.event_type == AndroidA11yEventType::ViewTextChanged
            && e.virtual_view_id == title_vid
            && e.text.as_deref() == Some("Updated")
    }));
    assert!(ev2.iter().any(|e| {
        e.event_type == AndroidA11yEventType::ViewSelected && e.virtual_view_id == title_vid
    }));
    assert!(ev2
        .iter()
        .any(|e| e.diff_kind == Some(AndroidA11yDiffKind::NodeAdded)));

    // 4. Remove the TalkBack-focused title node -> clears a11y focus & emits removal.
    let frame3 = vec![CanvasSemanticNode::new(
        "artboard-1",
        CanvasNodeKind::Artboard,
        "Hero",
        ElementBounds::new(0.0, 0.0, 400.0, 300.0),
    )];
    let proj3 = project_canvas_scene_nodes(&frame3, &CanvasProjectionConfig::default());
    let diff3 = adapter.apply_tree_update_diff(&proj3.update, Some(&proj3.node_id_map));
    assert_eq!(diff3.removed.len(), 2);
    assert!(adapter.find_focus(true).is_none());
    let ev3 = adapter.drain_events();
    assert!(ev3.iter().any(|e| {
        e.event_type == AndroidA11yEventType::ViewAccessibilityFocusCleared
            && e.virtual_view_id == title_vid
    }));
    assert!(ev3
        .iter()
        .any(|e| e.diff_kind == Some(AndroidA11yDiffKind::NodeRemoved)));
}
