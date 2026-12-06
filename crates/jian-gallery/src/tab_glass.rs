//! Gallery 2.0 Tab 6 — Liquid Glass: 20 glass components on colourful
//! stages, so their frosting and rim refraction (`GlassStyle`) show. Tabs,
//! Switch, Checkbox, Slider, Accordion and Button respond to clicks.

use jian_kit::prelude::*;
use jian_ui::prelude::*;

use crate::gallery_shell::Gallery2App;
use crate::tab_glass_parts::{self as parts, glass, label_text, FG, MUTED};

/// Segments of the `Travel` (Tabs) demo.
pub const GLASS_TABS: [&str; 4] = ["Day", "Week", "Month", "Year"];

/// Persistent state for the Liquid Glass tab.
#[derive(Debug, Clone, PartialEq)]
pub struct GlassTabState {
    pub tab: usize,
    pub switch_on: bool,
    pub checked: bool,
    pub slider: f32,
    pub accordion_open: usize,
    pub presses: usize,
}

impl Default for GlassTabState {
    fn default() -> Self {
        Self {
            tab: 1,
            switch_on: true,
            checked: true,
            slider: 0.4,
            accordion_open: 1,
            presses: 0,
        }
    }
}

const STAGE: Color = Color::rgb_u8(236, 236, 238);
/// Stage height: four rows of cards fit the gallery's 1180 x 820 window.
const STAGE_H: f32 = 136.0;
const PILLS: [Color; 6] = [
    Color::rgb_u8(10, 132, 255),
    Color::rgb_u8(255, 107, 61),
    Color::rgb_u8(48, 209, 88),
    Color::rgb_u8(255, 55, 95),
    Color::rgb_u8(255, 214, 10),
    Color::rgb_u8(191, 90, 242),
];

/// What slides behind the glass: two offset rows of colour and a fine grid.
fn backdrop(id: usize) -> Div {
    let row = |shift: usize| {
        h_flex().gap(8.0).children((0..7).map(move |i| {
            div()
                .w(44.0)
                .h(22.0)
                .rounded(11.0)
                .bg(PILLS[(i + shift + id) % PILLS.len()])
        }))
    };
    let lines = (0..8).map(|i| {
        div()
            .absolute()
            .top(0.0)
            .left(10.0 + i as f32 * 30.0)
            .w(1.0)
            .h(STAGE_H)
            .bg(Color::rgba_u8(0, 0, 0, 0.08))
    });
    div()
        .absolute()
        .top(0.0)
        .left(0.0)
        .w_full()
        .h_full()
        .children(lines)
        .child(
            v_flex()
                .absolute()
                .top(STAGE_H / 2.0 - 26.0)
                .left(-12.0)
                .gap(8.0)
                .child(row(0))
                .child(row(3)),
        )
}

/// One showcase card: name, verb, and a stage with the component on it.
fn stage(theme: Theme, index: usize, name: &str, verb: &str, component: impl IntoElement) -> Div {
    v_flex()
        .id(format!("lg-card-{index}"))
        .flex_1()
        .min_w(0.0)
        .gap(5.0)
        .child(
            h_flex()
                .gap(6.0)
                .items_center()
                .child(
                    text(name.to_owned())
                        .size(12.0)
                        .weight(700)
                        .color(theme.text_primary),
                )
                .child(
                    text(verb.to_owned())
                        .size(10.5)
                        .weight(600)
                        .color(theme.text_secondary),
                ),
        )
        .child(
            div()
                .id(format!("lg-stage-{index}"))
                .relative()
                .w_full()
                .h(STAGE_H)
                .rounded(12.0)
                .bg(STAGE)
                .overflow_hidden()
                .child(backdrop(index))
                .child(
                    h_flex()
                        .absolute()
                        .top(0.0)
                        .left(0.0)
                        .w_full()
                        .h_full()
                        .items_center()
                        .justify_center()
                        .child(component),
                ),
        )
}

/// Wrap `el` so a click runs `f` on the gallery's glass state.
fn on_click(el: Div, host: &Entity<Gallery2App>, f: fn(&mut GlassTabState)) -> Div {
    let host = host.clone();
    el.on_click(move |_, _, app| {
        host.update(app, |this, cx| {
            f(&mut this.glass);
            cx.notify();
        });
    })
}

fn tabs(host: &Entity<Gallery2App>, active: usize) -> Div {
    let mut track = h_flex()
        .p(3.0)
        .gap(2.0)
        .rounded(19.0)
        .bg(Color::rgba_u8(0, 0, 0, 0.07))
        .items_center();
    for (i, label) in GLASS_TABS.iter().enumerate() {
        let id = format!("lg-tab-{i}");
        let seg = if i == active {
            glass(&id, GlassStyle::regular(), 50.0, 30.0, 15.0).child(label_text(label, 11.5, FG))
        } else {
            h_flex()
                .id(id)
                .w(50.0)
                .h(30.0)
                .items_center()
                .justify_center()
                .child(
                    text((*label).to_owned())
                        .size(11.5)
                        .weight(500)
                        .color(MUTED),
                )
        };
        let host = host.clone();
        track = track.child(seg.on_click(move |_, _, app| {
            host.update(app, |this, cx| {
                this.glass.tab = i;
                cx.notify();
            });
        }));
    }
    track
}

/// Render the Liquid Glass tab: a 5 x 4 grid of glass components.
pub fn render_glass_tab(host: Entity<Gallery2App>, state: &GlassTabState, theme: Theme) -> Div {
    let h = &host;
    let cards: Vec<Div> = vec![
        stage(
            theme,
            0,
            "Button",
            &format!("Press · {}", state.presses),
            on_click(parts::button(), h, |s| s.presses += 1),
        ),
        stage(theme, 1, "Action Button", "Merge", parts::action_button()),
        stage(theme, 2, "Tabs", "Travel", tabs(h, state.tab)),
        stage(theme, 3, "Badge", "Flow", parts::badge()),
        stage(
            theme,
            4,
            "Slide to Confirm",
            "Drag",
            parts::slide_to_confirm(),
        ),
        stage(theme, 5, "Card", "Hold", parts::card()),
        stage(
            theme,
            6,
            "Slider",
            "Slide",
            on_click(parts::slider(state.slider), h, |s| {
                s.slider = if s.slider >= 0.9 { 0.1 } else { s.slider + 0.2 };
            }),
        ),
        stage(
            theme,
            7,
            "Switch",
            "Flip",
            on_click(parts::switch(state.switch_on), h, |s| {
                s.switch_on = !s.switch_on
            }),
        ),
        stage(
            theme,
            8,
            "Checkbox",
            "Tick",
            on_click(parts::checkbox(state.checked), h, |s| {
                s.checked = !s.checked
            }),
        ),
        stage(theme, 9, "Select", "Stretch", parts::select()),
        stage(theme, 10, "Button Group", "Share", parts::button_group()),
        stage(theme, 11, "Dropdown Menu", "Open", parts::dropdown_menu()),
        stage(theme, 12, "Popover", "Unfold", parts::popover()),
        stage(theme, 13, "Menu", "Grow", parts::menu()),
        stage(theme, 14, "Search", "Find", parts::search()),
        stage(theme, 15, "Input", "Type", parts::input()),
        stage(theme, 16, "Dialog", "Rise", parts::dialog()),
        stage(
            theme,
            17,
            "Accordion",
            "Part",
            on_click(parts::accordion(state.accordion_open), h, |s| {
                s.accordion_open = (s.accordion_open + 1) % parts::ACCORDION.len();
            }),
        ),
        stage(theme, 18, "Toast", "Arrive", parts::toast()),
        stage(theme, 19, "Sweep", "Turn", parts::sweep()),
    ];
    let mut grid = v_flex().w_full().gap(10.0);
    let mut cards = cards.into_iter();
    for _ in 0..4 {
        let mut row = h_flex().w_full().gap(12.0);
        for card in cards.by_ref().take(5) {
            row = row.child(card);
        }
        grid = grid.child(row);
    }
    v_flex()
        .id("stage-liquid-glass")
        .w_full()
        .flex_1()
        .px(14.0)
        .py(10.0)
        .bg(theme.background)
        .child(grid)
}
