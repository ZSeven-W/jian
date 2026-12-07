//! Drag and toggle demos of the mobile demo's cards (Slide to Confirm,
//! Slider, Switch, Checkbox, Select, Button Group, Menu).

use jian_ui::prelude::*;

use crate::glass_icons as ic;
use crate::mobile_demo_cards::{caption, ORANGE, RED, WHITE};
use crate::mobile_demo_motion::{ease_in_out, lerp, ramp, spring, squash, velocity, wobble};
use crate::tab_glass_parts::{glass, label_text, lift, BLUE, FG, MUTED};

pub fn slide_to_confirm(lt: f32) -> Div {
    let slid = |lt: f32| ramp(lt, 0.35, 1.0);
    let x = slid(lt);
    let done = lt > 1.45;
    let track_w = 250.0;
    let travel = track_w - 60.0;
    // Grabbed: the thumb swells; dragged: it stretches along the track.
    let grab = ramp(lt, 0.25, 0.15) * (1.0 - ramp(lt, 1.35, 0.15));
    let (along, across) = squash(velocity(|t| slid(t) * travel, lt), 0.0011);
    let size = 52.0 * (1.0 + 0.16 * grab);
    let settle = wobble(lt, 1.45, 2.6, 5.0);
    let (tw, th) = (
        size * along * (1.0 + 0.08 * settle),
        size * across * (1.0 - 0.06 * settle),
    );
    let thumb = if done {
        h_flex()
            .id("m-slide-thumb")
            .w(tw)
            .h(th)
            .rounded(th / 2.0)
            .bg(Color::rgb_u8(28, 28, 30))
            .items_center()
            .justify_center()
            .child(icon(ic::CHECK).size(22.0).color(WHITE).stroke(2.5))
    } else {
        glass("m-slide-thumb", GlassStyle::regular(), tw, th, th / 2.0)
            .child(div().w(14.0).h(14.0).rounded(3.0).bg(FG))
    };
    let label = if done {
        label_text("Stopped", 15.0, FG)
    } else {
        text("Slide to stop".to_owned())
            .size(15.0)
            .weight(600)
            .color(Color::rgba_u8(0, 0, 0, 0.32 * (1.0 - x)))
    };
    v_flex()
        .items_center()
        .gap(10.0)
        .child(text("10:51").size(38.0).weight(700).color(FG))
        .child(
            h_flex()
                .w(track_w)
                .h(46.0)
                .rounded(23.0)
                .bg(ORANGE)
                .items_center()
                .justify_center()
                .child(label_text("Snooze", 15.0, WHITE)),
        )
        .child(
            div()
                .relative()
                .w(track_w)
                .h(60.0)
                .rounded(30.0)
                .bg(Color::rgba_u8(0, 0, 0, if done { 0.0 } else { 0.07 }))
                .child(
                    h_flex()
                        .absolute()
                        .top(0.0)
                        .left(if done { 0.0 } else { 70.0 })
                        .w(if done { track_w - 70.0 } else { track_w - 80.0 })
                        .h(60.0)
                        .items_center()
                        .justify_center()
                        .child(label),
                )
                .child(
                    thumb
                        .absolute()
                        .top(30.0 - th / 2.0)
                        .left(4.0 + travel * x + 26.0 - tw / 2.0),
                ),
        )
}

pub fn slider(lt: f32) -> Div {
    let held = ramp(lt, 0.3, 0.15) * (1.0 - ramp(lt, 1.45, 0.2));
    let value = |lt: f32| lerp(0.29, 0.72, ramp(lt, 0.35, 1.1));
    let v = value(lt);
    let track_w = 230.0;
    let fill = track_w * v;
    // Held, the pill opens into a wide clear lens; moving, it stretches.
    let (along, across) = squash(velocity(|t| value(t) * track_w, lt), 0.0012);
    let settle = wobble(lt, 1.65, 2.8, 5.5);
    let tw = lerp(40.0, 66.0, held) * along * (1.0 + 0.1 * settle);
    let th = lerp(24.0, 36.0, held) * across * (1.0 - 0.08 * settle);
    let lens = if held > 0.5 {
        GlassStyle::clear().with_refraction(24.0).with_frost(0.0)
    } else {
        GlassStyle::regular()
    };
    v_flex()
        .w(track_w + 60.0)
        .gap(14.0)
        .child(
            h_flex()
                .justify_between()
                .child(label_text("Brightness", 13.0, FG))
                .child(caption(&format!("{}", (v * 100.0).round()), 13.0)),
        )
        .child(
            h_flex()
                .gap(12.0)
                .items_center()
                .child(icon(ic::MOON).size(15.0).color(MUTED))
                .child(
                    div()
                        .relative()
                        .w(track_w)
                        .h(40.0)
                        .child(
                            div()
                                .absolute()
                                .top(16.0)
                                .left(0.0)
                                .w(track_w)
                                .h(8.0)
                                .rounded(4.0)
                                .bg(Color::rgba_u8(0, 0, 0, 0.12)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(16.0)
                                .left(0.0)
                                .w(fill)
                                .h(8.0)
                                .rounded(4.0)
                                .bg(BLUE),
                        )
                        .child(
                            glass("m-slider-thumb", lens, tw, th, th / 2.0)
                                .absolute()
                                .top(20.0 - th / 2.0)
                                .left(fill - tw / 2.0),
                        ),
                )
                .child(icon(ic::SUN).size(16.0).color(MUTED)),
        )
}

pub fn switch(lt: f32) -> Div {
    let pos = |lt: f32| ramp(lt, 0.55, 0.32);
    let x = pos(lt);
    let crossing = x > 0.04 && x < 0.96;
    let track = Color {
        r: lerp(0.0, BLUE.r, x),
        g: lerp(0.0, BLUE.g, x),
        b: lerp(0.0, BLUE.b, x),
        a: lerp(0.14, 1.0, x),
    };
    // Crossing, the knob swells into clear glass and stretches; it lands
    // with a jiggle.
    let swell = (x * std::f32::consts::PI).sin();
    let (along, _) = squash(velocity(|t| pos(t) * 26.0, lt), 0.004);
    let land = wobble(lt, 0.87, 3.0, 6.0);
    let kh = (28.0 + 6.0 * swell) * (1.0 - 0.05 * land);
    let kw = (32.0 + 10.0 * swell) * along.min(1.35) * (1.0 + 0.07 * land);
    let knob = glass(
        "m-switch-knob",
        if crossing {
            GlassStyle::clear()
        } else {
            GlassStyle::regular()
        },
        kw,
        kh,
        kh / 2.0,
    );
    let travel = 60.0 - 6.0 - 32.0;
    h_flex()
        .gap(14.0)
        .items_center()
        .child(
            div()
                .relative()
                .w(60.0)
                .h(34.0)
                .rounded(17.0)
                .bg(track)
                .child(
                    knob.absolute()
                        .top(17.0 - kh / 2.0)
                        .left(3.0 + travel * x + 16.0 - kw / 2.0),
                ),
        )
        .child(
            v_flex()
                .gap(2.0)
                .child(label_text("Notifications", 14.0, FG))
                .child(caption("Banners and sounds", 12.0)),
        )
}

pub fn checkbox(lt: f32) -> Div {
    let mark = |id: &str, on: bool, round: bool| {
        let r = if round { 13.0 } else { 8.0 };
        if on {
            glass(id, GlassStyle::tinted(BLUE), 26.0, 26.0, r)
                .child(icon(ic::CHECK).size(16.0).color(WHITE).stroke(3.0))
        } else {
            glass(id, GlassStyle::clear(), 26.0, 26.0, r)
        }
    };
    let row = |id: &str, label: &str, on: bool, round: bool| {
        h_flex()
            .gap(12.0)
            .items_center()
            .child(mark(id, on, round))
            .child(label_text(label, 14.0, FG))
    };
    v_flex()
        .gap(14.0)
        .child(row(
            "m-check-remember",
            "Remember this device",
            lt < 0.55,
            false,
        ))
        .child(row("m-check-circle", "Circle", lt >= 1.35, true))
}

pub fn select(lt: f32) -> Div {
    // The list swells out of the field on a glass neck that stretches,
    // thins and snaps; picking Express folds it back.
    let open = if lt < 1.5 {
        spring(lt, 0.45, 0.55)
    } else {
        1.0 - ease_in_out((lt - 1.5) / 0.35)
    };
    let picked = lt >= 1.5;
    let rows = ["Standard", "Express", "Same day"];
    let list_h = 118.0 * open.max(0.0);
    let list_w = 220.0 * lerp(0.55, 1.0, open.clamp(0.0, 1.2));
    let mut list = lift(
        v_flex()
            .id("m-select-list")
            .w(list_w)
            .h(list_h)
            .p(6.0)
            .gap(2.0)
            .rounded(20.0)
            .glass(GlassStyle::regular())
            .overflow_hidden()
            .opacity(open.clamp(0.0, 1.0)),
    );
    for (i, r) in rows.iter().enumerate() {
        let hit = i == 1 && (picked || (lt > 1.35 && lt < 1.5));
        list = list.child(
            h_flex()
                .w_full()
                .h(34.0)
                .px(12.0)
                .rounded(12.0)
                .items_center()
                .bg(if hit {
                    Color::rgba_u8(0, 0, 0, 0.06)
                } else {
                    Color::rgba_u8(0, 0, 0, 0.0)
                })
                .child(label_text(r, 14.0, FG)),
        );
    }
    // The neck: widest as the list leaves, gone once it has snapped free.
    let neck = (open.clamp(0.0, 1.0) * std::f32::consts::PI).sin() * (1.0 - ramp(lt, 0.85, 0.12));
    let field_jelly = wobble(lt, 0.45, 2.8, 6.0);
    let mut stage = div().relative().w(220.0).h(200.0).child(
        div()
            .absolute()
            .top(0.0)
            .left(0.0)
            .child(label_text("Delivery", 13.0, FG)),
    );
    if neck > 0.02 {
        let nw = lerp(30.0, 90.0, neck);
        stage = stage.child(
            glass("m-select-neck", GlassStyle::regular(), nw, 18.0, 9.0)
                .absolute()
                .top(64.0)
                .left(110.0 - nw / 2.0),
        );
    }
    stage
        .child(
            glass(
                "m-select-field",
                GlassStyle::regular(),
                220.0 * (1.0 + 0.03 * field_jelly),
                42.0 * (1.0 - 0.04 * field_jelly),
                21.0,
            )
            .absolute()
            .top(26.0)
            .left(-3.3 * field_jelly)
            .justify_between()
            .px(16.0)
            .child(label_text(
                if picked { "Express" } else { "Choose a speed" },
                14.0,
                FG,
            ))
            .child(icon(ic::CHEVRON_DOWN).size(14.0).color(MUTED)),
        )
        .child(list.absolute().top(76.0).left(110.0 - list_w / 2.0))
}

pub fn button_group(lt: f32) -> Div {
    // Tap the flag at 0.5: "Report" slides out beside it and the body makes
    // room. Tap the dots at 1.35: their glass swells down into a menu.
    let reveal = spring(lt, 0.5, 0.45);
    let report_w = lerp(0.0, 50.0, reveal.clamp(0.0, 1.2)).max(0.0);
    let open = spring(lt, 1.4, 0.5).max(0.0);
    let show = ramp(open, 0.6, 0.4);
    let pair = glass(
        "m-group-pair",
        GlassStyle::regular(),
        84.0 + report_w,
        40.0,
        20.0,
    )
    .gap(12.0)
    .child(icon(ic::ARCHIVE).size(15.0).color(FG))
    .child(icon(ic::FLAG).size(15.0).color(FG))
    .child(
        div()
            .w(report_w)
            .overflow_hidden()
            .child(label_text("Report", 13.0, FG).size(13.0)),
    );
    let row = h_flex()
        .gap(8.0)
        .items_center()
        .child(
            glass("m-group-back", GlassStyle::tinted(FG), 40.0, 40.0, 20.0)
                .child(icon(ic::ARROW_LEFT).size(16.0).color(WHITE)),
        )
        .child(pair)
        .child(
            glass("m-group-snooze", GlassStyle::clear(), 40.0, 40.0, 20.0)
                .child(icon(ic::CLOCK).size(15.0).color(FG)),
        )
        .child(
            glass("m-group-more", GlassStyle::regular(), 40.0, 40.0, 20.0)
                .opacity(1.0 - 0.6 * open.min(1.0))
                .child(icon(ic::MORE).size(16.0).color(FG).stroke(3.0)),
        );
    let mut s = div()
        .relative()
        .w(300.0)
        .h(200.0)
        .child(row.absolute().top(24.0).left(0.0));
    if open > 0.02 {
        let rows = [
            (ic::MAIL, "Mark as read", FG),
            (ic::FLAG, "Add label", FG),
            (ic::BELL, "Mute thread", FG),
            (ic::TRASH, "Delete", RED),
        ];
        let mut menu = lift(
            v_flex()
                .id("m-group-menu")
                .w(lerp(40.0, 170.0, open))
                .h(lerp(40.0, 150.0, open))
                .p(6.0)
                .gap(1.0)
                .rounded(lerp(20.0, 20.0, open))
                .glass(GlassStyle::regular())
                .overflow_hidden(),
        );
        for (d, label, color) in rows {
            menu = menu.child(
                h_flex()
                    .w_full()
                    .h(33.0)
                    .px(10.0)
                    .gap(10.0)
                    .items_center()
                    .opacity(show)
                    .child(icon(d).size(14.0).color(color))
                    .child(label_text(label, 13.0, color)),
            );
        }
        s = s.child(
            menu.absolute()
                .top(70.0)
                .left(lerp(260.0, 130.0, open.min(1.0))),
        );
    }
    s
}

pub fn menu(lt: f32) -> Div {
    let open = spring(lt, 0.5, 0.5);
    let items = [
        (ic::HEART, "Save to library", FG),
        (ic::SHARE, "Share", FG),
        (ic::DOWNLOAD, "Download", FG),
        (ic::TRASH, "Delete", RED),
    ];
    let h = 156.0 * open.max(0.0);
    let mut panel = lift(
        v_flex()
            .id("m-menu-panel")
            .w(190.0)
            .h(h)
            .p(6.0)
            .gap(2.0)
            .rounded(22.0)
            .glass(GlassStyle::regular())
            .overflow_hidden()
            .opacity(open.clamp(0.0, 1.0)),
    );
    for (d, label, color) in items {
        panel = panel.child(
            h_flex()
                .w_full()
                .h(34.0)
                .px(12.0)
                .items_center()
                .gap(10.0)
                .child(icon(d).size(14.0).color(color))
                .child(label_text(label, 14.0, color)),
        );
    }
    div()
        .relative()
        .w(260.0)
        .h(200.0)
        .child(
            glass("m-menu-more", GlassStyle::regular(), 46.0, 46.0, 23.0)
                .absolute()
                .top(18.0)
                .left(0.0)
                .opacity(1.0 - open.clamp(0.0, 1.0) * 0.6)
                .child(icon(ic::MORE).size(17.0).color(FG).stroke(3.0)),
        )
        .child(panel.absolute().top(18.0).left(56.0))
}
