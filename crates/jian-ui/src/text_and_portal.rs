//! `TextElement` and `Deferred` Portal overlay elements.

use jian_a11y::accesskit::Role;
use jian_widgets::{Color, Painter, Point2D, Rect, TextLayout};

use crate::element::{AnyElement, Element, ElementId, IntoElement, LayoutId};
use crate::entity::App;
use crate::window::{A11yNodeSpec, Window};

/// Create a styled [`TextElement`].
pub fn text(content: impl Into<String>) -> TextElement {
    TextElement::new(content)
}

/// Wrap any element in a [`Deferred`] Portal overlay painted after the main tree
/// with elevated hit-test priority.
pub fn deferred(child: impl IntoElement) -> Deferred {
    Deferred::new(child.into_any_element())
}

/// Lightweight single-line/wrapped text element painted via `jian_widgets::Painter`.
pub struct TextElement {
    content: String,
    color: Color,
    font_size: f32,
    font_weight: u16,
    font_family: String,
    italic: bool,
    line_height_multiplier: f32,
    id: Option<ElementId>,
}

impl TextElement {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            color: Color::rgb_u8(230, 234, 240),
            font_size: 14.0,
            font_weight: 400,
            font_family: "sans-serif".to_string(),
            italic: false,
            line_height_multiplier: 1.35,
            id: None,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn size(mut self, px: f32) -> Self {
        self.font_size = px.max(1.0);
        self
    }

    pub fn weight(mut self, weight: u16) -> Self {
        self.font_weight = weight;
        self
    }

    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        self.font_family = family.into();
        self
    }

    pub fn italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    fn estimate_size(&self) -> (f32, f32) {
        let mut w = 0.0f32;
        for ch in self.content.chars() {
            w += if ch.is_ascii() {
                self.font_size * 0.56
            } else {
                self.font_size
            };
        }
        let h = (self.font_size * self.line_height_multiplier).ceil();
        (w.ceil().max(1.0), h.max(1.0))
    }
}

impl Element for TextElement {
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
        let (w, h) = self.estimate_size();
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Length(w),
                height: taffy::Dimension::Length(h),
            },
            flex_shrink: 0.0,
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
        _cx: &mut App,
    ) {
        if !self.content.is_empty() {
            window.register_a11y_node(A11yNodeSpec {
                stable_key: id
                    .map(ElementId::stable_key)
                    .unwrap_or_else(|| format!("text:{}", self.content)),
                role: Role::Label,
                label: Some(self.content.clone()),
                value: None,
                bounds,
                focusable: false,
                disabled: false,
                focus_id: None,
            });
        }
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        if self.content.is_empty() {
            return;
        }
        let core_color = jian_core::scene::Color::rgba(
            (self.color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        let layout = TextLayout::single_run(
            &self.content,
            &self.font_family,
            self.font_size,
            core_color,
            Point2D::ZERO,
        )
        .with_font_weight(self.font_weight)
        .with_italic(self.italic);
        let mut draw_origin = bounds.origin;
        if painter.text_origin_is_baseline() {
            draw_origin.y += painter.text_first_baseline(&jian_widgets::TextBaselineRequest {
                text: &self.content,
                font_family: &self.font_family,
                font_size: self.font_size,
                font_weight: self.font_weight,
                italic: self.italic,
                line_height: 0.0,
            });
        }
        painter.draw_text(&layout, draw_origin);
    }
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl IntoElement for &'static str {
    type Element = TextElement;

    fn into_element(self) -> TextElement {
        TextElement::new(self)
    }
}

impl IntoElement for String {
    type Element = TextElement;

    fn into_element(self) -> TextElement {
        TextElement::new(self)
    }
}

/// Portal overlay wrapper: schedules its child in [`Window::defer_portal`] so it
/// paints on top of the base tree AND intercepts pointer hits with elevated priority.
pub struct Deferred {
    child: Option<AnyElement>,
    priority: i32,
    anchored_bounds: Option<Rect>,
}

impl Deferred {
    pub fn new(child: AnyElement) -> Self {
        Self {
            child: Some(child),
            priority: 10,
            anchored_bounds: None,
        }
    }

    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Position this portal at explicit viewport-relative bounds (e.g. a popover or modal).
    pub fn with_bounds(mut self, bounds: Rect) -> Self {
        self.anchored_bounds = Some(bounds);
        self
    }
}

impl Element for Deferred {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            position: taffy::Position::Absolute,
            size: taffy::Size {
                width: taffy::Dimension::Length(0.0),
                height: taffy::Dimension::Length(0.0),
            },
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        if let Some(child) = self.child.take() {
            let portal_bounds = self.anchored_bounds.unwrap_or(bounds);
            window.defer_portal(self.priority, portal_bounds, child);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        _bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
        _painter: &mut dyn Painter,
    ) {
        // Painted later by `Window::render_element` in ascending Portal priority order.
    }
}

impl IntoElement for Deferred {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
