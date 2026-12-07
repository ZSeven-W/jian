//! The 20 Liquid Glass components of the Gallery 2.0 `Liquid Glass` tab,
//! built from `jian-ui` elements in [`GlassStyle`] (frosted, refracting glass).
//! After the open-source liquid-glass kit: one verb per component.

use jian_ui::prelude::*;

pub(crate) const FG: Color = Color::rgb_u8(11, 11, 12);
pub(crate) const MUTED: Color = Color::rgb_u8(102, 102, 110);
pub(crate) const BLUE: Color = Color::rgb_u8(10, 132, 255);
const GREEN: Color = Color::rgb_u8(48, 209, 88);
const ORANGE: Color = Color::rgb_u8(255, 122, 26);
const RED: Color = Color::rgb_u8(229, 72, 77);
const WHITE: Color = Color::rgb_u8(255, 255, 255);

/// Soft lift under a glass body: a wide shadow pulled in under it and a contact line.
pub(crate) fn lift(el: Div) -> Div {
    el.shadow(BoxShadow {
        offset_x: 0.0,
        offset_y: 10.0,
        blur_radius: 24.0,
        spread_radius: -9.0,
        color: Color::rgba_u8(0, 0, 0, 0.13),
    })
    .shadow(BoxShadow {
        offset_x: 0.0,
        offset_y: 1.0,
        blur_radius: 3.0,
        spread_radius: 0.0,
        color: Color::rgba_u8(0, 0, 0, 0.1),
    })
}

/// A rounded body of `glass`, centring its content.
pub(crate) fn glass(id: &str, material: GlassStyle, w: f32, h: f32, radius: f32) -> Div {
    lift(
        h_flex()
            .id(id.to_owned())
            .w(w)
            .h(h)
            .rounded(radius)
            .glass(material)
            .items_center()
            .justify_center()
            .gap(6.0),
    )
}

/// A capsule of regular glass with a label.
pub(crate) fn pill(id: &str, label: &str, w: f32) -> Div {
    glass(id, GlassStyle::regular(), w, 36.0, 18.0).child(label_text(label, 13.0, FG))
}

pub(crate) fn label_text(s: &str, size: f32, color: Color) -> TextElement {
    text(s.to_owned()).size(size).weight(600).color(color)
}

fn caption(s: &str) -> TextElement {
    text(s.to_owned()).size(10.5).weight(500).color(MUTED)
}

pub(crate) fn button() -> Div {
    h_flex()
        .gap(10.0)
        .child(pill("lg-button-play", "Play", 72.0))
        .child(
            glass("lg-button-save", GlassStyle::tinted(BLUE), 76.0, 36.0, 18.0)
                .child(label_text("Save", 13.0, WHITE)),
        )
}

pub(crate) fn action_button() -> Div {
    h_flex()
        .gap(6.0)
        .items_center()
        .child(
            glass(
                "lg-action-body",
                GlassStyle::tinted(BLUE),
                120.0,
                38.0,
                19.0,
            )
            .child(label_text("Deploy", 13.0, WHITE)),
        )
        .child(
            glass("lg-action-drop", GlassStyle::tinted(BLUE), 38.0, 38.0, 19.0)
                .child(label_text("→", 15.0, WHITE)),
        )
}

pub(crate) fn badge() -> Div {
    v_flex()
        .w(170.0)
        .p(12.0)
        .gap(4.0)
        .rounded(14.0)
        .bg(Color::rgba_u8(255, 255, 255, 0.6))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(label_text("December", 14.0, FG))
                .child(
                    glass("lg-badge-new", GlassStyle::tinted(ORANGE), 44.0, 20.0, 10.0)
                        .child(label_text("New", 10.5, WHITE)),
                ),
        )
        .child(caption("Sliders and switches, now in glass."))
}

pub(crate) fn slide_to_confirm() -> Div {
    h_flex()
        .w(190.0)
        .h(48.0)
        .p(4.0)
        .rounded(24.0)
        .bg(Color::rgba_u8(0, 0, 0, 0.08))
        .items_center()
        .gap(14.0)
        .child(
            glass("lg-slide-thumb", GlassStyle::regular(), 40.0, 40.0, 20.0)
                .child(div().w(12.0).h(12.0).rounded(2.0).bg(FG)),
        )
        .child(label_text(
            "Slide to stop",
            13.0,
            Color::rgb_u8(150, 150, 158),
        ))
}

pub(crate) fn card() -> Div {
    lift(
        v_flex()
            .id("lg-card")
            .w(150.0)
            .h(112.0)
            .p(12.0)
            .rounded(20.0)
            .glass(GlassStyle::regular())
            .justify_between(),
    )
    .child(
        v_flex()
            .child(label_text("Istanbul", 11.5, FG))
            .child(text("16°").size(32.0).weight(300).color(FG)),
    )
    .child(
        v_flex()
            .child(label_text("Cloudy", 11.0, FG))
            .child(caption("H:19° L:15°")),
    )
}

pub(crate) fn slider(value: f32) -> Div {
    let track_w = 170.0;
    let fill = (track_w * value).clamp(0.0, track_w);
    v_flex()
        .w(track_w)
        .gap(10.0)
        .child(
            h_flex()
                .justify_between()
                .child(label_text("Brightness", 12.0, FG))
                .child(caption(&format!("{}", (value * 100.0).round()))),
        )
        .child(
            div()
                .relative()
                .w(track_w)
                .h(24.0)
                .child(
                    div()
                        .absolute()
                        .top(8.0)
                        .left(0.0)
                        .w(track_w)
                        .h(8.0)
                        .rounded(4.0)
                        .bg(Color::rgba_u8(0, 0, 0, 0.12)),
                )
                .child(
                    div()
                        .absolute()
                        .top(8.0)
                        .left(0.0)
                        .w(fill)
                        .h(8.0)
                        .rounded(4.0)
                        .bg(BLUE),
                )
                .child(
                    glass("lg-slider-thumb", GlassStyle::regular(), 38.0, 24.0, 12.0)
                        .absolute()
                        .top(0.0)
                        .left((fill - 19.0).max(0.0)),
                ),
        )
}

pub(crate) fn switch(on: bool) -> Div {
    let track = if on {
        BLUE
    } else {
        Color::rgba_u8(0, 0, 0, 0.16)
    };
    h_flex()
        .gap(10.0)
        .items_center()
        .child(
            div()
                .relative()
                .w(52.0)
                .h(30.0)
                .rounded(15.0)
                .bg(track)
                .child(
                    glass("lg-switch-knob", GlassStyle::regular(), 30.0, 26.0, 13.0)
                        .absolute()
                        .top(2.0)
                        .left(if on { 20.0 } else { 2.0 }),
                ),
        )
        .child(
            v_flex()
                .child(label_text("Notifications", 12.5, FG))
                .child(caption(if on { "On" } else { "Off" })),
        )
}

pub(crate) fn checkbox(checked: bool) -> Div {
    let mark = if checked {
        glass("lg-check-box", GlassStyle::tinted(BLUE), 24.0, 24.0, 7.0)
            .child(div().w(10.0).h(10.0).rounded(3.0).bg(WHITE))
    } else {
        glass("lg-check-box", GlassStyle::clear(), 24.0, 24.0, 7.0)
    };
    h_flex()
        .gap(10.0)
        .items_center()
        .child(mark)
        .child(label_text("Remember this device", 12.5, FG))
}

pub(crate) fn select() -> Div {
    let row = |id: &str, label: &str, on: bool| {
        h_flex()
            .id(id.to_owned())
            .w_full()
            .h(26.0)
            .px(10.0)
            .rounded(9.0)
            .items_center()
            .justify_between()
            .bg(if on {
                Color::rgba_u8(0, 0, 0, 0.06)
            } else {
                Color::rgba_u8(0, 0, 0, 0.0)
            })
            .child(label_text(label, 12.0, FG))
            .child(div().w(6.0).h(6.0).rounded(3.0).bg(if on {
                BLUE
            } else {
                Color::rgba_u8(0, 0, 0, 0.0)
            }))
    };
    v_flex()
        .gap(6.0)
        .w(170.0)
        .child(
            glass("lg-select-field", GlassStyle::regular(), 170.0, 34.0, 17.0)
                .justify_between()
                .px(14.0)
                .child(label_text("Express", 12.5, FG))
                .child(label_text("›", 13.0, MUTED)),
        )
        .child(
            lift(
                v_flex()
                    .id("lg-select-list")
                    .w(170.0)
                    .p(5.0)
                    .gap(2.0)
                    .rounded(16.0)
                    .glass(GlassStyle::regular()),
            )
            .child(row("lg-select-standard", "Standard", false))
            .child(row("lg-select-express", "Express", true)),
        )
}

pub(crate) fn button_group() -> Div {
    h_flex()
        .gap(8.0)
        .items_center()
        .child(
            glass("lg-group-back", GlassStyle::tinted(FG), 36.0, 36.0, 18.0)
                .child(label_text("←", 14.0, WHITE)),
        )
        .child(
            glass("lg-group-pair", GlassStyle::regular(), 116.0, 36.0, 18.0)
                .gap(10.0)
                .child(label_text("Archive", 12.0, FG))
                .child(div().w(1.0).h(16.0).bg(Color::rgba_u8(0, 0, 0, 0.1)))
                .child(label_text("Report", 12.0, FG)),
        )
        .child(
            glass("lg-group-more", GlassStyle::clear(), 36.0, 36.0, 18.0)
                .child(label_text("⋯", 14.0, FG)),
        )
}

/// A glass menu panel with `items` (`(label, destructive)`).
pub(crate) fn menu_panel(id: &str, w: f32, items: &[(&str, bool)]) -> Div {
    let mut panel = lift(
        v_flex()
            .id(id.to_owned())
            .w(w)
            .p(5.0)
            .gap(1.0)
            .rounded(16.0)
            .glass(GlassStyle::regular()),
    );
    for (label, destructive) in items {
        panel = panel.child(
            h_flex()
                .w_full()
                .h(26.0)
                .px(10.0)
                .items_center()
                .child(label_text(label, 12.0, if *destructive { RED } else { FG })),
        );
    }
    panel
}

pub(crate) fn dropdown_menu() -> Div {
    h_flex()
        .gap(10.0)
        .items_start()
        .child(pill("lg-dropdown-trigger", "Options ›", 92.0))
        .child(menu_panel(
            "lg-dropdown-menu",
            104.0,
            &[("Rename", false), ("Duplicate", false), ("Delete", true)],
        ))
}

pub(crate) fn popover() -> Div {
    lift(
        v_flex()
            .id("lg-popover")
            .w(184.0)
            .p(12.0)
            .gap(6.0)
            .rounded(20.0)
            .glass(GlassStyle::regular()),
    )
    .child(label_text("Remind me", 13.5, FG))
    .child(caption("One notification, then quiet."))
    .child(pill("lg-popover-hour", "⏰  In an hour", 160.0))
}

pub(crate) fn menu() -> Div {
    h_flex()
        .gap(10.0)
        .items_start()
        .child(
            glass("lg-menu-more", GlassStyle::regular(), 36.0, 36.0, 18.0)
                .child(label_text("⋯", 14.0, FG)),
        )
        .child(menu_panel(
            "lg-menu-panel",
            130.0,
            &[
                ("Save to library", false),
                ("Move to  ›", false),
                ("Delete", true),
            ],
        ))
}

pub(crate) fn search() -> Div {
    h_flex()
        .gap(6.0)
        .items_center()
        .child(
            glass("lg-search-field", GlassStyle::regular(), 120.0, 36.0, 18.0)
                .justify_start()
                .px(12.0)
                .child(label_text("Search", 12.5, MUTED)),
        )
        .child(
            glass("lg-search-apps", GlassStyle::regular(), 30.0, 30.0, 15.0)
                .child(label_text("+", 13.0, FG)),
        )
        .child(
            glass("lg-search-people", GlassStyle::regular(), 30.0, 30.0, 15.0)
                .child(label_text("@", 11.5, FG)),
        )
}

pub(crate) fn input() -> Div {
    v_flex()
        .gap(6.0)
        .child(label_text("Email", 11.5, FG))
        .child(
            h_flex()
                .gap(6.0)
                .child(
                    glass("lg-input-field", GlassStyle::regular(), 124.0, 34.0, 17.0)
                        .justify_start()
                        .px(12.0)
                        .child(label_text("you@example.com", 11.5, MUTED)),
                )
                .child(pill("lg-input-go", "Join", 56.0)),
        )
}

pub(crate) fn dialog() -> Div {
    lift(
        v_flex()
            .id("lg-dialog")
            .w(190.0)
            .p(14.0)
            .gap(8.0)
            .rounded(22.0)
            .glass(GlassStyle::regular()),
    )
    .child(label_text("Rename Board", 14.0, FG))
    .child(caption("Everyone will see the new name."))
    .child(
        h_flex()
            .gap(6.0)
            .justify_end()
            .child(pill("lg-dialog-cancel", "Cancel", 66.0))
            .child(
                h_flex()
                    .id("lg-dialog-save")
                    .w(56.0)
                    .h(36.0)
                    .rounded(18.0)
                    .bg(FG)
                    .items_center()
                    .justify_center()
                    .child(label_text("Save", 12.5, WHITE)),
            ),
    )
}

pub(crate) const ACCORDION: [(&str, &str); 3] = [
    ("Shahada", "The testimony of faith."),
    ("Salah", "Five prayers a day, facing the Kaaba."),
    ("Zakat", "A fortieth of a year's savings, given."),
];

pub(crate) fn accordion(open: usize) -> Div {
    let mut list = v_flex().gap(6.0).w(180.0);
    for (i, (title, body)) in ACCORDION.iter().enumerate() {
        let id = format!("lg-accordion-{i}");
        list = list.child(if i == open {
            lift(
                v_flex()
                    .id(id)
                    .w(180.0)
                    .p(10.0)
                    .gap(4.0)
                    .rounded(16.0)
                    .glass(GlassStyle::regular()),
            )
            .child(label_text(&format!("−  {title}"), 12.5, FG))
            .child(caption(body))
        } else {
            glass(&id, GlassStyle::regular(), 110.0, 30.0, 15.0)
                .justify_start()
                .px(10.0)
                .child(label_text(&format!("+  {title}"), 12.0, FG))
        });
    }
    list
}

pub(crate) fn toast() -> Div {
    v_flex()
        .gap(0.0)
        .items_center()
        .child(
            glass("lg-toast", GlassStyle::regular(), 196.0, 48.0, 18.0)
                .justify_between()
                .px(12.0)
                .child(
                    v_flex()
                        .child(label_text("Event created", 12.5, FG))
                        .child(caption("Friday at 10:00")),
                )
                .child(pill("lg-toast-undo", "Undo", 54.0).h(28.0)),
        )
        .child(
            div()
                .w(180.0)
                .h(8.0)
                .rounded(6.0)
                .bg(Color::rgba_u8(255, 255, 255, 0.55)),
        )
}

pub(crate) fn sweep() -> Div {
    v_flex()
        .gap(10.0)
        .items_center()
        .child(text("$48.00").size(26.0).weight(700).color(FG))
        .child(
            lift(
                h_flex()
                    .id("lg-sweep-pay")
                    .w(124.0)
                    .h(38.0)
                    .rounded(19.0)
                    .bg(FG)
                    .px(14.0)
                    .items_center()
                    .justify_between(),
            )
            .child(label_text("Pay now", 12.5, WHITE))
            .child(label_text("↑", 13.0, WHITE)),
        )
        .child(
            h_flex()
                .w(124.0)
                .h(6.0)
                .rounded(3.0)
                .overflow_hidden()
                .children(
                    [BLUE, GREEN, Color::rgb_u8(255, 214, 10), RED]
                        .map(|c| div().flex_1().h(6.0).bg(c)),
                ),
        )
}
