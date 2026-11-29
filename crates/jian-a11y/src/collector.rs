//! Framework-ready `ElementSemantics` and incremental `A11yCollector` for
//! `jian-ui` and `jian-kit` (spec §4.7 & §5).
//!
//! Features:
//! - Ergonomic [`ElementSemantics`] descriptor mapping UI components onto
//!   `accesskit::Node` (roles, bounds, labels, values, ranges, toggles,
//!   expanded/selected state, disabled, actions, and modal markers).
//! - **Modal focus-trap scoping**: when one or more modal scopes are active,
//!   only the topmost modal subtree (plus live-region nodes) is exposed and
//!   focus is constrained inside the active modal.
//! - **Incremental node-diff emission**: hashes each collected node's semantic
//!   payload and child list across frames, emitting only changed nodes on
//!   subsequent frames (or `None` when nothing changed).

use std::collections::{BTreeMap, HashMap, HashSet};

use accesskit::{Live, Node, NodeId, Role, Tree, TreeUpdate};

use crate::live::{LiveAnnounceQueue, LivePoliteness};
use crate::projection::{LIVE_ASSERTIVE_NODE_ID, LIVE_POLITE_NODE_ID, ROOT_NODE_ID};
use crate::semantics::FnvHasher;
pub use crate::semantics::{ElementBounds, ElementRole, ElementSemantics};

/// Summary of an [`A11yCollector::finish_frame`] diff pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A11yDiffSummary {
    /// Number of nodes included in the emitted `TreeUpdate` (`0` if unchanged).
    pub emitted_nodes: usize,
    /// Total reachable nodes in the active tree (after modal focus-trap scoping).
    pub total_nodes: usize,
    /// `true` when a full `Tree` snapshot was emitted (first frame or after invalidate).
    pub is_full_tree: bool,
    /// Active topmost modal focus-trap container, if any.
    pub active_modal: Option<NodeId>,
}

/// Frame-by-frame accessibility collector with modal focus-trap scoping and
/// incremental node-diff emission for `jian-ui` / `jian-kit`.
#[derive(Default)]
pub struct A11yCollector {
    root_bounds: ElementBounds,
    root_label: Option<String>,
    nodes: BTreeMap<NodeId, ElementSemantics>,
    children: BTreeMap<NodeId, Vec<NodeId>>,
    insertion_order: Vec<NodeId>,
    modal_stack: Vec<NodeId>,
    requested_focus: Option<NodeId>,

    // Previous emitted frame state for incremental diffing.
    has_emitted_tree: bool,
    last_hashes: HashMap<NodeId, u64>,
    last_focus: Option<NodeId>,
    last_polite_text: Option<String>,
    last_assertive_text: Option<String>,
}

impl A11yCollector {
    /// Create a new collector. The first [`Self::finish_frame`] emits a full
    /// `TreeUpdate`; subsequent frames emit only modified nodes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Force the next [`Self::finish_frame`] to emit a full `TreeUpdate`.
    pub fn invalidate(&mut self) {
        self.has_emitted_tree = false;
        self.last_hashes.clear();
        self.last_focus = None;
        self.last_polite_text = None;
        self.last_assertive_text = None;
    }

    /// Begin collecting a fresh UI frame.
    pub fn begin_frame(&mut self, root_bounds: ElementBounds, root_label: Option<&str>) {
        self.root_bounds = root_bounds;
        self.root_label = root_label.map(str::to_owned);
        self.nodes.clear();
        self.children.clear();
        self.insertion_order.clear();
        self.modal_stack.clear();
        self.requested_focus = None;
    }

    /// Record a semantic element under `parent` (`None` attaches directly to
    /// [`ROOT_NODE_ID`]). Elements with `modal == true` automatically push onto
    /// the frame's modal focus-trap stack.
    pub fn push_node(&mut self, parent: Option<NodeId>, semantics: ElementSemantics) -> NodeId {
        let id = semantics.id;
        let parent_id = parent.unwrap_or(ROOT_NODE_ID);
        if semantics.modal && !self.modal_stack.contains(&id) {
            self.modal_stack.push(id);
        }
        self.nodes.insert(id, semantics);
        self.insertion_order.push(id);
        self.children.entry(parent_id).or_default().push(id);
        id
    }

    /// Set the requested keyboard focus target for this frame.
    pub fn set_focus(&mut self, focus: Option<NodeId>) {
        self.requested_focus = focus;
    }

    /// Active topmost modal focus-trap container, if one was pushed this frame.
    pub fn active_modal(&self) -> Option<NodeId> {
        self.modal_stack.last().copied()
    }

    /// Ordered list of focusable node ids for `Tab` / `Shift-Tab` traversal,
    /// constrained to the topmost active modal scope when a modal is open.
    pub fn focusable_order(&self) -> Vec<NodeId> {
        let reachable = self.reachable_node_set();
        self.insertion_order
            .iter()
            .copied()
            .filter(|id| {
                reachable.contains(id)
                    && self
                        .nodes
                        .get(id)
                        .is_some_and(|sem| sem.focusable && !sem.disabled)
            })
            .collect()
    }

    /// Finalize the frame and emit either an incremental [`TreeUpdate`] (only
    /// changed nodes + focus + live regions) or `None` when nothing changed.
    pub fn finish_frame(
        &mut self,
        live_queue: &mut LiveAnnounceQueue,
    ) -> (Option<TreeUpdate>, A11yDiffSummary) {
        let active_modal = self.active_modal();
        let reachable = self.reachable_node_set();

        // Drain live announcements into persistent polite / assertive text slots.
        for announcement in live_queue.drain() {
            match announcement.politeness {
                LivePoliteness::Polite => self.last_polite_text = Some(announcement.message),
                LivePoliteness::Assertive => self.last_assertive_text = Some(announcement.message),
            }
        }

        // Build root children: if a modal is active, expose only the modal root
        // (focus trap) plus live regions so screen readers cannot escape behind
        // the modal scrim.
        let mut root_children: Vec<NodeId> = match active_modal {
            Some(modal_id) => vec![modal_id],
            None => self
                .children
                .get(&ROOT_NODE_ID)
                .cloned()
                .unwrap_or_default(),
        };
        if self.last_polite_text.is_some() {
            root_children.push(LIVE_POLITE_NODE_ID);
        }
        if self.last_assertive_text.is_some() {
            root_children.push(LIVE_ASSERTIVE_NODE_ID);
        }

        // Resolve focus constrained to reachable nodes (modal focus trap).
        let effective_focus = self.resolve_effective_focus(&reachable, active_modal);

        let mut next_hashes: HashMap<NodeId, u64> = HashMap::new();
        let mut changed_nodes: Vec<(NodeId, Node)> = Vec::new();
        let is_full = !self.has_emitted_tree;

        // 1. Root window node.
        let mut root_node = Node::new(Role::Window);
        root_node.set_bounds(self.root_bounds.to_accesskit_rect());
        if let Some(label) = &self.root_label {
            root_node.set_label(label.clone());
        }
        if !root_children.is_empty() {
            root_node.set_children(root_children.clone());
        }
        let root_hash = hash_root(self.root_bounds, self.root_label.as_deref(), &root_children);
        next_hashes.insert(ROOT_NODE_ID, root_hash);
        if is_full || self.last_hashes.get(&ROOT_NODE_ID) != Some(&root_hash) {
            changed_nodes.push((ROOT_NODE_ID, root_node));
        }

        // 2. Reachable semantic nodes.
        for &id in &self.insertion_order {
            if !reachable.contains(&id) {
                continue;
            }
            let Some(sem) = self.nodes.get(&id) else {
                continue;
            };
            let child_ids: Vec<NodeId> = self
                .children
                .get(&id)
                .map(|list| {
                    list.iter()
                        .copied()
                        .filter(|c| reachable.contains(c))
                        .collect()
                })
                .unwrap_or_default();
            let hash = sem.content_hash(&child_ids);
            next_hashes.insert(id, hash);
            if is_full || self.last_hashes.get(&id) != Some(&hash) {
                changed_nodes.push((id, sem.to_accesskit_node(child_ids)));
            }
        }

        // 3. Live region nodes (polite & assertive).
        if let Some(msg) = &self.last_polite_text {
            let hash = hash_live(LIVE_POLITE_NODE_ID, LivePoliteness::Polite, msg);
            next_hashes.insert(LIVE_POLITE_NODE_ID, hash);
            if is_full || self.last_hashes.get(&LIVE_POLITE_NODE_ID) != Some(&hash) {
                let mut node = Node::new(Role::Status);
                node.set_live(Live::Polite);
                node.set_label(msg.clone());
                changed_nodes.push((LIVE_POLITE_NODE_ID, node));
            }
        }
        if let Some(msg) = &self.last_assertive_text {
            let hash = hash_live(LIVE_ASSERTIVE_NODE_ID, LivePoliteness::Assertive, msg);
            next_hashes.insert(LIVE_ASSERTIVE_NODE_ID, hash);
            if is_full || self.last_hashes.get(&LIVE_ASSERTIVE_NODE_ID) != Some(&hash) {
                let mut node = Node::new(Role::Alert);
                node.set_live(Live::Assertive);
                node.set_label(msg.clone());
                changed_nodes.push((LIVE_ASSERTIVE_NODE_ID, node));
            }
        }

        let focus_changed = self.last_focus != Some(effective_focus);
        let total_nodes = next_hashes.len();
        self.last_hashes = next_hashes;
        self.last_focus = Some(effective_focus);

        if !is_full && changed_nodes.is_empty() && !focus_changed {
            return (
                None,
                A11yDiffSummary {
                    emitted_nodes: 0,
                    total_nodes,
                    is_full_tree: false,
                    active_modal,
                },
            );
        }

        self.has_emitted_tree = true;
        let emitted_nodes = changed_nodes.len();
        let update = TreeUpdate {
            nodes: changed_nodes,
            tree: is_full.then(|| Tree::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus: effective_focus,
        };
        (
            Some(update),
            A11yDiffSummary {
                emitted_nodes,
                total_nodes,
                is_full_tree: is_full,
                active_modal,
            },
        )
    }

    fn reachable_node_set(&self) -> HashSet<NodeId> {
        let mut reachable = HashSet::new();
        let mut stack = match self.active_modal() {
            Some(modal_id) => vec![modal_id],
            None => self
                .children
                .get(&ROOT_NODE_ID)
                .cloned()
                .unwrap_or_default(),
        };
        while let Some(id) = stack.pop() {
            if reachable.insert(id) {
                if let Some(kids) = self.children.get(&id) {
                    stack.extend(kids.iter().copied());
                }
            }
        }
        reachable
    }

    fn resolve_effective_focus(
        &self,
        reachable: &HashSet<NodeId>,
        active_modal: Option<NodeId>,
    ) -> NodeId {
        if let Some(req) = self.requested_focus {
            if reachable.contains(&req) {
                return req;
            }
        }
        if let Some(modal_id) = active_modal {
            // Trap focus inside the active modal: pick first focusable descendant
            // or the modal container itself.
            for &id in &self.insertion_order {
                if reachable.contains(&id)
                    && self
                        .nodes
                        .get(&id)
                        .is_some_and(|sem| sem.focusable && !sem.disabled)
                {
                    return id;
                }
            }
            return modal_id;
        }
        ROOT_NODE_ID
    }
}

fn hash_root(bounds: ElementBounds, label: Option<&str>, children: &[NodeId]) -> u64 {
    let mut h = FnvHasher::new();
    h.write_u64(ROOT_NODE_ID.0);
    h.write_u64(bounds.x.to_bits());
    h.write_u64(bounds.y.to_bits());
    h.write_u64(bounds.width.to_bits());
    h.write_u64(bounds.height.to_bits());
    h.write_opt_str(label);
    h.write_u64(children.len() as u64);
    for &c in children {
        h.write_u64(c.0);
    }
    h.finish()
}

fn hash_live(id: NodeId, politeness: LivePoliteness, message: &str) -> u64 {
    let mut h = FnvHasher::new();
    h.write_u64(id.0);
    h.write_u8(match politeness {
        LivePoliteness::Polite => 1,
        LivePoliteness::Assertive => 2,
    });
    h.write_opt_str(Some(message));
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::Action;

    #[test]
    fn incremental_diff_emits_only_changed_nodes_and_skips_idle_frames() {
        let mut collector = A11yCollector::new();
        let mut live = LiveAnnounceQueue::new();
        let root_bounds = ElementBounds::new(0.0, 0.0, 800.0, 600.0);

        // Frame 1: full tree (root + 2 buttons = 3 nodes).
        collector.begin_frame(root_bounds, Some("OpenPencil"));
        let save_id = collector.push_node(
            None,
            ElementSemantics::new("btn-save", ElementRole::Button)
                .with_label("Save")
                .with_bounds(ElementBounds::new(10.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        let export_id = collector.push_node(
            None,
            ElementSemantics::new("btn-export", ElementRole::Button)
                .with_label("Export")
                .with_bounds(ElementBounds::new(100.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        collector.set_focus(Some(save_id));

        let (u1, s1) = collector.finish_frame(&mut live);
        assert!(s1.is_full_tree);
        assert_eq!(s1.emitted_nodes, 3);
        assert_eq!(s1.total_nodes, 3);
        assert_eq!(u1.unwrap().focus, save_id);

        // Frame 2: identical -> None emitted.
        collector.begin_frame(root_bounds, Some("OpenPencil"));
        collector.push_node(
            None,
            ElementSemantics::new("btn-save", ElementRole::Button)
                .with_label("Save")
                .with_bounds(ElementBounds::new(10.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        collector.push_node(
            None,
            ElementSemantics::new("btn-export", ElementRole::Button)
                .with_label("Export")
                .with_bounds(ElementBounds::new(100.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        collector.set_focus(Some(save_id));
        let (u2, s2) = collector.finish_frame(&mut live);
        assert!(u2.is_none());
        assert_eq!(s2.emitted_nodes, 0);

        // Frame 3: only `btn-export` label changes -> emits ONLY 1 node!
        collector.begin_frame(root_bounds, Some("OpenPencil"));
        collector.push_node(
            None,
            ElementSemantics::new("btn-save", ElementRole::Button)
                .with_label("Save")
                .with_bounds(ElementBounds::new(10.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        collector.push_node(
            None,
            ElementSemantics::new("btn-export", ElementRole::Button)
                .with_label("Export PNG")
                .with_bounds(ElementBounds::new(100.0, 10.0, 80.0, 32.0))
                .with_focusable(true)
                .with_action(Action::Click),
        );
        collector.set_focus(Some(save_id));
        let (u3, s3) = collector.finish_frame(&mut live);
        assert!(!s3.is_full_tree);
        assert_eq!(s3.emitted_nodes, 1);
        let u3 = u3.expect("incremental update");
        assert!(u3.tree.is_none());
        assert_eq!(u3.nodes.len(), 1);
        assert_eq!(u3.nodes[0].0, export_id);
    }

    #[test]
    fn modal_focus_trap_scopes_tree_and_clamps_focus_inside_dialog() {
        let mut collector = A11yCollector::new();
        let mut live = LiveAnnounceQueue::new();
        let root_bounds = ElementBounds::new(0.0, 0.0, 800.0, 600.0);

        collector.begin_frame(root_bounds, Some("App"));
        let bg_btn = collector.push_node(
            None,
            ElementSemantics::new("bg-btn", ElementRole::Button)
                .with_label("Background Action")
                .with_focusable(true),
        );
        let dialog_id = collector.push_node(
            None,
            ElementSemantics::new("confirm-dialog", ElementRole::Dialog)
                .with_label("Delete Layer")
                .with_modal(true),
        );
        let ok_btn = collector.push_node(
            Some(dialog_id),
            ElementSemantics::new("dialog-ok", ElementRole::Button)
                .with_label("Confirm")
                .with_focusable(true)
                .with_action(Action::Click),
        );
        // Attempt to leave focus on the background button behind the modal.
        collector.set_focus(Some(bg_btn));

        assert_eq!(collector.active_modal(), Some(dialog_id));
        assert_eq!(collector.focusable_order(), vec![ok_btn]);

        let (update, summary) = collector.finish_frame(&mut live);
        assert_eq!(summary.active_modal, Some(dialog_id));
        // Root + Dialog + Confirm = 3 (background button excluded by trap).
        assert_eq!(summary.total_nodes, 3);
        let update = update.expect("tree emitted");
        assert_eq!(
            update.focus, ok_btn,
            "focus must be trapped inside the active modal dialog"
        );
        assert!(
            !update.nodes.iter().any(|(id, _)| *id == bg_btn),
            "background node must not be exposed while modal trap is active"
        );
    }
}
