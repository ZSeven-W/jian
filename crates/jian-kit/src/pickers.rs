//! Components 6, 7 & 8: [`ColorPicker`], [`Select`], and [`Combobox`].

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::error::{KitError, KitResult};
use crate::theme::Theme;

/// Reactive HSV + Alpha + Swatches state for [`ColorPicker`] (Component 6).
#[derive(Debug, Clone)]
pub struct ColorPickerState {
    /// Hue in degrees `[0.0, 360.0)`.
    pub hue: f32,
    /// Saturation in `[0.0, 1.0]`.
    pub saturation: f32,
    /// Value / brightness in `[0.0, 1.0]`.
    pub value: f32,
    /// Alpha opacity in `[0.0, 1.0]`.
    pub alpha: f32,
    pub swatches: Vec<Color>,
    focus_handle: FocusHandle,
}

impl ColorPickerState {
    pub fn from_color(color: Color) -> Self {
        let (h, s, v) = rgb_to_hsv(color.r, color.g, color.b);
        Self {
            hue: h,
            saturation: s,
            value: v,
            alpha: color.a.clamp(0.0, 1.0),
            swatches: vec![
                Color::rgb_u8(56, 128, 246),
                Color::rgb_u8(38, 178, 108),
                Color::rgb_u8(232, 168, 42),
                Color::rgb_u8(216, 62, 62),
                Color::rgb_u8(152, 92, 246),
                Color::rgb_u8(242, 245, 250),
            ],
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn with_swatches(mut self, swatches: Vec<Color>) -> Self {
        self.swatches = swatches;
        self
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn set_hsva(&mut self, h: f32, s: f32, v: f32, a: f32) {
        self.hue = h.rem_euclid(360.0);
        self.saturation = s.clamp(0.0, 1.0);
        self.value = v.clamp(0.0, 1.0);
        self.alpha = a.clamp(0.0, 1.0);
    }

    pub fn set_color(&mut self, color: Color) {
        let (h, s, v) = rgb_to_hsv(color.r, color.g, color.b);
        self.set_hsva(h, s, v, color.a);
    }

    /// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` into HSVA.
    pub fn set_hex(&mut self, hex: &str) -> KitResult<()> {
        let trimmed = hex.trim();
        let digits = trimmed
            .strip_prefix('#')
            .ok_or_else(|| KitError::InvalidHexColor {
                input: hex.to_string(),
                reason: "missing `#` prefix",
            })?;
        let parse_byte = |s: &str| {
            u8::from_str_radix(s, 16).map_err(|_| KitError::InvalidHexColor {
                input: hex.to_string(),
                reason: "non-hex digit",
            })
        };
        let (r, g, b, a) = match digits.len() {
            3 | 4 => {
                let expand = |i: usize| -> KitResult<u8> {
                    let v = parse_byte(&digits[i..=i])?;
                    Ok(v * 17)
                };
                let a = if digits.len() == 4 { expand(3)? } else { 255 };
                (expand(0)?, expand(1)?, expand(2)?, a)
            }
            6 | 8 => {
                let a = if digits.len() == 8 {
                    parse_byte(&digits[6..8])?
                } else {
                    255
                };
                (
                    parse_byte(&digits[0..2])?,
                    parse_byte(&digits[2..4])?,
                    parse_byte(&digits[4..6])?,
                    a,
                )
            }
            _ => {
                return Err(KitError::InvalidHexColor {
                    input: hex.to_string(),
                    reason: "expected 3, 4, 6, or 8 hex digits",
                });
            }
        };
        self.set_color(Color::rgba_u8(r, g, b, f32::from(a) / 255.0));
        Ok(())
    }

    pub fn to_color(&self) -> Color {
        let (r, g, b) = hsv_to_rgb(self.hue, self.saturation, self.value);
        Color {
            r,
            g,
            b,
            a: self.alpha,
        }
    }

    pub fn to_hex(&self) -> String {
        let c = self.to_color();
        let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 255 {
            format!("#{r:02X}{g:02X}{b:02X}")
        } else {
            format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
        }
    }
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let c = v * s;
    let hh = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hh % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if hh < 1.0 {
        (c, x, 0.0)
    } else if hh < 2.0 {
        (x, c, 0.0)
    } else if hh < 3.0 {
        (0.0, c, x)
    } else if hh < 4.0 {
        (0.0, x, c)
    } else if hh < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = v - c;
    (r1 + m, g1 + m, b1 + m)
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { delta / max };
    (h.rem_euclid(360.0), s, max)
}

/// Component 6: HSV/RGB/Hex + Alpha color picker with clickable swatches.
pub struct ColorPicker {
    id: ElementId,
    state: Entity<ColorPickerState>,
    theme: Theme,
}

impl ColorPicker {
    pub fn new(id: impl Into<ElementId>, state: Entity<ColorPickerState>) -> Self {
        Self {
            id: id.into(),
            state,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for ColorPicker {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let current = snap.to_color();
        let hex = snap.to_hex();
        let swatch_size = self.theme.density.min_hit_target().clamp(24.0, 32.0);

        let mut swatch_row = h_flex().gap(6.0).flex_wrap();
        for (idx, swatch_color) in snap.swatches.iter().copied().enumerate() {
            let st = self.state.clone();
            swatch_row = swatch_row.child(
                div()
                    .id(("color-swatch", idx))
                    .size(swatch_size)
                    .rounded(self.theme.radius_sm)
                    .bg(swatch_color)
                    .border_1()
                    .border_color(self.theme.border)
                    .cursor_pointer()
                    .a11y_role(Role::Button)
                    .a11y_label(format!("Color Swatch {idx}"))
                    .on_click(move |_, _, app| {
                        st.update(app, |s, scx| {
                            s.set_color(swatch_color);
                            scx.notify();
                        });
                    }),
            );
        }

        v_flex()
            .id(self.id)
            .w(220.0)
            .p(self.theme.density.padding_y())
            .gap(self.theme.density.gap())
            .bg(self.theme.surface_elevated)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .track_focus(snap.focus_handle())
            .a11y_role(Role::ColorWell)
            .a11y_label("Color Picker")
            .a11y_value(hex.clone())
            .child(
                h_flex()
                    .gap(8.0)
                    .items_center()
                    .child(
                        div()
                            .size(28.0)
                            .rounded(self.theme.radius_sm)
                            .bg(current)
                            .border_1()
                            .border_color(self.theme.border_strong),
                    )
                    .child(
                        text(hex)
                            .color(self.theme.text_primary)
                            .size(self.theme.density.font_size()),
                    )
                    .child(
                        text(format!("A:{:.0}%", snap.alpha * 100.0))
                            .color(self.theme.text_secondary)
                            .size(self.theme.density.font_size() - 1.0),
                    ),
            )
            .child(swatch_row)
    }
}

impl IntoElement for ColorPicker {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Option entry shared by [`Select`] (Component 7) and [`Combobox`] (Component 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// Reactive state for [`Select`] (Component 7) and [`Combobox`] (Component 8).
#[derive(Debug, Clone)]
pub struct SelectState {
    options: Vec<SelectOption>,
    selected_index: Option<usize>,
    highlighted_index: usize,
    open: bool,
    query: String,
    focus_handle: FocusHandle,
}

impl SelectState {
    pub fn new(options: Vec<SelectOption>) -> Self {
        Self {
            selected_index: if options.is_empty() { None } else { Some(0) },
            options,
            highlighted_index: 0,
            open: false,
            query: String::new(),
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn options(&self) -> &[SelectOption] {
        &self.options
    }

    pub fn selected(&self) -> Option<&SelectOption> {
        self.selected_index.and_then(|i| self.options.get(i))
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.highlighted_index = 0;
    }

    /// Return `(original_index, &SelectOption)` matching the current case-insensitive query.
    pub fn filtered_options(&self) -> Vec<(usize, &SelectOption)> {
        let needle = self.query.trim().to_ascii_lowercase();
        self.options
            .iter()
            .enumerate()
            .filter(|(_, opt)| {
                needle.is_empty()
                    || opt.label.to_ascii_lowercase().contains(&needle)
                    || opt.value.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn select_index(&mut self, index: usize) -> KitResult<()> {
        if index >= self.options.len() {
            return Err(KitError::IndexOutOfBounds {
                index,
                len: self.options.len(),
            });
        }
        self.selected_index = Some(index);
        self.open = false;
        Ok(())
    }

    pub fn highlight_next(&mut self) {
        let count = self.filtered_options().len();
        if count > 0 {
            self.highlighted_index = (self.highlighted_index + 1) % count;
        }
    }

    pub fn highlight_prev(&mut self) {
        let count = self.filtered_options().len();
        if count > 0 {
            self.highlighted_index = if self.highlighted_index == 0 {
                count - 1
            } else {
                self.highlighted_index - 1
            };
        }
    }

    pub fn commit_highlighted(&mut self) -> bool {
        let filtered = self.filtered_options();
        if let Some((orig_idx, _)) = filtered.get(self.highlighted_index).copied() {
            self.selected_index = Some(orig_idx);
            self.open = false;
            true
        } else {
            false
        }
    }
}

/// Component 7: Dropdown select with Portal menu and keyboard navigation.
pub struct Select {
    id: ElementId,
    state: Entity<SelectState>,
    placeholder: String,
    menu_bounds: Option<Rect>,
    theme: Theme,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, state: Entity<SelectState>) -> Self {
        Self {
            id: id.into(),
            state,
            placeholder: "Select...".to_string(),
            menu_bounds: None,
            theme: Theme::default(),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn menu_bounds(mut self, bounds: Rect) -> Self {
        self.menu_bounds = Some(bounds);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Select {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        render_select_or_combobox(
            self.id,
            self.state,
            self.placeholder,
            self.menu_bounds,
            self.theme,
            false,
            cx,
        )
    }
}

impl IntoElement for Select {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Component 8: Searchable Combobox with live filtering, Portal dropdown, and keyboard nav.
pub struct Combobox {
    id: ElementId,
    state: Entity<SelectState>,
    placeholder: String,
    menu_bounds: Option<Rect>,
    theme: Theme,
}

impl Combobox {
    pub fn new(id: impl Into<ElementId>, state: Entity<SelectState>) -> Self {
        Self {
            id: id.into(),
            state,
            placeholder: "Search...".to_string(),
            menu_bounds: None,
            theme: Theme::default(),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn menu_bounds(mut self, bounds: Rect) -> Self {
        self.menu_bounds = Some(bounds);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Combobox {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        render_select_or_combobox(
            self.id,
            self.state,
            self.placeholder,
            self.menu_bounds,
            self.theme,
            true,
            cx,
        )
    }
}

impl IntoElement for Combobox {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

fn render_select_or_combobox(
    id: ElementId,
    state: Entity<SelectState>,
    placeholder: String,
    menu_bounds: Option<Rect>,
    theme: Theme,
    searchable: bool,
    cx: &App,
) -> Div {
    let snap = state.read(cx).clone();
    let label_text = if searchable && snap.open && !snap.query.is_empty() {
        snap.query.clone()
    } else if let Some(sel) = snap.selected() {
        sel.label.clone()
    } else {
        placeholder
    };
    let h = theme.density.control_height();
    let row_h = theme.density.row_height();
    let ring = theme.focus_ring;
    let ring_w = theme.focus_ring_width;
    let handle = snap.focus_handle().clone();

    let st_click = state.clone();
    let focus_click = handle.clone();
    let st_key = state.clone();

    let mut root = h_flex()
        .id(id)
        .w_full()
        .h(h)
        .px(theme.density.padding_x())
        .items_center()
        .justify_between()
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_md)
        .cursor_pointer()
        .track_focus(&handle)
        .key_context(if searchable { "Combobox" } else { "Select" })
        .a11y_role(Role::ComboBox)
        .a11y_value(label_text.clone())
        .focus_style(move |s| s.border_color(ring).border_width(ring_w))
        .on_click(move |_, win, app| {
            win.focus(&focus_click);
            st_click.update(app, |s, scx| {
                s.toggle();
                scx.notify();
            });
        })
        .on_key_down(move |ev, _, app| {
            st_key.update(app, |s, scx| match ev.keystroke.key.as_str() {
                "arrowdown" => {
                    s.open = true;
                    s.highlight_next();
                    scx.notify();
                    true
                }
                "arrowup" => {
                    s.open = true;
                    s.highlight_prev();
                    scx.notify();
                    true
                }
                "enter" => {
                    let changed = if s.open {
                        s.commit_highlighted()
                    } else {
                        s.open = true;
                        true
                    };
                    if changed {
                        scx.notify();
                    }
                    changed
                }
                "escape" if s.open => {
                    s.open = false;
                    scx.notify();
                    true
                }
                "backspace" if searchable && s.open => {
                    let mut q = s.query.clone();
                    q.pop();
                    s.set_query(q);
                    scx.notify();
                    true
                }
                _ if searchable
                    && !ev
                        .keystroke
                        .modifiers
                        .intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT)
                    && ev.raw_key.chars().count() == 1 =>
                {
                    s.open = true;
                    let mut q = s.query.clone();
                    q.push_str(&ev.raw_key);
                    s.set_query(q);
                    scx.notify();
                    true
                }
                _ => false,
            })
        })
        .child(
            text(label_text)
                .color(theme.text_primary)
                .size(theme.density.font_size()),
        )
        .child(
            text(if snap.open { "▲" } else { "▼" })
                .color(theme.text_muted)
                .size(theme.density.font_size() - 2.0),
        );

    if snap.open {
        let filtered: Vec<(usize, SelectOption)> = snap
            .filtered_options()
            .into_iter()
            .map(|(i, o)| (i, o.clone()))
            .collect();
        let list_h = (filtered.len().max(1) as f32) * row_h + 8.0;
        let bounds = menu_bounds.unwrap_or_else(|| Rect::xywh(0.0, h + 4.0, 220.0, list_h));
        let mut menu = v_flex()
            .id("select-portal-menu")
            .w(bounds.size.x)
            .p(4.0)
            .bg(theme.surface_elevated)
            .border_1()
            .border_color(theme.border_strong)
            .rounded(theme.radius_md)
            .shadow_md()
            .block_mouse()
            .a11y_role(Role::ListBox);

        for (filtered_pos, (orig_idx, opt)) in filtered.into_iter().enumerate() {
            let is_highlighted = filtered_pos == snap.highlighted_index;
            let is_selected = snap.selected_index == Some(orig_idx);
            let st_opt = state.clone();
            menu = menu.child(
                h_flex()
                    .id(("select-opt", orig_idx))
                    .w_full()
                    .h(row_h)
                    .px(8.0)
                    .items_center()
                    .justify_between()
                    .rounded(theme.radius_sm)
                    .cursor_pointer()
                    .a11y_role(Role::ListBoxOption)
                    .a11y_label(opt.label.clone())
                    .when(is_highlighted, |d| d.bg(theme.surface_hover))
                    .on_click(move |_, _, app| {
                        st_opt.update(app, |s, scx| {
                            let _ = s.select_index(orig_idx);
                            scx.notify();
                        });
                    })
                    .child(
                        text(opt.label)
                            .color(theme.text_primary)
                            .size(theme.density.font_size()),
                    )
                    .when(is_selected, |d| {
                        d.child(
                            text("✓")
                                .color(theme.accent)
                                .size(theme.density.font_size()),
                        )
                    }),
            );
        }

        root = root.child(deferred(menu).with_priority(52).with_bounds(bounds));
    }

    root
}
