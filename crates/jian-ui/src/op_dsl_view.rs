//! `OpDslView` — embeds `jian_core::Runtime` as a first-class `jian-ui` [`crate::Render`] view
//! (spec §5.2 & §5.4).
//!
//! # Single Reactive Boundary Invariant (§5.4)
//! `jian_core::Signal<T>` stays strictly inside `.op` `Runtime::state`.
//! Whenever a `.op` signal/state mutation, timer, or pointer/key interaction marks the
//! `.op` runtime dirty, `OpDslView` bridges that dirty signal **in one direction only**
//! to its `jian-ui` `Entity<OpDslView>` via `cx.notify()`. Rust UI code NEVER reads
//! `Signal<T>` directly and `.op` signals NEVER read Rust `Entity<T>`.

use std::rc::Rc;

use jian_a11y::project_runtime_tree_with_context;
use jian_core::gesture::pointer::{
    MouseButtons, PointerEvent, PointerId, PointerKind, PointerPhase, ScrollMode, WheelEvent,
};
use jian_core::render::{collect_scene_paint_commands_with_widgets, WidgetRenderCtx, WidgetTheme};
use jian_core::runtime::FrameDirective;
use jian_core::Runtime;
use jian_ops_schema::document::PenDocument;
use jian_widgets::{Painter, Point2D, Rect};

use crate::element::{Element, ElementId, IntoElement, LayoutId};
use crate::entity::{App, Context, Entity, WeakEntity};
use crate::error::UiResult;
use crate::focus::FocusHandle;
use crate::op_dsl_paint::paint_op_scene_commands;
use crate::window::{EmbeddedA11ySubtree, HitboxBehavior, MouseButton, Window};

/// Standard `jian-ui` [`crate::Render`] view wrapping a live `.op` [`jian_core::Runtime`].
pub struct OpDslView {
    runtime: Runtime,
    last_source: Option<Box<str>>,
    focus_handle: FocusHandle,
    last_layout_size: (f32, f32),
    last_directive: FrameDirective,
    last_mutation_counter: u64,
    notify_generation: u64,
    clock_ms: u64,
    pointer_seq: u32,
    theme: WidgetTheme,
    element_id: Option<ElementId>,
}

impl OpDslView {
    /// Parse and mount a `.op` JSON/DSL source document inside a new `OpDslView`.
    pub fn from_source(src: &str) -> UiResult<Self> {
        let mut runtime = Runtime::new();
        runtime.load_str(src)?;
        let mut view = Self::from_runtime(runtime);
        view.remember_source(src);
        Ok(view)
    }

    /// Wrap an already-initialized [`jian_core::Runtime`] in an `OpDslView`.
    pub fn from_runtime(runtime: Runtime) -> Self {
        let last_mutation_counter = runtime.mutation_counter();
        Self {
            runtime,
            last_source: None,
            focus_handle: FocusHandle::new(),
            last_layout_size: (0.0, 0.0),
            last_directive: FrameDirective {
                needs_paint: true,
                next_wake_ms: None,
            },
            last_mutation_counter,
            notify_generation: 0,
            clock_ms: 0,
            pointer_seq: 1,
            theme: WidgetTheme::default(),
            element_id: Some(ElementId::name("op-dsl-view")),
        }
    }

    pub fn with_id(mut self, id: impl Into<ElementId>) -> Self {
        self.element_id = Some(id.into());
        self
    }

    pub fn host_id(&self) -> String {
        self.element_id
            .as_ref()
            .map(ElementId::stable_key)
            .unwrap_or_default()
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Read-only access to the underlying `.op` [`Runtime`] (for diagnostics / tests).
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Mutable access to the underlying `.op` [`Runtime`]; callers mutating runtime state
    /// should call [`Self::sync_dirty_to_notify`] afterwards.
    pub fn runtime_mut(&mut self) -> &mut Runtime {
        self.last_source = None;
        &mut self.runtime
    }

    /// Number of one-way dirty -> `cx.notify()` notifications bridged from `.op` signals.
    pub fn notify_generation(&self) -> u64 {
        self.notify_generation
    }

    /// Last [`FrameDirective`] returned by `jian_core::Runtime::pump`.
    pub fn last_frame_directive(&self) -> FrameDirective {
        self.last_directive
    }

    /// Hot-reload `.op` source while preserving live `$state.*` values in `StateGraph`.
    pub fn hot_reload_str(&mut self, src: &str, cx: &mut Context<Self>) -> UiResult<()> {
        if self.last_source.as_deref() == Some(src) {
            return Ok(());
        }
        self.last_source = None;
        self.runtime.load_str_and_relayout(src)?;
        self.remember_source(src);
        self.last_layout_size = (0.0, 0.0);
        self.bridge_notify(cx);
        Ok(())
    }

    // Skip identical editor/agent updates with exact equality. Bound retained
    // source memory and invalidate before any access that can replace the document.
    fn remember_source(&mut self, src: &str) {
        self.last_source = (src.len() <= 512 * 1024).then(|| src.into());
    }

    /// Hot-swap the parsed [`PenDocument`] while preserving live `StateGraph` entries.
    pub fn replace_document(&mut self, doc: PenDocument, cx: &mut Context<Self>) -> UiResult<()> {
        self.last_source = None;
        self.runtime.replace_document(doc)?;
        self.last_layout_size = (0.0, 0.0);
        self.bridge_notify(cx);
        Ok(())
    }

    /// Pump `.op` runtime timers/signals and bridge any dirty state to `cx.notify()`.
    pub fn pump(&mut self, now_ms: u64, cx: &mut Context<Self>) -> FrameDirective {
        self.clock_ms = self.clock_ms.max(now_ms);
        let directive = self.runtime.pump(self.clock_ms);
        self.last_directive = directive;
        let current_mutation = self.runtime.mutation_counter();
        let signal_dirty = current_mutation != self.last_mutation_counter;
        self.last_mutation_counter = current_mutation;
        if directive.needs_paint || signal_dirty {
            self.bridge_notify(cx);
        }
        directive
    }

    /// Explicitly synchronize `.op` runtime dirty state (including `Signal<T>` writes
    /// tracked by `Runtime::mutation_counter`) to `Entity<OpDslView>` `cx.notify()`.
    pub fn sync_dirty_to_notify(&mut self, cx: &mut Context<Self>) -> bool {
        let directive = self.runtime.pump(self.clock_ms);
        self.last_directive = directive;
        let current_mutation = self.runtime.mutation_counter();
        let signal_dirty = current_mutation != self.last_mutation_counter;
        self.last_mutation_counter = current_mutation;
        if directive.needs_paint || signal_dirty {
            self.bridge_notify(cx);
            true
        } else {
            false
        }
    }

    /// Forward a pointer event (already in local `.op` coordinates) and bridge any
    /// resulting `.op` Signal/state dirty flag to `cx.notify()`.
    pub fn dispatch_pointer(&mut self, event: PointerEvent, cx: &mut Context<Self>) -> bool {
        self.clock_ms = self.clock_ms.max(event.t_ms);
        self.runtime
            .set_activation(Some(u64::from(self.pointer_seq)));
        let _ = self.runtime.dispatch_pointer(event);
        self.sync_dirty_to_notify(cx)
    }

    /// Convenience synthetic tap (`Down` + `Up`) at local `.op` coordinates `(x, y)`.
    pub fn tap_at(&mut self, x: f32, y: f32, now_ms: u64, cx: &mut Context<Self>) -> bool {
        let pid = self.pointer_seq;
        self.pointer_seq = self.pointer_seq.wrapping_add(1).max(1);
        let down = PointerEvent {
            id: PointerId(pid),
            kind: PointerKind::Mouse,
            phase: PointerPhase::Down,
            position: jian_core::geometry::point(x, y),
            pressure: 1.0,
            buttons: MouseButtons::LEFT,
            modifiers: jian_core::gesture::pointer::Modifiers::empty(),
            tilt: None,
            t_ms: now_ms,
        };
        let up = PointerEvent {
            id: PointerId(pid),
            kind: PointerKind::Mouse,
            phase: PointerPhase::Up,
            position: jian_core::geometry::point(x, y),
            pressure: 0.0,
            buttons: MouseButtons::empty(),
            modifiers: jian_core::gesture::pointer::Modifiers::empty(),
            tilt: None,
            t_ms: now_ms.saturating_add(16),
        };
        let d1 = self.dispatch_pointer(down, cx);
        let d2 = self.dispatch_pointer(up, cx);
        d1 || d2
    }

    /// Forward a wheel event and bridge any dirty state to `cx.notify()`.
    pub fn dispatch_wheel(&mut self, event: WheelEvent, cx: &mut Context<Self>) -> bool {
        self.clock_ms = self.clock_ms.max(event.t_ms);
        let _ = self.runtime.dispatch_wheel(event);
        self.sync_dirty_to_notify(cx)
    }

    /// Forward a keyboard event into the `.op` runtime and bridge any dirty state to `cx.notify()`.
    pub fn dispatch_keyboard(
        &mut self,
        key: impl Into<String>,
        code: impl Into<String>,
        repeat: bool,
        modifiers: jian_core::gesture::pointer::Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let _ = self.runtime.dispatch_keyboard(key, code, repeat, modifiers);
        self.sync_dirty_to_notify(cx)
    }

    fn bridge_notify(&mut self, cx: &mut Context<Self>) {
        self.notify_generation = self.notify_generation.saturating_add(1);
        cx.notify();
    }

    fn ensure_layout_for_bounds(&mut self, width: f32, height: f32) {
        let w = width.max(1.0);
        let h = height.max(1.0);
        if ((self.last_layout_size.0 - w).abs() > 0.5 || (self.last_layout_size.1 - h).abs() > 0.5)
            && self.runtime.build_layout((w, h)).is_ok()
        {
            self.runtime.rebuild_spatial();
            self.last_layout_size = (w, h);
        }
    }

    fn paint_into_bounds(&mut self, bounds: Rect, painter: &mut dyn Painter) {
        self.ensure_layout_for_bounds(bounds.size.x, bounds.size.y);
        let Some(doc) = self.runtime.document.as_ref() else {
            return;
        };
        let focused_id = self.runtime.focused_widget_id();
        let widget_ctx = WidgetRenderCtx {
            states: &self.runtime.widget_states,
            theme: &self.theme,
            focused_id: focused_id.as_deref(),
            now_ms: self.runtime.now_ms,
            caret_x: None,
        };
        let commands = collect_scene_paint_commands_with_widgets(
            doc,
            &self.runtime.layout,
            &self.runtime.state,
            &widget_ctx,
        );
        painter.save();
        painter.clip_rect(bounds);
        paint_op_scene_commands(painter, bounds.origin, &commands);
        painter.restore();
        self.runtime.frame_presented();
    }
}

impl crate::element::Render for OpDslView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        OpDslElement {
            entity: cx.entity(),
            weak: cx.weak_entity(),
            focus_handle: self.focus_handle.clone(),
            id: self.element_id.clone(),
        }
    }
}

/// 3-phase [`Element`] backing [`OpDslView`].
pub struct OpDslElement {
    entity: Entity<OpDslView>,
    weak: WeakEntity<OpDslView>,
    focus_handle: FocusHandle,
    id: Option<ElementId>,
}

impl Element for OpDslElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Percent(1.0),
            },
            flex_grow: 1.0,
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_id = self.focus_handle.id();
        window.push_focus_node(focus_id, 0, false);

        // Sync `.op` layout & project `.op` semantics into `jian-a11y` `TreeUpdate`.
        let a11y_prefs = *window.a11y_preferences();
        let now = window.virtual_time_ms();
        let mut projected = self.entity.update(cx, |view, vcx| {
            if let Some(now) = now {
                view.pump(now, vcx);
            }
            view.ensure_layout_for_bounds(bounds.size.x, bounds.size.y);
            project_runtime_tree_with_context(
                &view.runtime,
                jian_core::geometry::rect(0.0, 0.0, bounds.size.x, bounds.size.y),
                &a11y_prefs,
                None,
            )
        });
        // Register pointer/wheel/key forwarding into `OpDslView` (bridging dirty -> `cx.notify()`).
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal, None, id.cloned());
        for (key, node) in &mut projected.update.nodes {
            if let Some(schema_id) = projected.id_map.get(key) {
                node.set_author_id(schema_id.clone());
            }
        }
        window.register_embedded_host(
            EmbeddedA11ySubtree {
                origin: bounds.origin,
                update: projected.update,
            },
            Some(hitbox.id),
        );
        window.op_hosts.push((hitbox.id, self.entity.clone()));
        let origin = bounds.origin;

        let weak_down = self.weak.clone();
        let focus_on_down = self.focus_handle.clone();
        window.on_hitbox_mouse_down(
            &hitbox,
            Rc::new(move |ev, win, app| {
                if ev.button != MouseButton::Left {
                    return false;
                }
                win.focus(&focus_on_down);
                let local = Point2D::new(ev.position.x - origin.x, ev.position.y - origin.y);
                let mods = ev.modifiers.to_core_modifiers();
                let _ = weak_down.update(app, |view, vcx| {
                    let next_t = win
                        .virtual_time_ms()
                        .unwrap_or_else(|| view.clock_ms.saturating_add(16));
                    let pid = view.pointer_seq;
                    let pe = PointerEvent {
                        id: PointerId(pid),
                        kind: PointerKind::Mouse,
                        phase: PointerPhase::Down,
                        position: jian_core::geometry::point(local.x, local.y),
                        pressure: 1.0,
                        buttons: MouseButtons::LEFT,
                        modifiers: mods,
                        tilt: None,
                        t_ms: next_t,
                    };
                    view.dispatch_pointer(pe, vcx);
                });
                true
            }),
        );

        let weak_up = self.weak.clone();
        window.on_hitbox_mouse_up(
            &hitbox,
            Rc::new(move |ev, win, app| {
                if ev.button != MouseButton::Left {
                    return false;
                }
                let local = Point2D::new(ev.position.x - origin.x, ev.position.y - origin.y);
                let mods = ev.modifiers.to_core_modifiers();
                let _ = weak_up.update(app, |view, vcx| {
                    let next_t = win
                        .virtual_time_ms()
                        .unwrap_or_else(|| view.clock_ms.saturating_add(16));
                    let pid = view.pointer_seq;
                    view.pointer_seq = view.pointer_seq.wrapping_add(1).max(1);
                    let pe = PointerEvent {
                        id: PointerId(pid),
                        kind: PointerKind::Mouse,
                        phase: PointerPhase::Up,
                        position: jian_core::geometry::point(local.x, local.y),
                        pressure: 0.0,
                        buttons: MouseButtons::empty(),
                        modifiers: mods,
                        tilt: None,
                        t_ms: next_t,
                    };
                    view.dispatch_pointer(pe, vcx);
                });
                true
            }),
        );

        let weak_wheel = self.weak.clone();
        window.on_hitbox_scroll(
            &hitbox,
            Rc::new(move |ev, win, app| {
                let local = Point2D::new(ev.position.x - origin.x, ev.position.y - origin.y);
                let mods = ev.modifiers.to_core_modifiers();
                let _ = weak_wheel.update(app, |view, vcx| {
                    let next_t = win
                        .virtual_time_ms()
                        .unwrap_or_else(|| view.clock_ms.saturating_add(16));
                    let we = WheelEvent {
                        position: jian_core::geometry::point(local.x, local.y),
                        delta: jian_core::geometry::point(ev.delta_x, ev.delta_y),
                        delta_z: 0.0,
                        mode: ScrollMode::Pixel,
                        modifiers: mods,
                        t_ms: next_t,
                    };
                    view.dispatch_wheel(we, vcx);
                });
                true
            }),
        );

        let weak_text = self.weak.clone();
        window.on_text_input(
            focus_id,
            Rc::new(move |text, _, app| {
                let mut handled = false;
                let _ = weak_text.update(app, |view, vcx| {
                    handled = view.runtime.dispatch_text_input(text).unwrap_or(false);
                    view.sync_dirty_to_notify(vcx);
                });
                handled
            }),
        );
        let weak_key = self.weak.clone();
        window.on_key_down(
            Some(focus_id),
            Rc::new(move |ev, _win, app| {
                let mods = ev.keystroke.modifiers.to_core_modifiers();
                let key = ev.raw_key.clone();
                let repeat = ev.repeat;
                let _ = weak_key.update(app, |view, vcx| {
                    view.dispatch_keyboard(key.clone(), key, repeat, mods, vcx);
                });
                true
            }),
        );

        window.pop_focus_node(false);
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        self.entity.update(cx, |view, _| {
            view.paint_into_bounds(bounds, painter);
        });
    }
}

impl IntoElement for OpDslElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
