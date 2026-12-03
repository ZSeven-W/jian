//! Fluent GPUI-style [`Styled`] builder trait for elements that carry a [`Style`].

use jian_widgets::Color;

use crate::style::{
    AlignItems, BoxShadow, Corners, CursorStyle, Display, Edges, FlexDirection, FlexWrap,
    JustifyContent, Length, Overflow, Position, Style,
};

/// Fluent GPUI-style builder trait for elements that carry a [`Style`].
pub trait Styled: Sized {
    fn style(&mut self) -> &mut Style;

    fn flex(mut self) -> Self {
        self.style().display = Display::Flex;
        self
    }

    fn flex_row(mut self) -> Self {
        let s = self.style();
        s.display = Display::Flex;
        s.flex_direction = FlexDirection::Row;
        self
    }

    fn flex_col(mut self) -> Self {
        let s = self.style();
        s.display = Display::Flex;
        s.flex_direction = FlexDirection::Column;
        self
    }

    fn flex_wrap(mut self) -> Self {
        self.style().flex_wrap = FlexWrap::Wrap;
        self
    }

    fn grid(mut self) -> Self {
        self.style().display = Display::Grid;
        self
    }

    fn grid_cols(mut self, cols: u16) -> Self {
        let s = self.style();
        s.display = Display::Grid;
        s.grid_cols = Some(cols);
        self
    }

    fn grid_rows(mut self, rows: u16) -> Self {
        let s = self.style();
        s.display = Display::Grid;
        s.grid_rows = Some(rows);
        self
    }

    fn block(mut self) -> Self {
        self.style().display = Display::Block;
        self
    }

    fn hidden(mut self) -> Self {
        self.style().display = Display::None;
        self
    }

    fn relative(mut self) -> Self {
        self.style().position = Position::Relative;
        self
    }

    fn absolute(mut self) -> Self {
        self.style().position = Position::Absolute;
        self
    }

    fn flex_1(mut self) -> Self {
        let s = self.style();
        s.flex_grow = 1.0;
        s.flex_shrink = 1.0;
        s.flex_basis = Length::Percent(0.0);
        self
    }

    fn flex_grow(mut self) -> Self {
        self.style().flex_grow = 1.0;
        self
    }

    fn flex_shrink_0(mut self) -> Self {
        self.style().flex_shrink = 0.0;
        self
    }

    fn items_start(mut self) -> Self {
        self.style().align_items = Some(AlignItems::Start);
        self
    }

    fn items_center(mut self) -> Self {
        self.style().align_items = Some(AlignItems::Center);
        self
    }

    fn items_end(mut self) -> Self {
        self.style().align_items = Some(AlignItems::End);
        self
    }

    fn items_stretch(mut self) -> Self {
        self.style().align_items = Some(AlignItems::Stretch);
        self
    }

    fn justify_start(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::Start);
        self
    }

    fn justify_center(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::Center);
        self
    }

    fn justify_end(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::End);
        self
    }

    fn justify_between(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::SpaceBetween);
        self
    }

    fn justify_around(mut self) -> Self {
        self.style().justify_content = Some(JustifyContent::SpaceAround);
        self
    }

    fn w(mut self, px: f32) -> Self {
        self.style().width = Length::Px(px);
        self
    }

    fn h(mut self, px: f32) -> Self {
        self.style().height = Length::Px(px);
        self
    }

    fn size(mut self, px: f32) -> Self {
        let s = self.style();
        s.width = Length::Px(px);
        s.height = Length::Px(px);
        self
    }

    fn w_full(mut self) -> Self {
        self.style().width = Length::Percent(1.0);
        self
    }

    fn h_full(mut self) -> Self {
        self.style().height = Length::Percent(1.0);
        self
    }

    fn size_full(mut self) -> Self {
        let s = self.style();
        s.width = Length::Percent(1.0);
        s.height = Length::Percent(1.0);
        self
    }

    fn min_w(mut self, px: f32) -> Self {
        self.style().min_width = Length::Px(px);
        self
    }

    fn min_h(mut self, px: f32) -> Self {
        self.style().min_height = Length::Px(px);
        self
    }

    fn max_w(mut self, px: f32) -> Self {
        self.style().max_width = Length::Px(px);
        self
    }

    fn max_h(mut self, px: f32) -> Self {
        self.style().max_height = Length::Px(px);
        self
    }

    fn p(mut self, px: f32) -> Self {
        self.style().padding = Edges::all(Length::Px(px));
        self
    }

    fn px(mut self, px: f32) -> Self {
        let s = self.style();
        s.padding.left = Length::Px(px);
        s.padding.right = Length::Px(px);
        self
    }

    fn py(mut self, px: f32) -> Self {
        let s = self.style();
        s.padding.top = Length::Px(px);
        s.padding.bottom = Length::Px(px);
        self
    }

    fn pt(mut self, px: f32) -> Self {
        self.style().padding.top = Length::Px(px);
        self
    }

    fn pr(mut self, px: f32) -> Self {
        self.style().padding.right = Length::Px(px);
        self
    }

    fn pb(mut self, px: f32) -> Self {
        self.style().padding.bottom = Length::Px(px);
        self
    }

    fn pl(mut self, px: f32) -> Self {
        self.style().padding.left = Length::Px(px);
        self
    }

    fn m(mut self, px: f32) -> Self {
        self.style().margin = Edges::all(Length::Px(px));
        self
    }

    fn mx(mut self, px: f32) -> Self {
        let s = self.style();
        s.margin.left = Length::Px(px);
        s.margin.right = Length::Px(px);
        self
    }

    fn my(mut self, px: f32) -> Self {
        let s = self.style();
        s.margin.top = Length::Px(px);
        s.margin.bottom = Length::Px(px);
        self
    }

    fn gap(mut self, px: f32) -> Self {
        let s = self.style();
        s.gap_x = Length::Px(px);
        s.gap_y = Length::Px(px);
        self
    }

    fn gap_x(mut self, px: f32) -> Self {
        self.style().gap_x = Length::Px(px);
        self
    }

    fn gap_y(mut self, px: f32) -> Self {
        self.style().gap_y = Length::Px(px);
        self
    }

    fn top(mut self, px: f32) -> Self {
        self.style().inset.top = Length::Px(px);
        self
    }

    fn right(mut self, px: f32) -> Self {
        self.style().inset.right = Length::Px(px);
        self
    }

    fn bottom(mut self, px: f32) -> Self {
        self.style().inset.bottom = Length::Px(px);
        self
    }

    fn left(mut self, px: f32) -> Self {
        self.style().inset.left = Length::Px(px);
        self
    }

    fn bg(mut self, color: Color) -> Self {
        self.style().background = Some(color);
        self
    }

    fn border_width(mut self, px: f32) -> Self {
        self.style().border_width = px.max(0.0);
        self
    }

    fn border_1(mut self) -> Self {
        self.style().border_width = 1.0;
        self
    }

    fn border_color(mut self, color: Color) -> Self {
        self.style().border_color = Some(color);
        self
    }

    fn rounded(mut self, radius: f32) -> Self {
        self.style().corner_radii = Corners::all(radius.max(0.0));
        self
    }

    fn rounded_corners(mut self, radii: [f32; 4]) -> Self {
        self.style().corner_radii = Corners {
            top_left: radii[0].max(0.0),
            top_right: radii[1].max(0.0),
            bottom_right: radii[2].max(0.0),
            bottom_left: radii[3].max(0.0),
        };
        self
    }

    fn rounded_full(mut self) -> Self {
        self.style().corner_radii = Corners::all(9999.0);
        self
    }

    fn shadow(mut self, shadow: BoxShadow) -> Self {
        self.style().box_shadows.push(shadow);
        self
    }

    /// Make this element liquid glass: it frosts and refracts what is
    /// painted behind it (see [`crate::GlassStyle`]).
    fn glass(mut self, glass: crate::glass_style::GlassStyle) -> Self {
        self.style().glass = Some(glass);
        self
    }

    fn shadow_md(self) -> Self {
        self.shadow(BoxShadow {
            offset_x: 0.0,
            offset_y: 4.0,
            blur_radius: 12.0,
            spread_radius: 0.0,
            color: Color::rgba_u8(0, 0, 0, 0.25),
        })
    }

    fn opacity(mut self, opacity: f32) -> Self {
        self.style().opacity = opacity.clamp(0.0, 1.0);
        self
    }

    fn overflow_hidden(mut self) -> Self {
        let s = self.style();
        s.overflow_x = Overflow::Hidden;
        s.overflow_y = Overflow::Hidden;
        self
    }

    fn overflow_scroll(mut self) -> Self {
        let s = self.style();
        s.overflow_x = Overflow::Scroll;
        s.overflow_y = Overflow::Scroll;
        self
    }

    fn overflow_visible(mut self) -> Self {
        let s = self.style();
        s.overflow_x = Overflow::Visible;
        s.overflow_y = Overflow::Visible;
        self
    }

    fn cursor(mut self, cursor: CursorStyle) -> Self {
        self.style().cursor = Some(cursor);
        self
    }

    fn cursor_pointer(mut self) -> Self {
        self.style().cursor = Some(CursorStyle::Pointer);
        self
    }

    fn cursor_nwse_resize(mut self) -> Self {
        self.style().cursor = Some(CursorStyle::NwseResize);
        self
    }

    fn cursor_nesw_resize(mut self) -> Self {
        self.style().cursor = Some(CursorStyle::NeswResize);
        self
    }

    fn cursor_move(mut self) -> Self {
        self.style().cursor = Some(CursorStyle::Move);
        self
    }

    fn cursor_crosshair(mut self) -> Self {
        self.style().cursor = Some(CursorStyle::Crosshair);
        self
    }

    fn text_color(mut self, color: Color) -> Self {
        self.style().text_color = Some(color);
        self
    }

    fn text_size(mut self, px: f32) -> Self {
        self.style().text_size = Some(px.max(1.0));
        self
    }

    fn font_weight(mut self, weight: u16) -> Self {
        self.style().font_weight = Some(weight);
        self
    }

    fn font_family(mut self, family: impl Into<String>) -> Self {
        self.style().font_family = Some(family.into());
        self
    }
}
