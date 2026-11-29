//! Host-testable Android `AccessibilityNodeProvider` / `AccessibilityNodeInfo`
//! adapter (`AndroidAccessibilityAdapter`, spec §4.7).
//!
//! Translates [`accesskit::TreeUpdate`] snapshots into Android virtual-view
//! hierarchies with standard Android `AccessibilityNodeInfo` action bitmasks,
//! Explore-by-Touch hit-testing, accessibility focus tracking, and
//! `AccessibilityEvent` queueing — 100% pure Rust and unit-testable on desktop.

use std::collections::HashMap;

use accesskit::{Action, NodeId, Role, Toggled, TreeUpdate};

use crate::desktop::A11yActionIntent;
use crate::error::{A11yError, A11yResult};
use crate::live::LiveAnnouncement;

/// Android `AccessibilityNodeProvider.HOST_VIEW_ID` sentinel (`-1`).
pub const ANDROID_HOST_VIEW_ID: i32 = -1;

// Standard `android.view.accessibility.AccessibilityNodeInfo` action bitmasks.
pub const ANDROID_ACTION_FOCUS: u32 = 0x0000_0001;
pub const ANDROID_ACTION_CLEAR_FOCUS: u32 = 0x0000_0002;
pub const ANDROID_ACTION_CLICK: u32 = 0x0000_0010;
pub const ANDROID_ACTION_ACCESSIBILITY_FOCUS: u32 = 0x0000_0040;
pub const ANDROID_ACTION_CLEAR_ACCESSIBILITY_FOCUS: u32 = 0x0000_0080;
pub const ANDROID_ACTION_SCROLL_FORWARD: u32 = 0x0000_1000;
pub const ANDROID_ACTION_SCROLL_BACKWARD: u32 = 0x0000_2000;
pub const ANDROID_ACTION_EXPAND: u32 = 0x0004_0000;
pub const ANDROID_ACTION_COLLAPSE: u32 = 0x0008_0000;
pub const ANDROID_ACTION_SET_TEXT: u32 = 0x0020_0000;

/// Subset of `android.view.accessibility.AccessibilityEvent` type codes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum AndroidA11yEventType {
    ViewFocused = 0x0000_0008,
    WindowContentChanged = 0x0000_0800,
    Announcement = 0x0000_4000,
    ViewAccessibilityFocused = 0x0000_8000,
}

/// Outbound Android `AccessibilityEvent` queued for JNI delivery to TalkBack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidA11yEvent {
    pub event_type: AndroidA11yEventType,
    pub virtual_view_id: i32,
    pub text: Option<String>,
}

/// Virtual view node mirroring `android.view.accessibility.AccessibilityNodeInfo`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidVirtualViewNode {
    pub virtual_view_id: i32,
    pub node_id: NodeId,
    pub schema_id: String,
    pub parent_virtual_id: i32,
    pub class_name: &'static str,
    pub content_description: Option<String>,
    pub text: Option<String>,
    /// `[left, top, right, bottom]` in screen pixels.
    pub bounds_in_screen: [i32; 4],
    pub actions_bitmask: u32,
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub accessibility_focused: bool,
    pub clickable: bool,
    pub selected: bool,
    pub checkable: bool,
    pub checked: bool,
    pub child_virtual_ids: Vec<i32>,
}

/// Stateful pure-Rust Android `AccessibilityNodeProvider` adapter.
#[derive(Debug, Default)]
pub struct AndroidAccessibilityAdapter {
    root_virtual_id: i32,
    input_focused_id: Option<i32>,
    a11y_focused_id: Option<i32>,
    nodes: HashMap<i32, AndroidVirtualViewNode>,
    node_to_virtual: HashMap<NodeId, i32>,
    outbound_events: Vec<AndroidA11yEvent>,
}

impl AndroidAccessibilityAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Materialize an [`accesskit::TreeUpdate`] into Android virtual views.
    pub fn apply_tree_update(
        &mut self,
        update: &TreeUpdate,
        id_map: Option<&HashMap<NodeId, String>>,
    ) {
        let prev_focus = self.input_focused_id;
        let root_node_id = update.tree.as_ref().map(|t| t.root).unwrap_or(update.focus);

        // Assign deterministic non-negative virtual IDs (root -> HOST_VIEW_ID).
        self.node_to_virtual.clear();
        for (id, _) in &update.nodes {
            let vid = if *id == root_node_id {
                ANDROID_HOST_VIEW_ID
            } else {
                node_id_to_android_virtual_id(*id)
            };
            self.node_to_virtual.insert(*id, vid);
        }
        self.root_virtual_id = ANDROID_HOST_VIEW_ID;
        self.input_focused_id = self.node_to_virtual.get(&update.focus).copied();

        let mut parent_by_child: HashMap<i32, i32> = HashMap::new();
        for (id, node) in &update.nodes {
            let pid = self.node_to_virtual[id];
            for child in node.children() {
                if let Some(&cid) = self.node_to_virtual.get(child) {
                    parent_by_child.insert(cid, pid);
                }
            }
        }

        self.nodes.clear();
        for (id, node) in &update.nodes {
            let vid = self.node_to_virtual[id];
            let parent_virtual_id = parent_by_child
                .get(&vid)
                .copied()
                .unwrap_or(ANDROID_HOST_VIEW_ID);
            let child_virtual_ids: Vec<i32> = node
                .children()
                .iter()
                .filter_map(|c| self.node_to_virtual.get(c).copied())
                .collect();

            let bounds = node.bounds().unwrap_or(accesskit::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 0.0,
                y1: 0.0,
            });
            let bounds_in_screen = [
                bounds.x0.round() as i32,
                bounds.y0.round() as i32,
                bounds.x1.round() as i32,
                bounds.y1.round() as i32,
            ];

            let mut mask =
                ANDROID_ACTION_ACCESSIBILITY_FOCUS | ANDROID_ACTION_CLEAR_ACCESSIBILITY_FOCUS;
            if node.supports_action(Action::Focus) {
                mask |= ANDROID_ACTION_FOCUS | ANDROID_ACTION_CLEAR_FOCUS;
            }
            if node.supports_action(Action::Click) {
                mask |= ANDROID_ACTION_CLICK;
            }
            if node.supports_action(Action::SetValue) {
                mask |= ANDROID_ACTION_SET_TEXT;
            }
            if node.supports_action(Action::Expand) {
                mask |= ANDROID_ACTION_EXPAND;
            }
            if node.supports_action(Action::Collapse) {
                mask |= ANDROID_ACTION_COLLAPSE;
            }
            if node.supports_action(Action::ScrollDown) || node.supports_action(Action::ScrollRight)
            {
                mask |= ANDROID_ACTION_SCROLL_FORWARD;
            }
            if node.supports_action(Action::ScrollUp) || node.supports_action(Action::ScrollLeft) {
                mask |= ANDROID_ACTION_SCROLL_BACKWARD;
            }

            let schema_id = id_map
                .and_then(|m| m.get(id).cloned())
                .unwrap_or_else(|| format!("node:{}", id.0));

            let checkable = matches!(
                node.role(),
                Role::CheckBox | Role::Switch | Role::RadioButton
            ) || node.toggled().is_some();
            let checked = matches!(node.toggled(), Some(Toggled::True));

            let vnode = AndroidVirtualViewNode {
                virtual_view_id: vid,
                node_id: *id,
                schema_id,
                parent_virtual_id,
                class_name: map_role_to_android_class(node.role()),
                content_description: node.label().map(str::to_owned),
                text: node.value().map(str::to_owned),
                bounds_in_screen,
                actions_bitmask: mask,
                enabled: !node.is_disabled(),
                focusable: node.supports_action(Action::Focus),
                focused: self.input_focused_id == Some(vid),
                accessibility_focused: self.a11y_focused_id == Some(vid),
                clickable: node.supports_action(Action::Click),
                selected: node.is_selected().unwrap_or(false),
                checkable,
                checked,
                child_virtual_ids,
            };
            self.nodes.insert(vid, vnode);
        }

        self.outbound_events.push(AndroidA11yEvent {
            event_type: AndroidA11yEventType::WindowContentChanged,
            virtual_view_id: ANDROID_HOST_VIEW_ID,
            text: None,
        });
        if self.input_focused_id != prev_focus {
            if let Some(fid) = self.input_focused_id {
                self.outbound_events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewFocused,
                    virtual_view_id: fid,
                    text: None,
                });
            }
        }
    }

    /// Mirrors `AccessibilityNodeProvider.createAccessibilityNodeInfo(virtualViewId)`.
    pub fn create_accessibility_node_info(
        &self,
        virtual_view_id: i32,
    ) -> Option<&AndroidVirtualViewNode> {
        self.nodes.get(&virtual_view_id)
    }

    /// Mirrors `AccessibilityNodeProvider.findFocus(focusType)`.
    pub fn find_focus(&self, accessibility_focus: bool) -> Option<&AndroidVirtualViewNode> {
        let target = if accessibility_focus {
            self.a11y_focused_id
        } else {
            self.input_focused_id
        }?;
        self.nodes.get(&target)
    }

    /// Explore-by-Touch spatial hit test returning the smallest-area non-root
    /// virtual view containing `(x, y)`.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<i32> {
        let ix = x.round() as i32;
        let iy = y.round() as i32;
        let mut best: Option<(i32, i64)> = None;
        for (&vid, node) in &self.nodes {
            if vid == ANDROID_HOST_VIEW_ID {
                continue;
            }
            let [l, t, r, b] = node.bounds_in_screen;
            if ix >= l && ix <= r && iy >= t && iy <= b {
                let area = i64::from((r - l).max(0)) * i64::from((b - t).max(0));
                if best.is_none_or(|(_, prev)| area <= prev) {
                    best = Some((vid, area));
                }
            }
        }
        best.map(|(vid, _)| vid)
    }

    /// Mirrors `AccessibilityNodeProvider.performAction(virtualViewId, action, args)`.
    ///
    /// Handles TalkBack accessibility focus locally and translates semantic
    /// actions into [`A11yActionIntent`] for the host runtime.
    pub fn perform_action(
        &mut self,
        virtual_view_id: i32,
        action_mask: u32,
        text_arg: Option<String>,
    ) -> A11yResult<Option<A11yActionIntent>> {
        let schema_id = self
            .nodes
            .get(&virtual_view_id)
            .map(|n| n.schema_id.clone())
            .ok_or(A11yError::UnknownNodeId(virtual_view_id as u64))?;

        match action_mask {
            ANDROID_ACTION_ACCESSIBILITY_FOCUS => {
                if let Some(prev) = self.a11y_focused_id {
                    if let Some(node) = self.nodes.get_mut(&prev) {
                        node.accessibility_focused = false;
                    }
                }
                self.a11y_focused_id = Some(virtual_view_id);
                if let Some(node) = self.nodes.get_mut(&virtual_view_id) {
                    node.accessibility_focused = true;
                }
                self.outbound_events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewAccessibilityFocused,
                    virtual_view_id,
                    text: None,
                });
                Ok(None)
            }
            ANDROID_ACTION_CLEAR_ACCESSIBILITY_FOCUS => {
                if self.a11y_focused_id == Some(virtual_view_id) {
                    self.a11y_focused_id = None;
                    if let Some(node) = self.nodes.get_mut(&virtual_view_id) {
                        node.accessibility_focused = false;
                    }
                }
                Ok(None)
            }
            ANDROID_ACTION_CLICK => Ok(Some(A11yActionIntent::Click { schema_id })),
            ANDROID_ACTION_FOCUS => Ok(Some(A11yActionIntent::Focus { schema_id })),
            ANDROID_ACTION_CLEAR_FOCUS => Ok(Some(A11yActionIntent::Blur { schema_id })),
            ANDROID_ACTION_EXPAND => Ok(Some(A11yActionIntent::Expand { schema_id })),
            ANDROID_ACTION_COLLAPSE => Ok(Some(A11yActionIntent::Collapse { schema_id })),
            ANDROID_ACTION_SCROLL_FORWARD => {
                Ok(Some(A11yActionIntent::ScrollIntoView { schema_id }))
            }
            ANDROID_ACTION_SCROLL_BACKWARD => {
                Ok(Some(A11yActionIntent::ScrollIntoView { schema_id }))
            }
            ANDROID_ACTION_SET_TEXT => {
                let value = text_arg.ok_or_else(|| {
                    A11yError::UnsupportedAction("ACTION_SET_TEXT requires text_arg".into())
                })?;
                Ok(Some(A11yActionIntent::SetValue { schema_id, value }))
            }
            other => Err(A11yError::UnsupportedAction(format!(
                "unsupported Android accessibility action 0x{other:x}"
            ))),
        }
    }

    /// Queue a TalkBack `TYPE_ANNOUNCEMENT` event from a [`LiveAnnouncement`].
    pub fn announce(&mut self, announcement: &LiveAnnouncement) {
        self.outbound_events.push(AndroidA11yEvent {
            event_type: AndroidA11yEventType::Announcement,
            virtual_view_id: ANDROID_HOST_VIEW_ID,
            text: Some(announcement.message.clone()),
        });
    }

    /// Drain queued [`AndroidA11yEvent`]s for JNI dispatch.
    pub fn drain_events(&mut self) -> Vec<AndroidA11yEvent> {
        std::mem::take(&mut self.outbound_events)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

fn node_id_to_android_virtual_id(id: NodeId) -> i32 {
    // Fold 64-bit AccessKit NodeId into a positive 31-bit Android virtual view id (`>= 1`).
    let folded = ((id.0 ^ (id.0 >> 32)) as u32) & 0x7fff_ffff;
    if folded == 0 {
        1
    } else {
        folded as i32
    }
}

fn map_role_to_android_class(role: Role) -> &'static str {
    match role {
        Role::Button | Role::DefaultButton => "android.widget.Button",
        Role::CheckBox => "android.widget.CheckBox",
        Role::Switch => "android.widget.Switch",
        Role::RadioButton => "android.widget.RadioButton",
        Role::Slider => "android.widget.SeekBar",
        Role::ProgressIndicator => "android.widget.ProgressBar",
        Role::TextInput | Role::MultilineTextInput | Role::NumberInput | Role::SearchInput => {
            "android.widget.EditText"
        }
        Role::Label | Role::Heading | Role::Paragraph | Role::TextRun => "android.widget.TextView",
        Role::Image => "android.widget.ImageView",
        Role::ScrollView => "android.widget.ScrollView",
        Role::List => "android.widget.ListView",
        Role::Dialog | Role::AlertDialog => "android.app.Dialog",
        _ => "android.view.View",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas_projection::{
        project_canvas_scene_nodes, CanvasNodeKind, CanvasProjectionConfig, CanvasSemanticNode,
    };
    use crate::live::LivePoliteness;
    use crate::semantics::ElementBounds;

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
        assert!(events.iter().any(|e| e.event_type
            == AndroidA11yEventType::ViewAccessibilityFocused
            && e.virtual_view_id == hit_vid));
        assert!(events.iter().any(|e| {
            e.event_type == AndroidA11yEventType::Announcement
                && e.text.as_deref() == Some("Saved design")
        }));
    }
}
