//! Controlled single-select segments with optional leading icons and keyboard focus.
use crate::Theme;
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use std::rc::Rc;

type Change = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Option inside a [`SegmentedControl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentItem {
    pub id: String,
    pub label: String,
}

impl SegmentItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// A single-choice group. Pass the selected index back to the control after
/// each change. Item IDs must be unique in the group. Each hit target is
/// addressed by `<group id>:<item id>` even after reordering or translation.
pub struct SegmentedControl {
    id: ElementId,
    label: String,
    items: Vec<(SegmentItem, Option<&'static str>)>,
    selected_index: usize,
    on_change: Option<Change>,
    theme: Theme,
    focus: Option<FocusHandle>,
    min_width: f32,
    inset: f32,
    gap: f32,
    disabled: bool,
}

impl SegmentedControl {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<String>,
        items: Vec<SegmentItem>,
        selected_index: usize,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().map(|item| (item, None)).collect(),
            selected_index,
            on_change: None,
            theme: Theme::default(),
            focus: None,
            min_width: 0.,
            inset: 2.,
            gap: 2.,
            disabled: false,
        }
    }

    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Add a 24×24 SVG stroke path beside this item's text. The label remains
    /// available to assistive technologies.
    pub fn icon(mut self, id: &str, path: &'static str) -> Self {
        if let Some((_, glyph)) = self.items.iter_mut().find(|(item, _)| item.id == id) {
            *glyph = Some(path);
        }
        self
    }

    /// Minimum segment width. Longer translations may expand an item.
    pub fn min_item_width(mut self, width: f32) -> Self {
        self.min_width = width.max(0.);
        self
    }

    /// Outer inset and space between adjacent hit targets in logical pixels.
    pub fn spacing(mut self, inset: f32, gap: f32) -> Self {
        self.inset = inset.max(0.);
        self.gap = gap.max(0.);
        self
    }

    /// Use one persistent focus stop for the group. Arrow keys wrap, Home
    /// and End select the first and last options.
    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let theme = self.theme;
        let density = theme.density;
        let selected = self.selected_index;
        let count = self.items.len();
        let disabled = self.disabled || self.on_change.is_none() || count == 0;
        let mut bar = h_flex()
            .id(self.id.clone())
            .p(self.inset)
            .gap(self.gap)
            .items_center()
            .bg(theme.surface_elevated)
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_md)
            .a11y_role(Role::RadioGroup)
            .a11y_label(self.label)
            .a11y_disabled(disabled)
            .when(self.disabled, |d| d.opacity(0.6));

        if let (false, Some(handle), Some(change)) = (disabled, &self.focus, self.on_change.clone())
        {
            bar = bar
                .track_focus(handle)
                .focus_style(|s| s.border_color(theme.focus_ring))
                .on_key_down(move |event, win, app| {
                    if !event.keystroke.modifiers.is_empty() {
                        return false;
                    }
                    let next = match event.keystroke.key.as_str() {
                        "arrowleft" | "arrowup" => {
                            if selected == 0 || selected >= count {
                                count - 1
                            } else {
                                selected - 1
                            }
                        }
                        "arrowright" | "arrowdown" => {
                            if selected >= count - 1 {
                                0
                            } else {
                                selected + 1
                            }
                        }
                        "home" => 0,
                        "end" => count - 1,
                        _ => return false,
                    };
                    if next != selected {
                        change(next, win, app);
                    }
                    true
                });
        }

        for (idx, (item, glyph)) in self.items.into_iter().enumerate() {
            let active = idx == selected;
            let ink = if active {
                theme.accent_foreground
            } else {
                theme.text_primary
            };
            let mut cell = h_flex()
                .id(format!("{}:{}", self.id, item.id))
                .h(density.control_height())
                .min_w(self.min_width.max(density.min_hit_target()))
                .flex_shrink_0()
                .px(density.padding_x())
                .gap((density.font_size() * 0.42).round())
                .items_center()
                .justify_center()
                .rounded(theme.radius_sm)
                .when(active, |d| d.bg(theme.accent))
                .a11y_role(Role::RadioButton)
                .a11y_label(item.label.clone())
                .a11y_value(if active { "selected" } else { "unselected" })
                .a11y_disabled(disabled)
                .when_some(glyph, |d, path| {
                    d.child(icon(path).size(density.font_size() + 2.).color(ink))
                })
                .child(
                    text(item.label)
                        .measured()
                        .size(density.font_size())
                        .weight(550)
                        .color(ink),
                );
            if let (false, Some(change)) = (disabled, self.on_change.clone()) {
                let focus = self.focus.clone();
                cell = cell
                    .cursor_pointer()
                    .when(!active, |d| d.hover(|s| s.bg(theme.surface_hover)))
                    .active(|s| s.opacity(0.84))
                    .on_click(move |_, win, app| {
                        if let Some(handle) = &focus {
                            win.focus(handle);
                        }
                        if !active {
                            change(idx, win, app);
                        }
                    });
            }
            bar = bar.child(cell);
        }
        bar
    }
}

impl IntoElement for SegmentedControl {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
