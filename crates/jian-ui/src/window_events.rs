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
    MouseButton, MouseDownEvent, MouseDownListener, MouseMoveEvent, MouseMoveListener,
    MouseUpEvent, MouseUpListener, ScrollWheelEvent, ScrollWheelListener, TouchPhase, Window,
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

    pub(crate) fn refresh_hovered_elements(&mut self) -> Vec<Hitbox> {
        let hits = self.hit_test(self.mouse_position);
        self.hovered_elements.clear();
        self.hovered_elements
            .extend(hits.iter().filter_map(|hb| hb.element_id.clone()));
        hits
    }

    /// Dispatch a pointer move event, updating hover state and invoking matching listeners.
    pub fn dispatch_mouse_move(&mut self, event: MouseMoveEvent, cx: &mut App) -> bool {
        self.move_and_damage(event, cx).0
    }

    pub(crate) fn move_and_damage(&mut self, event: MouseMoveEvent, cx: &mut App) -> (bool, bool) {
        self.mouse_position = event.position;
        let hits = self.hit_test(event.position);
        let mut changed = false;
        let mut count = 0;
        for id in hits.iter().filter_map(|hit| hit.element_id.as_ref()) {
            count += 1;
            changed |= !self.hovered_elements.contains(id);
        }
        changed |= count != self.hovered_elements.len();
        if changed {
            self.hovered_elements.clear();
            self.hovered_elements
                .extend(hits.iter().filter_map(|hit| hit.element_id.clone()));
        }
        if self.mouse_move_listeners.is_empty() {
            cx.flush_effects();
            return (false, changed);
        }
        let hit_ids: HashSet<HitboxId> = hits.iter().map(|h| h.id).collect();
        let mut listeners: Vec<(i32, u64, MouseMoveListener)> = self
            .mouse_move_listeners
            .iter()
            .filter(|l| hit_ids.contains(&l.hitbox_id))
            .map(|l| (l.layer_priority, l.paint_order, Rc::clone(&l.handler)))
            .collect();
        listeners.sort_by_key(|entry| Reverse((entry.0, entry.1)));

        changed |= !listeners.is_empty();
        let mut handled = false;
        for (_, _, handler) in listeners {
            if handler(&event, self, cx) {
                handled = true;
                break;
            }
        }
        cx.flush_effects();
        (handled, changed)
    }

    /// Dispatch a pointer button down event in Portal-priority reverse paint order.
    pub fn dispatch_mouse_down(&mut self, event: MouseDownEvent, cx: &mut App) -> bool {
        self.reset_window_caret();
        self.mouse_position = event.position;
        let hits = self.refresh_hovered_elements();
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

    // Use exactly the same winner for checked interactions and real dispatch.
    pub(crate) fn click_listener_at(
        &self,
        hit_ids: &HashSet<HitboxId>,
    ) -> Option<&crate::window::HitListener<ClickListener>> {
        self.click_listeners
            .iter()
            .filter(|listener| hit_ids.contains(&listener.hitbox_id))
            .min_by_key(|listener| Reverse((listener.layer_priority, listener.paint_order)))
    }

    /// Dispatch a pointer button up event; fires `on_click` on the topmost matching hitbox.
    pub fn dispatch_mouse_up(&mut self, event: MouseUpEvent, cx: &mut App) -> bool {
        self.mouse_position = event.position;
        let hits = self.refresh_hovered_elements();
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
            if let Some(listener) = self.click_listener_at(&hit_ids) {
                let handler = Rc::clone(&listener.handler);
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

    /// Dispatch a touch event with tap vs drag-to-scroll disambiguation.
    pub fn dispatch_touch(&mut self, phase: TouchPhase, position: Point2D, cx: &mut App) -> bool {
        match phase {
            TouchPhase::Began => {
                self.touch_start = Some(position);
                self.touch_last = position;
                self.touch_scrolling = false;
                let captured = self.dispatch_mouse_down(
                    MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Modifiers::empty(),
                        click_count: 1,
                    },
                    cx,
                );
                self.touch_captured = captured;
                captured
            }
            TouchPhase::Moved => {
                if self.touch_captured {
                    self.touch_last = position;
                    return self.dispatch_mouse_move(
                        MouseMoveEvent {
                            position,
                            modifiers: Modifiers::empty(),
                        },
                        cx,
                    );
                }
                let dx = position.x - self.touch_last.x;
                let dy = position.y - self.touch_last.y;
                let dist = self
                    .touch_start
                    .map(|s| (position.x - s.x).hypot(position.y - s.y))
                    .unwrap_or(0.0);
                if self.touch_scrolling || dist >= 8.0 {
                    self.touch_scrolling = true;
                    self.touch_last = position;
                    self.active_hitbox = None;
                    self.active_element = None;
                    self.dispatch_scroll_wheel(
                        ScrollWheelEvent {
                            position,
                            delta_x: dx,
                            delta_y: dy,
                            modifiers: Modifiers::empty(),
                        },
                        cx,
                    )
                } else {
                    self.touch_last = position;
                    self.dispatch_mouse_move(
                        MouseMoveEvent {
                            position,
                            modifiers: Modifiers::empty(),
                        },
                        cx,
                    )
                }
            }
            TouchPhase::Ended => {
                let was_scrolling = self.touch_scrolling;
                self.touch_start = None;
                self.touch_scrolling = false;
                self.touch_captured = false;
                if was_scrolling {
                    self.active_hitbox = None;
                    self.active_element = None;
                    cx.flush_effects();
                    true
                } else {
                    self.dispatch_mouse_up(
                        MouseUpEvent {
                            position,
                            button: MouseButton::Left,
                            modifiers: Modifiers::empty(),
                        },
                        cx,
                    )
                }
            }
            TouchPhase::Cancelled => {
                let was_captured = self.touch_captured;
                self.touch_start = None;
                self.touch_scrolling = false;
                self.touch_captured = false;
                self.active_hitbox = None;
                self.active_element = None;
                if was_captured {
                    self.dispatch_mouse_up(
                        MouseUpEvent {
                            position,
                            button: MouseButton::Left,
                            modifiers: Modifiers::empty(),
                        },
                        cx,
                    )
                } else {
                    cx.flush_effects();
                    false
                }
            }
        }
    }

    fn bubble_key(&mut self, event: &KeyDownEvent, cx: &mut App) -> bool {
        // Most windows have only one eligible listener. Snapshot the handlers
        // before calling user code, but allocate a list only if it can bubble.
        let path = self.focus_tracker.focus_path();
        let mut eligible = self.key_down_listeners.iter().filter_map(|listener| {
            let depth = match listener.focus_id {
                Some(id) => path.iter().position(|&node| node == id)? + 1,
                None => 0,
            };
            Some((depth, listener.paint_order, Rc::clone(&listener.handler)))
        });
        let Some(first) = eligible.next() else {
            return false;
        };
        let Some(second) = eligible.next() else {
            let (_, _, handler) = first;
            return handler(event, self, cx);
        };
        let mut candidates = vec![first, second];
        candidates.extend(eligible);
        candidates.sort_unstable_by_key(|entry| Reverse((entry.0, entry.1)));
        candidates
            .into_iter()
            .any(|(_, _, handler)| handler(event, self, cx))
    }

    /// Dispatch a keyboard key-down event:
    /// 1. Bubble through `on_key_down` listeners along the active focus chain.
    /// 2. Resolve `(keystroke, active_context_stack)` through [`App::keymap`] and
    ///    dispatch the matched [`Action`].
    /// 3. Handle built-in `Tab` / `Shift-Tab` focus traversal if still unconsumed.
    pub fn dispatch_key_down(&mut self, event: KeyDownEvent, cx: &mut App) -> bool {
        self.reset_window_caret();
        if self.bubble_key(&event, cx) {
            cx.flush_effects();
            return true;
        }

        let contexts = self.focus_tracker.active_contexts();
        if let Some(action) = cx.keymap().resolve(&event.keystroke, contexts) {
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

    /// Deliver the entire commit to one focused field. Legacy key-only controls
    /// still receive characters, but never activate key bindings or Tab traversal.
    pub fn dispatch_text_input(&mut self, text: &str, cx: &mut App) -> bool {
        self.ime_preedit = None;
        if text.is_empty() {
            return false;
        }
        self.reset_window_caret();
        let target = self.focused();
        if let Some(handler) = target.and_then(|id| self.text_inputs.get(&id)).cloned() {
            let handled = handler(text, self, cx);
            cx.flush_effects();
            return handled;
        }
        let mut any_handled = false;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            let key = match ch {
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    "enter".to_string()
                }
                '\n' => "enter".to_string(),
                '\t' => "tab".to_string(),
                other => other.to_string(),
            };
            let handled = self.bubble_key(
                &KeyDownEvent {
                    keystroke: crate::Keystroke::new(&key, crate::Modifiers::empty()),
                    raw_key: key,
                    repeat: false,
                },
                cx,
            );
            any_handled |= handled;
            cx.flush_effects();
            if self.focused() != target {
                break;
            }
        }
        any_handled
    }

    /// Dispatch a typed [`Action`] from the focused element up the focus chain to global handlers.
    pub fn dispatch_action(&mut self, action: &dyn Action, cx: &mut App) -> bool {
        let target_type = action.as_any().type_id();
        let focus_path = self.focus_tracker.focus_path();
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

        let mut occurrences = std::collections::HashMap::<String, usize>::new();
        for (idx, spec) in self.a11y_nodes.iter().enumerate() {
            // Insertions elsewhere in a list must not renumber a focused control.
            let path = &self.semantic_paths[idx];
            let key = format!("jian-ui:{path:?}:{:?}", spec.stable_key);
            let ordinal = occurrences.entry(key.clone()).or_default();
            let id = stable_node_id(&format!("{key}:{ordinal}"));
            *ordinal += 1;
            let mut node = Node::new(spec.role);
            node.set_author_id(spec.stable_key.clone());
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

        for (i, subtree) in self.embedded_a11y_subtrees.iter().enumerate() {
            let prefix = format!("jian-op:{:?}", self.embedded_hosts[i].0);
            let ordinal = occurrences.entry(prefix.clone()).or_default();
            let remap = |id: NodeId| stable_node_id(&format!("{prefix}:{ordinal}:{}", id.0));
            let mut root_child_ids = Vec::new();
            for (nid, mut node) in subtree.update.nodes.clone() {
                if nid == ROOT_NODE_ID {
                    root_child_ids.extend(node.children().iter().copied().map(remap));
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
                node.set_children(
                    node.children()
                        .iter()
                        .copied()
                        .map(remap)
                        .collect::<Vec<_>>(),
                );
                nodes.push((remap(nid), node));
            }
            root_children.extend(root_child_ids);
            if focus_node_id == ROOT_NODE_ID && subtree.update.focus != ROOT_NODE_ID {
                focus_node_id = remap(subtree.update.focus);
            }
            *ordinal += 1;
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

#[cfg(test)]
mod touch_tests {
    use crate::prelude::*;
    use crate::TestAppContext;

    struct TouchProbe {
        clicks: usize,
        scroll_dy: f32,
        drag_moves: usize,
        capture_drag: bool,
    }

    impl Render for TouchProbe {
        fn render(&mut self, _win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let e_click = cx.entity();
            let e_scroll = cx.entity();
            let e_drag_down = cx.entity();
            let e_drag_move = cx.entity();
            let capture = self.capture_drag;
            v_flex()
                .id("scroll-host")
                .size_full()
                .on_scroll_wheel(move |ev, _, app| {
                    e_scroll.update(app, |this, _| {
                        this.scroll_dy += ev.delta_y;
                    });
                    true
                })
                .child(
                    div()
                        .id("tap-target")
                        .w(120.0)
                        .h(60.0)
                        .when(capture, |d| {
                            d.on_mouse_down(move |_, _, _| true)
                                .on_mouse_move(move |_, _, app| {
                                    e_drag_move.update(app, |this, _| {
                                        this.drag_moves += 1;
                                    });
                                    true
                                })
                        })
                        .when(!capture, |d| {
                            d.on_mouse_down(move |_, _, _| false)
                                .on_click(move |_, _, app| {
                                    e_click.update(app, |this, _| {
                                        this.clicks += 1;
                                    });
                                })
                        }),
                )
                .when(capture, |d| {
                    let _ = e_drag_down;
                    d
                })
        }
    }

    #[test]
    fn touch_tap_vs_drag_scroll_vs_capture() {
        let mut cx = TestAppContext::new(400.0, 400.0);
        let view = cx.app.new_entity(|_| TouchProbe {
            clicks: 0,
            scroll_dy: 0.0,
            drag_moves: 0,
            capture_drag: false,
        });
        cx.render_view(&view).expect("render touch probe");

        // 1. Short tap -> click fires, scroll == 0
        cx.window
            .dispatch_touch(TouchPhase::Began, Point2D::new(40.0, 20.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Moved, Point2D::new(42.0, 22.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Ended, Point2D::new(42.0, 22.0), &mut cx.app);
        assert_eq!(view.read(&cx.app).clicks, 1);
        assert_eq!(view.read(&cx.app).scroll_dy, 0.0);

        // 2. Drag >= 8px -> scroll fires, click suppressed
        cx.window
            .dispatch_touch(TouchPhase::Began, Point2D::new(40.0, 20.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Moved, Point2D::new(40.0, 60.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Ended, Point2D::new(40.0, 60.0), &mut cx.app);
        assert_eq!(view.read(&cx.app).clicks, 1);
        assert!((view.read(&cx.app).scroll_dy - 40.0).abs() < 0.01);

        // 3. Captured on_mouse_down -> drag move fires instead of scroll
        view.update(&mut cx.app, |this, tcx| {
            this.capture_drag = true;
            this.scroll_dy = 0.0;
            tcx.notify();
        });
        cx.render_frame().expect("re-render captured");
        cx.window
            .dispatch_touch(TouchPhase::Began, Point2D::new(40.0, 20.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Moved, Point2D::new(40.0, 50.0), &mut cx.app);
        cx.window
            .dispatch_touch(TouchPhase::Ended, Point2D::new(40.0, 50.0), &mut cx.app);
        assert_eq!(view.read(&cx.app).drag_moves, 1);
        assert_eq!(view.read(&cx.app).scroll_dy, 0.0);
    }

    struct OverflowClipProbe {
        top_clicks: usize,
        scrolled_off_clicks: usize,
        visible_clicks: usize,
    }

    impl Render for OverflowClipProbe {
        fn render(&mut self, _win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let e_top = cx.entity();
            let e_off = cx.entity();
            let e_vis = cx.entity();
            v_flex()
                .size_full()
                .child(
                    div()
                        .id("top-btn")
                        .w(120.0)
                        .h(40.0)
                        .on_click(move |_, _, app| {
                            e_top.update(app, |this, _| this.top_clicks += 1);
                        }),
                )
                .child(
                    v_flex()
                        .id("clipped-viewport")
                        .w(120.0)
                        .h(80.0)
                        .overflow_hidden()
                        .child(
                            v_flex()
                                .w_full()
                                .top(-36.0)
                                .child(div().id("scrolled-off-item").w_full().h(36.0).on_click(
                                    move |_, _, app| {
                                        e_off.update(app, |this, _| {
                                            this.scrolled_off_clicks += 1;
                                        });
                                    },
                                ))
                                .child(div().id("visible-item").w_full().h(36.0).on_click(
                                    move |_, _, app| {
                                        e_vis.update(app, |this, _| {
                                            this.visible_clicks += 1;
                                        });
                                    },
                                )),
                        ),
                )
        }
    }

    #[test]
    fn clipped_overflow_children_do_not_steal_hitboxes_outside_viewport() {
        let mut cx = TestAppContext::new(200.0, 200.0);
        let view = cx.app.new_entity(|_| OverflowClipProbe {
            top_clicks: 0,
            scrolled_off_clicks: 0,
            visible_clicks: 0,
        });
        cx.render_view(&view).expect("render overflow clip probe");

        // Top button is at y: 0..40; scrolled-off child's layout sits at y: 4..40 with higher paint order,
        // but must be clipped out by the overflow_hidden viewport (y: 40..120).
        cx.click(20.0, 20.0);
        assert_eq!(view.read(&cx.app).top_clicks, 1);
        assert_eq!(view.read(&cx.app).scrolled_off_clicks, 0);

        // Visible child sits at y: 40..76 inside the viewport and should receive clicks normally.
        cx.click(20.0, 55.0);
        assert_eq!(view.read(&cx.app).visible_clicks, 1);
    }

    struct TextInputProbe {
        handle: crate::FocusHandle,
        keys: Vec<String>,
    }

    impl Render for TextInputProbe {
        fn render(&mut self, _win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let e_key = cx.entity();
            div()
                .id("text-probe")
                .size(120.0)
                .track_focus(&self.handle)
                .a11y_role(jian_a11y::accesskit::Role::TextInput)
                .on_key_down(move |ev, _, app| {
                    let k = ev.raw_key.clone();
                    e_key.update(app, |this, _| this.keys.push(k));
                    true
                })
        }
    }

    #[test]
    fn wants_text_input_and_dispatch_text_input_handle_utf8_and_newlines() {
        let mut cx = TestAppContext::new(200.0, 200.0);
        let handle = crate::FocusHandle::new();
        let view = cx.app.new_entity(|_| TextInputProbe {
            handle: handle.clone(),
            keys: Vec::new(),
        });
        cx.render_view(&view).expect("render text probe");
        assert!(!cx.window.wants_text_input());

        cx.window.focus(&handle);
        cx.render_frame().expect("re-render focused text probe");
        assert!(cx.window.wants_text_input());

        assert!(cx.window.dispatch_text_input("你好\r\nA", &mut cx.app));
        assert_eq!(view.read(&cx.app).keys, vec!["你", "好", "enter", "A"]);
    }
}
