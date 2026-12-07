//! Overlay demos of the mobile demo's cards: glass that opens out of its own
//! button (Dropdown Menu, Popover, Search, Dialog, Accordion, Toast).

use jian_ui::prelude::*;

use crate::glass_icons as ic;
use crate::mobile_demo_cards::{caption, CARD_W, RED, STAGE_H, WHITE};
use crate::mobile_demo_motion::{ease_in_out, lerp, ramp, spring, squash, velocity, wobble};
use crate::tab_glass_parts::{glass, label_text, lift, FG, MUTED};

fn glyph(d: &'static str, size: f32, color: Color) -> IconElement {
    icon(d).size(size).color(color)
}

/// How open something is that opens at `at` and closes at `close`:
/// springs out (overshooting), folds back eased.
fn opened(lt: f32, at: f32, close: f32) -> f32 {
    if lt < close {
        spring(lt, at, 0.5)
    } else {
        1.0 - ease_in_out((lt - close) / 0.35)
    }
}

/// A glass panel that grows out of a `bw` x `bh` button into `pw` x `ph` as
/// `open` goes 0 to 1, centred on the same point; `rows` show once it is open.
fn swell_panel(id: &str, open: f32, (bw, bh): (f32, f32), (pw, ph): (f32, f32)) -> Div {
    let k = open.max(0.0);
    let w = lerp(bw, pw, k);
    let h = lerp(bh, ph, k);
    let r = lerp(bh / 2.0, 22.0, k.min(1.0));
    lift(
        v_flex()
            .id(id.to_owned())
            .w(w)
            .h(h)
            .p(lerp(0.0, 6.0, k.min(1.0)))
            .gap(2.0)
            .rounded(r)
            .glass(GlassStyle::regular())
            .overflow_hidden(),
    )
}

fn menu_row(icon_d: &'static str, label: &str, color: Color, hit: bool, show: f32) -> Div {
    h_flex()
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(10.0)
        .rounded(12.0)
        .items_center()
        .opacity(show)
        .bg(if hit {
            Color::rgba_u8(0, 0, 0, 0.06)
        } else {
            Color::rgba_u8(0, 0, 0, 0.0)
        })
        .child(glyph(icon_d, 15.0, color))
        .child(label_text(label, 14.0, color))
}

/// Centre `el` (of size `w` x `h`) on the stage.
fn centred(el: Div, w: f32, h: f32) -> Div {
    el.absolute()
        .top((STAGE_H - h) / 2.0)
        .left((CARD_W - w) / 2.0)
}

fn stage() -> Div {
    div().relative().w(CARD_W).h(STAGE_H)
}

pub fn dropdown_menu(lt: f32) -> Div {
    let open = opened(lt, 0.45, 1.5);
    let show = ramp(open, 0.6, 0.4);
    let (bw, bh, pw, ph) = (124.0, 44.0, 196.0, 166.0);
    let mut s = stage();
    if open <= 0.02 {
        let jelly = wobble(lt, 1.85, 2.6, 5.0);
        let (w, h) = (bw * (1.0 + 0.08 * jelly), bh * (1.0 - 0.05 * jelly));
        s = s.child(centred(
            glass("m-dd-trigger", GlassStyle::regular(), w, h, h / 2.0)
                .child(label_text("Options", 14.0, FG))
                .child(glyph(ic::CHEVRON_DOWN, 13.0, MUTED)),
            w,
            h,
        ));
    } else {
        let k = open.max(0.0);
        let (w, h) = (lerp(bw, pw, k), lerp(bh, ph, k));
        let hit = lt > 1.4 && lt < 1.5;
        let panel = swell_panel("m-dd-menu", open, (bw, bh), (pw, ph))
            .child(menu_row(ic::PENCIL, "Rename", FG, false, show))
            .child(menu_row(ic::COPY, "Duplicate", FG, hit, show))
            .child(menu_row(ic::SHARE, "Share", FG, false, show))
            .child(
                div()
                    .w_full()
                    .h(1.0)
                    .my(2.0)
                    .bg(Color::rgba_u8(0, 0, 0, 0.08))
                    .opacity(show),
            )
            .child(menu_row(ic::TRASH, "Delete", RED, false, show));
        s = s.child(centred(panel, w, h));
    }
    s
}

pub fn popover(lt: f32) -> Div {
    let open = opened(lt, 0.45, 1.6);
    let show = ramp(open, 0.6, 0.4);
    let picked = lt >= 1.6;
    let (bw, bh, pw, ph) = (150.0, 44.0, 250.0, 196.0);
    let mut s = stage();
    if open <= 0.02 {
        let jelly = wobble(lt, 1.95, 2.6, 5.0);
        let (w, h) = (bw * (1.0 + 0.08 * jelly), bh * (1.0 - 0.05 * jelly));
        s = s.child(centred(
            glass("m-pop-trigger", GlassStyle::regular(), w, h, h / 2.0)
                .child(glyph(ic::ALARM, 15.0, FG))
                .child(label_text(
                    if picked { "Tonight at 8" } else { "Remind me" },
                    14.0,
                    FG,
                )),
            w,
            h,
        ));
    } else {
        let k = open.max(0.0);
        let (w, h) = (lerp(bw, pw, k), lerp(bh, ph, k));
        let choice = |id: &str, d: &'static str, label: &str, hit: bool| {
            let base = glass(id, GlassStyle::regular(), 224.0, 38.0, 19.0)
                .justify_start()
                .px(14.0)
                .opacity(show)
                .child(glyph(d, 14.0, FG))
                .child(label_text(label, 13.0, FG));
            if hit {
                base.bg(Color::rgba_u8(0, 0, 0, 0.05))
            } else {
                base
            }
        };
        let panel = swell_panel("m-pop-panel", open, (bw, bh), (pw, ph))
            .px(lerp(0.0, 13.0, k.min(1.0)))
            .gap(6.0)
            .child(
                v_flex()
                    .pt(6.0)
                    .gap(2.0)
                    .opacity(show)
                    .child(label_text("Remind me", 15.0, FG))
                    .child(caption("One notification, then quiet.", 12.0)),
            )
            .child(choice("m-pop-hour", ic::ALARM, "In an hour", false))
            .child(choice("m-pop-tonight", ic::MOON, "Tonight at 8", lt > 1.5))
            .child(choice("m-pop-morning", ic::SUN, "Tomorrow morning", false));
        s = s.child(centred(panel, w, h));
    }
    s
}

pub fn search(lt: f32) -> Div {
    // Tapped at 0.4: its layers bud off the end as droplets. Typing at 1.3:
    // they melt back and the field grows down into its results.
    let bud = spring(lt, 0.45, 0.5) * (1.0 - ramp(lt, 1.3, 0.3));
    let grow = spring(lt, 1.4, 0.55);
    let typed = lt > 1.3;
    let fw = 210.0;
    let fh = lerp(44.0, 176.0, grow.max(0.0));
    let fx = (CARD_W - fw) / 2.0 - lerp(26.0, 0.0, ramp(lt, 1.3, 0.3));
    let fy = lerp(90.0, 24.0, grow.clamp(0.0, 1.0));
    let mut s = stage();
    let layers = [ic::CLOCK, ic::MAIL, ic::HEART];
    for (i, d) in layers.iter().enumerate() {
        let k = bud;
        if k <= 0.01 {
            continue;
        }
        let dx_at = |lt: f32| {
            let k = spring(lt, 0.45 + i as f32 * 0.06, 0.5) * (1.0 - ramp(lt, 1.3, 0.3));
            fx + fw - 30.0 + k * (40.0 + i as f32 * 40.0)
        };
        let dx = dx_at(lt);
        let (along, across) = squash(velocity(dx_at, lt), 0.0012);
        let dsize = 34.0 * k.min(1.0);
        s = s.child(
            glass(
                &format!("m-search-layer-{i}"),
                GlassStyle::regular(),
                dsize * along,
                dsize * across,
                dsize * across / 2.0,
            )
            .absolute()
            .top(fy + 22.0 - dsize * across / 2.0)
            .left(dx)
            .child(glyph(d, 13.0 * k.min(1.0), FG)),
        );
    }
    let show = ramp(grow, 0.55, 0.4);
    let result = |d: &'static str, label: &str, kind: &str| {
        h_flex()
            .w_full()
            .h(38.0)
            .px(10.0)
            .gap(10.0)
            .items_center()
            .opacity(show)
            .child(
                h_flex()
                    .w(26.0)
                    .h(26.0)
                    .rounded(8.0)
                    .bg(Color::rgba_u8(0, 0, 0, 0.05))
                    .items_center()
                    .justify_center()
                    .child(glyph(d, 13.0, FG)),
            )
            .child(
                v_flex()
                    .child(label_text(label, 13.0, FG))
                    .child(caption(kind, 10.5)),
            )
    };
    let field = lift(
        v_flex()
            .id("m-search-field")
            .w(fw)
            .h(fh)
            .p(4.0)
            .rounded(22.0)
            .glass(GlassStyle::regular())
            .overflow_hidden(),
    )
    .child(
        h_flex()
            .w_full()
            .h(36.0)
            .px(10.0)
            .gap(8.0)
            .items_center()
            .child(glyph(ic::SEARCH, 15.0, MUTED))
            .child(if typed {
                h_flex().child(label_text("n", 14.0, FG)).child(
                    text("otes")
                        .size(14.0)
                        .weight(600)
                        .color(Color::rgba_u8(0, 0, 0, 0.3)),
                )
            } else {
                h_flex().child(text("Search").size(14.0).weight(500).color(MUTED))
            }),
    )
    .child(result(ic::PENCIL, "Notes", "Apps"))
    .child(result(ic::ROCKET, "New note", "Actions"))
    .child(result(ic::COPY, "Friday notes.md", "Documents"));
    s.child(field.absolute().top(fy).left(fx))
}

pub fn dialog(lt: f32) -> Div {
    // Tapped at 0.45: the stage dims and a pane of glass rises, a little past
    // its size, then settles. Save at 1.75 closes it.
    let open = opened(lt, 0.5, 1.8);
    let dim = ramp(lt, 0.45, 0.25) * (1.0 - ramp(lt, 1.8, 0.3));
    let k = open.max(0.0);
    let (pw, ph) = (lerp(260.0, 276.0, (k - 1.0).max(0.0) * 4.0), 176.0);
    let mut s = stage().child(centred(
        glass("m-dialog-trigger", GlassStyle::regular(), 164.0, 44.0, 22.0)
            .child(glyph(ic::PENCIL, 14.0, FG))
            .child(label_text("Spring launch", 14.0, FG)),
        164.0,
        44.0,
    ));
    if dim > 0.0 {
        s = s.child(
            div()
                .absolute()
                .top(0.0)
                .left(0.0)
                .w(CARD_W)
                .h(STAGE_H)
                .bg(Color::rgba_u8(0, 0, 0, 0.2 * dim)),
        );
    }
    if k > 0.02 {
        let rise = lerp(60.0, 0.0, k.min(1.2));
        let pane = lift(
            v_flex()
                .id("m-dialog-pane")
                .w(pw)
                .h(ph * k.clamp(0.0, 1.06))
                .p(18.0)
                .gap(8.0)
                .rounded(26.0)
                .glass(GlassStyle::regular())
                .overflow_hidden()
                .opacity(k.min(1.0)),
        )
        .child(label_text("Rename Board", 16.0, FG))
        .child(caption("Everyone on the team will see it.", 12.0))
        .child(
            h_flex()
                .w_full()
                .h(38.0)
                .px(14.0)
                .rounded(19.0)
                .bg(Color::rgba_u8(0, 0, 0, 0.06))
                .items_center()
                .child(label_text("Spring launch", 13.0, FG)),
        )
        .child(
            h_flex()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(
                    glass("m-dialog-cancel", GlassStyle::regular(), 76.0, 34.0, 17.0)
                        .child(label_text("Cancel", 12.5, FG)),
                )
                .child(
                    h_flex()
                        .id("m-dialog-save")
                        .w(64.0)
                        .h(34.0)
                        .rounded(17.0)
                        .bg(FG)
                        .items_center()
                        .justify_center()
                        .child(label_text("Save", 12.5, WHITE)),
                ),
        );
        s = s.child(
            pane.absolute()
                .top((STAGE_H - ph) / 2.0 + rise)
                .left((CARD_W - pw) / 2.0),
        );
    }
    s
}

const PILLARS: [(&str, &str); 4] = [
    ("Shahada", "The testimony of faith."),
    ("Salah", "Five prayers a day, facing the Kaaba."),
    ("Zakat", "A fortieth of a year's savings, given."),
    ("Sawm", "The fast of Ramadan, dawn to sunset."),
];

pub fn accordion(lt: f32) -> Div {
    // Salah, tapped at 0.5, grows into a card; the others make room.
    let grow = spring(lt, 0.5, 0.55).max(0.0);
    let jelly = wobble(lt, 1.05, 2.6, 5.0);
    let mut list = v_flex().gap(8.0).w(230.0);
    for (i, (title, body)) in PILLARS.iter().enumerate() {
        let id = format!("m-acc-{i}");
        let el = if i == 1 && grow > 0.01 {
            let w = lerp(116.0, 230.0, grow.min(1.1)) * (1.0 + 0.03 * jelly);
            let h = lerp(36.0, 92.0, grow);
            lift(
                v_flex()
                    .id(id)
                    .w(w)
                    .h(h)
                    .px(12.0)
                    .py(lerp(0.0, 10.0, grow.min(1.0)))
                    .gap(4.0)
                    .rounded(lerp(18.0, 20.0, grow.min(1.0)))
                    .glass(GlassStyle::regular())
                    .justify_center()
                    .overflow_hidden(),
            )
            .child(
                h_flex()
                    .gap(8.0)
                    .items_center()
                    .child(glyph(ic::MINUS_CIRCLE, 16.0, FG))
                    .child(label_text(title, 13.5, FG)),
            )
            .child(
                div()
                    .opacity(ramp(grow, 0.6, 0.4))
                    .child(caption(body, 12.0)),
            )
        } else {
            glass(&id, GlassStyle::regular(), 116.0, 36.0, 18.0)
                .justify_start()
                .px(12.0)
                .child(glyph(ic::PLUS_CIRCLE, 16.0, FG))
                .child(label_text(title, 13.5, FG))
        };
        list = list.child(el);
    }
    list
}

pub fn toast(lt: f32) -> Div {
    // Notify, tapped at 0.4 and 1.3: each toast comes down from the top with
    // a spring; the older one steps back behind the newest.
    let first = spring(lt, 0.45, 0.55).max(0.0);
    let second = spring(lt, 1.35, 0.55).max(0.0);
    let press_jelly = wobble(lt, 0.4, 2.8, 6.0) + wobble(lt, 1.3, 2.8, 6.0);
    let card = |id: &str, title: &str, sub: &str, action: &str, w: f32| {
        glass(id, GlassStyle::regular(), w, 54.0, 20.0)
            .justify_between()
            .px(14.0)
            .child(
                v_flex()
                    .gap(1.0)
                    .child(label_text(title, 13.0, FG))
                    .child(caption(sub, 11.0)),
            )
            .child(
                glass(
                    &format!("{id}-act"),
                    GlassStyle::regular(),
                    54.0,
                    30.0,
                    15.0,
                )
                .child(label_text(action, 12.0, FG)),
            )
    };
    let mut s = stage();
    if first > 0.01 {
        // Once the second arrives, the first steps back: narrower, higher, fainter.
        let back = second.min(1.0);
        let w = lerp(280.0, 252.0, back);
        let y = lerp(-60.0, 16.0, first) - 10.0 * back;
        s = s.child(
            card("m-toast-1", "Event created", "Friday at 10:00", "Undo", w)
                .absolute()
                .top(y)
                .left((CARD_W - w) / 2.0)
                .opacity(lerp(1.0, 0.75, back)),
        );
    }
    if second > 0.01 {
        let y = lerp(-60.0, 22.0, second);
        s = s.child(
            card(
                "m-toast-2",
                "Message sent",
                "To the design team",
                "Undo",
                280.0,
            )
            .absolute()
            .top(y)
            .left((CARD_W - 280.0) / 2.0),
        );
    }
    let (bw, bh) = (
        116.0 * (1.0 + 0.08 * press_jelly),
        44.0 * (1.0 - 0.05 * press_jelly),
    );
    s.child(
        glass("m-toast-notify", GlassStyle::regular(), bw, bh, bh / 2.0)
            .absolute()
            .top(150.0 - bh / 2.0)
            .left((CARD_W - bw) / 2.0)
            .child(glyph(ic::BELL, 15.0, FG))
            .child(label_text("Notify", 14.0, FG)),
    )
}
