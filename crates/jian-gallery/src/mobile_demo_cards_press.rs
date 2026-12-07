//! Press, merge and flow demos of the mobile demo's cards (Button, Action
//! Button, Tabs, Badge, Card).

use jian_ui::prelude::*;

use crate::glass_icons as ic;
use crate::mobile_demo_cards::{caption, working_dots, CARD_W, GREEN, PILLS, STAGE_H, WHITE};
use crate::mobile_demo_motion::{ease_in_out, lerp, ramp, spring, squash, velocity, wobble};
use crate::tab_glass_parts::{glass, label_text, lift, BLUE, FG, MUTED};

pub fn button(lt: f32) -> Div {
    // Pressed at 0.5: swells, then the glass jiggles back like jelly.
    let swell = if lt < 0.5 {
        0.0
    } else if lt < 0.66 {
        ease_in_out((lt - 0.5) / 0.16)
    } else {
        wobble(lt, 0.66, 2.6, 5.0)
    };
    let (w, h) = (108.0 * (1.0 + 0.2 * swell), 44.0 * (1.0 + 0.1 * swell));
    glass("m-button-play", GlassStyle::regular(), w, h, h / 2.0)
        .child(icon(ic::PLAY).size(14.0).color(FG))
        .child(label_text("Play", 15.0, FG))
}

pub fn action_button(lt: f32) -> Div {
    // The droplet melts into the body through a glass neck at 0.5, then the
    // body works and turns green; it wobbles each time it changes.
    let merge = ramp(lt, 0.5, 0.5);
    let working = lt > 1.0 && lt < 2.6;
    let done = lt >= 2.6;
    let tint = if done { GREEN } else { BLUE };
    let label = if done {
        "Deployed"
    } else if merge > 0.55 {
        "Deploying"
    } else {
        "Deploy to production"
    };
    let jelly = wobble(lt, 1.0, 2.4, 5.0) + wobble(lt, 2.6, 2.4, 5.0);
    let body_w = if done {
        150.0
    } else {
        lerp(200.0, 172.0, merge)
    } * (1.0 + 0.06 * jelly);
    let body_h = 46.0 * (1.0 - 0.04 * jelly);
    let (cw, ch) = (290.0, 60.0);
    let body_x = (cw - body_w) / 2.0 - lerp(26.0, 0.0, merge);
    let mut stage = div().relative().w(cw).h(ch);
    if merge < 1.0 {
        // The droplet travels into the body's right end, stretching as it goes.
        let d = lerp(46.0, 34.0, merge);
        let drop_x = |m: f32| lerp(body_x + body_w + 10.0, body_x + body_w - d, ease_in_out(m));
        let speed = velocity(|lt| drop_x(ramp(lt, 0.5, 0.5)), lt);
        let (along, across) = squash(speed, 0.0016);
        let (dw, dh) = (d * along, d * across);
        let dx = drop_x(merge);
        // The neck: a band of the same glass bridging body and droplet.
        let neck_w = (dx - (body_x + body_w) + dw * 0.6).max(0.0) + 24.0;
        let neck_h = lerp(14.0, 30.0, merge);
        stage = stage.child(
            glass(
                "m-action-neck",
                GlassStyle::tinted(BLUE),
                neck_w,
                neck_h,
                neck_h / 2.0,
            )
            .absolute()
            .top((ch - neck_h) / 2.0)
            .left(body_x + body_w - 20.0)
            .opacity((merge * 3.0).min(1.0)),
        );
        stage = stage.child(
            glass("m-action-drop", GlassStyle::tinted(BLUE), dw, dh, dh / 2.0)
                .absolute()
                .top((ch - dh) / 2.0)
                .left(dx)
                .child(icon(ic::ARROW_RIGHT).size(16.0).color(WHITE)),
        );
    }
    let mut body = glass(
        "m-action-body",
        GlassStyle::tinted(tint),
        body_w,
        body_h,
        body_h / 2.0,
    )
    .absolute()
    .top((ch - body_h) / 2.0)
    .left(body_x)
    .child(label_text(label, 14.0, WHITE));
    if done {
        body = body.child(icon(ic::CHECK).size(15.0).color(WHITE).stroke(2.5));
    }
    if working {
        body = body.child(working_dots(lt, WHITE));
    }
    v_flex()
        .items_center()
        .gap(10.0)
        .child(stage.child(body))
        .child(
            h_flex()
                .gap(6.0)
                .items_center()
                .child(icon(ic::ROTATE_CCW).size(12.0).color(MUTED))
                .child(caption("Start over", 12.0)),
        )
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
    // Week, then Year (tap at 0.5), then Day (tap at 1.5). The lens stretches
    // along its travel, thins out, and wobbles round when it lands.
    let lens_at = |lt: f32| {
        if lt < 1.55 {
            lerp(1.0, 3.0, spring(lt, 0.55, 0.5))
        } else {
            lerp(3.0, 0.0, spring(lt, 1.55, 0.55))
        }
    };
    let seg_w = 72.0;
    let lens = lens_at(lt);
    let speed = velocity(|t| lens_at(t) * seg_w, lt);
    let (along, across) = squash(speed, 0.0009);
    let land = wobble(lt, 1.05, 3.0, 6.0) + wobble(lt, 2.1, 3.0, 6.0);
    let lw = seg_w * along * (1.0 + 0.05 * land);
    let lh = 34.0 * across * (1.0 - 0.05 * land);
    let moving = speed.abs() > 40.0;
    let lens_glass = if moving {
        GlassStyle::clear().with_refraction(26.0).with_frost(0.0)
    } else {
        GlassStyle::regular()
    };
    let (from, to, x) = if lt < 1.55 {
        (1, 3, ramp(lt, 0.55, 0.35))
    } else {
        (3, 0, ramp(lt, 1.55, 0.35))
    };
    let lens_el = glass("m-tabs-lens", lens_glass, lw, lh, lh / 2.0)
        .absolute()
        .top(21.0 - lh / 2.0)
        .left(4.0 + lens * seg_w + (seg_w - lw) / 2.0);
    let mut track = div()
        .relative()
        .w(seg_w * 4.0 + 8.0)
        .h(42.0)
        .rounded(21.0)
        .bg(Color::rgba_u8(0, 0, 0, 0.06));
    // At rest the lens sits under the labels so the selected one stays
    // crisp; while it travels it rides over them, clear, bending each one.
    let mut lens_el = Some(lens_el);
    if !moving {
        track = track.child(lens_el.take().expect("lens"));
    }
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
    if let Some(lens_el) = lens_el {
        track = track.child(lens_el);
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
