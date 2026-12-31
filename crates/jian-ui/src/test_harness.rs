//! Headless framework test harness (`TestAppContext`) for deterministic layout
//! snapshots, input/focus/action testing, a11y inspection, and headless `wgpu` readback.

mod inspect;
mod live;
pub use live::LiveInspection;
mod targets;
pub use inspect::{Control, Inspection};

pub use targets::TargetError;
pub(crate) use targets::TargetIndex;

use std::collections::HashMap;

use jian_a11y::accesskit::TreeUpdate;
use jian_render::PainterSceneAdapter;
use jian_widgets::{Color, Point2D, Rect};

use crate::action::{Action, KeyBinding, Keystroke, Modifiers};
use crate::element::{ElementId, Render};
use crate::entity::{AnyView, App, Context, Entity};
use crate::error::UiResult;
use crate::window::{
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollWheelEvent,
    Window,
};

/// Snapshot of a single rendered frame produced by [`TestAppContext`].
#[derive(Debug, Clone)]
pub struct FrameSnapshot {
    pub element_bounds: HashMap<ElementId, Rect>,
    pub hitbox_count: usize,
    pub deferred_portal_count: usize,
    pub a11y_tree: TreeUpdate,
}

impl FrameSnapshot {
    pub fn bounds(&self, id: impl Into<ElementId>) -> Option<Rect> {
        self.element_bounds.get(&id.into()).copied()
    }
}

/// Deterministic test harness combining an [`App`] and [`Window`].
pub struct TestAppContext {
    pub app: App,
    pub window: Window,
}

impl TestAppContext {
    /// Create a test harness with logical viewport `(width, height)` at `1.0x` scale.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            app: App::new(),
            window: Window::new(width, height, 1.0),
        }
    }

    /// Allocate a typed entity inside the test [`App`].
    pub fn new_entity<T: 'static>(
        &mut self,
        build: impl FnOnce(&mut Context<T>) -> T,
    ) -> Entity<T> {
        self.app.new_entity(build)
    }

    pub fn update_entity<T: 'static, R>(
        &mut self,
        entity: &Entity<T>,
        f: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> R {
        entity.update(&mut self.app, f)
    }

    pub fn read_entity<T: 'static, R>(&self, entity: &Entity<T>, f: impl FnOnce(&T) -> R) -> R {
        f(entity.read(&self.app))
    }

    pub fn bind_keys(&mut self, bindings: impl IntoIterator<Item = KeyBinding>) {
        self.app.bind_keys(bindings);
    }

    pub fn mount_root_view<V: Render + 'static>(&mut self, view: &Entity<V>) {
        self.window.set_root_view(AnyView::new(view.clone()));
    }

    /// Render the currently mounted root view into a [`PainterSceneAdapter`] and return
    /// a deterministic [`FrameSnapshot`].
    pub fn render_frame(&mut self) -> UiResult<FrameSnapshot> {
        Ok(self.record_frame(None, None)?.0)
    }

    fn record_frame(
        &mut self,
        clear: Option<Color>,
        renderer: Option<&jian_render::OffscreenRenderer>,
    ) -> UiResult<(FrameSnapshot, PainterSceneAdapter)> {
        let (w, h) = self.window.viewport_size();
        let mut adapter = PainterSceneAdapter::with_shared_text_engine(
            w.round().max(1.0) as u32,
            h.round().max(1.0) as u32,
            self.window.scale_factor(),
            self.window.text_engine().clone(),
        );
        if let Some(renderer) = renderer {
            renderer.prepare_layers(&mut adapter);
        }
        if let Some(color) = clear {
            adapter.set_clear_color(color);
        }
        let deferred_portal_count = self.window.render_root_view(&mut self.app, &mut adapter)?;
        let snapshot = FrameSnapshot {
            element_bounds: self.window.all_element_bounds().clone(),
            hitbox_count: self.window.hitboxes().len(),
            deferred_portal_count,
            a11y_tree: self.window.build_a11y_tree_update(),
        };
        Ok((snapshot, adapter))
    }

    /// Mount `view` as root and render one frame immediately.
    pub fn render_view<V: Render + 'static>(
        &mut self,
        view: &Entity<V>,
    ) -> UiResult<FrameSnapshot> {
        self.mount_root_view(view);
        self.render_frame()
    }

    /// Dispatch a synthetic pointer move to `(x, y)`.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        self.window.dispatch_mouse_move(
            MouseMoveEvent {
                position: Point2D::new(x, y),
                modifiers: Modifiers::empty(),
            },
            &mut self.app,
        )
    }

    /// Dispatch a synthetic left-button click (`MouseDown` + `MouseUp`) at `(x, y)`.
    pub fn click(&mut self, x: f32, y: f32) -> bool {
        let pos = Point2D::new(x, y);
        let down = self.window.dispatch_mouse_down(
            MouseDownEvent {
                position: pos,
                button: MouseButton::Left,
                modifiers: Modifiers::empty(),
                click_count: 1,
            },
            &mut self.app,
        );
        let up = self.window.dispatch_mouse_up(
            MouseUpEvent {
                position: pos,
                button: MouseButton::Left,
                modifiers: Modifiers::empty(),
            },
            &mut self.app,
        );
        down || up
    }

    /// Dispatch a synthetic scroll wheel event at `(x, y)`.
    pub fn scroll(&mut self, x: f32, y: f32, delta_x: f32, delta_y: f32) -> bool {
        self.window.dispatch_scroll_wheel(
            ScrollWheelEvent {
                position: Point2D::new(x, y),
                delta_x,
                delta_y,
                modifiers: Modifiers::empty(),
            },
            &mut self.app,
        )
    }

    /// Dispatch a synthetic key-down event (handles `on_key_down`, `Keymap` actions, and `Tab`).
    pub fn key_down(&mut self, key: &str, modifiers: Modifiers) -> bool {
        self.window.dispatch_key_down(
            KeyDownEvent {
                keystroke: Keystroke::new(key, modifiers),
                raw_key: key.to_string(),
                repeat: false,
            },
            &mut self.app,
        )
    }

    /// Send committed text through the focused window input chain, including
    /// multi-character commits. Returns true if at least one key was handled.
    pub fn text_input(&mut self, text: &str) -> bool {
        self.window.dispatch_text_input(text, &mut self.app)
    }

    /// Dispatch a typed [`Action`] directly into the active focus chain.
    pub fn dispatch_action(&mut self, action: &dyn Action) -> bool {
        self.window.dispatch_action(action, &mut self.app)
    }

    /// Render the mounted root view through `jian-render`'s headless `wgpu`
    /// [`jian_render::OffscreenRenderer`] and return the tightly-packed RGBA8 frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_wgpu_rgba8(
        &mut self,
        clear_color: Color,
    ) -> UiResult<(FrameSnapshot, jian_render::OffscreenFrame)> {
        if self.window.root_view().is_none() {
            return Err(crate::UiError::NoRootView);
        }
        let mut renderer = jian_render::OffscreenRenderer::new_headless()?
            .with_text_engine(self.window.text_engine().clone());
        self.render_wgpu_rgba8_with(&mut renderer, clear_color)
    }

    /// Capture a sequence using the caller's device, pipelines and caches.
    /// Layout and semantic state are rebuilt on each frame. Create a separate
    /// renderer when a test needs to exercise cold startup or device loss.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_wgpu_rgba8_with(
        &mut self,
        renderer: &mut jian_render::OffscreenRenderer,
        clear_color: Color,
    ) -> UiResult<(FrameSnapshot, jian_render::OffscreenFrame)> {
        let (w, h) = self.window.viewport_size();
        let mut config =
            jian_render::OffscreenConfig::new(w.round().max(1.0) as u32, h.round().max(1.0) as u32);
        config.dpr = self.window.scale_factor();
        config.clear_color = jian_render::Color4::from_widget_color(clear_color);
        let (snapshot, adapter) = self.record_frame(Some(clear_color), Some(renderer))?;
        let timer = self.window.timer();
        let frame = renderer.render_scene(&config, adapter.scene())?;
        if let Some(stats) = self.window.profile.as_mut() {
            stats.gpu_submit_readback_us = timer.elapsed();
        }
        Ok((snapshot, frame))
    }
}
