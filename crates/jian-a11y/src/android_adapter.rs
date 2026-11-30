//! Host-testable Android `AccessibilityNodeProvider` / `AccessibilityNodeInfo`
//! adapter (`AndroidAccessibilityAdapter`, spec §4.7).
//!
//! Translates [`accesskit::TreeUpdate`] snapshots into Android virtual-view
//! hierarchies with standard Android `AccessibilityNodeInfo` action bitmasks,
//! Explore-by-Touch hit-testing, accessibility focus tracking, incremental
//! tree diffing ([`AndroidAccessibilityAdapter::apply_tree_update_diff`]), and
//! `AccessibilityEvent` queueing — 100% pure Rust and unit-testable on desktop.

use std::collections::{BTreeSet, HashMap};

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

// Standard `android.view.accessibility.AccessibilityEvent.CONTENT_CHANGE_TYPE_*` flags.
pub const ANDROID_CONTENT_CHANGE_TYPE_SUBTREE: u32 = 0x0000_0001;
pub const ANDROID_CONTENT_CHANGE_TYPE_TEXT: u32 = 0x0000_0002;
pub const ANDROID_CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION: u32 = 0x0000_0004;

/// Subset of `android.view.accessibility.AccessibilityEvent` type codes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum AndroidA11yEventType {
    ViewSelected = 0x0000_0004,
    ViewFocused = 0x0000_0008,
    ViewTextChanged = 0x0000_0010,
    WindowContentChanged = 0x0000_0800,
    Announcement = 0x0000_4000,
    ViewAccessibilityFocused = 0x0000_8000,
    ViewAccessibilityFocusCleared = 0x0001_0000,
}

/// Granular diff classification attached to incremental Android accessibility events.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AndroidA11yDiffKind {
    /// A virtual view node was inserted into the accessibility hierarchy.
    NodeAdded,
    /// A virtual view node was removed from the accessibility hierarchy.
    NodeRemoved,
    /// A node's geometry, children, actions, or description changed.
    SubtreeChanged,
    /// Input focus moved to another virtual view.
    FocusChanged,
    /// A node's textual value changed.
    TextChanged,
    /// A node's selection state became active.
    SelectionChanged,
}

/// Summary returned by [`AndroidAccessibilityAdapter::apply_tree_update_diff`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AndroidA11yDiffSummary {
    /// Newly materialized virtual view IDs (sorted ascending).
    pub added: Vec<i32>,
    /// Removed virtual view IDs (sorted ascending).
    pub removed: Vec<i32>,
    /// Existing virtual view IDs whose attributes/children changed (sorted ascending).
    pub updated: Vec<i32>,
    /// `Some(new_focus)` if input focus changed during this update.
    pub focus_changed: Option<Option<i32>>,
    /// Number of [`AndroidA11yEvent`]s queued by this update.
    pub events_emitted: usize,
}

impl AndroidA11yDiffSummary {
    /// Returns `true` when no nodes changed and focus stayed identical.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.updated.is_empty()
            && self.focus_changed.is_none()
    }

    /// Returns `true` when virtual views were added or removed.
    pub fn has_structural_changes(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// Outbound Android `AccessibilityEvent` queued for JNI delivery to TalkBack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidA11yEvent {
    pub event_type: AndroidA11yEventType,
    pub virtual_view_id: i32,
    pub text: Option<String>,
    pub diff_kind: Option<AndroidA11yDiffKind>,
}

impl AndroidA11yEvent {
    /// Android `AccessibilityEvent.setContentChangeTypes(...)` bitmask for
    /// `TYPE_WINDOW_CONTENT_CHANGED` events (`0` for non-content events).
    pub const fn content_change_types(&self) -> u32 {
        match (self.event_type, self.diff_kind) {
            (
                AndroidA11yEventType::WindowContentChanged,
                Some(AndroidA11yDiffKind::TextChanged),
            ) => ANDROID_CONTENT_CHANGE_TYPE_TEXT,
            (
                AndroidA11yEventType::WindowContentChanged,
                Some(AndroidA11yDiffKind::NodeAdded | AndroidA11yDiffKind::NodeRemoved),
            ) => ANDROID_CONTENT_CHANGE_TYPE_SUBTREE,
            (
                AndroidA11yEventType::WindowContentChanged,
                Some(AndroidA11yDiffKind::SubtreeChanged),
            ) => {
                ANDROID_CONTENT_CHANGE_TYPE_SUBTREE
                    | ANDROID_CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION
            }
            (AndroidA11yEventType::WindowContentChanged, _) => ANDROID_CONTENT_CHANGE_TYPE_SUBTREE,
            _ => 0,
        }
    }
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

    /// Materialize an [`accesskit::TreeUpdate`] into Android virtual views,
    /// queueing a full `WindowContentChanged` refresh and focus event.
    pub fn apply_tree_update(
        &mut self,
        update: &TreeUpdate,
        id_map: Option<&HashMap<NodeId, String>>,
    ) {
        let prev_focus = self.input_focused_id;
        let (next_nodes, next_node_to_virtual, next_focus) = self.materialize_tree(update, id_map);

        self.nodes = next_nodes;
        self.node_to_virtual = next_node_to_virtual;
        self.root_virtual_id = ANDROID_HOST_VIEW_ID;
        self.input_focused_id = next_focus;
        if let Some(a11y_fid) = self.a11y_focused_id {
            if !self.nodes.contains_key(&a11y_fid) {
                self.a11y_focused_id = None;
            }
        }

        self.outbound_events.push(AndroidA11yEvent {
            event_type: AndroidA11yEventType::WindowContentChanged,
            virtual_view_id: ANDROID_HOST_VIEW_ID,
            text: None,
            diff_kind: Some(AndroidA11yDiffKind::SubtreeChanged),
        });
        if self.input_focused_id != prev_focus {
            if let Some(fid) = self.input_focused_id {
                self.outbound_events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewFocused,
                    virtual_view_id: fid,
                    text: None,
                    diff_kind: Some(AndroidA11yDiffKind::FocusChanged),
                });
            }
        }
    }

    /// Incrementally diff an [`accesskit::TreeUpdate`] against the current
    /// virtual-view snapshot and queue only granular TalkBack events
    /// (`NodeAdded`, `NodeRemoved`, `SubtreeChanged`, `TextChanged`,
    /// `SelectionChanged`, `FocusChanged`). Idle frames with zero changes emit
    /// zero events.
    pub fn apply_tree_update_diff(
        &mut self,
        update: &TreeUpdate,
        id_map: Option<&HashMap<NodeId, String>>,
    ) -> AndroidA11yDiffSummary {
        let prev_focus = self.input_focused_id;
        let prev_a11y_focus = self.a11y_focused_id;
        let (mut next_nodes, next_node_to_virtual, next_focus) =
            self.materialize_tree(update, id_map);

        let prev_ids: BTreeSet<i32> = self.nodes.keys().copied().collect();
        let next_ids: BTreeSet<i32> = next_nodes.keys().copied().collect();

        let added: Vec<i32> = next_ids.difference(&prev_ids).copied().collect();
        let removed: Vec<i32> = prev_ids.difference(&next_ids).copied().collect();

        let mut updated = Vec::new();
        let mut events = Vec::new();

        // Emit removal notifications first and clear stale TalkBack focus.
        for &vid in &removed {
            if prev_a11y_focus == Some(vid) {
                self.a11y_focused_id = None;
                events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewAccessibilityFocusCleared,
                    virtual_view_id: vid,
                    text: None,
                    diff_kind: Some(AndroidA11yDiffKind::NodeRemoved),
                });
            }
            let target_parent = self
                .nodes
                .get(&vid)
                .map(|n| n.parent_virtual_id)
                .filter(|p| next_nodes.contains_key(p))
                .unwrap_or(ANDROID_HOST_VIEW_ID);
            events.push(AndroidA11yEvent {
                event_type: AndroidA11yEventType::WindowContentChanged,
                virtual_view_id: target_parent,
                text: None,
                diff_kind: Some(AndroidA11yDiffKind::NodeRemoved),
            });
        }

        // Emit granular node-added notifications.
        for &vid in &added {
            let label = next_nodes
                .get(&vid)
                .and_then(|n| n.content_description.clone().or_else(|| n.text.clone()));
            events.push(AndroidA11yEvent {
                event_type: AndroidA11yEventType::WindowContentChanged,
                virtual_view_id: vid,
                text: label,
                diff_kind: Some(AndroidA11yDiffKind::NodeAdded),
            });
        }

        // Compare retained nodes for property, text, selection, and subtree diffs.
        for &vid in prev_ids.intersection(&next_ids) {
            let Some(prev_node) = self.nodes.get(&vid) else {
                continue;
            };
            let Some(next_node) = next_nodes.get(&vid) else {
                continue;
            };
            if prev_node == next_node {
                continue;
            }
            updated.push(vid);

            if prev_node.text != next_node.text {
                events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewTextChanged,
                    virtual_view_id: vid,
                    text: next_node.text.clone(),
                    diff_kind: Some(AndroidA11yDiffKind::TextChanged),
                });
            }
            if !prev_node.selected && next_node.selected {
                events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewSelected,
                    virtual_view_id: vid,
                    text: next_node.content_description.clone(),
                    diff_kind: Some(AndroidA11yDiffKind::SelectionChanged),
                });
            }
            let subtree_changed = prev_node.bounds_in_screen != next_node.bounds_in_screen
                || prev_node.content_description != next_node.content_description
                || prev_node.child_virtual_ids != next_node.child_virtual_ids
                || prev_node.actions_bitmask != next_node.actions_bitmask
                || prev_node.enabled != next_node.enabled
                || prev_node.checked != next_node.checked
                || prev_node.class_name != next_node.class_name;
            if subtree_changed {
                events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::WindowContentChanged,
                    virtual_view_id: vid,
                    text: next_node.content_description.clone(),
                    diff_kind: Some(AndroidA11yDiffKind::SubtreeChanged),
                });
            }
        }

        // Preserve active accessibility_focused flag on retained nodes.
        if let Some(a11y_fid) = self.a11y_focused_id {
            if let Some(node) = next_nodes.get_mut(&a11y_fid) {
                node.accessibility_focused = true;
            }
        }

        let focus_changed = if next_focus != prev_focus {
            if let Some(fid) = next_focus {
                let label = next_nodes
                    .get(&fid)
                    .and_then(|n| n.content_description.clone().or_else(|| n.text.clone()));
                events.push(AndroidA11yEvent {
                    event_type: AndroidA11yEventType::ViewFocused,
                    virtual_view_id: fid,
                    text: label,
                    diff_kind: Some(AndroidA11yDiffKind::FocusChanged),
                });
            }
            Some(next_focus)
        } else {
            None
        };

        self.nodes = next_nodes;
        self.node_to_virtual = next_node_to_virtual;
        self.root_virtual_id = ANDROID_HOST_VIEW_ID;
        self.input_focused_id = next_focus;

        let events_emitted = events.len();
        self.outbound_events.extend(events);

        AndroidA11yDiffSummary {
            added,
            removed,
            updated,
            focus_changed,
            events_emitted,
        }
    }

    fn materialize_tree(
        &self,
        update: &TreeUpdate,
        id_map: Option<&HashMap<NodeId, String>>,
    ) -> (
        HashMap<i32, AndroidVirtualViewNode>,
        HashMap<NodeId, i32>,
        Option<i32>,
    ) {
        let root_node_id = update.tree.as_ref().map(|t| t.root).unwrap_or(update.focus);

        let mut node_to_virtual = HashMap::with_capacity(update.nodes.len());
        for (id, _) in &update.nodes {
            let vid = if *id == root_node_id {
                ANDROID_HOST_VIEW_ID
            } else {
                node_id_to_android_virtual_id(*id)
            };
            node_to_virtual.insert(*id, vid);
        }
        let next_focus = node_to_virtual.get(&update.focus).copied();

        let mut parent_by_child: HashMap<i32, i32> = HashMap::new();
        for (id, node) in &update.nodes {
            let pid = node_to_virtual[id];
            for child in node.children() {
                if let Some(&cid) = node_to_virtual.get(child) {
                    parent_by_child.insert(cid, pid);
                }
            }
        }

        let mut nodes = HashMap::with_capacity(update.nodes.len());
        for (id, node) in &update.nodes {
            let vid = node_to_virtual[id];
            let parent_virtual_id = parent_by_child
                .get(&vid)
                .copied()
                .unwrap_or(ANDROID_HOST_VIEW_ID);
            let child_virtual_ids: Vec<i32> = node
                .children()
                .iter()
                .filter_map(|c| node_to_virtual.get(c).copied())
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
                focused: next_focus == Some(vid),
                accessibility_focused: self.a11y_focused_id == Some(vid),
                clickable: node.supports_action(Action::Click),
                selected: node.is_selected().unwrap_or(false),
                checkable,
                checked,
                child_virtual_ids,
            };
            nodes.insert(vid, vnode);
        }

        (nodes, node_to_virtual, next_focus)
    }

    /// Mirrors `AccessibilityNodeProvider.createAccessibilityNodeInfo(virtualViewId)`.
    pub fn create_accessibility_node_info(
        &self,
        virtual_view_id: i32,
    ) -> Option<&AndroidVirtualViewNode> {
        self.nodes.get(&virtual_view_id)
    }

    /// Look up the assigned Android virtual view ID for an AccessKit [`NodeId`].
    pub fn virtual_id_for_node(&self, id: NodeId) -> Option<i32> {
        self.node_to_virtual.get(&id).copied()
    }

    /// Look up the assigned Android virtual view ID by schema node ID.
    pub fn virtual_id_for_schema_id(&self, schema_id: &str) -> Option<i32> {
        self.nodes
            .values()
            .find(|n| n.schema_id == schema_id)
            .map(|n| n.virtual_view_id)
    }

    /// Iterate over all currently materialized virtual view nodes.
    pub fn nodes(&self) -> impl Iterator<Item = &AndroidVirtualViewNode> {
        self.nodes.values()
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
                    diff_kind: Some(AndroidA11yDiffKind::FocusChanged),
                });
                Ok(None)
            }
            ANDROID_ACTION_CLEAR_ACCESSIBILITY_FOCUS => {
                if self.a11y_focused_id == Some(virtual_view_id) {
                    self.a11y_focused_id = None;
                    if let Some(node) = self.nodes.get_mut(&virtual_view_id) {
                        node.accessibility_focused = false;
                    }
                    self.outbound_events.push(AndroidA11yEvent {
                        event_type: AndroidA11yEventType::ViewAccessibilityFocusCleared,
                        virtual_view_id,
                        text: None,
                        diff_kind: Some(AndroidA11yDiffKind::FocusChanged),
                    });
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
            diff_kind: None,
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
