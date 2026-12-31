//! Gallery 2.0 Tab 2 — Forms & Design Inputs (`jian-kit` components 3–8):
//! `Input`, `TextArea`, `ScrubInput`, `ColorPicker`, `Select`, and `Combobox`.

use jian_kit::prelude::*;
use jian_ui::prelude::*;

/// Persistent state for Tab 2 (`Forms & Design Inputs`).
pub struct FormsTabState {
    pub input: Entity<InputState>,
    pub text_area: Entity<TextAreaState>,
    pub scrub_width: Entity<ScrubInputState>,
    pub scrub_opacity: Entity<ScrubInputState>,
    pub color_picker: Entity<ColorPickerState>,
    pub select: Entity<SelectState>,
    pub combobox: Entity<SelectState>,
}

impl FormsTabState {
    pub fn new(cx: &mut App) -> Self {
        let input = cx.new_entity(|_| {
            InputState::new("Hero Artboard").with_placeholder("Enter layer name...")
        });
        let text_area = cx.new_entity(|_| {
            TextAreaState::new("Multi-line design notes\nSupports UTF-16 & CJK 字体测试")
                .with_placeholder("Add description...")
                .with_wrap_columns(36)
        });
        let scrub_width = cx.new_entity(|_| {
            ScrubInputState::new(320.0, 16.0, 4096.0)
                .with_step(1.0)
                .with_unit("px")
                .with_precision(0)
        });
        let scrub_opacity = cx.new_entity(|_| {
            ScrubInputState::new(92.0, 0.0, 100.0)
                .with_step(1.0)
                .with_unit("%")
                .with_precision(0)
        });
        let color_picker = cx.new_entity(|_| {
            ColorPickerState::from_color(Color::rgb_u8(59, 130, 246)).with_swatches(vec![
                Color::rgb_u8(59, 130, 246),
                Color::rgb_u8(16, 185, 129),
                Color::rgb_u8(245, 158, 11),
                Color::rgb_u8(239, 68, 68),
                Color::rgb_u8(168, 85, 247),
            ])
        });
        let select = cx.new_entity(|_| {
            let mut st = SelectState::new(vec![
                SelectOption::new("normal", "Normal"),
                SelectOption::new("multiply", "Multiply"),
                SelectOption::new("screen", "Screen"),
                SelectOption::new("overlay", "Overlay"),
            ]);
            let _ = st.select_index(0);
            st
        });
        let combobox = cx.new_entity(|_| {
            let mut st = SelectState::new(vec![
                SelectOption::new("inter", "Inter"),
                SelectOption::new("roboto", "Roboto"),
                SelectOption::new("harmonyos-sans", "HarmonyOS Sans"),
                SelectOption::new("noto-cjk", "Noto Sans CJK"),
            ]);
            let _ = st.select_index(0);
            st
        });
        Self {
            input,
            text_area,
            scrub_width,
            scrub_opacity,
            color_picker,
            select,
            combobox,
        }
    }
}

/// Render Tab 2 (`Forms`): `Input`, `TextArea`, `ScrubInput`, `ColorPicker`, `Select`, `Combobox`.
pub fn render_forms_tab(state: &FormsTabState, theme: Theme) -> Div {
    forms_layout(state, theme, None)
}

pub(crate) fn forms_layout(state: &FormsTabState, theme: Theme, narrow: Option<f32>) -> Div {
    let gap = theme.density.gap();

    let left_col = v_flex()
        .when(narrow.is_none(), |d| d.flex_1())
        .when(narrow.is_some(), |d| d.w_full().min_w(0.))
        .p(14.0)
        .gap(12.0)
        .rounded(theme.radius_lg)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            text("3. Input, 4. TextArea & 5. ScrubInput")
                .size(14.0)
                .weight(700)
                .color(theme.text_primary),
        )
        .child(
            Input::new("kit-input-name", state.input.clone())
                .agent(AgentHint::Input(
                    "form.name",
                    "Focus or edit the layer name",
                ))
                .label("Layer Name")
                .theme(theme),
        )
        .child(
            TextArea::new("kit-textarea-notes", state.text_area.clone())
                .label("Design Notes")
                .height(92.0)
                .theme(theme),
        )
        .child(
            h_flex()
                .gap(gap)
                .child(
                    ScrubInput::new("kit-scrub-width", "Width", state.scrub_width.clone())
                        .theme(theme),
                )
                .child(
                    ScrubInput::new("kit-scrub-opacity", "Opacity", state.scrub_opacity.clone())
                        .theme(theme),
                ),
        );

    let right_col = v_flex()
        .when(narrow.is_none(), |d| d.flex_1())
        .when(narrow.is_some(), |d| d.w_full().min_w(0.))
        .p(14.0)
        .gap(12.0)
        .rounded(theme.radius_lg)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            text("6. ColorPicker, 7. Select & 8. Combobox")
                .size(14.0)
                .weight(700)
                .color(theme.text_primary),
        )
        .child(ColorPicker::new("kit-color-picker", state.color_picker.clone()).theme(theme))
        .child(
            h_flex()
                .gap(gap)
                .child(
                    Select::new("kit-select-blend", state.select.clone())
                        .placeholder("Blend mode")
                        .menu_bounds(Rect::xywh(
                            if narrow.is_some() { 16. } else { 580. },
                            390.0,
                            220.0,
                            148.0,
                        ))
                        .theme(theme),
                )
                .child(
                    Combobox::new("kit-combobox-font", state.combobox.clone())
                        .placeholder("Search font...")
                        .menu_bounds(Rect::xywh(
                            narrow.map_or(820., |w| (w - 256.).max(0.)),
                            390.0,
                            240.0,
                            168.0,
                        ))
                        .theme(theme),
                ),
        );

    h_flex()
        .id("stage-forms")
        .when(narrow.is_some(), |d| d.flex_col())
        .w_full()
        .when(narrow.is_none(), |d| d.flex_1())
        .when(narrow.is_some(), |d| d.w_full().min_w(0.))
        .p(14.0)
        .gap(14.0)
        .child(left_col)
        .child(right_col)
}
