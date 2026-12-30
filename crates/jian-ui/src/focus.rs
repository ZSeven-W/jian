//! Focus handles, focus chains, Tab/Shift-Tab traversal, and modal focus traps.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::action::KeyContext;

static NEXT_FOCUS_ID: AtomicU64 = AtomicU64::new(1);

/// Stable identifier for a focusable element or view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FocusId(u64);

impl FocusId {
    pub fn next() -> Self {
        Self(NEXT_FOCUS_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Cloneable handle tracked by elements via `.track_focus(&handle)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FocusHandle {
    id: FocusId,
}

impl FocusHandle {
    pub fn new() -> Self {
        Self {
            id: FocusId::next(),
        }
    }

    pub fn id(&self) -> FocusId {
        self.id
    }
}

impl Default for FocusHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Focus node registered during `prepaint` for traversal and key-context dispatch.
#[derive(Debug, Clone)]
pub(crate) struct RegisteredFocusNode {
    pub id: FocusId,
    pub tab_index: i32,
    pub paint_order: u64,
    pub layer_priority: i32,
    /// Ancestor `FocusId`s from root to this node (inclusive).
    pub focus_path: Vec<FocusId>,
    /// Active `KeyContext` stack from root to this node.
    pub context_stack: Vec<KeyContext>,
    /// Whether this focus node belongs to a focus-trap scope (e.g. modal portal).
    pub trap_root: Option<FocusId>,
}

/// Per-window keyboard focus tracker.
#[derive(Debug, Default)]
pub struct FocusTracker {
    focused: Option<FocusId>,
    nodes: Vec<RegisteredFocusNode>,
    active_trap_root: Option<FocusId>,
}

impl FocusTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear per-frame registered nodes before `prepaint` rebuilds the focus chain.
    pub(crate) fn begin_frame(&mut self) {
        self.nodes.clear();
        self.active_trap_root = None;
    }

    pub(crate) fn register_node(&mut self, node: RegisteredFocusNode, is_trap_root: bool) {
        if is_trap_root {
            // Highest layer priority / latest portal trap wins.
            self.active_trap_root = Some(node.id);
        }
        self.nodes.push(node);
    }

    /// Programmatically move keyboard focus to `id`.
    pub fn focus(&mut self, id: FocusId) {
        self.focused = Some(id);
    }

    /// Clear keyboard focus.
    pub fn blur(&mut self) {
        self.focused = None;
    }

    /// Currently focused [`FocusId`], if any.
    pub fn focused(&self) -> Option<FocusId> {
        self.focused
    }

    /// Returns `true` if `id` is the exact focused element.
    pub fn is_focused(&self, id: FocusId) -> bool {
        self.focused == Some(id)
    }

    /// Returns `true` if `id` is focused or is an ancestor of the focused element.
    pub fn contains_focus(&self, id: FocusId) -> bool {
        let Some(focused) = self.focused else {
            return false;
        };
        if focused == id {
            return true;
        }
        self.nodes
            .iter()
            .find(|n| n.id == focused)
            .is_some_and(|n| n.focus_path.contains(&id))
    }

    /// Returns the active [`KeyContext`] stack for the currently focused element
    /// (ordered root -> focused leaf).
    pub fn active_context_stack(&self) -> Vec<KeyContext> {
        self.active_contexts().to_vec()
    }

    pub(crate) fn active_contexts(&self) -> &[KeyContext] {
        self.active_node().map_or(&[], |node| &node.context_stack)
    }

    /// Returns the focus path from root to the focused node (inclusive).
    pub fn focused_path(&self) -> Vec<FocusId> {
        self.focus_path().to_vec()
    }

    pub(crate) fn focus_path(&self) -> &[FocusId] {
        self.active_node()
            .map_or(self.focused.as_slice(), |node| &node.focus_path)
    }

    fn active_node(&self) -> Option<&RegisteredFocusNode> {
        let id = self.focused?;
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Compute the tab-ordered list of eligible focusable nodes (respecting any active
    /// modal focus trap and excluding `tab_index < 0`).
    fn tab_order(&self) -> Vec<FocusId> {
        let trap = self.active_trap_root;
        let mut eligible: Vec<&RegisteredFocusNode> = self
            .nodes
            .iter()
            .filter(|n| n.tab_index >= 0)
            .filter(|n| trap.is_none_or(|root| n.trap_root == Some(root) || n.id == root))
            .collect();

        // Standard tab-order: positive tab_index ascending first, then 0 in paint order.
        eligible.sort_by_key(|n| {
            let group = if n.tab_index > 0 { 0u8 } else { 1u8 };
            (group, n.tab_index, n.layer_priority, n.paint_order)
        });
        eligible.into_iter().map(|n| n.id).collect()
    }

    /// Advance keyboard focus (`Tab`). Returns the newly focused `FocusId`, if any.
    pub fn focus_next(&mut self) -> Option<FocusId> {
        let order = self.tab_order();
        if order.is_empty() {
            return None;
        }
        let next = match self
            .focused
            .and_then(|f| order.iter().position(|id| *id == f))
        {
            Some(idx) => order[(idx + 1) % order.len()],
            None => order[0],
        };
        self.focused = Some(next);
        Some(next)
    }

    /// Move keyboard focus backwards (`Shift-Tab`). Returns the newly focused `FocusId`, if any.
    pub fn focus_prev(&mut self) -> Option<FocusId> {
        let order = self.tab_order();
        if order.is_empty() {
            return None;
        }
        let prev = match self
            .focused
            .and_then(|f| order.iter().position(|id| *id == f))
        {
            Some(0) | None => *order.last()?,
            Some(idx) => order[idx - 1],
        };
        self.focused = Some(prev);
        Some(prev)
    }
}
