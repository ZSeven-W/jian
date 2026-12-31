//! Components 1 & 2: [`Button`] and [`IconButton`].

use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::ClickEvent;

use crate::theme::Theme;

/// Visual emphasis variant for [`Button`] and [`IconButton`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Secondary,
    Ghost,
    Destructive,
    Outline,
}

/// Control size preset scaled by [`crate::Density`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
    Lg,
}

impl ButtonSize {
    fn height(self, theme: &Theme) -> f32 {
        match self {
            Self::Sm => theme.density.control_height_sm(),
            Self::Md => theme.density.control_height(),
            Self::Lg => theme.density.control_height_lg(),
        }
    }

    fn font_size(self, theme: &Theme) -> f32 {
        let base = theme.density.font_size();
        match self {
            Self::Sm => (base - 1.5).max(11.0),
            Self::Md => base,
            Self::Lg => base + 1.5,
        }
    }
}

type ClickHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Component 1: Accessible, themed action button supporting 5 variants, 3 sizes,
/// disabled/loading states, keyboard activation (`Enter`/`Space`), and `Density::Touch`.
pub struct Button {
    id: ElementId,
    agent: Option<AgentHint>,
    label: String,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    loading: bool,
    theme: Theme,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            agent: None,
            label: label.into(),
            variant: ButtonVariant::Primary,
            size: ButtonSize::Md,
            disabled: false,
            loading: false,
            theme: Theme::default(),
            focus_handle: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    pub fn secondary(self) -> Self {
        self.variant(ButtonVariant::Secondary)
    }

    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    pub fn destructive(self) -> Self {
        self.variant(ButtonVariant::Destructive)
    }

    pub fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    fn resolve_colors(&self) -> (Option<Color>, Color, Color, Option<Color>) {
        let t = &self.theme;
        match self.variant {
            ButtonVariant::Primary => (Some(t.accent), t.accent_hover, t.accent_foreground, None),
            ButtonVariant::Secondary => (
                Some(t.surface_elevated),
                t.surface_hover,
                t.text_primary,
                Some(t.border),
            ),
            ButtonVariant::Ghost => (None, t.surface_hover, t.text_primary, None),
            ButtonVariant::Destructive => (
                Some(t.destructive),
                t.destructive,
                t.destructive_foreground,
                None,
            ),
            ButtonVariant::Outline => (
                Some(t.surface),
                t.surface_hover,
                t.text_primary,
                Some(t.border_strong),
            ),
        }
    }
    /// Attach explicit semantics for the agent tools.
    pub fn agent(mut self, hint: AgentHint) -> Self {
        self.agent = Some(hint);
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (bg, hover_bg, fg, border_color) = self.resolve_colors();
        let h = self
            .size
            .height(&self.theme)
            .max(self.theme.density.min_hit_target());
        let px = self.theme.density.padding_x();
        let font_size = self.size.font_size(&self.theme);
        let interactive = !self.disabled && !self.loading;
        let display_label = if self.loading {
            format!("... {}", self.label)
        } else {
            self.label.clone()
        };

        let mut el = h_flex()
            .id(self.id)
            .when_some(self.agent, |d, hint| d.agent(hint))
            .h(h)
            .min_w(self.theme.density.min_hit_target())
            .flex_shrink_0()
            .px(px)
            .gap(self.theme.density.gap() * 0.75)
            .items_center()
            .justify_center()
            .rounded(self.theme.radius_md)
            .a11y_role(Role::Button)
            .a11y_label(self.label)
            .a11y_disabled(!interactive)
            .when_some(bg, |d, c| d.bg(c))
            .when_some(border_color, |d, c| d.border_1().border_color(c))
            .when(!interactive, |d| {
                d.opacity(0.5).cursor(CursorStyle::NotAllowed)
            })
            .when(interactive, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .focus_style({
                        let ring = self.theme.focus_ring;
                        let ring_w = self.theme.focus_ring_width;
                        move |s| s.border_color(ring).border_width(ring_w)
                    })
            })
            .child(text(display_label).color(fg).size(font_size).weight(500));

        if let Some(handle) = &self.focus_handle {
            el = el.track_focus(handle);
        }

        if interactive {
            if let Some(cb) = self.on_click {
                let cb_click = Rc::clone(&cb);
                el = el.on_click(move |_ev: &ClickEvent, win, app| {
                    cb_click(win, app);
                });
                let cb_key = cb;
                el = el.on_key_down(move |ev, win, app| {
                    if ev.keystroke.key == "enter" || ev.keystroke.key == "space" {
                        cb_key(win, app);
                        true
                    } else {
                        false
                    }
                });
            }
        }
        el
    }
}

impl IntoElement for Button {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Component 2: Square icon-only button enforcing an explicit accessible label and
/// `>= 44×44px` hit target under [`crate::Density::Touch`].
pub struct IconButton {
    id: ElementId,
    glyph: String,
    accessible_label: String,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    theme: Theme,
    focus_handle: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        glyph: impl Into<String>,
        accessible_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            glyph: glyph.into(),
            accessible_label: accessible_label.into(),
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Md,
            disabled: false,
            theme: Theme::default(),
            focus_handle: None,
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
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

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let side = self
            .size
            .height(&self.theme)
            .max(self.theme.density.min_hit_target());
        let (bg, fg, border_color) = match self.variant {
            ButtonVariant::Primary => (Some(self.theme.accent), self.theme.accent_foreground, None),
            ButtonVariant::Secondary => (
                Some(self.theme.surface_elevated),
                self.theme.text_primary,
                Some(self.theme.border),
            ),
            ButtonVariant::Ghost => (None, self.theme.text_primary, None),
            ButtonVariant::Destructive => (
                Some(self.theme.destructive),
                self.theme.destructive_foreground,
                None,
            ),
            ButtonVariant::Outline => (
                Some(self.theme.surface),
                self.theme.text_primary,
                Some(self.theme.border_strong),
            ),
        };
        let hover_bg = self.theme.surface_hover;
        let ring = self.theme.focus_ring;
        let ring_w = self.theme.focus_ring_width;

        let mut el = h_flex()
            .id(self.id)
            .w(side)
            .h(side)
            .items_center()
            .justify_center()
            .rounded(self.theme.radius_md)
            .a11y_role(Role::Button)
            .a11y_label(self.accessible_label)
            .a11y_disabled(self.disabled)
            .when_some(bg, |d, c| d.bg(c))
            .when_some(border_color, |d, c| d.border_1().border_color(c))
            .when(self.disabled, |d| {
                d.opacity(0.45).cursor(CursorStyle::NotAllowed)
            })
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .focus_style(move |s| s.border_color(ring).border_width(ring_w))
            })
            .child(
                text(self.glyph)
                    .color(fg)
                    .size(self.size.font_size(&self.theme)),
            );

        if let Some(handle) = &self.focus_handle {
            el = el.track_focus(handle);
        }
        if !self.disabled {
            if let Some(cb) = self.on_click {
                let cb_click = Rc::clone(&cb);
                el = el.on_click(move |_, win, app| cb_click(win, app));
                let cb_key = cb;
                el = el.on_key_down(move |ev, win, app| {
                    if ev.keystroke.key == "enter" || ev.keystroke.key == "space" {
                        cb_key(win, app);
                        true
                    } else {
                        false
                    }
                });
            }
        }
        el
    }
}

impl IntoElement for IconButton {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
