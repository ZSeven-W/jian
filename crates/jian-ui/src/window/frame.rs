//! Per-frame state, layout, deferred portals and paint.
use super::{AnyElement, App, DeferredPortalElement, Painter, Point2D, Window};
use crate::error::{UiError, UiResult};

impl Window {
    // --- 3-phase frame driver ---

    fn reset_frame_state(&mut self) {
        self.layout_tree.begin_frame();
        self.element_path.clear();
        if let Some(bindings) = self.agent_bindings.as_mut() {
            bindings.clear();
        }
        self.semantic_paths.clear();
        self.embedded_hosts.clear();
        self.op_hosts.clear();
        self.web_views.clear();
        if let Some(stats) = self.profile.as_mut() {
            *stats = Default::default();
        }
        self.element_bounds.clear();
        self.next_hitbox_id = 1;
        self.next_paint_order = 1;
        self.next_defer_order = 1;
        self.current_layer_priority = 0;
        self.hitboxes.clear();
        self.mouse_down_listeners.clear();
        self.mouse_up_listeners.clear();
        self.mouse_move_listeners.clear();
        self.click_listeners.clear();
        self.scroll_listeners.clear();
        self.text_inputs.clear();
        self.key_down_listeners.clear();
        self.action_listeners.clear();
        self.focus_tracker.begin_frame();
        self.focus_stack.clear();
        self.context_stack.clear();
        self.trap_stack.clear();
        self.deferred_portals.clear();
        self.deferred_draws.clear();
        self.clip_stack.clear();
        self.a11y_nodes.clear();
        self.embedded_a11y_subtrees.clear();
        self.ime_cursor_rect = None;
    }

    /// Execute the full 3-phase pipeline (`request_layout -> prepaint -> paint`)
    /// for the mounted root view, including deferred Portal overlays.
    pub fn render_root_view(&mut self, cx: &mut App, painter: &mut dyn Painter) -> UiResult<usize> {
        let Some(root_view) = self.root_view.clone() else {
            return Err(UiError::NoRootView);
        };
        let mut root_el = root_view.render(self, cx);
        self.render_element(&mut root_el, cx, painter)
    }

    /// Execute the full 3-phase pipeline for an arbitrary [`AnyElement`].
    pub fn render_element(
        &mut self,
        root: &mut AnyElement,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) -> UiResult<usize> {
        painter.begin_frame();
        let res = self.render_element_embedded(root, Point2D::ZERO, cx, painter);
        painter.end_frame();
        res
    }

    /// Execute the full 3-phase pipeline (`request_layout -> prepaint -> paint`)
    /// for an arbitrary [`AnyElement`] at `origin` inside an **already-active**
    /// [`Painter`] frame (does NOT call `begin_frame()` / `end_frame()`).
    pub fn render_element_embedded(
        &mut self,
        root: &mut AnyElement,
        origin: Point2D,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) -> UiResult<usize> {
        self.reset_frame_state();

        // Phase 1: Layout request + Taffy solve
        let timer = self.timer();
        let root_layout_id = root.request_layout(self, cx);
        self.layout_tree.compute_layout(
            root_layout_id,
            self.viewport_width,
            self.viewport_height,
        )?;
        let root_bounds = self.layout_tree.layout_bounds(root_layout_id, origin);

        if let Some(stats) = self.profile.as_mut() {
            stats.layout_us = timer.elapsed();
        }
        let timer = self.timer();
        // Phase 2: Prepaint base tree
        self.current_layer_priority = 0;
        root.prepaint(root_bounds, self, cx);
        self.clip_stack.clear();

        // Prepaint deferred Portal elements in ascending priority order (supporting nested portals).
        let mut prepared_portals: Vec<DeferredPortalElement> = Vec::new();
        while !self.deferred_portals.is_empty() {
            let mut batch = std::mem::take(&mut self.deferred_portals);
            batch.sort_by_key(|p| (p.priority, p.insertion_order));
            for mut portal in batch {
                let prev_priority = self.current_layer_priority;
                self.current_layer_priority = portal.priority;
                let portal_layout_id = portal.element.request_layout(self, cx);
                let avail_w = if portal.bounds.size.x > 0.0 {
                    portal.bounds.size.x
                } else {
                    self.viewport_width
                };
                let avail_h = if portal.bounds.size.y > 0.0 {
                    portal.bounds.size.y
                } else {
                    self.viewport_height
                };
                self.layout_tree
                    .compute_layout(portal_layout_id, avail_w, avail_h)?;
                let portal_origin = Point2D::new(
                    origin.x + portal.bounds.origin.x,
                    origin.y + portal.bounds.origin.y,
                );
                let resolved = self
                    .layout_tree
                    .layout_bounds(portal_layout_id, portal_origin);
                portal.bounds = resolved;
                portal.element.prepaint(resolved, self, cx);
                self.current_layer_priority = prev_priority;
                prepared_portals.push(portal);
            }
        }
        prepared_portals.sort_by_key(|p| (p.priority, p.insertion_order));
        let portal_count = prepared_portals.len() + self.deferred_draws.len();

        // Refresh hover states after hitboxes are finalized.
        self.refresh_hovered_elements();

        if let Some(stats) = self.profile.as_mut() {
            stats.prepaint_us = timer.elapsed();
            (stats.layout_nodes, stats.reused_nodes) = self.layout_tree.counts();
        }
        let timer = self.timer();
        // Phase 3: Paint base tree, then Portal elements & deferred draws by ascending priority.
        root.paint(root_bounds, self, cx, painter);

        let mut draws = std::mem::take(&mut self.deferred_draws);
        draws.sort_by_key(|d| (d.priority, d.insertion_order));

        let mut portal_iter = prepared_portals.into_iter().peekable();
        let mut draw_iter = draws.into_iter().peekable();
        loop {
            match (portal_iter.peek(), draw_iter.peek()) {
                (Some(p), Some(d)) => {
                    if (p.priority, p.insertion_order) <= (d.priority, d.insertion_order) {
                        let mut p = portal_iter.next().unwrap();
                        p.element.paint(p.bounds, self, cx, painter);
                    } else {
                        let d = draw_iter.next().unwrap();
                        (d.paint)(self, cx, painter);
                    }
                }
                (Some(_), None) => {
                    let mut p = portal_iter.next().unwrap();
                    p.element.paint(p.bounds, self, cx, painter);
                }
                (None, Some(_)) => {
                    let d = draw_iter.next().unwrap();
                    (d.paint)(self, cx, painter);
                }
                (None, None) => break,
            }
        }

        if let Some(stats) = self.profile.as_mut() {
            stats.paint_us = timer.elapsed();
        }
        cx.flush_effects();
        Ok(portal_count)
    }
}
