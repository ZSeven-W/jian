//! Fluent GPUI-style primitives: `div()`, `h_flex()`, `v_flex()`, `text()`, and
//! `deferred()` Portal overlay wrapper.

use std::rc::Rc;

use jian_a11y::accesskit::Role;
use jian_widgets::{Color, Painter, Rect};

use crate::action::{Action, KeyContext};
use crate::element::{AnyElement, Element, ElementId, IntoElement, LayoutId};
use crate::entity::App;
use crate::focus::{FocusHandle, FocusId};
use crate::style::{CursorStyle, Overflow, Style, StyleRefinement, Styled};
pub use crate::text_and_portal::{deferred, text, Deferred, TextElement};
use crate::window::{
    A11yNodeSpec, ActionListener, ClickEvent, ClickListener, Hitbox, HitboxBehavior, KeyDownEvent,
    KeyDownListener, MouseDownEvent, MouseDownListener, MouseMoveEvent, MouseMoveListener,
    MouseUpEvent, MouseUpListener, ScrollWheelEvent, ScrollWheelListener, Window,
};

/// Create a default flex container [`Div`].
pub fn div() -> Div {
    Div::new()
}

/// Create a horizontal flex container (`flex-row`).
pub fn h_flex() -> Div {
    Div::new().flex_row()
}

/// Create a vertical flex container (`flex-col`).
pub fn v_flex() -> Div {
    Div::new().flex_col()
}

struct PendingActionHandler {
    action_type: std::any::TypeId,
    handler: ActionListener,
}

/// Core layout & painting container element with fluent [`Styled`] builders and
/// interactive event/focus/accessibility hooks.
pub struct Div {
    id: Option<ElementId>,
    style: Style,
    hover_style: Option<StyleRefinement>,
    active_style: Option<StyleRefinement>,
    focus_style: Option<StyleRefinement>,
    hitbox_behavior: HitboxBehavior,
    children: Vec<AnyElement>,
    paint_cache: Option<(u64, u64)>,

    // Focus & key-context
    focus_handle: Option<FocusHandle>,
    tab_index: i32,
    key_context: Option<KeyContext>,
    focus_trap: bool,

    // Event & action listeners
    on_click: Option<ClickListener>,
    on_mouse_down: Option<MouseDownListener>,
    on_mouse_up: Option<MouseUpListener>,
    on_mouse_move: Option<MouseMoveListener>,
    on_scroll_wheel: Option<ScrollWheelListener>,
    on_text_input: Option<crate::window::TextInputListener>,
    on_key_down: Option<KeyDownListener>,
    action_handlers: Vec<PendingActionHandler>,

    // Accessibility metadata
    a11y_role: Option<Role>,
    a11y_label: Option<String>,
    a11y_value: Option<String>,
    a11y_disabled: bool,
    agent: Option<crate::AgentHint>,
}

impl Default for Div {
    fn default() -> Self {
        Self::new()
    }
}

impl Div {
    pub fn new() -> Self {
        Self {
            id: None,
            style: Style::default(),
            hover_style: None,
            active_style: None,
            focus_style: None,
            hitbox_behavior: HitboxBehavior::Normal,
            children: Vec::new(),
            paint_cache: None,
            focus_handle: None,
            tab_index: 0,
            key_context: None,
            focus_trap: false,
            on_click: None,
            on_mouse_down: None,
            on_mouse_up: None,
            on_mouse_move: None,
            on_scroll_wheel: None,
            on_text_input: None,
            on_key_down: None,
            action_handlers: Vec::new(),
            a11y_role: None,
            a11y_label: None,
            a11y_value: None,
            a11y_disabled: false,
            agent: None,
        }
    }

    /// Cache a self-contained, clipped subtree. Give each layer a unique key
    /// within the renderer and change its revision on *every* visual change
    /// (including hover, theme and child content). Do not cache backdrops,
    /// shadows extending outside the bounds, or animated content.
    pub fn cache_paint(mut self, key: u64, revision: u64) -> Self {
        self.paint_cache = Some((key, revision));
        self
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children<I, E>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item = E>,
        E: IntoElement,
    {
        for child in children {
            self.children.push(child.into_any_element());
        }
        self
    }

    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition {
            f(self)
        } else {
            self
        }
    }

    pub fn when_some<T>(self, option: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        if let Some(val) = option {
            f(self, val)
        } else {
            self
        }
    }

    pub fn hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.hover_style = Some(f(self.hover_style.unwrap_or_default()));
        self
    }

    pub fn active(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.active_style = Some(f(self.active_style.unwrap_or_default()));
        self
    }

    pub fn focus_style(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.focus_style = Some(f(self.focus_style.unwrap_or_default()));
        self
    }

    pub fn block_mouse(mut self) -> Self {
        self.hitbox_behavior = HitboxBehavior::BlockMouse;
        self
    }

    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub fn tab_index(mut self, index: i32) -> Self {
        self.tab_index = index;
        self
    }

    pub fn key_context(mut self, context: impl AsRef<str>) -> Self {
        self.key_context = Some(KeyContext::new(context));
        self
    }

    pub fn focus_trap(mut self) -> Self {
        self.focus_trap = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        if self.style.cursor.is_none() {
            self.style.cursor = Some(CursorStyle::Pointer);
        }
        self
    }

    pub fn on_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_mouse_down = Some(Rc::new(handler));
        self
    }

    pub fn on_mouse_up(
        mut self,
        handler: impl Fn(&MouseUpEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_mouse_up = Some(Rc::new(handler));
        self
    }

    pub fn on_mouse_move(
        mut self,
        handler: impl Fn(&MouseMoveEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_mouse_move = Some(Rc::new(handler));
        self
    }

    pub fn on_scroll_wheel(
        mut self,
        handler: impl Fn(&ScrollWheelEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_scroll_wheel = Some(Rc::new(handler));
        self
    }

    /// Receive a complete paste or IME commit on a tracked focus handle.
    /// Key bindings and focus traversal are never invoked by this callback.
    pub fn on_text_input(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_text_input = Some(Rc::new(handler));
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(handler));
        self
    }

    pub fn on_action<A: Action>(
        mut self,
        handler: impl Fn(&A, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.action_handlers.push(PendingActionHandler {
            action_type: std::any::TypeId::of::<A>(),
            handler: Rc::new(move |action_dyn, window, cx| {
                if let Some(typed) = action_dyn.as_any().downcast_ref::<A>() {
                    handler(typed, window, cx)
                } else {
                    false
                }
            }),
        });
        self
    }

    pub fn a11y_role(mut self, role: Role) -> Self {
        self.a11y_role = Some(role);
        self
    }

    /// Describe this control to a semantic agent session. Only collected
    /// on inspection frames. Does not install a listener or open a server.
    pub fn agent(mut self, hint: crate::AgentHint) -> Self {
        self.agent = Some(hint);
        self
    }

    pub fn a11y_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    pub fn a11y_value(mut self, value: impl Into<String>) -> Self {
        self.a11y_value = Some(value.into());
        self
    }

    pub fn a11y_disabled(mut self, disabled: bool) -> Self {
        self.a11y_disabled = disabled;
        self
    }

    fn resolve_effective_style(&self, window: &Window) -> Style {
        let mut resolved = self.style.clone();
        if let Some(id) = &self.id {
            if window.is_element_hovered(id) {
                if let Some(refinement) = &self.hover_style {
                    resolved.apply_refinement(refinement);
                }
            }
            if window.is_element_active(id) {
                if let Some(refinement) = &self.active_style {
                    resolved.apply_refinement(refinement);
                }
            }
        }
        if let Some(handle) = &self.focus_handle {
            if window.is_focused(handle) {
                if let Some(refinement) = &self.focus_style {
                    resolved.apply_refinement(refinement);
                }
            }
        }
        resolved
    }
}

impl Styled for Div {
    fn style(&mut self) -> &mut Style {
        &mut self.style
    }
}

pub struct DivLayoutState {
    child_layout_ids: Vec<LayoutId>,
    effective_style: Style,
}

pub struct DivPrepaintState {
    child_bounds: Vec<Rect>,
    _hitbox: Option<Hitbox>,
}

impl Element for Div {
    type RequestLayoutState = DivLayoutState;
    type PrepaintState = DivPrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, DivLayoutState) {
        let effective_style = self.resolve_effective_style(window);
        let mut child_layout_ids = Vec::with_capacity(self.children.len());
        for child in &mut self.children {
            child_layout_ids.push(child.request_layout(window, cx));
        }
        let taffy_style = effective_style.to_taffy_style();
        let layout_id = window.request_layout(taffy_style, &child_layout_ids);
        (
            layout_id,
            DivLayoutState {
                child_layout_ids,
                effective_style,
            },
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut DivLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> DivPrepaintState {
        let has_context = self.key_context.is_some();
        if let Some(ctx) = &self.key_context {
            window.push_key_context(ctx.clone());
        }

        let focus_id: Option<FocusId> = self.focus_handle.as_ref().map(|h| h.id());
        if let Some(fid) = focus_id {
            window.push_focus_node(fid, self.tab_index, self.focus_trap);
        }

        let needs_hitbox = self.hitbox_behavior == HitboxBehavior::BlockMouse
            || self.on_click.is_some()
            || self.on_mouse_down.is_some()
            || self.on_mouse_up.is_some()
            || self.on_mouse_move.is_some()
            || self.on_scroll_wheel.is_some()
            || self.hover_style.is_some()
            || self.active_style.is_some()
            || request_layout.effective_style.cursor.is_some()
            || self.id.is_some()
            || self.agent.is_some();

        let hitbox = if needs_hitbox {
            let hb = window.insert_hitbox(
                bounds,
                self.hitbox_behavior,
                request_layout.effective_style.cursor,
                id.cloned(),
            );
            if let Some(cb) = &self.on_click {
                window.on_hitbox_click(&hb, Rc::clone(cb));
            }
            if let Some(cb) = &self.on_mouse_down {
                window.on_hitbox_mouse_down(&hb, Rc::clone(cb));
            }
            if let Some(cb) = &self.on_mouse_up {
                window.on_hitbox_mouse_up(&hb, Rc::clone(cb));
            }
            if let Some(cb) = &self.on_mouse_move {
                window.on_hitbox_mouse_move(&hb, Rc::clone(cb));
            }
            if let Some(cb) = &self.on_scroll_wheel {
                window.on_hitbox_scroll(&hb, Rc::clone(cb));
            }
            Some(hb)
        } else {
            None
        };

        if let (Some(fid), Some(cb)) = (focus_id, &self.on_text_input) {
            window.on_text_input(fid, Rc::clone(cb));
        }
        if let Some(cb) = &self.on_key_down {
            window.on_key_down(focus_id, Rc::clone(cb));
        }
        for pending in &self.action_handlers {
            // Register pre-type-erased action handler directly onto Window via helper.
            register_pending_action(
                window,
                focus_id,
                pending.action_type,
                Rc::clone(&pending.handler),
            );
        }

        if self.a11y_role.is_some()
            || self.a11y_label.is_some()
            || focus_id.is_some()
            || self.agent.is_some()
        {
            if let (Some(hint), Some(index)) = (self.agent, &mut window.test_targets) {
                index.agent_hints.insert(window.a11y_nodes.len(), hint);
            }
            if let (Some(hint), Some(bindings)) = (self.agent, &mut window.agent_bindings) {
                bindings.push((window.a11y_nodes.len(), hitbox.as_ref().map(|h| h.id), hint));
            }
            let role = self.a11y_role.unwrap_or_else(|| {
                if self.on_click.is_some() {
                    Role::Button
                } else {
                    Role::GenericContainer
                }
            });
            let stable_key = id
                .map(ElementId::stable_key)
                .or_else(|| self.a11y_label.clone())
                .unwrap_or_else(|| format!("div:{:.0}x{:.0}", bounds.origin.x, bounds.origin.y));
            let spec = A11yNodeSpec {
                stable_key,
                role,
                label: self.a11y_label.clone(),
                value: self.a11y_value.clone(),
                bounds,
                focusable: focus_id.is_some(),
                disabled: self.a11y_disabled,
                focus_id,
            };
            if let Some(hb) = &hitbox {
                window.register_a11y_hitbox(spec, hb);
            } else {
                window.register_a11y_node(spec);
            }
        }

        let clips_children = matches!(self.style.overflow_x, Overflow::Hidden | Overflow::Scroll)
            || matches!(self.style.overflow_y, Overflow::Hidden | Overflow::Scroll);
        if clips_children {
            window.push_clip_rect(bounds);
        }

        let mut child_bounds = Vec::with_capacity(self.children.len());
        for (child, child_layout_id) in self
            .children
            .iter_mut()
            .zip(request_layout.child_layout_ids.iter().copied())
        {
            let rect = window.layout_bounds(child_layout_id, bounds.origin);
            child.prepaint(rect, window, cx);
            child_bounds.push(rect);
        }

        if clips_children {
            window.pop_clip_rect();
        }

        if focus_id.is_some() {
            window.pop_focus_node(self.focus_trap);
        }
        if has_context {
            window.pop_key_context();
        }

        DivPrepaintState {
            child_bounds,
            _hitbox: hitbox,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut DivLayoutState,
        prepaint: &mut DivPrepaintState,
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let style = &request_layout.effective_style;
        let opacity = style.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
            return;
        }

        let mut recording = None;
        if let Some(token) = self
            .paint_cache
            .filter(|_| painter.supports_cached_layers())
        {
            use std::hash::{Hash, Hasher};
            let mut hash = std::hash::DefaultHasher::new();
            (
                "jian-ui-layer",
                token,
                bounds.size.x.to_bits(),
                bounds.size.y.to_bits(),
                window.scale_factor().to_bits(),
            )
                .hash(&mut hash);
            let key = hash.finish();
            if painter.draw_cached_layer(key, bounds) {
                if let Some(stats) = window.profile.as_mut() {
                    stats.cached_paints += 1;
                }
                return;
            }
            if painter.begin_cached_layer(key, bounds) {
                recording = Some(key);
            }
        }
        let radii = clamp_radii(style.corner_radii.as_array(), bounds);
        let max_radius = radii.into_iter().fold(0.0f32, f32::max);

        for shadow in &style.box_shadows {
            let shadow_rect = Rect::xywh(
                bounds.origin.x + shadow.offset_x - shadow.spread_radius,
                bounds.origin.y + shadow.offset_y - shadow.spread_radius,
                bounds.size.x + shadow.spread_radius * 2.0,
                bounds.size.y + shadow.spread_radius * 2.0,
            );
            painter.fill_drop_shadow(
                shadow_rect,
                max_radius,
                shadow.blur_radius,
                fold_opacity(shadow.color, opacity),
            );
        }

        if let Some(bg) = style.background {
            let color = fold_opacity(bg, opacity);
            if max_radius > 0.0 {
                painter.fill_round_rect_per_corner(bounds, radii, color);
            } else {
                painter.fill_rect(bounds, color);
            }
        }
        if let Some(glass) = &style.glass {
            crate::glass_style::open_glass(painter, glass, bounds, radii, opacity);
        }

        let clip = matches!(style.overflow_x, Overflow::Hidden | Overflow::Scroll)
            || matches!(style.overflow_y, Overflow::Hidden | Overflow::Scroll);
        if clip {
            painter.save();
            if max_radius > 0.0 {
                painter.clip_round_rect_per_corner(bounds, radii);
            } else {
                painter.clip_rect(bounds);
            }
        }

        for (child, child_rect) in self
            .children
            .iter_mut()
            .zip(prepaint.child_bounds.iter().copied())
        {
            child.paint(child_rect, window, cx, painter);
        }

        if clip {
            painter.restore();
        }
        if let Some(glass) = &style.glass {
            crate::glass_style::close_glass(painter, glass, bounds, radii, opacity);
        }

        if style.border_width > 0.0 {
            if let Some(bc) = style.border_color {
                let color = fold_opacity(bc, opacity);
                if max_radius > 0.0 {
                    painter.stroke_round_rect_per_corner(bounds, radii, color, style.border_width);
                } else {
                    painter.stroke_rect(bounds, color, style.border_width);
                }
            }
        }
        if let Some(key) = recording {
            painter.end_cached_layer();
            painter.draw_cached_layer(key, bounds);
            if let Some(stats) = window.profile.as_mut() {
                stats.painted_layers += 1;
            }
        }
    }
}

impl IntoElement for Div {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

fn register_pending_action(
    window: &mut Window,
    focus_id: Option<FocusId>,
    action_type: std::any::TypeId,
    handler: ActionListener,
) {
    window.register_raw_action_listener(focus_id, action_type, handler);
}

fn clamp_radii(radii: [f32; 4], bounds: Rect) -> [f32; 4] {
    let limit = (bounds.size.x.min(bounds.size.y) * 0.5).max(0.0);
    [
        radii[0].clamp(0.0, limit),
        radii[1].clamp(0.0, limit),
        radii[2].clamp(0.0, limit),
        radii[3].clamp(0.0, limit),
    ]
}

fn fold_opacity(color: Color, opacity: f32) -> Color {
    Color {
        r: color.r,
        g: color.g,
        b: color.b,
        a: (color.a * opacity).clamp(0.0, 1.0),
    }
}
