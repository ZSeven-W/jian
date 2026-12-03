//! Fluent style model (`Style`, `StyleRefinement`, `Styled`) mapped to `taffy 0.5`.

use jian_widgets::Color;

/// One-dimensional CSS-like length.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Length {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
}

impl Length {
    pub fn px(value: f32) -> Self {
        Self::Px(value)
    }

    pub fn percent(fraction: f32) -> Self {
        Self::Percent(fraction)
    }

    pub(crate) fn to_taffy_dimension(self) -> taffy::Dimension {
        match self {
            Self::Auto => taffy::Dimension::Auto,
            Self::Px(v) => taffy::Dimension::Length(v),
            Self::Percent(v) => taffy::Dimension::Percent(v),
        }
    }

    pub(crate) fn to_taffy_lp(self) -> taffy::LengthPercentage {
        match self {
            Self::Auto => taffy::LengthPercentage::Length(0.0),
            Self::Px(v) => taffy::LengthPercentage::Length(v),
            Self::Percent(v) => taffy::LengthPercentage::Percent(v),
        }
    }

    pub(crate) fn to_taffy_lpa(self) -> taffy::LengthPercentageAuto {
        match self {
            Self::Auto => taffy::LengthPercentageAuto::Auto,
            Self::Px(v) => taffy::LengthPercentageAuto::Length(v),
            Self::Percent(v) => taffy::LengthPercentageAuto::Percent(v),
        }
    }
}

/// Four-sided edge values (top, right, bottom, left).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Edges<T> {
    pub const fn all(v: T) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }
}

/// Four-corner radii `[top_left, top_right, bottom_right, bottom_left]`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub const ZERO: Self = Self::all(0.0);

    pub const fn all(v: f32) -> Self {
        Self {
            top_left: v,
            top_right: v,
            bottom_right: v,
            bottom_left: v,
        }
    }

    pub const fn as_array(self) -> [f32; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    #[default]
    Flex,
    Grid,
    Block,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Relative,
    Absolute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    Column,
    RowReverse,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignItems {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JustifyContent {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorStyle {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    NotAllowed,
    EwResize,
    NsResize,
    NwseResize,
    NeswResize,
    Move,
    Crosshair,
}

/// Drop shadow visual specification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur_radius: f32,
    pub spread_radius: f32,
    pub color: Color,
}

/// Complete layout + visual style for an element.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub display: Display,
    pub position: Position,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub align_items: Option<AlignItems>,
    pub justify_content: Option<JustifyContent>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Length,
    pub grid_cols: Option<u16>,
    pub grid_rows: Option<u16>,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub padding: Edges<Length>,
    pub margin: Edges<Length>,
    pub inset: Edges<Length>,
    pub gap_x: Length,
    pub gap_y: Length,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub background: Option<Color>,
    pub border_color: Option<Color>,
    pub border_width: f32,
    pub corner_radii: Corners,
    pub box_shadows: Vec<BoxShadow>,
    /// Liquid-glass material: frost and refract the backdrop (see
    /// [`crate::GlassStyle`]).
    pub glass: Option<crate::glass_style::GlassStyle>,
    pub opacity: f32,
    pub cursor: Option<CursorStyle>,
    pub text_color: Option<Color>,
    pub text_size: Option<f32>,
    pub font_weight: Option<u16>,
    pub font_family: Option<String>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            display: Display::Flex,
            position: Position::Relative,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            align_items: None,
            justify_content: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            grid_cols: None,
            grid_rows: None,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            padding: Edges::all(Length::Px(0.0)),
            margin: Edges::all(Length::Px(0.0)),
            inset: Edges::all(Length::Auto),
            gap_x: Length::Px(0.0),
            gap_y: Length::Px(0.0),
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            background: None,
            border_color: None,
            border_width: 0.0,
            corner_radii: Corners::ZERO,
            box_shadows: Vec::new(),
            glass: None,
            opacity: 1.0,
            cursor: None,
            text_color: None,
            text_size: None,
            font_weight: None,
            font_family: None,
        }
    }
}

impl Style {
    /// Convert this `Style` into a `taffy 0.5` layout node style.
    pub fn to_taffy_style(&self) -> taffy::Style {
        let mut s = taffy::Style {
            display: match self.display {
                Display::Flex => taffy::Display::Flex,
                Display::Grid => taffy::Display::Grid,
                Display::Block => taffy::Display::Block,
                Display::None => taffy::Display::None,
            },
            position: match self.position {
                Position::Relative => taffy::Position::Relative,
                Position::Absolute => taffy::Position::Absolute,
            },
            flex_direction: match self.flex_direction {
                FlexDirection::Row => taffy::FlexDirection::Row,
                FlexDirection::Column => taffy::FlexDirection::Column,
                FlexDirection::RowReverse => taffy::FlexDirection::RowReverse,
                FlexDirection::ColumnReverse => taffy::FlexDirection::ColumnReverse,
            },
            flex_wrap: match self.flex_wrap {
                FlexWrap::NoWrap => taffy::FlexWrap::NoWrap,
                FlexWrap::Wrap => taffy::FlexWrap::Wrap,
            },
            align_items: self.align_items.map(|a| match a {
                AlignItems::Start => taffy::AlignItems::FlexStart,
                AlignItems::Center => taffy::AlignItems::Center,
                AlignItems::End => taffy::AlignItems::FlexEnd,
                AlignItems::Stretch => taffy::AlignItems::Stretch,
            }),
            justify_content: self.justify_content.map(|j| match j {
                JustifyContent::Start => taffy::JustifyContent::FlexStart,
                JustifyContent::Center => taffy::JustifyContent::Center,
                JustifyContent::End => taffy::JustifyContent::FlexEnd,
                JustifyContent::SpaceBetween => taffy::JustifyContent::SpaceBetween,
                JustifyContent::SpaceAround => taffy::JustifyContent::SpaceAround,
            }),
            flex_grow: self.flex_grow,
            flex_shrink: self.flex_shrink,
            flex_basis: self.flex_basis.to_taffy_dimension(),
            size: taffy::Size {
                width: self.width.to_taffy_dimension(),
                height: self.height.to_taffy_dimension(),
            },
            min_size: taffy::Size {
                width: self.min_width.to_taffy_dimension(),
                height: self.min_height.to_taffy_dimension(),
            },
            max_size: taffy::Size {
                width: self.max_width.to_taffy_dimension(),
                height: self.max_height.to_taffy_dimension(),
            },
            padding: taffy::Rect {
                top: self.padding.top.to_taffy_lp(),
                right: self.padding.right.to_taffy_lp(),
                bottom: self.padding.bottom.to_taffy_lp(),
                left: self.padding.left.to_taffy_lp(),
            },
            margin: taffy::Rect {
                top: self.margin.top.to_taffy_lpa(),
                right: self.margin.right.to_taffy_lpa(),
                bottom: self.margin.bottom.to_taffy_lpa(),
                left: self.margin.left.to_taffy_lpa(),
            },
            inset: taffy::Rect {
                top: self.inset.top.to_taffy_lpa(),
                right: self.inset.right.to_taffy_lpa(),
                bottom: self.inset.bottom.to_taffy_lpa(),
                left: self.inset.left.to_taffy_lpa(),
            },
            gap: taffy::Size {
                width: self.gap_x.to_taffy_lp(),
                height: self.gap_y.to_taffy_lp(),
            },
            overflow: taffy::Point {
                x: to_taffy_overflow(self.overflow_x),
                y: to_taffy_overflow(self.overflow_y),
            },
            border: taffy::Rect {
                top: taffy::LengthPercentage::Length(self.border_width),
                right: taffy::LengthPercentage::Length(self.border_width),
                bottom: taffy::LengthPercentage::Length(self.border_width),
                left: taffy::LengthPercentage::Length(self.border_width),
            },
            ..Default::default()
        };

        if let Some(cols) = self.grid_cols {
            s.grid_template_columns = vec![taffy::prelude::fr(1.0_f32); usize::from(cols.max(1))];
        }
        if let Some(rows) = self.grid_rows {
            s.grid_template_rows = vec![taffy::prelude::fr(1.0_f32); usize::from(rows.max(1))];
        }
        s
    }

    /// Apply a partial interactive refinement (hover/active/focus) on top of this style.
    pub fn apply_refinement(&mut self, r: &StyleRefinement) {
        if let Some(bg) = r.background {
            self.background = Some(bg);
        }
        if let Some(bc) = r.border_color {
            self.border_color = Some(bc);
        }
        if let Some(bw) = r.border_width {
            self.border_width = bw;
        }
        if let Some(radii) = r.corner_radii {
            self.corner_radii = radii;
        }
        if let Some(opacity) = r.opacity {
            self.opacity = opacity;
        }
        if let Some(cursor) = r.cursor {
            self.cursor = Some(cursor);
        }
        if let Some(tc) = r.text_color {
            self.text_color = Some(tc);
        }
        if !r.box_shadows.is_empty() {
            self.box_shadows = r.box_shadows.clone();
        }
    }
}

fn to_taffy_overflow(overflow: Overflow) -> taffy::Overflow {
    match overflow {
        Overflow::Visible => taffy::Overflow::Visible,
        Overflow::Hidden => taffy::Overflow::Hidden,
        Overflow::Scroll => taffy::Overflow::Scroll,
    }
}

/// Partial style override used by `.hover(...)`, `.active(...)`, and `.focus_style(...)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleRefinement {
    pub background: Option<Color>,
    pub border_color: Option<Color>,
    pub border_width: Option<f32>,
    pub corner_radii: Option<Corners>,
    pub box_shadows: Vec<BoxShadow>,
    pub opacity: Option<f32>,
    pub cursor: Option<CursorStyle>,
    pub text_color: Option<Color>,
}

impl StyleRefinement {
    pub fn bg(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    pub fn border_color(mut self, color: Color) -> Self {
        self.border_color = Some(color);
        self
    }

    pub fn border_width(mut self, width: f32) -> Self {
        self.border_width = Some(width);
        self
    }

    pub fn rounded(mut self, radius: f32) -> Self {
        self.corner_radii = Some(Corners::all(radius));
        self
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity.clamp(0.0, 1.0));
        self
    }

    pub fn cursor(mut self, cursor: CursorStyle) -> Self {
        self.cursor = Some(cursor);
        self
    }

    pub fn text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    pub fn shadow(mut self, shadow: BoxShadow) -> Self {
        self.box_shadows.push(shadow);
        self
    }
}

pub use crate::styled::Styled;
