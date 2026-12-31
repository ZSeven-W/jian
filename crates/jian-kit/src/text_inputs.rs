//! Components 3, 4 & 5: [`Input`], [`TextArea`], and [`ScrubInput`].

use jian_core::render::utf16_to_byte_offset;
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{LayoutId, Painter};
use jian_widgets::{TextBaselineRequest, TextLayout};
use unicode_segmentation::UnicodeSegmentation;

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
    type PrepaintState = Option<usize>;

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
    ) -> Self::PrepaintState {
        // Both IME composition and plain insertion use the same UTF-8 boundary.
        self.caret_byte.map(|index| {
            let mut cursor = index.min(self.text.len());
            while !self.text.is_char_boundary(cursor) {
                cursor -= 1;
            }
            cursor
        })
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        caret: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let preedit = window.ime_preedit().filter(|text| !text.is_empty());
        if let (Some(safe_caret), Some(pre)) = (*caret, preedit) {
            let prefix = &self.text[..safe_caret];
            let suffix = &self.text[safe_caret..];
            let baseline_sample = if prefix.is_empty() { pre } else { prefix };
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
                painter.measure_text_family_styled(pre, self.font_size, "sans-serif", 400, false);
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
                pre,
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
            if window.caret_visible() {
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

        if let Some(safe_caret) = *caret {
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
            if window.caret_visible() {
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

mod edit;
pub use edit::InputState;
/// Component 3: Single-line UTF-16 text input backed by `Entity<InputState>`.
pub struct Input {
    id: ElementId,
    agent: Option<AgentHint>,
    state: Entity<InputState>,
    label: Option<String>,
    disabled: bool,
    theme: Theme,
}

impl Input {
    pub fn new(id: impl Into<ElementId>, state: Entity<InputState>) -> Self {
        Self {
            id: id.into(),
            agent: None,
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
    /// Attach explicit semantics for the agent tools.
    pub fn agent(mut self, hint: AgentHint) -> Self {
        self.agent = Some(hint);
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
        let state_for_text = self.state.clone();
        let focus_on_click = handle.clone();
        let disabled = self.disabled;

        h_flex()
            .id(self.id)
            .when_some(self.agent, |d, hint| d.agent(hint))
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
                    .on_text_input(move |text, _, app| {
                        state_for_text.update(app, |st, scx| {
                            let changed = st.commit(text, false);
                            if changed {
                                scx.notify();
                            }
                            changed
                        })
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
        self.wrapped_line_ranges()
            .into_iter()
            .map(|(a, b)| self.value()[a..b].to_owned())
            .collect()
    }

    fn navigate_lines(&mut self, key: &str, extend: bool, lines: usize) {
        let ranges = self.wrapped_line_ranges();
        if ranges.is_empty() {
            return;
        }
        let pos = utf16_to_byte_offset(self.value(), self.input.focus_utf16);
        let row = ranges
            .partition_point(|&(_, end)| end < pos)
            .min(ranges.len() - 1);
        let col = self.value()[ranges[row].0..pos].graphemes(true).count();
        let step = if key.starts_with("page") { lines } else { 1 };
        let target = if key.ends_with("up") {
            row.saturating_sub(step)
        } else {
            (row + step).min(ranges.len() - 1)
        };
        let (start, end) = ranges[target];
        let to = self.value()[start..end]
            .grapheme_indices(true)
            .nth(col)
            .map_or(end, |(n, _)| start + n);
        self.input.move_to(to, extend);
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
                for (rel_idx, _) in raw_line.grapheme_indices(true) {
                    if count >= self.wrap_columns {
                        let abs_idx = line_start + rel_idx;
                        out.push((seg_start, abs_idx));
                        seg_start = abs_idx;
                        count = 0;
                    }
                    count += 1;
                }
                out.push((seg_start, line_end));
            }
            line_start = line_end + 1;
        }
        out
    }

    pub fn scroll_by(&mut self, delta_y: f32, viewport_height: f32, line_height: f32) {
        let content_h = self.wrapped_line_ranges().len() as f32 * line_height;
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
        let state_text = self.state.clone();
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
            .on_text_input(move |text, _, app| {
                state_text.update(app, |st, scx| {
                    let changed = st.input.commit(text, true);
                    if changed {
                        scx.notify();
                    }
                    changed
                })
            })
            .on_key_down(move |ev, _, app| {
                state_key.update(app, |st, scx| {
                    if ev.keystroke.key == "enter" {
                        st.insert_newline();
                        scx.notify();
                        true
                    } else if matches!(
                        ev.keystroke.key.as_str(),
                        "arrowup" | "arrowdown" | "pageup" | "pagedown"
                    ) {
                        st.navigate_lines(
                            &ev.keystroke.key,
                            ev.keystroke.modifiers.contains(Modifiers::SHIFT),
                            visible_count,
                        );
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

mod scrub;
pub use scrub::{ScrubInput, ScrubInputState};
