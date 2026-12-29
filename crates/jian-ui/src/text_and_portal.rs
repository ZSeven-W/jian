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
    truncate_overflow: bool,
    measured_width: bool,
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
            truncate_overflow: true,
            measured_width: false,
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

    pub fn no_truncate(mut self) -> Self {
        self.truncate_overflow = false;
        self
    }

    pub fn truncate(mut self) -> Self {
        self.truncate_overflow = true;
        self
    }

    /// Size a single-line label using the window's cached, shaped text width.
    /// Useful for centered icons and translated labels with combining marks.
    /// The default remains the inexpensive estimate for general text.
    pub fn measured(mut self) -> Self {
        self.measured_width = true;
        self
    }

    /// Width in logical pixels at the configured family, weight and size.
    pub fn natural_width(&self, window: &Window) -> f32 {
        let width = window.text_engine().measure_text_family_styled(
            &self.content,
            self.font_size,
            &self.font_family,
            self.font_weight,
            self.italic,
        );
        if width.is_finite() && width > 0. {
            width.ceil()
        } else {
            self.estimate_width()
        }
    }

    fn estimate_width(&self) -> f32 {
        let mut w = 0.0f32;
        for ch in self.content.chars() {
            w += if ch.is_ascii() {
                if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
                    self.font_size * 0.64
                } else {
                    self.font_size * 0.56
                }
            } else {
                self.font_size
            };
        }
        if self.font_weight >= 600 {
            w *= 1.04;
        }
        w.ceil().max(1.0)
    }
}

fn truncate_to_width(
    painter: &mut dyn Painter,
    content: &str,
    max_width: f32,
    font_size: f32,
    font_family: &str,
    font_weight: u16,
    italic: bool,
) -> String {
    let ellipsis = "…";
    let ellipsis_w =
        painter.measure_text_family_styled(ellipsis, font_size, font_family, font_weight, italic);
    if max_width <= ellipsis_w {
        return String::new();
    }
    let boundaries: Vec<usize> = content.char_indices().map(|(i, _)| i).collect();
    let mut lo = 0usize;
    let mut hi = boundaries.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let byte_end = if mid == boundaries.len() {
            content.len()
        } else {
            boundaries[mid]
        };
        let mut candidate = String::with_capacity(byte_end + ellipsis.len());
        candidate.push_str(&content[..byte_end]);
        candidate.push_str(ellipsis);
        let cw = painter.measure_text_family_styled(
            &candidate,
            font_size,
            font_family,
            font_weight,
            italic,
        );
        if cw <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        ellipsis.to_string()
    } else {
        let byte_end = if lo == boundaries.len() {
            content.len()
        } else {
            boundaries[lo]
        };
        format!("{}{ellipsis}", &content[..byte_end])
    }
}

impl Element for TextElement {
    type RequestLayoutState = f32;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, f32) {
        let timer = window.timer();
        let w = if self.measured_width {
            self.natural_width(window)
        } else {
            self.estimate_width()
        };
        if let Some(stats) = window.profile.as_mut() {
            stats.measured_labels += 1;
            stats.measure_ns += timer.elapsed_ns();
        }
        let h = (self.font_size * self.line_height_multiplier)
            .ceil()
            .max(1.0);
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Length(w),
                height: taffy::Dimension::Length(h),
            },
            max_size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Auto,
            },
            min_size: taffy::Size {
                width: taffy::Dimension::Length(0.0),
                height: taffy::Dimension::Length(h),
            },
            flex_shrink: 1.0,
            ..Default::default()
        };
        (window.request_layout(style, &[]), w)
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut f32,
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
        est_w: &mut f32,
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        if self.content.is_empty() || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
            return;
        }
        let mut owned_truncated: Option<String> = None;
        let should_clip =
            self.truncate_overflow && bounds.size.x > 1.0 && bounds.size.x + 2.0 < *est_w;
        if should_clip {
            let full_w = painter.measure_text_family_styled(
                &self.content,
                self.font_size,
                &self.font_family,
                self.font_weight,
                self.italic,
            );
            if full_w > bounds.size.x {
                let shortened = truncate_to_width(
                    painter,
                    &self.content,
                    bounds.size.x,
                    self.font_size,
                    &self.font_family,
                    self.font_weight,
                    self.italic,
                );
                if shortened.is_empty() {
                    return;
                }
                owned_truncated = Some(shortened);
            }
        }
        let draw_str = owned_truncated.as_deref().unwrap_or(&self.content);
        let core_color = jian_core::scene::Color::rgba(
            (self.color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        let layout = TextLayout::single_run(
            draw_str,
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
                text: draw_str,
                font_family: &self.font_family,
                font_size: self.font_size,
                font_weight: self.font_weight,
                italic: self.italic,
                line_height: 0.0,
            });
        }
        if owned_truncated.is_some() {
            painter.save();
            painter.clip_rect(bounds);
            painter.draw_text(&layout, draw_origin);
            painter.restore();
        } else {
            painter.draw_text(&layout, draw_origin);
        }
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

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use crate::TestAppContext;

    #[derive(Clone)]
    struct FixedCardView;

    impl Render for FixedCardView {
        fn render(&mut self, _win: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex().id("card").w(200.0).p(12.0).child(
                text("Very long document description that exceeds 200 logical pixels easily")
                    .id("clamped-label")
                    .size(14.0),
            )
        }
    }

    #[test]
    fn text_element_clamps_to_constrained_container() {
        let mut cx = TestAppContext::new(400.0, 300.0);
        let view = cx.app.new_entity(|_| FixedCardView);
        let snap = cx.render_view(&view).expect("render fixed card");
        let card = snap.bounds("card").expect("card bounds");
        let lbl = snap.bounds("clamped-label").expect("label bounds");
        assert!(
            lbl.size.x <= card.size.x - 24.0 + 0.5,
            "label width {} exceeded inner card width {}",
            lbl.size.x,
            card.size.x - 24.0
        );
    }
}
