//! The animated component cards of the Liquid Glass mobile demo. Each card
//! is a pure function of its local time `lt`: seconds since the page settled
//! on it (negative before), so it plays its demo while it is centred.

use jian_ui::prelude::*;

use crate::mobile_demo_motion::{ease_in_out, lerp, press, ramp, spring};
use crate::tab_glass_parts::{glass, label_text, lift, BLUE, FG, MUTED};

pub const CARD_W: f32 = 358.0;
pub const STAGE_H: f32 = 224.0;
pub const INFO_H: f32 = 92.0;
pub const CARD_H: f32 = STAGE_H + INFO_H;

const STAGE: Color = Color::rgb_u8(236, 236, 239);
const CARD: Color = Color::rgb_u8(244, 244, 246);
const WHITE: Color = Color::rgb_u8(255, 255, 255);
const ORANGE: Color = Color::rgb_u8(255, 106, 0);
const GREEN: Color = Color::rgb_u8(48, 196, 89);
const RED: Color = Color::rgb_u8(229, 72, 77);
const PILLS: [Color; 6] = [
    Color::rgb_u8(10, 132, 255),
    Color::rgb_u8(255, 107, 61),
    Color::rgb_u8(48, 209, 88),
    Color::rgb_u8(255, 55, 95),
    Color::rgb_u8(255, 214, 10),
    Color::rgb_u8(191, 90, 242),
];

/// A tap the touch indicator shows: local time and point in the stage.
#[derive(Debug, Clone, Copy)]
pub struct Tap {
    pub at: f32,
    /// `at` .. `until`: the finger stays down (a drag when `to` differs).
    pub until: f32,
    pub from: (f32, f32),
    pub to: (f32, f32),
}

const fn tap(at: f32, x: f32, y: f32) -> Tap {
    Tap {
        at,
        until: at + 0.18,
        from: (x, y),
        to: (x, y),
    }
}

const fn drag(at: f32, until: f32, from: (f32, f32), to: (f32, f32)) -> Tap {
    Tap {
        at,
        until,
        from,
        to,
    }
}

/// Name, one-line description and taps of each card, in page order.
pub const CARDS: [(&str, &str, &[Tap]); 12] = [
    (
        "Button",
        "Swells under the pointer; bends the page behind it.",
        &[tap(0.5, 179.0, 112.0)],
    ),
    (
        "Action Button",
        "One droplet: melts into the body on press, and stays.",
        &[tap(0.45, 248.0, 100.0)],
    ),
    (
        "Tabs",
        "The selection travels as a lens that magnifies.",
        &[tap(0.5, 290.0, 178.0), tap(1.5, 68.0, 178.0)],
    ),
    (
        "Badge",
        "Its text flows through the glass; the rim bends each letter.",
        &[],
    ),
    (
        "Slide to Confirm",
        "Drag the glass thumb to the end to confirm.",
        &[drag(0.35, 1.35, (90.0, 172.0), (282.0, 172.0))],
    ),
    (
        "Card",
        "Holds its content; its rim bends what slides behind.",
        &[],
    ),
    (
        "Slider",
        "The pill opens into a wide lens while it is held.",
        &[drag(0.35, 1.45, (150.0, 118.0), (262.0, 118.0))],
    ),
    (
        "Switch",
        "The knob swells into clear glass as it crosses.",
        &[tap(0.5, 128.0, 112.0)],
    ),
    (
        "Checkbox",
        "A cap of clear glass over every mark.",
        &[tap(0.5, 112.0, 96.0), tap(1.3, 112.0, 130.0)],
    ),
    (
        "Select",
        "The list swells out of the button on a neck that snaps.",
        &[tap(0.4, 179.0, 70.0), tap(1.45, 120.0, 160.0)],
    ),
    (
        "Button Group",
        "Related actions share one body of glass.",
        &[tap(0.5, 147.0, 112.0)],
    ),
    (
        "Menu",
        "The button's own glass pours down into the menu.",
        &[tap(0.45, 92.0, 64.0)],
    ),
];

fn caption(s: &str, size: f32) -> TextElement {
    text(s.to_owned()).size(size).weight(500).color(MUTED)
}

/// A card: a grid stage holding `demo`, then its name, line and arrow.
pub fn card(index: usize, demo: Div) -> Div {
    let (name, line, _) = CARDS[index];
    let grid_v = (0..10).map(|i| {
        div()
            .absolute()
            .top(0.0)
            .left(19.0 + i as f32 * 40.0)
            .w(1.0)
            .h(STAGE_H)
            .bg(Color::rgba_u8(0, 0, 0, 0.055))
    });
    let grid_h = (0..6).map(|i| {
        div()
            .absolute()
            .top(12.0 + i as f32 * 40.0)
            .left(0.0)
            .w(CARD_W)
            .h(1.0)
            .bg(Color::rgba_u8(0, 0, 0, 0.055))
    });
    v_flex()
        .id(format!("mobile-card-{index}"))
        .w(CARD_W)
        .h(CARD_H)
        .rounded(30.0)
        .bg(CARD)
        .overflow_hidden()
        .child(
            div()
                .relative()
                .w(CARD_W)
                .h(STAGE_H)
                .bg(STAGE)
                .overflow_hidden()
                .children(grid_v)
                .children(grid_h)
                .child(
                    h_flex()
                        .absolute()
                        .top(0.0)
                        .left(0.0)
                        .w(CARD_W)
                        .h(STAGE_H)
                        .items_center()
                        .justify_center()
                        .child(demo),
                ),
        )
        .child(
            h_flex()
                .w(CARD_W)
                .h(INFO_H)
                .px(20.0)
                .items_center()
                .justify_between()
                .child(
                    v_flex()
                        .w(260.0)
                        .gap(4.0)
                        .child(text(name.to_owned()).size(17.0).weight(700).color(FG))
                        .child(caption(line, 12.5)),
                )
                .child(
                    h_flex()
                        .w(32.0)
                        .h(32.0)
                        .rounded(16.0)
                        .bg(Color::rgba_u8(0, 0, 0, 0.05))
                        .items_center()
                        .justify_center()
                        .child(label_text("→", 13.0, FG)),
                ),
        )
}

/// Three dots pulsing in turn: the kit's spinner, without a rotating arc.
fn working_dots(lt: f32, color: Color) -> Div {
    h_flex().gap(3.0).children((0..3).map(move |i| {
        let k = ((lt * 3.0 - i as f32 * 0.33).rem_euclid(1.0) * std::f32::consts::TAU).sin();
        div().w(5.0).h(5.0).rounded(2.5).bg(Color {
            a: 0.35 + 0.65 * (0.5 + 0.5 * k),
            ..color
        })
    }))
}

pub fn button(lt: f32) -> Div {
    let swell = press(lt, 0.5, 0.18, 0.5);
    let (w, h) = (lerp(108.0, 120.0, swell), lerp(44.0, 50.0, swell));
    glass("m-button-play", GlassStyle::regular(), w, h, h / 2.0).child(label_text("Play", 15.0, FG))
}

pub fn action_button(lt: f32) -> Div {
    let merge = ramp(lt, 0.5, 0.45);
    let working = lt > 0.95 && lt < 2.6;
    let done = lt >= 2.6;
    let gap = lerp(8.0, -46.0, merge);
    let body_w = if done {
        150.0
    } else {
        lerp(196.0, 168.0, merge)
    };
    let tint = if done { GREEN } else { BLUE };
    let label = if done {
        "Deployed"
    } else if working || merge > 0.6 {
        "Deploying"
    } else {
        "Deploy to production"
    };
    let mut body = glass(
        "m-action-body",
        GlassStyle::tinted(tint),
        body_w,
        46.0,
        23.0,
    )
    .child(label_text(label, 14.0, WHITE));
    if working {
        body = body.child(working_dots(lt, WHITE));
    }
    let mut row = h_flex().items_center().child(body);
    if merge < 1.0 {
        let d = lerp(46.0, 30.0, merge);
        row = row.child(div().w(gap.max(-46.0)).h(1.0)).child(
            glass("m-action-drop", GlassStyle::tinted(BLUE), d, d, d / 2.0)
                .child(label_text("→", 15.0, WHITE)),
        );
    }
    v_flex()
        .items_center()
        .gap(14.0)
        .child(row)
        .child(caption("Start over", 12.0))
}

const TAB_LABELS: [&str; 4] = ["Day", "Week", "Month", "Year"];
const TAB_VALUES: [(&str, &str); 4] = [
    ("7.3", "Distance today"),
    ("52.1", "Distance this week"),
    ("214", "Distance this month"),
    ("2,480", "Distance this year"),
];

/// A number that rolls up from `from` to `to` as `x` goes 0 to 1.
fn rolling(from: &str, to: &str, x: f32) -> Div {
    let h = 52.0;
    div()
        .relative()
        .w(150.0)
        .h(h)
        .overflow_hidden()
        .child(
            h_flex()
                .absolute()
                .top(-h * x)
                .left(0.0)
                .w(150.0)
                .h(h)
                .justify_center()
                .opacity(1.0 - x)
                .child(text(from.to_owned()).size(46.0).weight(700).color(FG)),
        )
        .child(
            h_flex()
                .absolute()
                .top(h * (1.0 - x))
                .left(0.0)
                .w(150.0)
                .h(h)
                .justify_center()
                .opacity(x)
                .child(text(to.to_owned()).size(46.0).weight(700).color(FG)),
        )
}

pub fn tabs(lt: f32) -> Div {
    // Week, then Year (tap at 0.5), then Day (tap at 1.5).
    let to_year = spring(lt, 0.55, 0.5);
    let to_day = spring(lt, 1.55, 0.55);
    let lens = if lt < 1.55 {
        lerp(1.0, 3.0, to_year)
    } else {
        lerp(3.0, 0.0, to_day)
    };
    let (from, to, x) = if lt < 1.55 {
        (1, 3, ramp(lt, 0.55, 0.35))
    } else {
        (3, 0, ramp(lt, 1.55, 0.35))
    };
    let seg_w = 72.0;
    let mut track = div()
        .relative()
        .w(seg_w * 4.0 + 8.0)
        .h(42.0)
        .rounded(21.0)
        .bg(Color::rgba_u8(0, 0, 0, 0.06))
        .child(
            glass("m-tabs-lens", GlassStyle::regular(), seg_w, 34.0, 17.0)
                .absolute()
                .top(4.0)
                .left(4.0 + lens * seg_w),
        );
    for (i, label) in TAB_LABELS.iter().enumerate() {
        let near = 1.0 - (lens - i as f32).abs().min(1.0);
        track = track.child(
            h_flex()
                .absolute()
                .top(4.0)
                .left(4.0 + i as f32 * seg_w)
                .w(seg_w)
                .h(34.0)
                .items_center()
                .justify_center()
                .child(
                    text((*label).to_owned())
                        .size(13.0)
                        .weight(if near > 0.5 { 700 } else { 500 })
                        .color(if near > 0.5 { FG } else { MUTED }),
                ),
        );
    }
    v_flex()
        .items_center()
        .gap(6.0)
        .child(
            h_flex()
                .items_end()
                .gap(4.0)
                .child(rolling(TAB_VALUES[from].0, TAB_VALUES[to].0, x))
                .child(text("km").size(18.0).weight(500).color(MUTED)),
        )
        .child(caption(
            if x < 0.5 {
                TAB_VALUES[from].1
            } else {
                TAB_VALUES[to].1
            },
            12.5,
        ))
        .child(div().h(10.0))
        .child(track)
}

pub fn badge(lt: f32) -> Div {
    let flow = "New • Yeni • Neu • Nouveau • New • Yeni • ";
    let offset = (lt.max(0.0) * 26.0).rem_euclid(150.0);
    let badge = lift(
        div()
            .id("m-badge")
            .relative()
            .w(76.0)
            .h(22.0)
            .rounded(11.0)
            .glass(GlassStyle::tinted(Color::rgb_u8(255, 98, 44)))
            .overflow_hidden(),
    )
    .child(
        div()
            .absolute()
            .top(4.0)
            .left(6.0 - offset)
            .child(text(flow.to_owned()).size(10.5).weight(700).color(WHITE)),
    );
    div()
        .relative()
        .w(250.0)
        .h(110.0)
        .child(
            v_flex()
                .absolute()
                .top(8.0)
                .left(0.0)
                .w(250.0)
                .p(18.0)
                .gap(6.0)
                .rounded(20.0)
                .bg(Color::rgba_u8(255, 255, 255, 0.55))
                .child(text("December").size(20.0).weight(700).color(FG))
                .child(caption(
                    "Sliders, switches and checkboxes, now in liquid glass.",
                    12.0,
                )),
        )
        .child(badge.absolute().top(0.0).left(178.0))
}

pub fn slide_to_confirm(lt: f32) -> Div {
    let x = ramp(lt, 0.35, 1.0);
    let done = lt > 1.45;
    let track_w = 250.0;
    let travel = track_w - 60.0;
    let thumb = if done {
        h_flex()
            .id("m-slide-thumb")
            .w(52.0)
            .h(52.0)
            .rounded(26.0)
            .bg(Color::rgb_u8(28, 28, 30))
            .items_center()
            .justify_center()
            .child(label_text("OK", 13.0, WHITE))
    } else {
        glass("m-slide-thumb", GlassStyle::regular(), 52.0, 52.0, 26.0)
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
        .child(
            h_flex()
                .gap(6.0)
                .items_end()
                .child(text("10:51").size(38.0).weight(700).color(FG)),
        )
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
                .child(thumb.absolute().top(4.0).left(4.0 + travel * x)),
        )
}

pub fn card_demo(lt: f32) -> Div {
    let shift = lt.max(-2.0) * 34.0;
    let row = |k: usize, dir: f32| {
        h_flex()
            .absolute()
            .top(0.0)
            .left(-120.0 + (shift * dir).rem_euclid(108.0) - 108.0)
            .gap(12.0)
            .children(
                (0..8).map(move |i| div().w(96.0).h(46.0).rounded(23.0).bg(PILLS[(i + k) % 6])),
            )
    };
    let weather = lift(
        v_flex()
            .id("m-card-weather")
            .w(150.0)
            .h(150.0)
            .p(14.0)
            .rounded(26.0)
            .glass(GlassStyle::regular())
            .justify_between(),
    )
    .child(
        v_flex()
            .child(label_text("Istanbul", 12.5, FG))
            .child(text("16°").size(40.0).weight(300).color(FG)),
    )
    .child(
        v_flex()
            .child(label_text("Cloudy", 12.0, FG))
            .child(caption("H:19° L:15°", 11.0)),
    );
    div()
        .relative()
        .w(CARD_W)
        .h(STAGE_H)
        .child(
            div()
                .absolute()
                .top(58.0)
                .left(0.0)
                .w(CARD_W)
                .h(46.0)
                .child(row(0, 1.0)),
        )
        .child(
            div()
                .absolute()
                .top(116.0)
                .left(0.0)
                .w(CARD_W)
                .h(46.0)
                .child(row(3, -1.0)),
        )
        .child(weather.absolute().top(37.0).left(104.0))
}

pub fn slider(lt: f32) -> Div {
    let held = lt > 0.35 && lt < 1.45;
    let v = lerp(0.29, 0.72, ramp(lt, 0.35, 1.1));
    let track_w = 230.0;
    let fill = track_w * v;
    let (tw, th) = if held { (64.0, 34.0) } else { (40.0, 24.0) };
    let lens = if held {
        GlassStyle::clear().with_refraction(22.0)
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
                .child(label_text("−", 14.0, MUTED))
                .child(
                    div()
                        .relative()
                        .w(track_w)
                        .h(36.0)
                        .child(
                            div()
                                .absolute()
                                .top(14.0)
                                .left(0.0)
                                .w(track_w)
                                .h(8.0)
                                .rounded(4.0)
                                .bg(Color::rgba_u8(0, 0, 0, 0.12)),
                        )
                        .child(
                            div()
                                .absolute()
                                .top(14.0)
                                .left(0.0)
                                .w(fill)
                                .h(8.0)
                                .rounded(4.0)
                                .bg(BLUE),
                        )
                        .child(
                            glass("m-slider-thumb", lens, tw, th, th / 2.0)
                                .absolute()
                                .top(18.0 - th / 2.0)
                                .left(fill - tw / 2.0),
                        ),
                )
                .child(label_text("+", 14.0, MUTED)),
        )
}

pub fn switch(lt: f32) -> Div {
    let x = ramp(lt, 0.55, 0.32);
    let crossing = x > 0.05 && x < 0.95;
    let track = Color {
        r: lerp(0.0, BLUE.r, x),
        g: lerp(0.0, BLUE.g, x),
        b: lerp(0.0, BLUE.b, x),
        a: lerp(0.14, 1.0, x),
    };
    let (kw, kh) = if crossing { (40.0, 32.0) } else { (32.0, 28.0) };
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
                        .left(lerp(3.0, 57.0 - kw, x)),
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
            glass(id, GlassStyle::tinted(BLUE), 26.0, 26.0, r).child(
                div()
                    .w(10.0)
                    .h(10.0)
                    .rounded(if round { 5.0 } else { 3.0 })
                    .bg(WHITE),
            )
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
    let open = if lt < 1.5 {
        spring(lt, 0.45, 0.5)
    } else {
        1.0 - ease_in_out((lt - 1.5) / 0.35)
    };
    let picked = lt >= 1.5;
    let rows = ["Standard", "Express", "Same day"];
    let list_h = 118.0 * open.max(0.0);
    let mut list = lift(
        v_flex()
            .id("m-select-list")
            .w(220.0)
            .h(list_h)
            .p(6.0)
            .gap(2.0)
            .rounded(20.0)
            .glass(GlassStyle::regular())
            .overflow_hidden()
            .opacity(open.clamp(0.0, 1.0)),
    );
    for (i, r) in rows.iter().enumerate() {
        let hit = picked && i == 1 || (lt > 1.35 && lt < 1.5 && i == 1);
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
    v_flex()
        .w(220.0)
        .gap(8.0)
        .child(label_text("Delivery", 13.0, FG))
        .child(
            glass("m-select-field", GlassStyle::regular(), 220.0, 42.0, 21.0)
                .justify_between()
                .px(16.0)
                .child(label_text(
                    if picked { "Express" } else { "Choose a speed" },
                    14.0,
                    FG,
                ))
                .child(label_text("›", 14.0, MUTED)),
        )
        .child(list)
}

pub fn button_group(lt: f32) -> Div {
    let reveal = spring(lt, 0.5, 0.45);
    let report_w = lerp(0.0, 52.0, reveal.clamp(0.0, 1.2));
    h_flex()
        .gap(10.0)
        .items_center()
        .child(
            glass("m-group-back", GlassStyle::tinted(FG), 44.0, 44.0, 22.0)
                .child(label_text("←", 15.0, WHITE)),
        )
        .child(
            glass(
                "m-group-pair",
                GlassStyle::regular(),
                96.0 + report_w,
                44.0,
                22.0,
            )
            .gap(12.0)
            .child(label_text("Archive", 13.0, FG))
            .child(div().w(1.0).h(18.0).bg(Color::rgba_u8(0, 0, 0, 0.1)))
            .child(
                div()
                    .w(report_w.max(14.0))
                    .overflow_hidden()
                    .child(label_text(
                        if reveal > 0.4 { "Report" } else { "…" },
                        13.0,
                        FG,
                    )),
            ),
        )
        .child(
            glass("m-group-more", GlassStyle::clear(), 44.0, 44.0, 22.0)
                .child(label_text("⋯", 15.0, FG)),
        )
}

pub fn menu(lt: f32) -> Div {
    let open = spring(lt, 0.5, 0.5);
    let items = [
        ("Save to library", FG),
        ("Share", FG),
        ("Download", FG),
        ("Delete", RED),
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
    for (label, color) in items {
        panel = panel.child(
            h_flex()
                .w_full()
                .h(34.0)
                .px(12.0)
                .items_center()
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
                .child(label_text("⋯", 16.0, FG)),
        )
        .child(panel.absolute().top(18.0).left(56.0))
}

/// The demo of card `index` at local time `lt`.
pub fn demo(index: usize, lt: f32) -> Div {
    match index {
        0 => button(lt),
        1 => action_button(lt),
        2 => tabs(lt),
        3 => badge(lt),
        4 => slide_to_confirm(lt),
        5 => card_demo(lt),
        6 => slider(lt),
        7 => switch(lt),
        8 => checkbox(lt),
        9 => select(lt),
        10 => button_group(lt),
        _ => menu(lt),
    }
}
