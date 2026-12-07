//! `icon(d)`: a stroked line icon from an SVG path in a 24 x 24 viewBox (the
//! Lucide convention), drawn with `Painter::stroke_svg_path`. Unlike a text
//! glyph it never depends on which fonts the platform can fall back to.

use jian_widgets::{Color, Painter, Rect};

use crate::element::{Element, ElementId, IntoElement, LayoutId};
use crate::entity::App;
use crate::window::Window;

/// A line icon; build it with [`icon`].
pub struct IconElement {
    id: Option<ElementId>,
    d: &'static str,
    size: f32,
    color: Color,
    stroke: f32,
}

/// A line icon drawn from `d`, an SVG path in a 24 x 24 viewBox.
pub fn icon(d: &'static str) -> IconElement {
    IconElement {
        id: None,
        d,
        size: 16.0,
        color: Color::rgb_u8(0, 0, 0),
        stroke: 2.0,
    }
}

impl IconElement {
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Edge length of the square icon, in px.
    pub fn size(mut self, px: f32) -> Self {
        self.size = px.max(1.0);
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Stroke width in viewBox units (Lucide's default is 2).
    pub fn stroke(mut self, width: f32) -> Self {
        self.stroke = width.max(0.1);
        self
    }
}

impl Element for IconElement {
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
                width: taffy::Dimension::Length(self.size),
                height: taffy::Dimension::Length(self.size),
            },
            flex_shrink: 0.0,
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        _bounds: Rect,
        _request_layout: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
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
        let width = self.stroke * self.size / 24.0;
        painter.stroke_svg_path(self.d, bounds.origin, self.size, self.color, width);
    }
}

impl IntoElement for IconElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
