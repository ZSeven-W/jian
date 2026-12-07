//! The animated component cards of the Liquid Glass mobile demo. Each card
//! is a pure function of its local time `lt`: seconds since the page settled
//! on it (negative before), so it plays its demo while it is centred.

use jian_ui::prelude::*;

use crate::mobile_demo_cards_drag as drag;
use crate::mobile_demo_cards_more as more;
use crate::mobile_demo_cards_press as press;
use crate::tab_glass_parts::{FG, MUTED};

pub const CARD_W: f32 = 358.0;
pub const STAGE_H: f32 = 224.0;
pub const INFO_H: f32 = 92.0;
pub const CARD_H: f32 = STAGE_H + INFO_H;

const STAGE: Color = Color::rgb_u8(236, 236, 239);
const CARD: Color = Color::rgb_u8(244, 244, 246);
pub(crate) const WHITE: Color = Color::rgb_u8(255, 255, 255);
pub(crate) const ORANGE: Color = Color::rgb_u8(255, 106, 0);
pub(crate) const GREEN: Color = Color::rgb_u8(48, 196, 89);
pub(crate) const RED: Color = Color::rgb_u8(229, 72, 77);
pub(crate) const PILLS: [Color; 6] = [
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
pub const CARDS: [(&str, &str, &[Tap]); 18] = [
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
        "Dropdown Menu",
        "Its button swells out into the menu, then folds back.",
        &[tap(0.45, 179.0, 112.0), tap(1.45, 179.0, 88.0)],
    ),
    (
        "Popover",
        "A small surface its button unfolds into, right where it is.",
        &[tap(0.45, 179.0, 112.0), tap(1.55, 179.0, 129.0)],
    ),
    (
        "Menu",
        "The button's own glass pours down into the menu.",
        &[tap(0.45, 92.0, 64.0)],
    ),
    (
        "Search",
        "Layers bud off its end as droplets; typing grows the results.",
        &[tap(0.4, 153.0, 112.0)],
    ),
    (
        "Dialog",
        "A pane of glass rises over the page while the page dims.",
        &[tap(0.45, 179.0, 112.0), tap(1.75, 259.0, 165.0)],
    ),
    (
        "Accordion",
        "One pill grows into a card while the others make room.",
        &[tap(0.5, 122.0, 90.0)],
    ),
    (
        "Toast",
        "Toasts arrive from the top and pile up behind the newest.",
        &[tap(0.4, 179.0, 150.0), tap(1.3, 179.0, 150.0)],
    ),
];

pub(crate) fn caption(s: &str, size: f32) -> TextElement {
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
                        .child(icon(crate::glass_icons::ARROW_RIGHT).size(15.0).color(FG)),
                ),
        )
}

/// Three dots pulsing in turn: the kit's spinner, without a rotating arc.
pub(crate) fn working_dots(lt: f32, color: Color) -> Div {
    h_flex().gap(3.0).children((0..3).map(move |i| {
        let k = ((lt * 3.0 - i as f32 * 0.33).rem_euclid(1.0) * std::f32::consts::TAU).sin();
        div().w(5.0).h(5.0).rounded(2.5).bg(Color {
            a: 0.35 + 0.65 * (0.5 + 0.5 * k),
            ..color
        })
    }))
}

/// The demo of card `index` at local time `lt`.
pub fn demo(index: usize, lt: f32) -> Div {
    match index {
        0 => press::button(lt),
        1 => press::action_button(lt),
        2 => press::tabs(lt),
        3 => press::badge(lt),
        4 => drag::slide_to_confirm(lt),
        5 => press::card_demo(lt),
        6 => drag::slider(lt),
        7 => drag::switch(lt),
        8 => drag::checkbox(lt),
        9 => drag::select(lt),
        10 => drag::button_group(lt),
        11 => more::dropdown_menu(lt),
        12 => more::popover(lt),
        13 => drag::menu(lt),
        14 => more::search(lt),
        15 => more::dialog(lt),
        16 => more::accordion(lt),
        _ => more::toast(lt),
    }
}
