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
    avoid_display_occlusions: bool,
    children: Vec<AnyElement>,
    theme: Theme,
}

impl Toolbar {
    pub fn new(id: impl Into<ElementId>, accessible_label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: accessible_label.into(),
            vertical: false,
            avoid_display_occlusions: false,
            children: Vec::new(),
            theme: Theme::default(),
        }
    }

    pub fn vertical(mut self, vertical: bool) -> Self {
        self.vertical = vertical;
        self
    }

    pub fn avoid_display_occlusions(mut self, avoid: bool) -> Self {
        self.avoid_display_occlusions = avoid;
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
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let base_pad = self.theme.density.padding_y();
        let mut pl = base_pad;
        let mut pr = base_pad;
        if !self.vertical && self.avoid_display_occlusions {
            let (vw, _) = window.viewport_size();
            let dm = window.display_metrics();
            let sa = dm.effective_safe_area();
            let (lead_occ, trail_occ) = dm.top_occlusion_insets(vw, 56.0);
            pl = pl.max(sa.left).max(lead_occ);
            pr = pr.max(sa.right).max(trail_occ);
        }
        let base = if self.vertical { v_flex() } else { h_flex() };
        base.id(self.id)
            .pt(base_pad)
            .pb(base_pad)
            .pl(pl)
            .pr(pr)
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

/// Container that applies 4-edge safe-area, curved-corner, and optional top occlusion insets
/// from `window.display_metrics()`.
pub struct SafeAreaView {
    id: ElementId,
    child: AnyElement,
    edges_top: bool,
    edges_right: bool,
    edges_bottom: bool,
    edges_left: bool,
    avoid_top_occlusion: bool,
    top_band_height: f32,
    bg: Option<Color>,
}

impl SafeAreaView {
    pub fn new(id: impl Into<ElementId>, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            child: child.into_any_element(),
            edges_top: true,
            edges_right: true,
            edges_bottom: true,
            edges_left: true,
            avoid_top_occlusion: false,
            top_band_height: 56.0,
            bg: None,
        }
    }

    pub fn edges(mut self, top: bool, right: bool, bottom: bool, left: bool) -> Self {
        self.edges_top = top;
        self.edges_right = right;
        self.edges_bottom = bottom;
        self.edges_left = left;
        self
    }

    pub fn avoid_top_occlusion(mut self, avoid: bool) -> Self {
        self.avoid_top_occlusion = avoid;
        self
    }

    pub fn top_band_height(mut self, height: f32) -> Self {
        self.top_band_height = height.max(0.0);
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }
}

impl RenderOnce for SafeAreaView {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let dm = window.display_metrics();
        let sa = dm.effective_safe_area();
        let (vw, _) = window.viewport_size();
        let (lead_occ, trail_occ) = if self.avoid_top_occlusion {
            dm.top_occlusion_insets(vw, self.top_band_height)
        } else {
            (0.0, 0.0)
        };
        let pt = if self.edges_top { sa.top } else { 0.0 };
        let pb = if self.edges_bottom { sa.bottom } else { 0.0 };
        let pl = if self.edges_left {
            sa.left.max(lead_occ)
        } else {
            0.0
        };
        let pr = if self.edges_right {
            sa.right.max(trail_occ)
        } else {
            0.0
        };

        v_flex()
            .id(self.id)
            .size_full()
            .overflow_hidden()
            .when_some(self.bg, |d, c| d.bg(c))
            .pt(pt)
            .pb(pb)
            .pl(pl)
            .pr(pr)
            .child(self.child)
    }
}

impl IntoElement for SafeAreaView {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Placement mode selected by [`AdaptiveAccessoryShell`] for an accessory toolbar or navigation bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessoryPlacement {
    BottomBar,
    LeadingRail,
    TrailingRail,
}

type ToolbarBuilder = Box<dyn FnOnce(AccessoryPlacement, Option<SideAccessorySlot>) -> AnyElement>;

/// Adaptive shell that places primary navigation / accessory toolbars into a blank
/// [`SideAccessorySlot`] (e.g. iPhone Duo's trailing column below the hardware pill)
/// when present, and falls back to a safe-area-inset bottom bar otherwise.
pub struct AdaptiveAccessoryShell {
    id: ElementId,
    content: AnyElement,
    toolbar_builder: ToolbarBuilder,
    overlays: Vec<AnyElement>,
    theme: Theme,
    style: jian_ui::StyleRefinement,
    rail_bg: Option<Color>,
    fallback_safe_area: DisplaySafeArea,
}

impl AdaptiveAccessoryShell {
    pub fn new(
        id: impl Into<ElementId>,
        content: impl IntoElement,
        toolbar_builder: impl FnOnce(AccessoryPlacement, Option<SideAccessorySlot>) -> AnyElement
            + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            content: content.into_any_element(),
            toolbar_builder: Box::new(toolbar_builder),
            overlays: Vec::new(),
            theme: Theme::default(),
            style: jian_ui::StyleRefinement::default(),
            rail_bg: None,
            fallback_safe_area: DisplaySafeArea::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.style = self.style.bg(color);
        self
    }

    pub fn rail_bg(mut self, color: Color) -> Self {
        self.rail_bg = Some(color);
        self
    }

    pub fn border_color(mut self, color: Color) -> Self {
        self.style = self.style.border_color(color);
        self
    }

    pub fn fallback_safe_area(mut self, sa: DisplaySafeArea) -> Self {
        self.fallback_safe_area = sa;
        self
    }

    pub fn overlay(mut self, overlay: impl IntoElement) -> Self {
        self.overlays.push(overlay.into_any_element());
        self
    }
}

impl RenderOnce for AdaptiveAccessoryShell {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let dm = window.display_metrics().clone();
        let sa = dm.effective_safe_area();
        let fb = self.fallback_safe_area;
        let top = if sa.top > 0.0 { sa.top } else { fb.top };
        let bottom = if sa.bottom > 0.0 {
            sa.bottom
        } else {
            fb.bottom
        };
        let left = if sa.left > 0.0 { sa.left } else { fb.left };
        let right = if sa.right > 0.0 { sa.right } else { fb.right };

        let (vw, vh) = window.viewport_size();
        let bg = self.style.background.unwrap_or(self.theme.background);
        let rail_bg = self.rail_bg.unwrap_or(self.theme.surface);
        let border = self.style.border_color.unwrap_or(self.theme.border);

        match dm.side_accessory_slot(vw, vh) {
            Some(slot) if slot.edge == SideAccessoryEdge::Trailing => h_flex()
                .id(self.id)
                .size_full()
                .bg(bg)
                .child(
                    v_flex()
                        .id("adaptive-shell-content")
                        .flex_1()
                        .min_w(0.0)
                        .h_full()
                        .pt(top)
                        .pb(bottom)
                        .pl(left)
                        .overflow_hidden()
                        .child(self.content),
                )
                .child(
                    v_flex()
                        .id("adaptive-shell-rail")
                        .w(slot.width)
                        .h_full()
                        .pt(slot.y)
                        .pb(bottom)
                        .bg(rail_bg)
                        .child(
                            h_flex()
                                .size_full()
                                .child(div().w(1.0).h_full().bg(border))
                                .child(
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .pl(4.0)
                                        .pr(8.0)
                                        .overflow_hidden()
                                        .child((self.toolbar_builder)(
                                            AccessoryPlacement::TrailingRail,
                                            Some(slot),
                                        )),
                                ),
                        ),
                )
                .children(self.overlays),
            Some(slot) if slot.edge == SideAccessoryEdge::Leading => h_flex()
                .id(self.id)
                .size_full()
                .bg(bg)
                .child(
                    v_flex()
                        .id("adaptive-shell-rail")
                        .w(slot.width)
                        .h_full()
                        .pt(slot.y)
                        .pb(bottom)
                        .bg(rail_bg)
                        .child(
                            h_flex()
                                .size_full()
                                .child(
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .pl(8.0)
                                        .pr(4.0)
                                        .overflow_hidden()
                                        .child((self.toolbar_builder)(
                                            AccessoryPlacement::LeadingRail,
                                            Some(slot),
                                        )),
                                )
                                .child(div().w(1.0).h_full().bg(border)),
                        ),
                )
                .child(
                    v_flex()
                        .id("adaptive-shell-content")
                        .flex_1()
                        .min_w(0.0)
                        .h_full()
                        .pt(top)
                        .pb(bottom)
                        .pr(right)
                        .overflow_hidden()
                        .child(self.content),
                )
                .children(self.overlays),
            _ => v_flex()
                .id(self.id)
                .size_full()
                .bg(bg)
                .pt(top)
                .pb(bottom)
                .pl(left)
                .pr(right)
                .child(
                    div()
                        .id("adaptive-shell-content")
                        .w_full()
                        .flex_1()
                        .min_h(0.0)
                        .overflow_hidden()
                        .child(self.content),
                )
                .child(div().w_full().h(1.0).bg(border))
                .child((self.toolbar_builder)(AccessoryPlacement::BottomBar, None))
                .children(self.overlays),
        }
    }
}

impl IntoElement for AdaptiveAccessoryShell {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

#[cfg(test)]
mod safe_area_tests {
    use super::*;
    use jian_ui::{DisplayMetrics, DisplaySafeArea, ReservedRegion, TestAppContext};

    struct DuoSafeAreaHarness {
        dm: DisplayMetrics,
    }

    impl Render for DuoSafeAreaHarness {
        fn render(&mut self, win: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            win.set_display_metrics(self.dm.clone());
            SafeAreaView::new("duo-safe-root", div().id("duo-safe-child").size_full())
                .avoid_top_occlusion(true)
        }
    }

    #[test]
    fn safe_area_view_applies_corner_and_occlusion_insets() {
        let mut cx = TestAppContext::new(466.0, 678.0);
        let view = cx.app.new_entity(|_| DuoSafeAreaHarness {
            dm: DisplayMetrics {
                safe_area: DisplaySafeArea::new(16.0, 0.0, 24.0, 0.0),
                corner_safe_area: DisplaySafeArea::new(16.0, 12.0, 24.0, 14.0),
                occlusion_rects: vec![ReservedRegion::new(380.0, 12.0, 74.0, 120.0)],
                division_rects: vec![],
            },
        });
        let snap = cx.render_view(&view).expect("render safe area harness");
        let root = snap.bounds("duo-safe-root").expect("root");
        let child = snap.bounds("duo-safe-child").expect("child");
        assert!((child.origin.x - 14.0).abs() < 0.5);
        assert!((child.origin.y - 16.0).abs() < 0.5);
        assert!((root.origin.x + root.size.x) - (child.origin.x + child.size.x) >= 93.0);
        assert!(
            ((root.origin.y + root.size.y) - (child.origin.y + child.size.y) - 24.0).abs() < 0.5
        );
    }

    struct AdaptiveShellHarness {
        dm: DisplayMetrics,
    }

    impl Render for AdaptiveShellHarness {
        fn render(&mut self, win: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            win.set_display_metrics(self.dm.clone());
            AdaptiveAccessoryShell::new(
                "adaptive-root",
                div().id("adaptive-body").size_full(),
                |placement, _| {
                    let is_rail = matches!(
                        placement,
                        AccessoryPlacement::LeadingRail | AccessoryPlacement::TrailingRail
                    );
                    div()
                        .id(if is_rail {
                            "adaptive-toolbar-rail"
                        } else {
                            "adaptive-toolbar-bottom"
                        })
                        .when(is_rail, |d| d.size_full())
                        .when(!is_rail, |d| d.w_full().h(56.0))
                        .into_any_element()
                },
            )
        }
    }

    #[test]
    fn adaptive_accessory_shell_docks_toolbar_in_duo_trailing_gutter() {
        let mut cx = TestAppContext::new(466.0, 678.0);
        let view = cx.app.new_entity(|_| AdaptiveShellHarness {
            dm: DisplayMetrics {
                safe_area: DisplaySafeArea::new(0.0, 84.0, 34.0, 0.0),
                corner_safe_area: DisplaySafeArea::new(17.3, 84.0, 34.0, 2.3),
                occlusion_rects: vec![
                    ReservedRegion::new(399.67, 29.33, 37.0, 37.0),
                    ReservedRegion::new(382.0, 0.0, 84.0, 174.0),
                ],
                division_rects: vec![],
            },
        });
        let snap = cx.render_view(&view).expect("render adaptive shell duo");
        assert!(snap.bounds("adaptive-toolbar-bottom").is_none());
        let rail = snap
            .bounds("adaptive-toolbar-rail")
            .expect("trailing rail toolbar");
        assert!(
            rail.origin.x >= 382.0,
            "rail x={} should start >= 382",
            rail.origin.x
        );
        assert!(
            rail.origin.y >= 182.0,
            "rail y={} should start below pill",
            rail.origin.y
        );
        assert!(
            rail.origin.y + rail.size.y <= 644.5,
            "rail bottom {} should respect 34pt bottom safe area",
            rail.origin.y + rail.size.y
        );
        let body = snap.bounds("adaptive-body").expect("adaptive body");
        assert!((body.size.y - (678.0 - 17.3 - 34.0)).abs() < 1.0);
    }

    #[test]
    fn adaptive_accessory_shell_uses_bottom_bar_on_standard_phone() {
        let mut cx = TestAppContext::new(393.0, 852.0);
        let view = cx.app.new_entity(|_| AdaptiveShellHarness {
            dm: DisplayMetrics {
                safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
                corner_safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
                occlusion_rects: vec![ReservedRegion::new(0.0, 0.0, 393.0, 59.0)],
                division_rects: vec![],
            },
        });
        let snap = cx.render_view(&view).expect("render adaptive shell phone");
        assert!(snap.bounds("adaptive-toolbar-rail").is_none());
        let bar = snap
            .bounds("adaptive-toolbar-bottom")
            .expect("bottom toolbar");
        assert!((bar.origin.y + bar.size.y - (852.0 - 34.0)).abs() < 1.0);
    }
}
