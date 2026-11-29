//! Additional atomic chrome primitives for `jian-kit`:
//! [`Badge`], [`Toolbar`], [`StatusBar`], [`Avatar`], [`Progress`], and [`Separator`].
//!
//! All primitives honor [`Theme`], [`crate::Density`] (`Touch` `>= 44px` where
//! interactive), WCAG AAA high-contrast tokens, and `accesskit` roles.

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::theme::Theme;

/// Visual emphasis variant for [`Badge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BadgeVariant {
    #[default]
    Default,
    Accent,
    Success,
    Warning,
    Destructive,
    Outline,
}

/// Compact semantic badge pill (`Role::Status`).
pub struct Badge {
    id: ElementId,
    label: String,
    variant: BadgeVariant,
    theme: Theme,
}

impl Badge {
    pub fn new(id: impl Into<ElementId>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: BadgeVariant::Default,
            theme: Theme::default(),
        }
    }

    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (bg, fg, border) = match self.variant {
            BadgeVariant::Default => (
                self.theme.surface_elevated,
                self.theme.text_primary,
                self.theme.border,
            ),
            BadgeVariant::Accent => (
                self.theme.accent,
                self.theme.accent_foreground,
                self.theme.accent,
            ),
            BadgeVariant::Success => (
                self.theme.success,
                self.theme.accent_foreground,
                self.theme.success,
            ),
            BadgeVariant::Warning => (
                self.theme.warning,
                Color::rgb_u8(15, 20, 30),
                self.theme.warning,
            ),
            BadgeVariant::Destructive => (
                self.theme.destructive,
                self.theme.destructive_foreground,
                self.theme.destructive,
            ),
            BadgeVariant::Outline => (
                Color::TRANSPARENT,
                self.theme.text_primary,
                self.theme.border_strong,
            ),
        };
        h_flex()
            .id(self.id)
            .px(8.0)
            .py(3.0)
            .items_center()
            .justify_center()
            .bg(bg)
            .border_1()
            .border_color(border)
            .rounded(999.0)
            .a11y_role(Role::Status)
            .a11y_label(self.label.clone())
            .child(
                text(self.label)
                    .size((self.theme.density.font_size() - 2.0).max(10.0))
                    .weight(600)
                    .color(fg),
            )
    }
}

impl IntoElement for Badge {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Accessible horizontal or vertical action toolbar (`Role::Toolbar`).
pub struct Toolbar {
    id: ElementId,
    label: String,
    vertical: bool,
    children: Vec<AnyElement>,
    theme: Theme,
}

impl Toolbar {
    pub fn new(id: impl Into<ElementId>, accessible_label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: accessible_label.into(),
            vertical: false,
            children: Vec::new(),
            theme: Theme::default(),
        }
    }

    pub fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children<I, E>(mut self, items: I) -> Self
    where
        I: IntoIterator<Item = E>,
        E: IntoElement,
    {
        for item in items {
            self.children.push(item.into_any_element());
        }
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let base = if self.vertical { v_flex() } else { h_flex() };
        base.id(self.id)
            .p(self.theme.density.padding_y())
            .gap(self.theme.density.gap())
            .items_center()
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .a11y_role(Role::Toolbar)
            .a11y_label(self.label)
            .children(self.children)
    }
}

impl IntoElement for Toolbar {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Bottom application status bar with leading, center, and trailing slots (`Role::Status`).
pub struct StatusBar {
    id: ElementId,
    label: String,
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
    theme: Theme,
}

impl StatusBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: "Status Bar".to_owned(),
            left: Vec::new(),
            right: Vec::new(),
            theme: Theme::default(),
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn left(mut self, item: impl IntoElement) -> Self {
        self.left.push(item.into_any_element());
        self
    }

    pub fn right(mut self, item: impl IntoElement) -> Self {
        self.right.push(item.into_any_element());
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let height = self.theme.density.control_height_sm().max(24.0);
        h_flex()
            .id(self.id)
            .w_full()
            .h(height)
            .px(self.theme.density.padding_x())
            .items_center()
            .justify_between()
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .a11y_role(Role::Status)
            .a11y_label(self.label)
            .child(
                h_flex()
                    .gap(self.theme.density.gap())
                    .items_center()
                    .children(self.left),
            )
            .child(
                h_flex()
                    .gap(self.theme.density.gap())
                    .items_center()
                    .children(self.right),
            )
    }
}

impl IntoElement for StatusBar {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Circular user/entity avatar displaying initials or an icon glyph (`Role::Image`).
pub struct Avatar {
    id: ElementId,
    initials: String,
    accessible_label: String,
    diameter: f32,
    background: Option<Color>,
    theme: Theme,
}

impl Avatar {
    pub fn new(
        id: impl Into<ElementId>,
        initials: impl Into<String>,
        accessible_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            initials: initials.into(),
            accessible_label: accessible_label.into(),
            diameter: 32.0,
            background: None,
            theme: Theme::default(),
        }
    }

    pub fn size(mut self, diameter: f32) -> Self {
        self.diameter = diameter.max(16.0);
        self
    }

    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Avatar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let diameter = self
            .diameter
            .max(self.theme.density.min_hit_target().min(36.0));
        let bg = self.background.unwrap_or(self.theme.accent);
        h_flex()
            .id(self.id)
            .w(diameter)
            .h(diameter)
            .items_center()
            .justify_center()
            .bg(bg)
            .border_1()
            .border_color(self.theme.border_strong)
            .rounded(diameter * 0.5)
            .a11y_role(Role::Image)
            .a11y_label(self.accessible_label)
            .child(
                text(self.initials)
                    .size((diameter * 0.42).clamp(10.0, 18.0))
                    .weight(700)
                    .color(self.theme.accent_foreground),
            )
    }
}

impl IntoElement for Avatar {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Determinate (`0.0..=1.0`) or indeterminate progress bar (`Role::ProgressIndicator`).
pub struct Progress {
    id: ElementId,
    value: Option<f32>,
    label: String,
    width: f32,
    height: f32,
    theme: Theme,
}

impl Progress {
    pub fn new(id: impl Into<ElementId>, value: f32) -> Self {
        Self {
            id: id.into(),
            value: Some(value.clamp(0.0, 1.0)),
            label: "Progress".to_owned(),
            width: 180.0,
            height: 8.0,
            theme: Theme::default(),
        }
    }

    pub fn indeterminate(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            value: None,
            label: "Loading".to_owned(),
            width: 180.0,
            height: 8.0,
            theme: Theme::default(),
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(24.0);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(4.0);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let ratio = self.value.unwrap_or(0.35);
        let fill_w = (self.width * ratio).clamp(0.0, self.width);
        let pct_text = match self.value {
            Some(v) => format!("{}%", (v * 100.0).round() as u32),
            None => "indeterminate".to_owned(),
        };

        h_flex()
            .id(self.id)
            .w(self.width)
            .h(self.height)
            .bg(self.theme.surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.height * 0.5)
            .a11y_role(Role::ProgressIndicator)
            .a11y_label(self.label)
            .a11y_value(pct_text)
            .child(
                div()
                    .w(fill_w)
                    .h_full()
                    .bg(self.theme.accent)
                    .rounded(self.height * 0.5),
            )
    }
}

impl IntoElement for Progress {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Orientation for [`Separator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeparatorOrientation {
    #[default]
    Horizontal,
    Vertical,
}

/// Visual hairline divider separating toolbar actions or panel sections.
pub struct Separator {
    id: ElementId,
    orientation: SeparatorOrientation,
    length: Option<f32>,
    theme: Theme,
}

impl Separator {
    pub fn horizontal(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            orientation: SeparatorOrientation::Horizontal,
            length: None,
            theme: Theme::default(),
        }
    }

    pub fn vertical(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            orientation: SeparatorOrientation::Vertical,
            length: None,
            theme: Theme::default(),
        }
    }

    pub fn length(mut self, px: f32) -> Self {
        self.length = Some(px.max(1.0));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Separator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        match self.orientation {
            SeparatorOrientation::Horizontal => {
                let d = div()
                    .id(self.id)
                    .h(1.0)
                    .bg(self.theme.border)
                    .a11y_role(Role::Splitter);
                match self.length {
                    Some(w) => d.w(w),
                    None => d.w_full(),
                }
            }
            SeparatorOrientation::Vertical => {
                let d = div()
                    .id(self.id)
                    .w(1.0)
                    .bg(self.theme.border)
                    .a11y_role(Role::Splitter);
                match self.length {
                    Some(h) => d.h(h),
                    None => d.h(self.theme.density.control_height_sm()),
                }
            }
        }
    }
}

impl IntoElement for Separator {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
