//! `jian-ui` — GPUI-style pure-Rust UI framework for Jian, OpenPencil, and Zode.
//!
//! # Architecture (Spec §5)
//! - **State & Entities**: [`App`], [`Entity<T>`], [`WeakEntity<T>`], [`Context<T>`]
//!   with runtime single-borrow lease guards (explicit panic on reentrant update of
//!   the same entity), [`Context::defer`] deferred mutation queue, `notify`, `emit`,
//!   `observe`, and `subscribe`.
//! - **3-Phase Element Pipeline**: [`Element`] (`request_layout -> prepaint -> paint`)
//!   laid out by `taffy 0.5` and painted onto [`jian_widgets::Painter`] /
//!   [`jian_render::PainterSceneAdapter`] -> `wgpu`.
//! - **Window, Focus & Portals**: [`Window`], [`Hitbox`] (reverse paint order with
//!   `defer_draw` / [`Deferred`] Portal priority), [`FocusHandle`] (`Tab`/`Shift-Tab`
//!   & modal focus trap), declarative [`actions!`] + [`KeyBinding`] / [`KeyContext`]
//!   hierarchical dispatch, and [`jian_a11y`] `accesskit::TreeUpdate` emission.
//! - **Fluent Style DSL**: [`div()`], [`h_flex`], [`v_flex`], [`text`], [`deferred`],
//!   and the [`Styled`] builder trait.
//! - **Embedded `.op` Runtime**: [`OpDslView`] wraps [`jian_core::Runtime`] as a
//!   standard [`Render`] view with a strict one-way reactive boundary (`.op`
//!   `Signal<T>` dirty -> `Entity<OpDslView>` `cx.notify()`), hot-reload state
//!   preservation, and `.op` `semantics` -> `jian-a11y` projection.

pub mod action;
mod agent;
pub use agent::AgentHint;
pub mod caret;
pub mod display;
pub mod div;
pub mod element;
pub mod entity;
mod entity_handle;
pub mod error;
pub mod focus;
mod glass_melt;
mod glass_style;
mod icon;
mod op_dsl_paint;
pub mod op_dsl_view;
pub mod style;
mod styled;
pub mod test_harness;
mod text_and_portal;
mod viewport3d;
mod web_view;
pub mod wgpu_host;
pub mod window;
mod window_events;

pub use action::{Action, DesktopCommand, KeyBinding, KeyContext, Keymap, Keystroke, Modifiers};
pub use caret::{
    caret_blink_next_toggle_ms, caret_blink_visible, reset_caret_blink, CARET_BLINK_INTERVAL_MS,
};
pub use display::{
    DisplayMetrics, DisplaySafeArea, ReservedRegion, SideAccessoryEdge, SideAccessorySlot,
};
pub use div::{deferred, div, h_flex, text, v_flex, Deferred, Div, TextElement};
pub use element::{
    AnyElement, Component, Element, ElementId, Empty, IntoElement, LayoutId, Render, RenderOnce,
    TaffyLayoutTree, ViewElement,
};
pub use entity::{AnyEntity, AnyView, App, Context, Entity, EntityId, Subscription, WeakEntity};
pub use error::{UiError, UiResult};
pub use focus::{FocusHandle, FocusId, FocusTracker};
pub use glass_melt::GlassMelt;
pub use glass_style::GlassStyle;
pub use icon::{icon, IconElement};
pub use jian_a11y::{accesskit, A11yPreferences, LiveAnnounceQueue};
#[cfg(feature = "model-3d")]
mod model3d;
#[cfg(feature = "physics-3d")]
pub mod physics3d;
/// Geometry, textures and optional game assets for the embedded viewport.
pub mod scene3d {
    #[cfg(feature = "model-3d")]
    pub use crate::model3d::{Clip3d, Model3d, Playback3d};
    pub use jian_widgets::scene3d::*;

    /// Decode PNG, JPEG or WebP. RGBA rows start at the top of the image.
    pub fn decode_texture(bytes: &[u8]) -> Result<Texture3d, String> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let rgba = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
        Texture3d::from_rgba8(rgba.width(), rgba.height(), rgba.into_raw()).map_err(str::to_owned)
    }
}
pub use jian_widgets::{Color, Painter, Point2D, Rect};
pub use op_dsl_view::{OpDslElement, OpDslView};
pub use style::{
    AlignItems, BoxShadow, Corners, CursorStyle, Display, Edges, FlexDirection, FlexWrap,
    JustifyContent, Length, Overflow, Position, Style, StyleRefinement, Styled,
};
pub use test_harness::{FrameSnapshot, TestAppContext};
pub use viewport3d::{viewport_3d, Viewport3d};
pub use web_view::{web_view, WebContent, WebView, WebViewPlacement};
pub use wgpu_host::{
    AgentControl, AgentError, AgentFrame, AgentOperation, FrameReport, WgpuHostError,
    WgpuHostResult, WgpuWindowHost,
};
pub use window::{
    A11yNodeSpec, ClickEvent, EmbeddedA11ySubtree, Hitbox, HitboxBehavior, HitboxId, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollWheelEvent, TouchPhase,
    Window,
};

/// Convenient glob-import prelude for building `jian-ui` views.
pub mod prelude {
    pub use crate::action::{Action, DesktopCommand, KeyBinding, KeyContext, Keystroke, Modifiers};
    pub use crate::actions;
    pub use crate::caret::{
        caret_blink_next_toggle_ms, caret_blink_visible, reset_caret_blink, CARET_BLINK_INTERVAL_MS,
    };
    pub use crate::display::{
        DisplayMetrics, DisplaySafeArea, ReservedRegion, SideAccessoryEdge, SideAccessorySlot,
    };
    pub use crate::div::{deferred, div, h_flex, text, v_flex, Deferred, Div, TextElement};
    pub use crate::element::{
        AnyElement, Component, Element, ElementId, IntoElement, Render, RenderOnce,
    };
    pub use crate::entity::{AnyView, App, Context, Entity, Subscription, WeakEntity};
    pub use crate::focus::FocusHandle;
    pub use crate::glass_style::GlassStyle;
    pub use crate::icon::{icon, IconElement};
    pub use crate::op_dsl_view::OpDslView;
    pub use crate::style::{BoxShadow, CursorStyle, Styled};
    pub use crate::window::{TouchPhase, Window};
    pub use crate::AgentHint;
    pub use crate::{scene3d, viewport_3d, web_view, Viewport3d, WebContent, WebView};
    pub use jian_widgets::{Color, Point2D, Rect};
}
