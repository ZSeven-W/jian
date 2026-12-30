//! Controlled integer entry. The owner decides how and when to persist a change.
use crate::{ButtonVariant, IconButton, Theme};
use jian_ui::prelude::*;
use std::rc::Rc;

type Change = Rc<dyn Fn(i32, &mut Window, &mut App)>;

/// A compact decrement / value / increment control. Values never wrap at the
/// bounds. A new value is proposed to the owner, not retained by the widget.
pub struct Stepper {
    id: ElementId,
    label: String,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    theme: Theme,
    change: Option<Change>,
    focus: Option<[FocusHandle; 2]>,
}

impl Stepper {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<String>,
        value: i32,
        min: i32,
        max: i32,
    ) -> Self {
        let max = max.max(min);
        Self {
            id: id.into(),
            label: label.into(),
            value: value.clamp(min, max),
            min,
            max,
            step: 1,
            theme: Theme::default(),
            change: None,
            focus: None,
        }
    }

    pub fn step(mut self, step: i32) -> Self {
        self.step = step.max(1);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Use persistent focus handles for keyboard access across rerenders.
    pub fn focus_handles(mut self, decrease: &FocusHandle, increase: &FocusHandle) -> Self {
        self.focus = Some([decrease.clone(), increase.clone()]);
        self
    }

    pub fn on_change(mut self, f: impl Fn(i32, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Rc::new(f));
        self
    }

    fn next(&self, up: bool) -> i32 {
        if up {
            self.value.saturating_add(self.step).min(self.max)
        } else {
            self.value.saturating_sub(self.step).max(self.min)
        }
    }

    fn button(&self, up: bool) -> IconButton {
        let value = self.next(up);
        let (glyph, part) = if up { ("+", "inc") } else { ("−", "dec") };
        let mut btn = IconButton::new(
            format!("{}:{part}", self.id.stable_key()),
            glyph,
            format!("{} {glyph} {}", self.label, self.step),
        )
        .variant(ButtonVariant::Ghost)
        .theme(self.theme)
        .disabled(value == self.value || self.change.is_none());
        if let Some(handles) = &self.focus {
            btn = btn.focus_handle(&handles[usize::from(up)]);
        }
        if let Some(f) = self.change.clone() {
            btn = btn.on_click(move |win, app| f(value, win, app));
        }
        btn
    }
}
impl RenderOnce for Stepper {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        h_flex()
            .id(self.id.clone())
            .items_center()
            .bg(self.theme.surface)
            .rounded(self.theme.radius_md)
            .border_1()
            .border_color(self.theme.border)
            .child(self.button(false))
            .child(
                h_flex().min_w(48.).px(4.).justify_center().child(
                    text(self.value.to_string())
                        .size(self.theme.density.font_size())
                        .weight(600)
                        .color(self.theme.text_primary),
                ),
            )
            .child(self.button(true))
    }
}
impl IntoElement for Stepper {
    type Element = Component<Self>;
    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_are_bounded_even_at_integer_limits() {
        let a = Stepper::new("a", "Size", i32::MAX - 1, -3, i32::MAX).step(4);
        assert_eq!(a.next(true), i32::MAX);
        assert_eq!(a.next(false), i32::MAX - 5);
        let b = Stepper::new("b", "Size", i32::MIN + 1, i32::MIN, 5).step(4);
        assert_eq!(b.next(false), i32::MIN);
        assert_eq!(Stepper::new("c", "Size", 0, 4, 2).next(true), 4);
        assert_eq!(Stepper::new("d", "Size", 3, 0, 5).step(0).next(false), 2);
    }
}
