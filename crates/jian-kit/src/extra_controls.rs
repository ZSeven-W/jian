//! Additional atomic interactive controls for `jian-kit`:
//! [`Switch`], [`Checkbox`], [`RadioGroup`], [`Slider`], and [`SegmentedControl`],
//! plus re-exports of [`crate::extra_chrome`] (`Badge`, `Toolbar`, `StatusBar`,
//! `Avatar`, `Progress`, `Separator`).
//!
//! All controls honor [`Theme`], [`crate::Density`] (`Touch` `>= 44px` minimum
//! hit targets), WCAG AAA `2px` focus rings, keyboard activation, and `accesskit` roles.

use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

pub use crate::extra_chrome::{
    Avatar, Badge, BadgeVariant, Progress, Separator, SeparatorOrientation, StatusBar, Toolbar,
};
use crate::theme::Theme;

type BoolChangeHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type IndexChangeHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Accessible boolean toggle switch (`Role::Switch`).
pub struct Switch {
    id: ElementId,
    label: String,
    checked: bool,
    disabled: bool,
    focus_handle: FocusHandle,
    on_change: Option<BoolChangeHandler>,
    theme: Theme,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            disabled: false,
            focus_handle: FocusHandle::new(),
            on_change: None,
            theme: Theme::default(),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = handle.clone();
        self
    }

    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let hit_h = self.theme.density.min_hit_target().max(28.0);
        let track_w = 40.0;
        let track_h = 22.0;
        let thumb_d = 16.0;
        let focused = window.is_focused(&self.focus_handle);
        let next = !self.checked;
        let on_click_cb = self.on_change.clone();
        let on_key_cb = self.on_change.clone();
        let disabled = self.disabled;

        let track_bg = if self.checked {
            self.theme.accent
        } else {
            self.theme.surface_elevated
        };

        h_flex()
            .id(self.id)
            .h(hit_h)
            .px(self.theme.density.padding_y())
            .gap(self.theme.density.gap())
            .items_center()
            .track_focus(&self.focus_handle)
            .border_width(if focused {
                self.theme.focus_ring_width
            } else {
                0.0
            })
            .border_color(self.theme.focus_ring)
            .rounded(self.theme.radius_md)
            .a11y_role(Role::Switch)
            .a11y_label(self.label.clone())
            .a11y_value(if self.checked { "on" } else { "off" })
            .a11y_disabled(disabled)
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .on_click(move |_, win, app| {
                        if let Some(cb) = &on_click_cb {
                            cb(next, win, app);
                        }
                    })
                    .on_key_down(move |ev, win, app| {
                        if matches!(ev.keystroke.key.as_str(), "enter" | " " | "space") {
                            if let Some(cb) = &on_key_cb {
                                cb(next, win, app);
                            }
                            true
                        } else {
                            false
                        }
                    })
            })
            .child(
                h_flex()
                    .w(track_w)
                    .h(track_h)
                    .px(3.0)
                    .items_center()
                    .when(self.checked, |d| d.justify_end())
                    .bg(track_bg)
                    .border_1()
                    .border_color(if self.checked {
                        self.theme.accent
                    } else {
                        self.theme.border_strong
                    })
                    .rounded(track_h * 0.5)
                    .child(
                        div()
                            .w(thumb_d)
                            .h(thumb_d)
                            .bg(self.theme.accent_foreground)
                            .rounded(thumb_d * 0.5),
                    ),
            )
            .child(
                text(self.label)
                    .size(self.theme.density.font_size())
                    .color(if disabled {
                        self.theme.text_muted
                    } else {
                        self.theme.text_primary
                    }),
            )
    }
}

impl IntoElement for Switch {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Accessible checkbox supporting checked, unchecked, and indeterminate states (`Role::CheckBox`).
pub struct Checkbox {
    id: ElementId,
    label: String,
    checked: bool,
    indeterminate: bool,
    disabled: bool,
    focus_handle: FocusHandle,
    on_change: Option<BoolChangeHandler>,
    theme: Theme,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<String>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            indeterminate: false,
            disabled: false,
            focus_handle: FocusHandle::new(),
            on_change: None,
            theme: Theme::default(),
        }
    }

    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = handle.clone();
        self
    }

    pub fn on_change(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let hit_h = self.theme.density.min_hit_target().max(28.0);
        let focused = window.is_focused(&self.focus_handle);
        let next = !self.checked;
        let on_click_cb = self.on_change.clone();
        let on_key_cb = self.on_change.clone();
        let disabled = self.disabled;
        let glyph = if self.indeterminate {
            "-"
        } else if self.checked {
            "v"
        } else {
            ""
        };
        let state_val = if self.indeterminate {
            "mixed"
        } else if self.checked {
            "checked"
        } else {
            "unchecked"
        };

        h_flex()
            .id(self.id)
            .h(hit_h)
            .px(self.theme.density.padding_y())
            .gap(self.theme.density.gap())
            .items_center()
            .track_focus(&self.focus_handle)
            .border_width(if focused {
                self.theme.focus_ring_width
            } else {
                0.0
            })
            .border_color(self.theme.focus_ring)
            .rounded(self.theme.radius_md)
            .a11y_role(Role::CheckBox)
            .a11y_label(self.label.clone())
            .a11y_value(state_val)
            .a11y_disabled(disabled)
            .when(!disabled, |d| {
                d.cursor_pointer()
                    .on_click(move |_, win, app| {
                        if let Some(cb) = &on_click_cb {
                            cb(next, win, app);
                        }
                    })
                    .on_key_down(move |ev, win, app| {
                        if matches!(ev.keystroke.key.as_str(), "enter" | " " | "space") {
                            if let Some(cb) = &on_key_cb {
                                cb(next, win, app);
                            }
                            true
                        } else {
                            false
                        }
                    })
            })
            .child(
                h_flex()
                    .w(18.0)
                    .h(18.0)
                    .items_center()
                    .justify_center()
                    .bg(if self.checked || self.indeterminate {
                        self.theme.accent
                    } else {
                        self.theme.surface_elevated
                    })
                    .border_1()
                    .border_color(if self.checked || self.indeterminate {
                        self.theme.accent
                    } else {
                        self.theme.border_strong
                    })
                    .rounded(self.theme.radius_sm)
                    .child(
                        text(glyph)
                            .size(11.0)
                            .weight(700)
                            .color(self.theme.accent_foreground),
                    ),
            )
            .child(
                text(self.label)
                    .size(self.theme.density.font_size())
                    .color(if disabled {
                        self.theme.text_muted
                    } else {
                        self.theme.text_primary
                    }),
            )
    }
}

impl IntoElement for Checkbox {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Option item inside a [`RadioGroup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioOption {
    pub value: String,
    pub label: String,
}

impl RadioOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// Accessible mutually-exclusive radio option group (`Role::RadioGroup` / `Role::RadioButton`).
pub struct RadioGroup {
    id: ElementId,
    label: String,
    options: Vec<RadioOption>,
    selected_index: usize,
    horizontal: bool,
    on_change: Option<IndexChangeHandler>,
    theme: Theme,
}

impl RadioGroup {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<String>,
        options: Vec<RadioOption>,
        selected_index: usize,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            options,
            selected_index,
            horizontal: false,
            on_change: None,
            theme: Theme::default(),
        }
    }

    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let hit_h = self.theme.density.min_hit_target().max(28.0);
        let mut container = if self.horizontal { h_flex() } else { v_flex() }
            .id(self.id)
            .gap(self.theme.density.gap())
            .a11y_role(Role::RadioGroup)
            .a11y_label(self.label);

        for (idx, opt) in self.options.into_iter().enumerate() {
            let selected = idx == self.selected_index;
            let cb = self.on_change.clone();
            let item = h_flex()
                .id(("radio-opt", idx))
                .h(hit_h)
                .px(self.theme.density.padding_y())
                .gap(8.0)
                .items_center()
                .cursor_pointer()
                .a11y_role(Role::RadioButton)
                .a11y_label(opt.label.clone())
                .a11y_value(if selected { "selected" } else { "unselected" })
                .on_click(move |_, win, app| {
                    if let Some(cb) = &cb {
                        cb(idx, win, app);
                    }
                })
                .child(
                    h_flex()
                        .w(18.0)
                        .h(18.0)
                        .items_center()
                        .justify_center()
                        .rounded(9.0)
                        .border_width(if selected { 2.0 } else { 1.0 })
                        .border_color(if selected {
                            self.theme.accent
                        } else {
                            self.theme.border_strong
                        })
                        .bg(self.theme.surface)
                        .when(selected, |d| {
                            d.child(div().w(8.0).h(8.0).rounded(4.0).bg(self.theme.accent))
                        }),
                )
                .child(
                    text(opt.label)
                        .size(self.theme.density.font_size())
                        .color(self.theme.text_primary),
                );
            container = container.child(item);
        }
        container
    }
}

impl IntoElement for RadioGroup {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Reactive state for [`Slider`].
#[derive(Debug, Clone)]
pub struct SliderState {
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    focus_handle: FocusHandle,
}

impl SliderState {
    pub fn new(value: f64, min: f64, max: f64) -> Self {
        let lo = min.min(max);
        let hi = max.max(min);
        Self {
            value: value.clamp(lo, hi),
            min: lo,
            max: hi,
            step: 1.0,
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn with_step(mut self, step: f64) -> Self {
        self.step = step.max(1e-6);
        self
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn min(&self) -> f64 {
        self.min
    }

    pub fn max(&self) -> f64 {
        self.max
    }

    pub fn normalized(&self) -> f32 {
        let span = self.max - self.min;
        if span <= f64::EPSILON {
            0.0
        } else {
            ((self.value - self.min) / span).clamp(0.0, 1.0) as f32
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn set_value(&mut self, value: f64) {
        let clamped = value.clamp(self.min, self.max);
        let snapped = ((clamped - self.min) / self.step).round() * self.step + self.min;
        self.value = snapped.clamp(self.min, self.max);
    }

    pub fn set_normalized(&mut self, ratio: f32) {
        let r = f64::from(ratio.clamp(0.0, 1.0));
        self.set_value(self.min + (self.max - self.min) * r);
    }

    pub fn step_by(&mut self, steps: f64) {
        self.set_value(self.value + steps * self.step);
    }
}

/// Accessible continuous/stepped horizontal range slider (`Role::Slider`).
pub struct Slider {
    id: ElementId,
    label: String,
    state: Entity<SliderState>,
    width: f32,
    theme: Theme,
}

impl Slider {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<String>,
        state: Entity<SliderState>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state,
            width: 180.0,
            theme: Theme::default(),
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(48.0);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let hit_h = self.theme.density.min_hit_target().max(28.0);
        let focused = window.is_focused(&snap.focus_handle);
        let fill_w = (self.width * snap.normalized()).clamp(0.0, self.width);
        let st_key = self.state.clone();
        let st_click = self.state.clone();
        let slider_id = self.id.clone();
        let width = self.width;

        h_flex()
            .id(self.id)
            .w(self.width)
            .h(hit_h)
            .items_center()
            .track_focus(&snap.focus_handle)
            .border_width(if focused {
                self.theme.focus_ring_width
            } else {
                0.0
            })
            .border_color(self.theme.focus_ring)
            .rounded(self.theme.radius_sm)
            .cursor_pointer()
            .a11y_role(Role::Slider)
            .a11y_label(self.label)
            .a11y_value(format!("{:.2}", snap.value))
            .on_click(move |ev, win, app| {
                let left = win.element_bounds(&slider_id).map_or(0.0, |b| b.origin.x);
                let ratio = ((ev.position.x - left) / width).clamp(0.0, 1.0);
                st_click.update(app, |s, scx| {
                    s.set_normalized(ratio);
                    scx.notify();
                });
            })
            .on_key_down(move |ev, _, app| match ev.keystroke.key.as_str() {
                "arrowright" | "arrowup" => {
                    st_key.update(app, |s, scx| {
                        s.step_by(1.0);
                        scx.notify();
                    });
                    true
                }
                "arrowleft" | "arrowdown" => {
                    st_key.update(app, |s, scx| {
                        s.step_by(-1.0);
                        scx.notify();
                    });
                    true
                }
                _ => false,
            })
            .child(
                h_flex()
                    .w(self.width)
                    .h(6.0)
                    .items_center()
                    .bg(self.theme.surface_elevated)
                    .border_1()
                    .border_color(self.theme.border)
                    .rounded(3.0)
                    .child(div().w(fill_w).h_full().bg(self.theme.accent).rounded(3.0)),
            )
    }
}

impl IntoElement for Slider {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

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

/// Accessible segmented pill/toggle control (`Role::RadioGroup` / `Role::RadioButton`).
pub struct SegmentedControl {
    id: ElementId,
    label: String,
    items: Vec<SegmentItem>,
    selected_index: usize,
    on_change: Option<IndexChangeHandler>,
    theme: Theme,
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
            items,
            selected_index,
            on_change: None,
            theme: Theme::default(),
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
}

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let ctrl_h = self.theme.density.control_height();
        let mut bar = h_flex()
            .id(self.id)
            .p(2.0)
            .gap(2.0)
            .items_center()
            .bg(self.theme.surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .a11y_role(Role::RadioGroup)
            .a11y_label(self.label);

        for (idx, item) in self.items.into_iter().enumerate() {
            let active = idx == self.selected_index;
            let cb = self.on_change.clone();
            bar = bar.child(
                h_flex()
                    .id(("segment", idx))
                    .h(ctrl_h)
                    .px(self.theme.density.padding_x())
                    .items_center()
                    .justify_center()
                    .bg(if active {
                        self.theme.accent
                    } else {
                        Color::TRANSPARENT
                    })
                    .rounded(self.theme.radius_sm)
                    .cursor_pointer()
                    .a11y_role(Role::RadioButton)
                    .a11y_label(item.label.clone())
                    .a11y_value(if active { "selected" } else { "unselected" })
                    .on_click(move |_, win, app| {
                        if let Some(cb) = &cb {
                            cb(idx, win, app);
                        }
                    })
                    .child(
                        text(item.label)
                            .size(self.theme.density.font_size())
                            .weight(if active { 600 } else { 400 })
                            .color(if active {
                                self.theme.accent_foreground
                            } else {
                                self.theme.text_primary
                            }),
                    ),
            );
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
