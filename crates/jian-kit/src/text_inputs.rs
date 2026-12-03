//! Components 3, 4 & 5: [`Input`], [`TextArea`], and [`ScrubInput`].

use jian_core::render::{
    byte_to_utf16_offset, normalize_utf16_offset, utf16_len, utf16_to_byte_offset,
};
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{LayoutId, Painter};
use jian_widgets::{TextBaselineRequest, TextLayout};

use crate::error::{KitError, KitResult};
use crate::theme::Theme;

/// Internal single-line text element with pixel-accurate blinking caret driven by
/// `jian_ui::caret_blink_visible()` and `Painter::measure_text_family_styled`.
struct InputTextElement {
    text: String,
    placeholder: String,
    caret_byte: Option<usize>,
    font_size: f32,
    color: Color,
    placeholder_color: Color,
    caret_color: Color,
}

impl InputTextElement {
    fn new(
        text: impl Into<String>,
        placeholder: impl Into<String>,
        caret_byte: Option<usize>,
        font_size: f32,
        color: Color,
        placeholder_color: Color,
        caret_color: Color,
    ) -> Self {
        Self {
            text: text.into(),
            placeholder: placeholder.into(),
            caret_byte,
            font_size: font_size.max(1.0),
            color,
            placeholder_color,
            caret_color,
        }
    }
}

impl Element for InputTextElement {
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
        let h = (self.font_size * 1.25).ceil().max(15.0);
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Length(h),
            },
            min_size: taffy::Size {
                width: taffy::Dimension::Length(4.0),
                height: taffy::Dimension::Auto,
            },
            flex_grow: 1.0,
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
        window: &mut Window,
        _cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let preedit = self.caret_byte.and_then(|_| {
            window
                .ime_preedit()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });

        if let (Some(raw_caret), Some(pre)) = (self.caret_byte, preedit) {
            let mut safe_caret = raw_caret.min(self.text.len());
            while safe_caret > 0 && !self.text.is_char_boundary(safe_caret) {
                safe_caret -= 1;
            }
            let prefix = &self.text[..safe_caret];
            let suffix = &self.text[safe_caret..];
            let baseline_sample = if prefix.is_empty() {
                pre.as_str()
            } else {
                prefix
            };
            let baseline = painter.text_first_baseline(&TextBaselineRequest {
                text: baseline_sample,
                font_family: "sans-serif",
                font_size: self.font_size,
                font_weight: 400,
                italic: false,
                line_height: 0.0,
            });
            let prefix_w = if prefix.is_empty() {
                0.0
            } else {
                painter.measure_text_family_styled(prefix, self.font_size, "sans-serif", 400, false)
            };
            let pre_w =
                painter.measure_text_family_styled(&pre, self.font_size, "sans-serif", 400, false);
            let caret_w = (self.font_size * 0.14).clamp(1.8, 2.5);
            let caret_top =
                (bounds.origin.y + baseline - self.font_size * 0.88).max(bounds.origin.y);
            let caret_bottom = (bounds.origin.y + baseline + self.font_size * 0.24)
                .min(bounds.origin.y + bounds.size.y);
            let caret_h = (caret_bottom - caret_top).clamp(
                (self.font_size * 1.05).round().min(bounds.size.y),
                bounds.size.y,
            );
            let text_y = bounds.origin.y
                + if painter.text_origin_is_baseline() {
                    baseline
                } else {
                    0.0
                };

            if !prefix.is_empty() {
                let layout = TextLayout::single_run(
                    prefix,
                    "sans-serif",
                    self.font_size,
                    self.color.to_jian(),
                    Point2D::ZERO,
                )
                .with_font_weight(400);
                painter.draw_text(&layout, Point2D::new(bounds.origin.x, text_y));
            }

            let pre_x = bounds.origin.x + prefix_w;
            painter.fill_round_rect(
                Rect::xywh(pre_x, caret_top, pre_w, caret_h),
                3.0,
                Color::rgba_u8(20, 86, 240, 0.08),
            );
            let pre_layout = TextLayout::single_run(
                &pre,
                "sans-serif",
                self.font_size,
                self.color.to_jian(),
                Point2D::ZERO,
            )
            .with_font_weight(400);
            painter.draw_text(&pre_layout, Point2D::new(pre_x, text_y));
            painter.fill_rect(
                Rect::xywh(pre_x, (caret_bottom - 1.5).max(caret_top), pre_w, 1.5),
                self.caret_color,
            );

            if !suffix.is_empty() {
                let suffix_layout = TextLayout::single_run(
                    suffix,
                    "sans-serif",
                    self.font_size,
                    self.color.to_jian(),
                    Point2D::ZERO,
                )
                .with_font_weight(400);
                painter.draw_text(&suffix_layout, Point2D::new(pre_x + pre_w, text_y));
            }

            window.set_ime_cursor_rect(Rect::xywh(pre_x, caret_top, pre_w.max(caret_w), caret_h));
            if jian_ui::caret_blink_visible() {
                let max_x = bounds.origin.x + (bounds.size.x - caret_w).max(0.0);
                let caret_x = (pre_x + pre_w).clamp(bounds.origin.x, max_x);
                painter.fill_round_rect(
                    Rect::xywh(caret_x, caret_top, caret_w, caret_h),
                    caret_w * 0.45,
                    self.caret_color,
                );
            }
            return;
        }

        let is_empty = self.text.is_empty();
        let display_str = if is_empty {
            self.placeholder.as_str()
        } else {
            self.text.as_str()
        };
        let draw_color = if is_empty {
            self.placeholder_color
        } else {
            self.color
        };

        let baseline = painter.text_first_baseline(&TextBaselineRequest {
            text: if display_str.is_empty() {
                "Hg"
            } else {
                display_str
            },
            font_family: "sans-serif",
            font_size: self.font_size,
            font_weight: 400,
            italic: false,
            line_height: 0.0,
        });

        if !display_str.is_empty() {
            let layout = TextLayout::single_run(
                display_str,
                "sans-serif",
                self.font_size,
                draw_color.to_jian(),
                Point2D::ZERO,
            )
            .with_font_weight(400);
            let mut draw_origin = bounds.origin;
            if painter.text_origin_is_baseline() {
                draw_origin.y += baseline;
            }
            painter.draw_text(&layout, draw_origin);
        }

        if let Some(raw_caret) = self.caret_byte {
            let mut safe_caret = raw_caret.min(self.text.len());
            while safe_caret > 0 && !self.text.is_char_boundary(safe_caret) {
                safe_caret -= 1;
            }
            let prefix_w = if safe_caret == 0 {
                0.0
            } else {
                painter.measure_text_family_styled(
                    &self.text[..safe_caret],
                    self.font_size,
                    "sans-serif",
                    400,
                    false,
                )
            };
            let caret_w = (self.font_size * 0.14).clamp(1.8, 2.5);
            let caret_top =
                (bounds.origin.y + baseline - self.font_size * 0.88).max(bounds.origin.y);
            let caret_bottom = (bounds.origin.y + baseline + self.font_size * 0.24)
                .min(bounds.origin.y + bounds.size.y);
            let caret_h = (caret_bottom - caret_top).clamp(
                (self.font_size * 1.05).round().min(bounds.size.y),
                bounds.size.y,
            );
            let max_x = bounds.origin.x + (bounds.size.x - caret_w).max(0.0);
            let caret_x = (bounds.origin.x + prefix_w).clamp(bounds.origin.x, max_x);
            let caret_rect = Rect::xywh(caret_x, caret_top, caret_w, caret_h);
            window.set_ime_cursor_rect(caret_rect);
            if jian_ui::caret_blink_visible() {
                painter.fill_round_rect(caret_rect, caret_w * 0.45, self.caret_color);
            }
        }
    }
}

impl IntoElement for InputTextElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// Reactive UTF-16 editing state for [`Input`] (Component 3).
#[derive(Debug, Clone)]
pub struct InputState {
    value: String,
    placeholder: String,
    anchor_utf16: u32,
    focus_utf16: u32,
    focus_handle: FocusHandle,
}

impl InputState {
    pub fn new(initial: impl Into<String>) -> Self {
        let value = initial.into();
        let end = utf16_len(&value);
        Self {
            value,
            placeholder: String::new(),
            anchor_utf16: end,
            focus_utf16: end,
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn selection_utf16(&self) -> (u32, u32) {
        (self.anchor_utf16, self.focus_utf16)
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        let end = utf16_len(&self.value);
        self.anchor_utf16 = end;
        self.focus_utf16 = end;
    }

    pub fn set_selection_utf16(&mut self, anchor: u32, focus: u32) {
        self.anchor_utf16 = normalize_utf16_offset(&self.value, anchor);
        self.focus_utf16 = normalize_utf16_offset(&self.value, focus);
    }

    pub fn select_all(&mut self) {
        self.anchor_utf16 = 0;
        self.focus_utf16 = utf16_len(&self.value);
    }

    pub fn selected_text(&self) -> &str {
        let (lo, hi) = self.ordered_byte_selection();
        &self.value[lo..hi]
    }

    fn ordered_byte_selection(&self) -> (usize, usize) {
        let lo_u16 = self.anchor_utf16.min(self.focus_utf16);
        let hi_u16 = self.anchor_utf16.max(self.focus_utf16);
        let lo = utf16_to_byte_offset(&self.value, lo_u16);
        let hi = utf16_to_byte_offset(&self.value, hi_u16);
        (lo, hi)
    }

    /// Insert text at the current UTF-16 caret/selection (respecting surrogate pairs).
    pub fn insert_str(&mut self, text: &str) {
        let (lo, hi) = self.ordered_byte_selection();
        self.value.replace_range(lo..hi, text);
        let new_byte = lo + text.len();
        let new_u16 = byte_to_utf16_offset(&self.value, new_byte);
        self.anchor_utf16 = new_u16;
        self.focus_utf16 = new_u16;
    }

    pub fn backspace(&mut self) {
        let (lo, hi) = self.ordered_byte_selection();
        if lo != hi {
            self.value.replace_range(lo..hi, "");
            let u16_pos = byte_to_utf16_offset(&self.value, lo);
            self.anchor_utf16 = u16_pos;
            self.focus_utf16 = u16_pos;
        } else if lo > 0 {
            let prev = self.value[..lo]
                .char_indices()
                .next_back()
                .map_or(0, |(idx, _)| idx);
            self.value.replace_range(prev..lo, "");
            let u16_pos = byte_to_utf16_offset(&self.value, prev);
            self.anchor_utf16 = u16_pos;
            self.focus_utf16 = u16_pos;
        }
    }

    pub fn delete_forward(&mut self) {
        let (lo, hi) = self.ordered_byte_selection();
        if lo != hi {
            self.value.replace_range(lo..hi, "");
            let u16_pos = byte_to_utf16_offset(&self.value, lo);
            self.anchor_utf16 = u16_pos;
            self.focus_utf16 = u16_pos;
        } else if hi < self.value.len() {
            let next = self.value[hi..]
                .chars()
                .next()
                .map_or(hi, |ch| hi + ch.len_utf8());
            self.value.replace_range(hi..next, "");
        }
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        let byte_pos = utf16_to_byte_offset(&self.value, self.focus_utf16);
        let prev = self.value[..byte_pos]
            .char_indices()
            .next_back()
            .map_or(0, |(idx, _)| idx);
        let next_u16 = byte_to_utf16_offset(&self.value, prev);
        self.focus_utf16 = next_u16;
        if !extend_selection {
            self.anchor_utf16 = next_u16;
        }
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        let byte_pos = utf16_to_byte_offset(&self.value, self.focus_utf16);
        let next = self.value[byte_pos..]
            .chars()
            .next()
            .map_or(self.value.len(), |ch| byte_pos + ch.len_utf8());
        let next_u16 = byte_to_utf16_offset(&self.value, next);
        self.focus_utf16 = next_u16;
        if !extend_selection {
            self.anchor_utf16 = next_u16;
        }
    }

    pub(crate) fn handle_key_event(&mut self, key: &str, raw_key: &str, mods: Modifiers) -> bool {
        let shift = mods.contains(Modifiers::SHIFT);
        match key {
            "backspace" => {
                self.backspace();
                true
            }
            "delete" => {
                self.delete_forward();
                true
            }
            "arrowleft" => {
                self.move_left(shift);
                true
            }
            "arrowright" => {
                self.move_right(shift);
                true
            }
            "home" => {
                self.focus_utf16 = 0;
                if !shift {
                    self.anchor_utf16 = 0;
                }
                true
            }
            "end" => {
                let end = utf16_len(&self.value);
                self.focus_utf16 = end;
                if !shift {
                    self.anchor_utf16 = end;
                }
                true
            }
            "a" if mods.contains(Modifiers::META) || mods.contains(Modifiers::CONTROL) => {
                self.select_all();
                true
            }
            _ if !mods.intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT)
                && !raw_key.is_empty()
                && !raw_key.chars().all(|c| c.is_control())
                && !matches!(key, "enter" | "escape" | "tab") =>
            {
                self.insert_str(raw_key);
                true
            }
            _ => false,
        }
    }
}

/// Component 3: Single-line UTF-16 text input backed by `Entity<InputState>`.
pub struct Input {
    id: ElementId,
    state: Entity<InputState>,
    label: Option<String>,
    disabled: bool,
    theme: Theme,
}

impl Input {
    pub fn new(id: impl Into<ElementId>, state: Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            state,
            label: None,
            disabled: false,
            theme: Theme::default(),
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let handle = snap.focus_handle.clone();
        let focused = window.is_focused(&handle);
        let caret_byte = utf16_to_byte_offset(&snap.value, snap.focus_utf16);
        let ring = self.theme.focus_ring;
        let ring_w = self.theme.focus_ring_width;
        let h = self.theme.density.control_height();

        let state_for_key = self.state.clone();
        let focus_on_click = handle.clone();
        let disabled = self.disabled;

        h_flex()
            .id(self.id)
            .w_full()
            .h(h)
            .px(self.theme.density.padding_x())
            .items_center()
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .overflow_hidden()
            .track_focus(&handle)
            .key_context("TextInput")
            .a11y_role(Role::TextInput)
            .a11y_value(snap.value.clone())
            .a11y_disabled(disabled)
            .when_some(self.label, |d, l| d.a11y_label(l))
            .when(!disabled, |d| {
                d.cursor(CursorStyle::Text)
                    .focus_style(move |s| s.border_color(ring).border_width(ring_w))
                    .on_click(move |_, win, _| {
                        win.focus(&focus_on_click);
                    })
                    .on_key_down(move |ev, _, app| {
                        state_for_key.update(app, |st, scx| {
                            if st.handle_key_event(
                                &ev.keystroke.key,
                                &ev.raw_key,
                                ev.keystroke.modifiers,
                            ) {
                                scx.notify();
                                true
                            } else {
                                false
                            }
                        })
                    })
            })
            .when(disabled, |d| d.opacity(0.5).cursor(CursorStyle::NotAllowed))
            .child(InputTextElement::new(
                snap.value,
                snap.placeholder,
                if focused && !disabled {
                    Some(caret_byte)
                } else {
                    None
                },
                self.theme.density.font_size(),
                self.theme.text_primary,
                self.theme.text_muted,
                self.theme.accent,
            ))
    }
}

impl IntoElement for Input {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Reactive multi-line editing & scroll state for [`TextArea`] (Component 4).
#[derive(Debug, Clone)]
pub struct TextAreaState {
    input: InputState,
    scroll_y: f32,
    wrap_columns: usize,
}

impl TextAreaState {
    pub fn new(initial: impl Into<String>) -> Self {
        Self {
            input: InputState::new(initial),
            scroll_y: 0.0,
            wrap_columns: 60,
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.input = self.input.with_placeholder(placeholder);
        self
    }

    pub fn with_wrap_columns(mut self, cols: usize) -> Self {
        self.wrap_columns = cols.max(8);
        self
    }

    pub fn value(&self) -> &str {
        self.input.value()
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        self.input.focus_handle()
    }

    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    pub fn insert_str(&mut self, text: &str) {
        self.input.insert_str(text);
    }

    pub fn insert_newline(&mut self) {
        self.input.insert_str("\n");
    }

    pub fn backspace(&mut self) {
        self.input.backspace();
    }

    /// Compute soft-wrapped lines for deterministic layout & scrolling.
    pub fn wrapped_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.input.value().is_empty() {
            return out;
        }
        for raw_line in self.input.value().split('\n') {
            if raw_line.is_empty() {
                out.push(String::new());
                continue;
            }
            let mut buf = String::new();
            let mut count = 0usize;
            for ch in raw_line.chars() {
                buf.push(ch);
                count += 1;
                if count >= self.wrap_columns {
                    out.push(std::mem::take(&mut buf));
                    count = 0;
                }
            }
            if !buf.is_empty() {
                out.push(buf);
            }
        }
        out
    }

    fn wrapped_line_ranges(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let raw = self.input.value();
        if raw.is_empty() {
            return out;
        }
        let mut line_start = 0usize;
        for raw_line in raw.split('\n') {
            let line_end = line_start + raw_line.len();
            if raw_line.is_empty() {
                out.push((line_start, line_start));
            } else {
                let mut seg_start = line_start;
                let mut count = 0usize;
                for (rel_idx, ch) in raw_line.char_indices() {
                    if count >= self.wrap_columns {
                        let abs_idx = line_start + rel_idx;
                        out.push((seg_start, abs_idx));
                        seg_start = abs_idx;
                        count = 0;
                    }
                    count += 1;
                    let _ = ch;
                }
                out.push((seg_start, line_end));
            }
            line_start = line_end + 1;
        }
        out
    }

    pub fn scroll_by(&mut self, delta_y: f32, viewport_height: f32, line_height: f32) {
        let content_h = self.wrapped_lines().len() as f32 * line_height;
        let max_scroll = (content_h - viewport_height).max(0.0);
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
    }
}

/// Component 4: Multi-line wrapped and scrollable text area.
pub struct TextArea {
    id: ElementId,
    state: Entity<TextAreaState>,
    height: f32,
    label: Option<String>,
    theme: Theme,
}

impl TextArea {
    pub fn new(id: impl Into<ElementId>, state: Entity<TextAreaState>) -> Self {
        Self {
            id: id.into(),
            state,
            height: 120.0,
            label: None,
            theme: Theme::default(),
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(48.0);
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let handle = snap.focus_handle().clone();
        let focused = window.is_focused(&handle);
        let font_size = self.theme.density.font_size();
        let line_h = (font_size * 1.4).ceil();
        let ranges = snap.wrapped_line_ranges();
        let skip = (snap.scroll_y / line_h).floor().max(0.0) as usize;
        let visible_count = ((self.height / line_h).ceil() as usize).max(1);
        let ring = self.theme.focus_ring;
        let ring_w = self.theme.focus_ring_width;
        let caret_byte = utf16_to_byte_offset(snap.value(), snap.input.focus_utf16);

        let state_key = self.state.clone();
        let state_wheel = self.state.clone();
        let focus_click = handle.clone();
        let viewport_h = self.height;

        let mut container = v_flex()
            .id(self.id)
            .w_full()
            .h(self.height)
            .p(self.theme.density.padding_y())
            .gap(2.0)
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .overflow_hidden()
            .cursor(CursorStyle::Text)
            .track_focus(&handle)
            .key_context("TextArea")
            .a11y_role(Role::MultilineTextInput)
            .a11y_value(snap.value().to_string())
            .when_some(self.label, |d, l| d.a11y_label(l))
            .focus_style(move |s| s.border_color(ring).border_width(ring_w))
            .on_click(move |_, win, _| win.focus(&focus_click))
            .on_scroll_wheel(move |ev, _, app| {
                state_wheel.update(app, |st, scx| {
                    st.scroll_by(-ev.delta_y, viewport_h, line_h);
                    scx.notify();
                });
                true
            })
            .on_key_down(move |ev, _, app| {
                state_key.update(app, |st, scx| {
                    if ev.keystroke.key == "enter" {
                        st.insert_newline();
                        scx.notify();
                        true
                    } else if st.input.handle_key_event(
                        &ev.keystroke.key,
                        &ev.raw_key,
                        ev.keystroke.modifiers,
                    ) {
                        scx.notify();
                        true
                    } else {
                        false
                    }
                })
            });

        if ranges.is_empty() {
            container = container.child(InputTextElement::new(
                "",
                snap.input.placeholder(),
                if focused { Some(0) } else { None },
                font_size,
                self.theme.text_primary,
                self.theme.text_muted,
                self.theme.accent,
            ));
        } else {
            let full_text = snap.value();
            let mut caret_drawn = false;
            for (start, end) in ranges.into_iter().skip(skip).take(visible_count) {
                let slice = &full_text[start..end];
                let line_caret =
                    if focused && !caret_drawn && caret_byte >= start && caret_byte <= end {
                        caret_drawn = true;
                        Some(caret_byte.saturating_sub(start))
                    } else {
                        None
                    };
                container = container.child(InputTextElement::new(
                    if slice.is_empty() && line_caret.is_none() {
                        " "
                    } else {
                        slice
                    },
                    "",
                    line_caret,
                    font_size,
                    self.theme.text_primary,
                    self.theme.text_muted,
                    self.theme.accent,
                ));
            }
        }
        container
    }
}

impl IntoElement for TextArea {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Reactive numeric scrub & direct-entry state for [`ScrubInput`] (Component 5).
#[derive(Debug, Clone)]
pub struct ScrubInputState {
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    unit: String,
    precision: usize,
    scrub_anchor_x: Option<f32>,
    scrub_start_value: f64,
    focus_handle: FocusHandle,
}

impl ScrubInputState {
    pub fn new(value: f64, min: f64, max: f64) -> Self {
        let lo = min.min(max);
        let hi = min.max(max);
        Self {
            value: value.clamp(lo, hi),
            min: lo,
            max: hi,
            step: 1.0,
            unit: String::new(),
            precision: 1,
            scrub_anchor_x: None,
            scrub_start_value: value.clamp(lo, hi),
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn with_step(mut self, step: f64) -> Self {
        self.step = step.abs().max(1e-6);
        self
    }

    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    pub fn with_precision(mut self, precision: usize) -> Self {
        self.precision = precision.min(6);
        self
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn unit(&self) -> &str {
        &self.unit
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn set_value(&mut self, value: f64) {
        if value.is_finite() {
            self.value = value.clamp(self.min, self.max);
        }
    }

    /// Parse direct user numeric input (stripping any trailing unit suffix) and clamp.
    pub fn set_from_text(&mut self, raw: &str) -> KitResult<()> {
        let trimmed = raw
            .trim()
            .strip_suffix(&self.unit)
            .unwrap_or(raw.trim())
            .trim();
        let parsed: f64 = trimmed.parse().map_err(|_| KitError::InvalidNumber {
            input: raw.to_string(),
        })?;
        self.set_value(parsed);
        Ok(())
    }

    pub fn step_by(&mut self, steps: f64) {
        self.set_value(self.value + steps * self.step);
    }

    pub fn begin_scrub(&mut self, x: f32) {
        self.scrub_anchor_x = Some(x);
        self.scrub_start_value = self.value;
    }

    pub fn update_scrub(&mut self, x: f32, fine: bool) -> bool {
        let Some(anchor) = self.scrub_anchor_x else {
            return false;
        };
        let scale = if fine { 0.1 } else { 1.0 };
        let delta = f64::from(x - anchor) * self.step * scale;
        self.set_value(self.scrub_start_value + delta);
        true
    }

    pub fn end_scrub(&mut self) {
        self.scrub_anchor_x = None;
    }

    pub fn formatted(&self) -> String {
        if self.precision == 0 || (self.value.fract().abs() < 1e-6) {
            format!("{:.0}{}", self.value, self.unit)
        } else {
            format!("{:.prec$}{}", self.value, self.unit, prec = self.precision)
        }
    }
}

/// Component 5: Design-inspector numeric drag-scrub + direct-entry input with unit suffix & clamp.
pub struct ScrubInput {
    id: ElementId,
    label: String,
    state: Entity<ScrubInputState>,
    theme: Theme,
}

impl ScrubInput {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<String>,
        state: Entity<ScrubInputState>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for ScrubInput {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let handle = snap.focus_handle().clone();
        let formatted = snap.formatted();
        let h = self.theme.density.control_height();
        let font_size = self.theme.density.font_size();
        let ring = self.theme.focus_ring;
        let ring_w = self.theme.focus_ring_width;

        let st_down = self.state.clone();
        let st_move = self.state.clone();
        let st_up = self.state.clone();
        let st_key = self.state.clone();
        let focus_down = handle.clone();

        h_flex()
            .id(self.id)
            .h(h)
            .min_w(84.0)
            .px(self.theme.density.padding_x() * 0.75)
            .gap(6.0)
            .items_center()
            .justify_between()
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .cursor(CursorStyle::EwResize)
            .track_focus(&handle)
            .key_context("ScrubInput")
            .a11y_role(Role::NumberInput)
            .a11y_label(self.label.clone())
            .a11y_value(formatted.clone())
            .focus_style(move |s| s.border_color(ring).border_width(ring_w))
            .on_mouse_down(move |ev, win, app| {
                win.focus(&focus_down);
                st_down.update(app, |st, _| st.begin_scrub(ev.position.x));
                true
            })
            .on_mouse_move(move |ev, _, app| {
                st_move.update(app, |st, scx| {
                    let fine = ev.modifiers.contains(Modifiers::SHIFT);
                    if st.update_scrub(ev.position.x, fine) {
                        scx.notify();
                        true
                    } else {
                        false
                    }
                })
            })
            .on_mouse_up(move |_, _, app| {
                st_up.update(app, |st, _| st.end_scrub());
                true
            })
            .on_key_down(move |ev, _, app| {
                let mult = if ev.keystroke.modifiers.contains(Modifiers::SHIFT) {
                    10.0
                } else {
                    1.0
                };
                st_key.update(app, |st, scx| match ev.keystroke.key.as_str() {
                    "arrowup" | "arrowright" => {
                        st.step_by(mult);
                        scx.notify();
                        true
                    }
                    "arrowdown" | "arrowleft" => {
                        st.step_by(-mult);
                        scx.notify();
                        true
                    }
                    _ => false,
                })
            })
            .child(
                text(self.label)
                    .color(self.theme.text_muted)
                    .size(font_size - 1.0),
            )
            .child(
                text(formatted)
                    .color(self.theme.text_primary)
                    .size(font_size),
            )
    }
}

impl IntoElement for ScrubInput {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
