//! Window hit-testing (Portal-priority reverse paint order), pointer/keyboard/action
//! dispatch, and `jian-a11y` (`accesskit::TreeUpdate`) emission.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::rc::Rc;

use jian_a11y::accesskit::{self, Node, NodeId, Rect as AkRect, Role, Tree, TreeUpdate};
use jian_a11y::{stable_node_id, ROOT_NODE_ID};
use jian_widgets::Point2D;

use crate::action::{Action, Modifiers};
use crate::entity::App;
use crate::window::{
    ActionListener, ClickEvent, ClickListener, Hitbox, HitboxBehavior, HitboxId, KeyDownEvent,
    KeyDownListener, MouseButton, MouseDownEvent, MouseDownListener, MouseMoveEvent,
    MouseMoveListener, MouseUpEvent, MouseUpListener, ScrollWheelEvent, ScrollWheelListener,
    Window,
};

impl Window {
    /// Hit-test `point` in **reverse paint order with Portal overlay priority**:
    /// highest `layer_priority` first, then highest `paint_order` first.
    /// Stops behind any [`HitboxBehavior::BlockMouse`] hitbox.
    pub fn hit_test(&self, point: Point2D) -> Vec<Hitbox> {
        let mut candidates: Vec<&Hitbox> = self
            .hitboxes
            .iter()
            .filter(|hb| hb.behavior != HitboxBehavior::Transparent && hb.bounds.contains(point))
            .collect();
        candidates.sort_by_key(|hb| Reverse((hb.layer_priority, hb.paint_order)));

        let mut out = Vec::with_capacity(candidates.len());
        for hb in candidates {
            out.push(hb.clone());
            if hb.behavior == HitboxBehavior::BlockMouse {
                break;
            }
        }
        out
    }

    pub(crate) fn refresh_hovered_elements(&mut self) {
        self.hovered_elements.clear();
        for hb in self.hit_test(self.mouse_position) {
            if let Some(id) = hb.element_id {
                self.hovered_elements.insert(id);
            }
        }
    }

    /// Dispatch a pointer move event, updating hover state and invoking matching listeners.
    pub fn dispatch_mouse_move(&mut self, event: MouseMoveEvent, cx: &mut App) -> bool {
        self.mouse_position = event.position;
        self.refresh_hovered_elements();
        let hits = self.hit_test(event.position);
        let hit_ids: HashSet<HitboxId> = hits.iter().map(|h| h.id).collect();
        let mut listeners: Vec<(i32, u64, MouseMoveListener)> = self
            .mouse_move_listeners
            .iter()
            .filter(|l| hit_ids.contains(&l.hitbox_id))
            .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
            .collect();
        listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        let mut handled = false;
        for (_, _, handler) in listeners {
            if handler(&event, self, cx) {
                handled = true;
                break;
            }
        }
        cx.flush_effects();
        handled
    }

    /// Dispatch a pointer button down event in Portal-priority reverse paint order.
    pub fn dispatch_mouse_down(&mut self, event: MouseDownEvent, cx: &mut App) -> bool {
        self.mouse_position = event.position;
        self.refresh_hovered_elements();
        let hits = self.hit_test(event.position);
        self.active_hitbox = hits.first().map(|h| h.id);
        self.active_element = hits.iter().find_map(|h| h.element_id.clone());

        let hit_ids: HashSet<HitboxId> = hits.iter().map(|h| h.id).collect();
        let mut listeners: Vec<(i32, u64, MouseDownListener)> = self
            .mouse_down_listeners
            .iter()
            .filter(|l| hit_ids.contains(&l.hitbox_id))
            .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
            .collect();
        listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        let mut handled = false;
        for (_, _, handler) in listeners {
            if handler(&event, self, cx) {
                handled = true;
                break;
            }
        }
        cx.flush_effects();
        handled
    }

    /// Dispatch a pointer button up event; fires `on_click` on the topmost matching hitbox.
    pub fn dispatch_mouse_up(&mut self, event: MouseUpEvent, cx: &mut App) -> bool {
        self.mouse_position = event.position;
        self.refresh_hovered_elements();
        let hits = self.hit_test(event.position);
        let hit_ids: HashSet<HitboxId> = hits.iter().map(|h| h.id).collect();

        let mut up_listeners: Vec<(i32, u64, MouseUpListener)> = self
            .mouse_up_listeners
            .iter()
            .filter(|l| hit_ids.contains(&l.hitbox_id))
            .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
            .collect();
        up_listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        let mut handled = false;
        for (_, _, handler) in up_listeners {
            if handler(&event, self, cx) {
                handled = true;
                break;
            }
        }

        if event.button == MouseButton::Left && !hits.is_empty() {
            let click_event = ClickEvent {
                position: event.position,
                modifiers: event.modifiers,
            };
            let mut click_listeners: Vec<(i32, u64, ClickListener)> = self
                .click_listeners
                .iter()
                .filter(|l| hit_ids.contains(&l.hitbox_id))
                .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
                .collect();
            click_listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

            if let Some((_, _, handler)) = click_listeners.into_iter().next() {
                handler(&click_event, self, cx);
                handled = true;
            }
        }

        self.active_hitbox = None;
        self.active_element = None;
        cx.flush_effects();
        handled
    }

    /// Dispatch a scroll wheel event in Portal-priority reverse paint order.
    pub fn dispatch_scroll_wheel(&mut self, event: ScrollWheelEvent, cx: &mut App) -> bool {
        let hits = self.hit_test(event.position);
        let hit_ids: HashSet<HitboxId> = hits.iter().map(|h| h.id).collect();
        let mut listeners: Vec<(i32, u64, ScrollWheelListener)> = self
            .scroll_listeners
            .iter()
            .filter(|l| hit_ids.contains(&l.hitbox_id))
            .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
            .collect();
        listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        let mut handled = false;
        for (_, _, handler) in listeners {
            if handler(&event, self, cx) {
                handled = true;
                break;
            }
        }
        cx.flush_effects();
        handled
    }

    /// Dispatch a keyboard key-down event:
    /// 1. Bubble through `on_key_down` listeners along the active focus chain.
    /// 2. Resolve `(keystroke, active_context_stack)` through [`App::keymap`] and
    ///    dispatch the matched [`Action`].
    /// 3. Handle built-in `Tab` / `Shift-Tab` focus traversal if still unconsumed.
    pub fn dispatch_key_down(&mut self, event: KeyDownEvent, cx: &mut App) -> bool {
        let focus_path = self.focus_tracker.focused_path();
        let mut candidates: Vec<(usize, u64, KeyDownListener)> = Vec::new();
        for l in &self.key_down_listeners {
            let depth = match l.focus_id {
                Some(fid) => {
                    let Some(pos) = focus_path.iter().position(|id| *id == fid) else {
                        continue;
                    };
                    pos + 1
                }
                None => 0,
            };
            candidates.push((depth, l.paint_order, Rc::clone(&l.handler)));
        }
        candidates.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        for (_, _, handler) in candidates {
            if handler(&event, self, cx) {
                cx.flush_effects();
                return true;
            }
        }

        let contexts = self.focus_tracker.active_context_stack();
        if let Some(action) = cx.keymap().resolve(&event.keystroke, &contexts) {
            if self.dispatch_action(action.as_ref(), cx) {
                return true;
            }
        }

        if event.keystroke.key == "tab"
            && !event
                .keystroke
                .modifiers
                .intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::META)
        {
            let moved = if event.keystroke.modifiers.contains(Modifiers::SHIFT) {
                self.focus_prev().is_some()
            } else {
                self.focus_next().is_some()
            };
            cx.flush_effects();
            return moved;
        }

        cx.flush_effects();
        false
    }

    /// Dispatch a typed [`Action`] from the focused element up the focus chain to global handlers.
    pub fn dispatch_action(&mut self, action: &dyn Action, cx: &mut App) -> bool {
        let target_type = action.as_any().type_id();
        let focus_path = self.focus_tracker.focused_path();
        let mut candidates: Vec<(usize, u64, ActionListener)> = Vec::new();
        for l in &self.action_listeners {
            if l.action_type != target_type {
                continue;
            }
            let depth = match l.focus_id {
                Some(fid) => {
                    let Some(pos) = focus_path.iter().position(|id| *id == fid) else {
                        continue;
                    };
                    pos + 1
                }
                None => 0,
            };
            candidates.push((depth, l.paint_order, Rc::clone(&l.handler)));
        }
        candidates.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        let mut handled = false;
        for (_, _, handler) in candidates {
            if handler(action, self, cx) {
                handled = true;
                break;
            }
        }
        cx.flush_effects();
        handled
    }

    /// Build a complete [`accesskit::TreeUpdate`] combining all registered `jian-ui`
    /// element semantics and any embedded [`crate::OpDslView`] `.op` semantic subtrees.
    pub fn build_a11y_tree_update(&self) -> TreeUpdate {
        let mut nodes: Vec<(NodeId, Node)> = Vec::new();
        let mut root_children: Vec<NodeId> = Vec::new();
        let mut focus_node_id = ROOT_NODE_ID;

        for (idx, spec) in self.a11y_nodes.iter().enumerate() {
            let id = stable_node_id(&format!("jian-ui:{}:{idx}", spec.stable_key));
            let mut node = Node::new(spec.role);
            if let Some(label) = &spec.label {
                node.set_label(label.clone());
            }
            if let Some(value) = &spec.value {
                node.set_value(value.clone());
            }
            node.set_bounds(AkRect {
                x0: f64::from(spec.bounds.origin.x),
                y0: f64::from(spec.bounds.origin.y),
                x1: f64::from(spec.bounds.origin.x + spec.bounds.size.x),
                y1: f64::from(spec.bounds.origin.y + spec.bounds.size.y),
            });
            if spec.disabled {
                node.set_disabled();
            }
            if spec.focusable && !spec.disabled {
                node.add_action(accesskit::Action::Focus);
            }
            if spec.focus_id.is_some() && spec.focus_id == self.focus_tracker.focused() {
                focus_node_id = id;
            }
            root_children.push(id);
            nodes.push((id, node));
        }

        for subtree in &self.embedded_a11y_subtrees {
            let mut root_child_ids = Vec::new();
            for (nid, mut node) in subtree.update.nodes.clone() {
                if nid == ROOT_NODE_ID {
                    root_child_ids.extend(node.children().iter().copied());
                    continue;
                }
                if let Some(b) = node.bounds() {
                    let dx = f64::from(subtree.origin.x);
                    let dy = f64::from(subtree.origin.y);
                    node.set_bounds(AkRect {
                        x0: b.x0 + dx,
                        y0: b.y0 + dy,
                        x1: b.x1 + dx,
                        y1: b.y1 + dy,
                    });
                }
                nodes.push((nid, node));
            }
            root_children.extend(root_child_ids);
            if focus_node_id == ROOT_NODE_ID && subtree.update.focus != ROOT_NODE_ID {
                focus_node_id = subtree.update.focus;
            }
        }

        let mut root = Node::new(Role::Window);
        root.set_bounds(AkRect {
            x0: 0.0,
            y0: 0.0,
            x1: f64::from(self.viewport_width),
            y1: f64::from(self.viewport_height),
        });
        root.set_children(root_children);
        nodes.insert(0, (ROOT_NODE_ID, root));

        TreeUpdate {
            nodes,
            tree: Some(Tree::new(ROOT_NODE_ID)),
            tree_id: accesskit::TreeId::ROOT,
            focus: focus_node_id,
        }
    }
}
