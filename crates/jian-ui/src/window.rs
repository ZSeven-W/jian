//! `Window`, `Hitbox`, `defer_draw` Portal stack, input/action dispatch, and
//! `jian-a11y` (`accesskit::TreeUpdate`) emission.

use jian_render::JianTextEngine;
use std::any::TypeId;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use jian_a11y::accesskit::{Role, TreeUpdate};
use jian_a11y::{A11yPreferences, LiveAnnounceQueue};
use jian_widgets::{Painter, Point2D, Rect};

use crate::action::{Action, KeyContext, Keystroke, Modifiers};
use crate::display::DisplayMetrics;
use crate::element::{AnyElement, ElementId, LayoutId, TaffyLayoutTree};
use crate::entity::{AnyView, App};
use crate::error::{UiError, UiResult};
use crate::focus::{FocusHandle, FocusId, FocusTracker, RegisteredFocusNode};
use crate::style::CursorStyle;

/// Unique per-frame hitbox identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HitboxId(u64);

/// Hit-testing occlusion mode for a registered [`Hitbox`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitboxBehavior {
    /// Normal hitbox: receives events and allows bubbling to ancestors.
    #[default]
    Normal,
    /// Blocks pointer hit-testing for lower siblings / underlying layers (e.g. Modal backdrop).
    BlockMouse,
    /// Does not participate in hit-testing.
    Transparent,
}

/// Interactive region recorded during `prepaint`.
#[derive(Debug, Clone)]
pub struct Hitbox {
    pub id: HitboxId,
    pub bounds: Rect,
    pub behavior: HitboxBehavior,
    pub cursor: Option<CursorStyle>,
    pub layer_priority: i32,
    pub paint_order: u64,
    pub element_id: Option<ElementId>,
}

/// Pointer button identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Touch contact phase for touch-drag scrolling vs tap/capture disambiguation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchPhase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseDownEvent {
    pub position: Point2D,
    pub button: MouseButton,
    pub modifiers: Modifiers,
    pub click_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseUpEvent {
    pub position: Point2D,
    pub button: MouseButton,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy)]
pub struct MouseMoveEvent {
    pub position: Point2D,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy)]
pub struct ClickEvent {
    pub position: Point2D,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone, Copy)]
pub struct ScrollWheelEvent {
    pub position: Point2D,
    pub delta_x: f32,
    pub delta_y: f32,
    pub modifiers: Modifiers,
}

#[derive(Debug, Clone)]
pub struct KeyDownEvent {
    pub keystroke: Keystroke,
    pub raw_key: String,
    pub repeat: bool,
}

pub type MouseDownListener = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) -> bool>;
pub type MouseUpListener = Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App) -> bool>;
pub type MouseMoveListener = Rc<dyn Fn(&MouseMoveEvent, &mut Window, &mut App) -> bool>;
pub type ClickListener = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type ScrollWheelListener = Rc<dyn Fn(&ScrollWheelEvent, &mut Window, &mut App) -> bool>;
pub type KeyDownListener = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App) -> bool>;
pub type ActionListener = Rc<dyn Fn(&dyn Action, &mut Window, &mut App) -> bool>;
pub type DeferredPaintFn = Box<dyn FnOnce(&mut Window, &mut App, &mut dyn Painter)>;

pub(crate) struct HitListener<F> {
    pub(crate) hitbox_id: HitboxId,
    pub(crate) layer_priority: i32,
    pub(crate) paint_order: u64,
    pub(crate) handler: F,
}

pub(crate) struct RegisteredKeyListener {
    pub(crate) focus_id: Option<FocusId>,
    pub(crate) paint_order: u64,
    pub(crate) handler: KeyDownListener,
}

pub(crate) struct RegisteredActionListener {
    pub(crate) action_type: TypeId,
    pub(crate) focus_id: Option<FocusId>,
    pub(crate) paint_order: u64,
    pub(crate) handler: ActionListener,
}

struct DeferredDrawEntry {
    priority: i32,
    insertion_order: u64,
    paint: DeferredPaintFn,
}

struct DeferredPortalElement {
    priority: i32,
    insertion_order: u64,
    bounds: Rect,
    element: AnyElement,
}

/// Accessibility node specification registered by a `jian-ui` element during `prepaint`.
#[derive(Debug, Clone)]
pub struct A11yNodeSpec {
    pub stable_key: String,
    pub role: Role,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: Rect,
    pub focusable: bool,
    pub disabled: bool,
    pub focus_id: Option<FocusId>,
}

/// Embedded accessibility subtree projected by an [`crate::OpDslView`] via `jian-a11y`.
#[derive(Debug, Clone)]
pub struct EmbeddedA11ySubtree {
    pub origin: Point2D,
    pub update: TreeUpdate,
}

/// Per-window layout, hit-test, Portal overlay, focus, input, and accessibility coordinator.
pub struct Window {
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    scale_factor: f32,
    root_view: Option<AnyView>,
    text_engine: OnceCell<Arc<JianTextEngine>>,
    layout_tree: TaffyLayoutTree,
    element_bounds: HashMap<ElementId, Rect>,

    // Hitboxes and pointer state
    next_hitbox_id: u64,
    next_paint_order: u64,
    next_defer_order: u64,
    current_layer_priority: i32,
    pub(crate) hitboxes: Vec<Hitbox>,
    pub(crate) mouse_position: Point2D,
    pub(crate) hovered_elements: HashSet<ElementId>,
    pub(crate) active_element: Option<ElementId>,
    pub(crate) active_hitbox: Option<HitboxId>,

    // Touch gesture disambiguation state
    pub(crate) touch_start: Option<Point2D>,
    pub(crate) touch_last: Point2D,
    pub(crate) touch_scrolling: bool,
    pub(crate) touch_captured: bool,
    pub(crate) display_metrics: DisplayMetrics,

    // Per-frame listeners
    pub(crate) mouse_down_listeners: Vec<HitListener<MouseDownListener>>,
    pub(crate) mouse_up_listeners: Vec<HitListener<MouseUpListener>>,
    pub(crate) mouse_move_listeners: Vec<HitListener<MouseMoveListener>>,
    pub(crate) click_listeners: Vec<HitListener<ClickListener>>,
    pub(crate) scroll_listeners: Vec<HitListener<ScrollWheelListener>>,
    pub(crate) key_down_listeners: Vec<RegisteredKeyListener>,
    pub(crate) action_listeners: Vec<RegisteredActionListener>,

    // Focus & key-context traversal stacks during prepaint
    pub(crate) focus_tracker: FocusTracker,
    focus_stack: Vec<FocusId>,
    context_stack: Vec<KeyContext>,
    trap_stack: Vec<FocusId>,

    // Deferred Portal overlay queues
    deferred_portals: Vec<DeferredPortalElement>,
    deferred_draws: Vec<DeferredDrawEntry>,
    pub(crate) clip_stack: Vec<Rect>,

    // Accessibility
    a11y_preferences: A11yPreferences,
    live_announcer: LiveAnnounceQueue,
    pub(crate) a11y_nodes: Vec<A11yNodeSpec>,
    pub(crate) embedded_a11y_subtrees: Vec<EmbeddedA11ySubtree>,
    pub(crate) ime_cursor_rect: Option<Rect>,
    pub(crate) ime_preedit: Option<String>,
}

impl Window {
    /// Construct a new logical window with viewport dimensions and DPI scale factor.
    pub fn new(width: f32, height: f32, scale_factor: f32) -> Self {
        Self {
            viewport_width: width.max(1.0),
            viewport_height: height.max(1.0),
            scale_factor: scale_factor.max(0.25),
            root_view: None,
            text_engine: OnceCell::new(),
            layout_tree: TaffyLayoutTree::new(),
            element_bounds: HashMap::new(),
            next_hitbox_id: 1,
            next_paint_order: 1,
            next_defer_order: 1,
            current_layer_priority: 0,
            hitboxes: Vec::new(),
            mouse_position: Point2D::new(-1.0, -1.0),
            hovered_elements: HashSet::new(),
            active_element: None,
            active_hitbox: None,
            touch_start: None,
            touch_last: Point2D::ZERO,
            touch_scrolling: false,
            touch_captured: false,
            display_metrics: DisplayMetrics::default(),
            mouse_down_listeners: Vec::new(),
            mouse_up_listeners: Vec::new(),
            mouse_move_listeners: Vec::new(),
            click_listeners: Vec::new(),
            scroll_listeners: Vec::new(),
            key_down_listeners: Vec::new(),
            action_listeners: Vec::new(),
            focus_tracker: FocusTracker::new(),
            focus_stack: Vec::new(),
            context_stack: Vec::new(),
            trap_stack: Vec::new(),
            deferred_portals: Vec::new(),
            deferred_draws: Vec::new(),
            clip_stack: Vec::new(),
            a11y_preferences: A11yPreferences::default(),
            live_announcer: LiveAnnounceQueue::default(),
            a11y_nodes: Vec::new(),
            embedded_a11y_subtrees: Vec::new(),
            ime_cursor_rect: None,
            ime_preedit: None,
        }
    }

    pub fn viewport_size(&self) -> (f32, f32) {
        (self.viewport_width, self.viewport_height)
    }

    pub fn viewport_bounds(&self) -> Rect {
        Rect::xywh(0.0, 0.0, self.viewport_width, self.viewport_height)
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    pub fn display_metrics(&self) -> &DisplayMetrics {
        &self.display_metrics
    }

    pub fn set_display_metrics(&mut self, metrics: DisplayMetrics) {
        self.display_metrics = metrics;
    }

    pub fn resize(&mut self, width: f32, height: f32, scale_factor: f32) {
        self.viewport_width = width.max(1.0);
        self.viewport_height = height.max(1.0);
        self.scale_factor = scale_factor.max(0.25);
    }

    pub fn set_root_view(&mut self, view: impl Into<AnyView>) {
        self.root_view = Some(view.into());
    }

    pub fn root_view(&self) -> Option<&AnyView> {
        self.root_view.as_ref()
    }

    /// The per-window font and measurement cache. Plain windows that never
    /// request text metrics do not initialize fonts. The default renderer
    /// reuses this engine, including across display scale changes.
    pub fn text_engine(&self) -> &Arc<JianTextEngine> {
        self.text_engine
            .get_or_init(|| Arc::new(JianTextEngine::new()))
    }

    pub fn new_focus_handle(&self) -> FocusHandle {
        FocusHandle::new()
    }

    pub fn focus(&mut self, handle: &FocusHandle) {
        if self.focus_tracker.focused() != Some(handle.id()) {
            self.ime_preedit = None;
        }
        self.focus_tracker.focus(handle.id());
        crate::caret::reset_caret_blink();
    }

    pub fn blur(&mut self) {
        self.ime_preedit = None;
        self.focus_tracker.blur();
    }

    pub fn focused(&self) -> Option<FocusId> {
        self.focus_tracker.focused()
    }

    pub fn is_focused(&self, handle: &FocusHandle) -> bool {
        self.focus_tracker.is_focused(handle.id())
    }

    pub fn contains_focus(&self, handle: &FocusHandle) -> bool {
        self.focus_tracker.contains_focus(handle.id())
    }

    /// Returns `true` when the currently focused element declares a text-entry accessibility role
    /// (`TextInput`, `MultilineTextInput`, or `SearchBox`), allowing mobile/IME hosts to manage
    /// software keyboard visibility accurately.
    pub fn wants_text_input(&self) -> bool {
        let Some(focused) = self.focus_tracker.focused() else {
            return false;
        };
        self.a11y_nodes.iter().any(|n| {
            n.focus_id == Some(focused)
                && matches!(
                    n.role,
                    jian_a11y::accesskit::Role::TextInput
                        | jian_a11y::accesskit::Role::MultilineTextInput
                        | jian_a11y::accesskit::Role::Search
                )
        })
    }

    /// Record the screen-space rectangle of the currently focused blinking text caret so OS IME
    /// candidate windows track the live cursor position.
    pub fn set_ime_cursor_rect(&mut self, rect: Rect) {
        self.ime_cursor_rect = Some(rect);
    }

    /// Update active inline IME preedit / marked composition text (`None` or empty clears).
    pub fn set_ime_preedit(&mut self, text: Option<String>) {
        self.ime_preedit = text.filter(|s| !s.is_empty());
        crate::caret::reset_caret_blink();
    }

    /// Returns the active inline IME preedit / marked composition string, if any.
    pub fn ime_preedit(&self) -> Option<&str> {
        self.ime_preedit.as_deref()
    }

    /// Returns the active text caret rectangle if painted during the last frame, or falls back to
    /// the focused text-entry element's bounds when focused without an active inline caret element.
    pub fn ime_cursor_rect(&self) -> Option<Rect> {
        if self.ime_cursor_rect.is_some() {
            return self.ime_cursor_rect;
        }
        let focused = self.focus_tracker.focused()?;
        self.a11y_nodes
            .iter()
            .find(|n| {
                n.focus_id == Some(focused)
                    && matches!(
                        n.role,
                        jian_a11y::accesskit::Role::TextInput
                            | jian_a11y::accesskit::Role::MultilineTextInput
                            | jian_a11y::accesskit::Role::Search
                    )
            })
            .map(|n| n.bounds)
    }

    pub fn focus_next(&mut self) -> Option<FocusId> {
        self.focus_tracker.focus_next()
    }

    pub fn focus_prev(&mut self) -> Option<FocusId> {
        self.focus_tracker.focus_prev()
    }

    pub fn active_context_stack(&self) -> Vec<KeyContext> {
        self.focus_tracker.active_context_stack()
    }

    pub fn a11y_preferences(&self) -> &A11yPreferences {
        &self.a11y_preferences
    }

    pub fn a11y_preferences_mut(&mut self) -> &mut A11yPreferences {
        &mut self.a11y_preferences
    }

    pub fn live_announcer(&self) -> &LiveAnnounceQueue {
        &self.live_announcer
    }

    pub fn live_announcer_mut(&mut self) -> &mut LiveAnnounceQueue {
        &mut self.live_announcer
    }

    /// Look up the resolved screen-space bounds of a keyed element from the most recent frame.
    pub fn element_bounds(&self, id: &ElementId) -> Option<Rect> {
        self.element_bounds.get(id).copied()
    }

    pub fn all_element_bounds(&self) -> &HashMap<ElementId, Rect> {
        &self.element_bounds
    }

    pub fn hitboxes(&self) -> &[Hitbox] {
        &self.hitboxes
    }

    pub fn mouse_position(&self) -> Point2D {
        self.mouse_position
    }

    pub fn is_element_hovered(&self, id: &ElementId) -> bool {
        self.hovered_elements.contains(id)
    }

    pub fn is_element_active(&self, id: &ElementId) -> bool {
        self.active_element.as_ref() == Some(id)
    }

    /// Resolve the cursor style from the topmost hovered hitbox.
    pub fn resolved_cursor(&self) -> CursorStyle {
        for hb in self.hit_test(self.mouse_position) {
            if let Some(cursor) = hb.cursor {
                return cursor;
            }
        }
        CursorStyle::Default
    }

    // --- Layout delegation ---

    pub fn request_layout(&mut self, style: taffy::Style, children: &[LayoutId]) -> LayoutId {
        self.layout_tree.request_layout(style, children)
    }

    pub fn layout_bounds(&self, layout_id: LayoutId, parent_origin: Point2D) -> Rect {
        self.layout_tree.layout_bounds(layout_id, parent_origin)
    }

    pub(crate) fn record_element_bounds(&mut self, id: ElementId, bounds: Rect) {
        self.element_bounds.insert(id, bounds);
    }

    // --- Prepaint registration APIs ---

    pub(crate) fn push_clip_rect(&mut self, rect: Rect) {
        let clipped = if let Some(prev) = self.clip_stack.last().copied() {
            let x0 = prev.origin.x.max(rect.origin.x);
            let y0 = prev.origin.y.max(rect.origin.y);
            let x1 = (prev.origin.x + prev.size.x).min(rect.origin.x + rect.size.x);
            let y1 = (prev.origin.y + prev.size.y).min(rect.origin.y + rect.size.y);
            Rect::xywh(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
        } else {
            rect
        };
        self.clip_stack.push(clipped);
    }

    pub(crate) fn pop_clip_rect(&mut self) {
        self.clip_stack.pop();
    }

    pub(crate) fn current_clip_rect(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }

    pub fn insert_hitbox(
        &mut self,
        bounds: Rect,
        behavior: HitboxBehavior,
        cursor: Option<CursorStyle>,
        element_id: Option<ElementId>,
    ) -> Hitbox {
        let id = HitboxId(self.next_hitbox_id);
        self.next_hitbox_id += 1;
        let paint_order = self.next_paint_order;
        self.next_paint_order += 1;

        let effective_bounds = if let Some(clip) = self.current_clip_rect() {
            let x0 = bounds.origin.x.max(clip.origin.x);
            let y0 = bounds.origin.y.max(clip.origin.y);
            let x1 = (bounds.origin.x + bounds.size.x).min(clip.origin.x + clip.size.x);
            let y1 = (bounds.origin.y + bounds.size.y).min(clip.origin.y + clip.size.y);
            if x1 <= x0 || y1 <= y0 {
                return Hitbox {
                    id,
                    bounds: Rect::xywh(0.0, 0.0, 0.0, 0.0),
                    behavior,
                    cursor,
                    layer_priority: self.current_layer_priority,
                    paint_order,
                    element_id,
                };
            }
            Rect::xywh(x0, y0, x1 - x0, y1 - y0)
        } else {
            bounds
        };

        let hitbox = Hitbox {
            id,
            bounds: effective_bounds,
            behavior,
            cursor,
            layer_priority: self.current_layer_priority,
            paint_order,
            element_id,
        };
        self.hitboxes.push(hitbox.clone());
        hitbox
    }

    pub fn on_hitbox_mouse_down(&mut self, hitbox: &Hitbox, listener: MouseDownListener) {
        self.mouse_down_listeners.push(HitListener {
            hitbox_id: hitbox.id,
            layer_priority: hitbox.layer_priority,
            paint_order: hitbox.paint_order,
            handler: listener,
        });
    }

    pub fn on_hitbox_mouse_up(&mut self, hitbox: &Hitbox, listener: MouseUpListener) {
        self.mouse_up_listeners.push(HitListener {
            hitbox_id: hitbox.id,
            layer_priority: hitbox.layer_priority,
            paint_order: hitbox.paint_order,
            handler: listener,
        });
    }

    pub fn on_hitbox_mouse_move(&mut self, hitbox: &Hitbox, listener: MouseMoveListener) {
        self.mouse_move_listeners.push(HitListener {
            hitbox_id: hitbox.id,
            layer_priority: hitbox.layer_priority,
            paint_order: hitbox.paint_order,
            handler: listener,
        });
    }

    pub fn on_hitbox_click(&mut self, hitbox: &Hitbox, listener: ClickListener) {
        self.click_listeners.push(HitListener {
            hitbox_id: hitbox.id,
            layer_priority: hitbox.layer_priority,
            paint_order: hitbox.paint_order,
            handler: listener,
        });
    }

    pub fn on_hitbox_scroll(&mut self, hitbox: &Hitbox, listener: ScrollWheelListener) {
        self.scroll_listeners.push(HitListener {
            hitbox_id: hitbox.id,
            layer_priority: hitbox.layer_priority,
            paint_order: hitbox.paint_order,
            handler: listener,
        });
    }

    pub fn on_key_down(&mut self, focus_id: Option<FocusId>, listener: KeyDownListener) {
        let paint_order = self.next_paint_order;
        self.next_paint_order += 1;
        self.key_down_listeners.push(RegisteredKeyListener {
            focus_id,
            paint_order,
            handler: listener,
        });
    }

    pub fn on_action<A: Action>(
        &mut self,
        focus_id: Option<FocusId>,
        listener: impl Fn(&A, &mut Window, &mut App) -> bool + 'static,
    ) {
        self.register_raw_action_listener(
            focus_id,
            TypeId::of::<A>(),
            Rc::new(move |action_dyn, window, cx| {
                if let Some(typed) = action_dyn.as_any().downcast_ref::<A>() {
                    listener(typed, window, cx)
                } else {
                    false
                }
            }),
        );
    }

    pub(crate) fn register_raw_action_listener(
        &mut self,
        focus_id: Option<FocusId>,
        action_type: TypeId,
        handler: ActionListener,
    ) {
        let paint_order = self.next_paint_order;
        self.next_paint_order += 1;
        self.action_listeners.push(RegisteredActionListener {
            action_type,
            focus_id,
            paint_order,
            handler,
        });
    }

    pub(crate) fn push_key_context(&mut self, ctx: KeyContext) {
        self.context_stack.push(ctx);
    }

    pub(crate) fn pop_key_context(&mut self) {
        self.context_stack.pop();
    }

    pub(crate) fn push_focus_node(&mut self, id: FocusId, tab_index: i32, is_trap_root: bool) {
        self.focus_stack.push(id);
        if is_trap_root {
            self.trap_stack.push(id);
        }
        let paint_order = self.next_paint_order;
        self.next_paint_order += 1;
        self.focus_tracker.register_node(
            RegisteredFocusNode {
                id,
                tab_index,
                paint_order,
                layer_priority: self.current_layer_priority,
                focus_path: self.focus_stack.clone(),
                context_stack: self.context_stack.clone(),
                trap_root: self.trap_stack.last().copied(),
            },
            is_trap_root,
        );
    }

    pub(crate) fn pop_focus_node(&mut self, is_trap_root: bool) {
        self.focus_stack.pop();
        if is_trap_root {
            self.trap_stack.pop();
        }
    }

    /// Schedule a Portal overlay element to be prepainted (with elevated hit-test
    /// priority) and painted after the main tree in ascending `priority` order.
    pub fn defer_portal(&mut self, priority: i32, bounds: Rect, element: AnyElement) {
        let insertion_order = self.next_defer_order;
        self.next_defer_order += 1;
        self.deferred_portals.push(DeferredPortalElement {
            priority,
            insertion_order,
            bounds,
            element,
        });
    }

    /// Schedule a raw deferred draw callback (`defer_draw` Portal stack).
    /// Callbacks run after the base element tree in ascending `priority` order.
    pub fn defer_draw(
        &mut self,
        priority: i32,
        paint: impl FnOnce(&mut Window, &mut App, &mut dyn Painter) + 'static,
    ) {
        let insertion_order = self.next_defer_order;
        self.next_defer_order += 1;
        self.deferred_draws.push(DeferredDrawEntry {
            priority,
            insertion_order,
            paint: Box::new(paint),
        });
    }

    pub fn register_a11y_node(&mut self, spec: A11yNodeSpec) {
        self.a11y_nodes.push(spec);
    }

    pub fn register_embedded_a11y_subtree(&mut self, subtree: EmbeddedA11ySubtree) {
        self.embedded_a11y_subtrees.push(subtree);
    }

    // --- 3-phase frame driver ---

    fn reset_frame_state(&mut self) {
        self.layout_tree.clear();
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
        let root_layout_id = root.request_layout(self, cx);
        self.layout_tree.compute_layout(
            root_layout_id,
            self.viewport_width,
            self.viewport_height,
        )?;
        let root_bounds = self.layout_tree.layout_bounds(root_layout_id, origin);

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

        cx.flush_effects();
        Ok(portal_count)
    }
}
