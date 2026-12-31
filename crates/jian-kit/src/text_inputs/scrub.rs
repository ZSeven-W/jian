use super::*;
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
