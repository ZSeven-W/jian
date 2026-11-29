//! Direct `jian-ui` -> `jian_widgets::Painter` bridge for incremental host
//! adoption (e.g. OpenPencil's `op-editor-ui` painting real `jian-kit`
//! components directly into an active `&mut dyn Painter` frame).
//!
//! Runs the full 3-phase `jian-ui` Taffy pipeline (`request_layout -> prepaint
//! -> paint`) at `bounds.origin` without calling `painter.begin_frame()` /
//! `painter.end_frame()`, preserving surrounding caller draw commands.

use std::collections::HashMap;

use jian_a11y::accesskit::TreeUpdate;
use jian_ui::{
    AnyView, App, ElementId, Entity, IntoElement, Painter, Rect, Render, UiResult, Window,
};

use crate::theme::{Theme, ThemeMode};

/// Output metadata returned after painting a `jian-kit` element or view via
/// [`paint_element_into`] or [`paint_view_into`].
#[derive(Debug, Clone)]
pub struct PaintBridgeOutput {
    /// Number of deferred Portal overlays painted during this pass.
    pub portal_count: usize,
    /// Resolved screen-space bounds of keyed elements in the painted subtree.
    pub element_bounds: HashMap<ElementId, Rect>,
    /// AccessKit `TreeUpdate` emitted by the painted subtree.
    pub a11y_tree: TreeUpdate,
}

fn configure_window(bounds: Rect, theme: &Theme, painter: &dyn Painter) -> Window {
    let mut window = Window::new(
        bounds.size.x.max(1.0),
        bounds.size.y.max(1.0),
        painter.dpi_scale().max(0.25),
    );
    window.a11y_preferences_mut().prefers_high_contrast = matches!(
        theme.mode,
        ThemeMode::HighContrastDark | ThemeMode::HighContrastLight
    );
    window
}

/// Run the full 3-phase `jian-ui` Taffy pipeline for `element` directly into an
/// active [`Painter`] within `bounds` using a fresh temporary [`App`].
pub fn paint_element_into(
    painter: &mut dyn Painter,
    bounds: Rect,
    theme: &Theme,
    element: impl IntoElement,
) -> UiResult<PaintBridgeOutput> {
    let mut app = App::new();
    paint_element_with_app(painter, bounds, theme, &mut app, element)
}

/// Run the full 3-phase `jian-ui` Taffy pipeline for `element` directly into an
/// active [`Painter`] within `bounds` using the caller's existing [`App`]
/// (required when `element` reads stateful `Entity<T>` handles).
pub fn paint_element_with_app(
    painter: &mut dyn Painter,
    bounds: Rect,
    theme: &Theme,
    app: &mut App,
    element: impl IntoElement,
) -> UiResult<PaintBridgeOutput> {
    let mut window = configure_window(bounds, theme, painter);
    let mut any_el = element.into_any_element();
    let portal_count = window.render_element_embedded(&mut any_el, bounds.origin, app, painter)?;
    Ok(PaintBridgeOutput {
        portal_count,
        element_bounds: window.all_element_bounds().clone(),
        a11y_tree: window.build_a11y_tree_update(),
    })
}

/// Render and paint a stateful `jian-ui` [`Render`] view (`Entity<V>`) directly
/// into an active [`Painter`] within `bounds`.
pub fn paint_view_into<V: Render + 'static>(
    painter: &mut dyn Painter,
    bounds: Rect,
    theme: &Theme,
    app: &mut App,
    view: &Entity<V>,
) -> UiResult<PaintBridgeOutput> {
    let mut window = configure_window(bounds, theme, painter);
    let any_view = AnyView::new(view.clone());
    let mut root_el = any_view.render(&mut window, app);
    let portal_count = window.render_element_embedded(&mut root_el, bounds.origin, app, painter)?;
    Ok(PaintBridgeOutput {
        portal_count,
        element_bounds: window.all_element_bounds().clone(),
        a11y_tree: window.build_a11y_tree_update(),
    })
}
