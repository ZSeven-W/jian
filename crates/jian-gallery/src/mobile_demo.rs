//! Liquid Glass mobile demo: a 390 x 844 phone screen that plays a scripted
//! tour, after the liquid-glass kit's own site on a phone. A hero whose glass
//! thumb is slid to explore, a refracting glass band sweeping to the
//! component page, then the page scrolling card by card while each card's
//! glass component plays its demo, with a touch dot on every tap.
//!
//! The view is a pure function of [`MobileDemo::t`], so a recording renders
//! frame-exact (`tests/record_mobile_demo.rs`) and the desktop player just
//! advances `t` with the clock.

use jian_ui::prelude::*;

use crate::mobile_demo_cards::{self as cards, CARDS, CARD_H, CARD_W};
use crate::mobile_demo_motion::{dwell_scroll, lerp, ramp};
use crate::tab_glass_parts::{glass, label_text, FG, MUTED};

/// Logical size of the phone screen.
pub const SCREEN: (f32, f32) = (390.0, 844.0);
const HEADER_H: f32 = 56.0;
const PAGE_BG: Color = Color::rgb_u8(248, 248, 249);

/// When the hero thumb starts and finishes its slide.
const SLIDE: (f32, f32) = (1.0, 2.3);
/// The glass band's sweep across the screen; the page swaps in mid-way.
const SWEEP: (f32, f32) = (3.3, 4.5);
/// The page settles on the intro, then on each card for `DWELL` seconds.
const PAGE_START: f32 = 4.6;
const FIRST_CARD: f32 = 5.4;
const DWELL: f32 = 2.35;
const TRAVEL: f32 = 0.55;
const INTRO_H: f32 = 132.0;
const GAP: f32 = 14.0;

/// Total length of the tour.
pub fn duration() -> f32 {
    FIRST_CARD + DWELL * CARDS.len() as f32 + 0.4
}

/// When the page settles on card `i`.
pub fn card_start(i: usize) -> f32 {
    FIRST_CARD + DWELL * i as f32
}

fn card_y(i: usize) -> f32 {
    INTRO_H + i as f32 * (CARD_H + GAP)
}

fn viewport_h() -> f32 {
    SCREEN.1 - HEADER_H
}

fn page_scroll(t: f32) -> f32 {
    let mut stops = vec![0.0];
    let mut starts = vec![PAGE_START];
    for i in 0..CARDS.len() {
        stops.push((card_y(i) + CARD_H / 2.0 - viewport_h() / 2.0).max(0.0));
        starts.push(card_start(i));
    }
    dwell_scroll(t, &stops, &starts, TRAVEL)
}

/// The scripted tour at time `t` (seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MobileDemo {
    pub t: f32,
}

fn header() -> Div {
    h_flex()
        .absolute()
        .top(0.0)
        .left(0.0)
        .w(SCREEN.0)
        .h(HEADER_H)
        .px(20.0)
        .items_center()
        .justify_between()
        .bg(Color::rgba_u8(250, 250, 251, 0.92))
        .child(text("LiquidGlass").size(19.0).weight(700).color(FG))
        .child(
            h_flex()
                .gap(16.0)
                .items_center()
                .child(text("★ 852").size(12.5).weight(600).color(MUTED))
                .child(
                    div()
                        .w(14.0)
                        .h(14.0)
                        .rounded(7.0)
                        .border_1()
                        .border_color(MUTED),
                )
                .child(
                    div()
                        .w(16.0)
                        .h(12.0)
                        .rounded(3.0)
                        .border_1()
                        .border_color(MUTED),
                ),
        )
}

fn hero(t: f32) -> Div {
    let track_w = 320.0;
    let thumb = 66.0;
    let slid = ramp(t, SLIDE.0, SLIDE.1 - SLIDE.0);
    let opening = t > SLIDE.1 + 0.15;
    let blue = ramp(t, SLIDE.1 + 0.6, 0.35);
    let control = if opening {
        let disc = if blue > 0.5 {
            GlassStyle::tinted(Color::rgb_u8(90, 190, 255))
        } else {
            GlassStyle::regular()
        };
        h_flex()
            .w(track_w)
            .h(78.0)
            .gap(18.0)
            .items_center()
            .justify_end()
            .child(label_text("Opening", 17.0, FG))
            .child(
                glass("m-hero-disc", disc, thumb, thumb, thumb / 2.0).child(working_dots(
                    t,
                    if blue > 0.5 {
                        Color::rgb_u8(255, 255, 255)
                    } else {
                        FG
                    },
                )),
            )
    } else {
        div()
            .relative()
            .w(track_w)
            .h(78.0)
            .rounded(39.0)
            .bg(Color::rgba_u8(0, 0, 0, 0.06))
            .child(
                h_flex()
                    .absolute()
                    .top(0.0)
                    .left(90.0)
                    .w(track_w - 110.0)
                    .h(78.0)
                    .items_center()
                    .justify_center()
                    .child(
                        text("Slide to explore")
                            .size(17.0)
                            .weight(600)
                            .color(Color::rgba_u8(0, 0, 0, 0.45 * (1.0 - slid))),
                    ),
            )
            .child(
                glass(
                    "m-hero-thumb",
                    GlassStyle::regular(),
                    thumb,
                    thumb,
                    thumb / 2.0,
                )
                .absolute()
                .top(6.0)
                .left(6.0 + (track_w - thumb - 12.0) * slid)
                .child(label_text("›", 22.0, FG)),
            )
    };
    v_flex()
        .absolute()
        .top(HEADER_H)
        .left(0.0)
        .w(SCREEN.0)
        .h(viewport_h())
        .items_center()
        .justify_center()
        .gap(18.0)
        .child(
            v_flex()
                .items_center()
                .child(text("Glass that").size(46.0).weight(800).color(FG))
                .child(text("bends the page.").size(46.0).weight(800).color(FG)),
        )
        .child(
            text("Liquid glass components, drawn in wgpu.")
                .size(15.0)
                .weight(400)
                .color(MUTED),
        )
        .child(div().h(30.0))
        .child(control)
}

/// Three dots pulsing in turn.
fn working_dots(t: f32, color: Color) -> Div {
    h_flex().gap(4.0).children((0..3).map(move |i| {
        let k = ((t * 3.0 - i as f32 * 0.33).rem_euclid(1.0) * std::f32::consts::TAU).sin();
        div().w(6.0).h(6.0).rounded(3.0).bg(Color {
            a: 0.3 + 0.7 * (0.5 + 0.5 * k),
            ..color
        })
    }))
}

fn page(t: f32) -> Div {
    let scroll = page_scroll(t);
    let mut column = v_flex()
        .absolute()
        .top(-scroll)
        .left(16.0)
        .w(CARD_W)
        .gap(GAP)
        .child(
            v_flex()
                .w(CARD_W)
                .h(INTRO_H - GAP)
                .pt(16.0)
                .gap(8.0)
                .child(text("Components").size(30.0).weight(800).color(FG))
                .child(
                    text("Glass components drawn by jian on wgpu. Each one does one thing: press, merge, travel, flow, drag, hold.")
                        .size(14.0)
                        .weight(400)
                        .color(MUTED),
                ),
        );
    for i in 0..CARDS.len() {
        column = column.child(cards::card(i, cards::demo(i, t - card_start(i))));
    }
    div()
        .absolute()
        .top(HEADER_H)
        .left(0.0)
        .w(SCREEN.0)
        .h(viewport_h())
        .overflow_hidden()
        .child(column)
}

/// Where the finger is (screen px) and how firmly (0..1), if it is down.
fn touch(t: f32) -> Option<(f32, f32, f32)> {
    let fade = |t: f32, at: f32, until: f32| {
        let a = ramp(t, at - 0.12, 0.12);
        let b = 1.0 - ramp(t, until, 0.18);
        (a * b).clamp(0.0, 1.0)
    };
    // The hero thumb, dragged to the end of its track.
    let hero_y = HEADER_H + viewport_h() / 2.0 + 96.0;
    let k = fade(t, SLIDE.0, SLIDE.1);
    if k > 0.0 {
        let x = lerp(
            41.0 + 35.0,
            41.0 + 320.0 - 39.0,
            ramp(t, SLIDE.0, SLIDE.1 - SLIDE.0),
        );
        return Some((x, hero_y, k));
    }
    let scroll = page_scroll(t);
    for (i, (_, _, taps)) in CARDS.iter().enumerate() {
        let lt = t - card_start(i);
        for tap in taps.iter() {
            let k = fade(lt, tap.at, tap.until);
            if k > 0.0 {
                let p = ramp(lt, tap.at, (tap.until - tap.at).max(1e-3));
                let x = 16.0 + lerp(tap.from.0, tap.to.0, p);
                let y = HEADER_H + card_y(i) - scroll + lerp(tap.from.1, tap.to.1, p);
                return Some((x, y, k));
            }
        }
    }
    None
}

impl Render for MobileDemo {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.t;
        let swap = (SWEEP.0 + SWEEP.1) / 2.0;
        let mut screen = div()
            .id("mobile-demo")
            .relative()
            .w(SCREEN.0)
            .h(SCREEN.1)
            .bg(PAGE_BG)
            .overflow_hidden();
        screen = if t < swap {
            screen.child(hero(t))
        } else {
            screen.child(page(t))
        };
        // The sweep: a tall band of tinted, strongly refracting glass.
        if t > SWEEP.0 && t < SWEEP.1 {
            let x = lerp(SCREEN.0 + 40.0, -300.0, ramp(t, SWEEP.0, SWEEP.1 - SWEEP.0));
            screen = screen.child(
                div()
                    .absolute()
                    .top(-40.0)
                    .left(x)
                    .w(260.0)
                    .h(SCREEN.1 + 80.0)
                    .rounded(130.0)
                    .glass(GlassStyle {
                        body: (
                            Color::rgba_u8(140, 190, 255, 0.28),
                            Color::rgba_u8(90, 160, 255, 0.18),
                        ),
                        rim_glow: Color::rgba_u8(170, 210, 255, 0.8),
                        ..GlassStyle::clear().with_refraction(48.0).with_frost(10.0)
                    }),
            );
        }
        screen = screen.child(header());
        if let Some((x, y, k)) = touch(t) {
            let r = lerp(15.0, 13.0, k);
            screen = screen.child(
                div()
                    .absolute()
                    .top(y - r)
                    .left(x - r)
                    .w(r * 2.0)
                    .h(r * 2.0)
                    .rounded(r)
                    .bg(Color::rgba_u8(120, 170, 255, 0.22 * k))
                    .border_width(1.5)
                    .border_color(Color::rgba_u8(70, 130, 255, 0.55 * k)),
            );
        }
        screen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_settles_on_each_card_centred() {
        for i in 1..CARDS.len() {
            let t = card_start(i) + 0.8;
            let centre = HEADER_H + card_y(i) - page_scroll(t) + CARD_H / 2.0;
            assert!(
                (centre - (HEADER_H + viewport_h() / 2.0)).abs() < 1.0,
                "card {i}: {centre}"
            );
        }
    }

    #[test]
    fn the_finger_shows_up_for_the_hero_slide_and_the_taps() {
        assert!(touch(SLIDE.0 + 0.5).is_some());
        assert!(touch(SWEEP.0 + 0.1).is_none());
        let (_, _, taps) = CARDS[0];
        assert!(touch(card_start(0) + taps[0].at + 0.05).is_some());
        assert!(duration() > 30.0);
    }
}
