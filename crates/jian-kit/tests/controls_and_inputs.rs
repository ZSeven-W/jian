//! Integration tests for Theme/Density + Components 1–8:
//! `Button`, `IconButton`, `Input`, `TextArea`, `ScrubInput`, `ColorPicker`,
//! `Select`, and `Combobox`.

use std::cell::RefCell;
use std::rc::Rc;

use jian_a11y::{A11yPreferences, HIGH_CONTRAST_FOCUS_RING_PX};
use jian_kit::prelude::*;
use jian_kit::KitError;
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::TestAppContext;

#[test]
fn theme_wcag_aaa_high_contrast_and_touch_density_tokens() {
    let hc_dark = Theme::high_contrast_dark(Density::Touch);
    let hc_light = Theme::high_contrast_light(Density::Touch);
    assert!(hc_dark.meets_wcag_aaa_palette());
    assert!(hc_light.meets_wcag_aaa_palette());
    assert!(hc_dark.primary_text_contrast() >= 7.0);
    assert!(hc_light.primary_text_contrast() >= 7.0);
    assert_eq!(hc_dark.focus_ring_width, HIGH_CONTRAST_FOCUS_RING_PX);
    assert!(hc_dark.density.min_hit_target() >= 44.0);
    assert!(hc_dark.density.control_height() >= 44.0);
    assert_eq!(hc_dark.density.canvas_handle_radius(), 22.0);

    let prefs = A11yPreferences {
        prefers_high_contrast: true,
        ..Default::default()
    };
    let resolved = Theme::for_preferences(ThemeMode::Dark, Density::Default, &prefs);
    assert_eq!(resolved.mode, ThemeMode::HighContrastDark);
    assert_eq!(resolved.focus_ring_width, 2.0);
}

#[test]
fn buttons_and_icon_buttons_click_keyboard_and_touch_targets() {
    struct ControlsView {
        clicks: Rc<RefCell<Vec<&'static str>>>,
        primary_focus: FocusHandle,
        theme: Theme,
    }

    impl Render for ControlsView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let c1 = Rc::clone(&self.clicks);
            let c2 = Rc::clone(&self.clicks);
            let c3 = Rc::clone(&self.clicks);

            h_flex()
                .size_full()
                .p(12.0)
                .gap(8.0)
                .child(
                    Button::new("save-btn", "Save")
                        .primary()
                        .theme(self.theme)
                        .focus_handle(&self.primary_focus)
                        .on_click(move |_, _| c1.borrow_mut().push("save")),
                )
                .child(
                    Button::new("disabled-btn", "Delete")
                        .destructive()
                        .disabled(true)
                        .theme(self.theme)
                        .on_click(move |_, _| c2.borrow_mut().push("disabled")),
                )
                .child(
                    IconButton::new("settings-icon", "⚙", "Open Settings")
                        .variant(ButtonVariant::Outline)
                        .theme(self.theme)
                        .on_click(move |_, _| c3.borrow_mut().push("settings")),
                )
        }
    }

    let clicks = Rc::new(RefCell::new(Vec::new()));
    let mut cx = TestAppContext::new(420.0, 120.0);
    let view = cx.new_entity(|ctx| ControlsView {
        clicks: Rc::clone(&clicks),
        primary_focus: ctx.focus_handle(),
        theme: Theme::dark(Density::Touch),
    });
    let snap = cx.render_view(&view).expect("render controls");

    // Touch density enforces >= 44px hit targets on both Button and IconButton!
    let save_rect = snap.bounds("save-btn").expect("save-btn bounds");
    let icon_rect = snap.bounds("settings-icon").expect("settings-icon bounds");
    assert!(save_rect.size.y >= 44.0);
    assert!(icon_rect.size.x >= 44.0 && icon_rect.size.y >= 44.0);

    // Click active button and icon button; disabled button ignores clicks.
    cx.click(save_rect.origin.x + 10.0, save_rect.origin.y + 10.0);
    let disabled_rect = snap.bounds("disabled-btn").expect("disabled-btn bounds");
    cx.click(disabled_rect.origin.x + 10.0, disabled_rect.origin.y + 10.0);
    cx.click(icon_rect.origin.x + 10.0, icon_rect.origin.y + 10.0);

    // Keyboard Enter on focused Save button activates it too.
    let fh = cx.read_entity(&view, |v| v.primary_focus.clone());
    cx.window.focus(&fh);
    cx.key_down("Enter", Modifiers::empty());

    assert_eq!(*clicks.borrow(), vec!["save", "settings", "save"]);

    let a11y_buttons: Vec<&str> = snap
        .a11y_tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label())
        .collect();
    assert!(a11y_buttons.contains(&"Save"));
    assert!(a11y_buttons.contains(&"Open Settings"));
}

#[test]
fn input_utf16_textarea_and_scrub_input_interactions() {
    struct FormView {
        input: Entity<InputState>,
        area: Entity<TextAreaState>,
        scrub: Entity<ScrubInputState>,
    }

    impl Render for FormView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .p(12.0)
                .gap(8.0)
                .child(Input::new("name-input", self.input.clone()).label("Layer Name"))
                .child(TextArea::new("notes-area", self.area.clone()).label("Notes"))
                .child(ScrubInput::new("width-scrub", "W", self.scrub.clone()))
        }
    }

    let mut cx = TestAppContext::new(360.0, 260.0);
    let input = cx.new_entity(|_| InputState::new("A😀").with_placeholder("Name"));
    let area = cx.new_entity(|_| TextAreaState::new("line 1\nline 2").with_wrap_columns(20));
    let scrub = cx.new_entity(|_| {
        ScrubInputState::new(100.0, 0.0, 500.0)
            .with_step(2.0)
            .with_unit("px")
    });

    // UTF-16 surrogate pair safety: "A😀" has UTF-16 length 3.
    cx.update_entity(&input, |st, _| {
        assert_eq!(st.selection_utf16(), (3, 3));
        st.insert_str("!");
        assert_eq!(st.value(), "A😀!");
        st.backspace();
        assert_eq!(st.value(), "A😀");
    });

    // ScrubInput direct entry + unit suffix + clamp + drag scrub.
    cx.update_entity(&scrub, |st, _| {
        st.set_from_text("999px").expect("parse with unit");
        assert_eq!(st.value(), 500.0);
        assert!(matches!(
            st.set_from_text("nan_text"),
            Err(KitError::InvalidNumber { .. })
        ));
        st.set_value(100.0);
        st.begin_scrub(50.0);
        st.update_scrub(75.0, false); // +25 * step 2.0 = +50
        st.end_scrub();
        assert_eq!(st.value(), 150.0);
        assert_eq!(st.formatted(), "150px");
    });

    let view = cx.new_entity({
        let (input, area, scrub) = (input.clone(), area.clone(), scrub.clone());
        move |_| FormView { input, area, scrub }
    });
    let snap = cx.render_view(&view).expect("render form");

    // Keyboard input into focused Input + ScrubInput ArrowUp
    let input_rect = snap.bounds("name-input").expect("input bounds");
    cx.click(input_rect.origin.x + 8.0, input_rect.origin.y + 8.0);
    cx.key_down("X", Modifiers::empty());
    assert_eq!(cx.read_entity(&input, |s| s.value().to_string()), "A😀X");

    let scrub_focus = cx.read_entity(&scrub, |s| s.focus_handle().clone());
    cx.window.focus(&scrub_focus);
    cx.key_down("ArrowUp", Modifiers::empty());
    assert_eq!(cx.read_entity(&scrub, |s| s.value()), 152.0);
}

#[test]
fn color_picker_select_and_combobox_search_portal() {
    struct PickerView {
        color: Entity<ColorPickerState>,
        select: Entity<SelectState>,
        combo: Entity<SelectState>,
    }

    impl Render for PickerView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .p(12.0)
                .gap(8.0)
                .child(ColorPicker::new("picker", self.color.clone()))
                .child(Select::new("font-select", self.select.clone()))
                .child(Combobox::new("cmd-combo", self.combo.clone()))
        }
    }

    let mut cx = TestAppContext::new(400.0, 320.0);
    let color = cx.new_entity(|_| ColorPickerState::from_color(Color::rgb_u8(255, 0, 0)));
    cx.update_entity(&color, |c, _| {
        assert_eq!(c.to_hex(), "#FF0000");
        c.set_hex("#20B86880").expect("parse 8-digit hex");
        assert!(c.alpha > 0.49 && c.alpha < 0.51);
        assert!(matches!(
            c.set_hex("not-hex"),
            Err(KitError::InvalidHexColor { .. })
        ));
    });

    let opts = vec![
        SelectOption::new("inter", "Inter"),
        SelectOption::new("mono", "JetBrains Mono"),
        SelectOption::new("noto", "Noto Sans CJK"),
    ];
    let select = cx.new_entity({
        let opts = opts.clone();
        move |_| SelectState::new(opts)
    });
    let combo = cx.new_entity(move |_| SelectState::new(opts));

    let view = cx.new_entity({
        let (color, select, combo) = (color.clone(), select.clone(), combo.clone());
        move |_| PickerView {
            color,
            select,
            combo,
        }
    });
    cx.render_view(&view).expect("initial picker render");

    // Combobox keyboard search filters to "JetBrains Mono" and commits on Enter.
    let combo_focus = cx.read_entity(&combo, |s| s.focus_handle().clone());
    cx.window.focus(&combo_focus);
    cx.key_down("j", Modifiers::empty());
    cx.key_down("e", Modifiers::empty());
    cx.key_down("t", Modifiers::empty());
    let snap_open = cx.render_frame().expect("render open combobox portal");
    assert!(snap_open.deferred_portal_count >= 1);
    assert_eq!(cx.read_entity(&combo, |s| s.filtered_options().len()), 1);

    cx.key_down("Enter", Modifiers::empty());
    assert_eq!(
        cx.read_entity(&combo, |s| s.selected().map(|o| o.value.clone())),
        Some("mono".to_string())
    );
}
