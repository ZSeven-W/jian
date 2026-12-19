//! Mochi's cloud bakery. A GLB produced by jian-model, played with two
//! skeletal clips and a Rapier capsule. Mouse and Space share game logic.
use crate::{
    island_world::rgb,
    mochi_game::{Round, STEPS},
    mochi_world::{Stage, SUITS},
};
use jian_ui::{
    prelude::*,
    scene3d::{Mat4, Model3d, Playback3d, Vec3},
    Div, MouseButton,
};

const INK: u32 = 0x543352;
const PINK: u32 = 0xfa5475;
const CREAM: u32 = 0xfffbf2;
const ARROW: &str = "M5 12h14 M13 6l6 6-6 6";
const SPIN: &str = "M3 12a9 9 0 1 1 3 6 M3 4v8h8";
const STAR: &str = "M12 2l3 6.4 7 .9-5 5 1.2 7-6.2-3.4-6.2 3.4 1.2-7-5-5 7-.9z";

pub struct Mochi {
    model: Model3d,
    fit: Mat4,
    custom: bool,
    pub game: Option<Round>,
    time: f32,
    last: Option<f32>,
    suit: usize,
    angle: f32,
    target: f32,
}
impl Default for Mochi {
    fn default() -> Self {
        Self {
            fit: Mat4::IDENTITY,
            custom: false,
            model: Model3d::from_bytes(include_bytes!("../assets/rabbit.glb"))
                .expect("bundled rabbit"),
            game: None,
            time: 0.,
            last: None,
            suit: 0,
            angle: 0.26,
            target: 0.26,
        }
    }
}
impl Mochi {
    /// An imported character may have different units or a ground offset.
    /// Fit by its rest bounds while keeping the original pivot for animation.
    pub fn load_glb(&mut self, bytes: &[u8]) -> Result<(), String> {
        let model = Model3d::from_bytes(bytes)?;
        let rest = model.pose(100, Mat4::IDENTITY, None, 0., Playback3d::Once)?;
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = -low;
        for o in &rest {
            for v in o.mesh.positions() {
                let p = o.transform.transform_point3((*v).into());
                low = low.min(p);
                high = high.max(p);
            }
        }
        let size = high - low;
        let scale = (size.y / 2.18).max(size.x / 1.68).max(size.z / 1.68);
        if !scale.is_finite() || scale < 1e-6 {
            return Err("degenerate character bounds".into());
        }
        let pivot = ((high + low) * 0.5).with_y(low.y);
        self.fit = Mat4::from_scale(Vec3::splat(scale.recip())) * Mat4::from_translation(-pivot);
        self.model = model;
        self.custom = true;
        self.suit = 0;
        Ok(())
    }
    pub fn tick(&mut self, seconds: f32) {
        let dt = (seconds - self.last.replace(seconds).unwrap_or(seconds)).clamp(0., 0.25);
        self.time += dt;
        self.angle += (self.target - self.angle) * (1. - (-dt * 9.).exp());
        if let Some(g) = &mut self.game {
            g.advance(dt);
        }
    }
    pub fn space(&mut self, down: bool) {
        if let Some(g) = &mut self.game {
            if down {
                g.begin()
            } else {
                g.release()
            }
        }
    }
    pub fn cancel(&mut self) {
        if let Some(g) = &mut self.game {
            g.cancel();
        }
    }
    fn wardrobe(&self, view: &Entity<Self>, w: f32, h: f32) -> Div {
        let start = view.clone();
        let turn = view.clone();
        let width = (w * 0.282).clamp(266., 352.);
        let mut swatches = h_flex().items_center().gap(7.).h(48.);
        for (i, &color) in SUITS.iter().enumerate() {
            let pick = view.clone();
            swatches = swatches.child(
                div()
                    .id(("swatch", i))
                    .size(39.)
                    .rounded_full()
                    .bg(rgb(color))
                    .cursor_pointer()
                    .items_center()
                    .justify_center()
                    .border_width(if self.suit == i { 3. } else { 0. })
                    .border_color(rgb(INK))
                    .when(self.suit == i, |d| {
                        d.child(
                            icon("M5 12l5 5L20 7")
                                .stroke(3.4)
                                .size(21.)
                                .color(Color::WHITE),
                        )
                    })
                    .on_click(move |_, _, app| {
                        pick.update(app, |s, cx| {
                            s.suit = i;
                            cx.notify();
                        })
                    }),
            );
        }
        let name = if self.suit == 0 && self.custom {
            "原装配色"
        } else {
            ["蜜橘汽水", "薄荷奶糖", "草莓牛乳", "紫芋布丁", "蓝莓果冻"][self.suit]
        };
        v_flex()
            .absolute()
            .right(w * 0.065)
            .top((h - 344.) * 0.5)
            .w(width)
            .h(344.)
            .p(22.)
            .rounded(32.)
            .items_center()
            .justify_between()
            .bg(rgb(CREAM))
            .border_width(4.)
            .border_color(Color::WHITE)
            .shadow_md()
            .block_mouse()
            .child(text("团子的衣橱").size(27.).weight(800).color(rgb(INK)))
            .child(text(name).size(17.).weight(700).color(rgb(0xb7685a)))
            .child(swatches)
            .child(
                button("turn", "转个身", SPIN, 0xffe3dc, INK)
                    .w(width - 52.)
                    .on_click(move |_, _, app| {
                        turn.update(app, |s, cx| {
                            s.target += std::f32::consts::FRAC_PI_2;
                            cx.notify();
                        })
                    }),
            )
            .child(
                button("play", "去摘星星", ARROW, PINK, 0xffffff)
                    .w(width - 52.)
                    .h(61.)
                    .on_click(move |_, _, app| {
                        start.update(app, |s, cx| {
                            s.game = Some(Round::default());
                            cx.notify();
                        })
                    }),
            )
    }

    fn hud(&self, game: &Round, view: &Entity<Self>, w: f32) -> Div {
        let home = view.clone();
        let retry = view.clone();
        let mut status = div().absolute().size_full().top(0.).left(0.);
        let line = if game.finished() {
            format!("摘到全部星星！  {} 次正中靶心", game.perfect)
        } else if game.charging() {
            "瞄准薄荷色区域，松开起跳".into()
        } else if game.airborne() {
            "冲呀，团子！".into()
        } else if game.clock - game.missed < 1.25 {
            "没踩稳，再试一次吧".into()
        } else if game.clock - game.landed < 1.05 && game.last_perfect {
            "正中靶心！".into()
        } else {
            "按住鼠标或空格蓄力，松开跳跃".into()
        };
        status = status.child(
            h_flex()
                .absolute()
                .right(24.)
                .top(22.)
                .gap(12.)
                .child(
                    button(
                        "home",
                        "换装",
                        "M8 3l-6 4 3 5 2-1v10h10V11l2 1 3-5-6-4a4 4 0 0 1-8 0",
                        CREAM,
                        INK,
                    )
                    .w(108.)
                    .on_click(move |_, _, app| {
                        home.update(app, |s, cx| {
                            s.game = None;
                            s.target = 0.26;
                            s.angle = 0.26;
                            cx.notify();
                        })
                    }),
                )
                .child(
                    button("restart", "重来", SPIN, CREAM, INK)
                        .w(108.)
                        .on_click(move |_, _, app| {
                            retry.update(app, |s, cx| {
                                s.game = Some(Round::default());
                                cx.notify();
                            })
                        }),
                ),
        );
        status = status.child(
            h_flex()
                .absolute()
                .left(24.)
                .top(22.)
                .h(52.)
                .px(20.)
                .gap(12.)
                .rounded(27.)
                .bg(rgb(CREAM))
                .items_center()
                .shadow_md()
                .block_mouse()
                .child(icon(STAR).size(26.).color(rgb(0xf9a616)).stroke(3.))
                .child(
                    text(format!("{} / {}", game.score, STEPS.len() - 1))
                        .size(20.)
                        .weight(800)
                        .color(rgb(INK)),
                )
                .child(
                    text(format!("{} 分", game.score * 10 + game.perfect * 5))
                        .size(17.)
                        .weight(700)
                        .color(rgb(PINK)),
                ),
        );
        let mut panel = v_flex()
            .absolute()
            .bottom(22.)
            .left(w * 0.5 - 186.)
            .w(372.)
            .gap(10.)
            .py(14.)
            .items_center()
            .bg(rgb(CREAM))
            .rounded(27.)
            .shadow_md()
            .child(text(line).size(18.).weight(700).color(rgb(INK)));
        if !game.finished() && !game.airborne() {
            let goal = game.goal().clamp(0.10, 0.90);
            let track = div()
                .w(314.)
                .h(14.)
                .rounded(7.)
                .bg(rgb(0xecdcdc))
                .child(
                    div()
                        .absolute()
                        .left(314. * (goal - 0.095))
                        .w(59.66)
                        .h(14.)
                        .rounded(7.)
                        .bg(rgb(0x53d8ae)),
                )
                .child(
                    div()
                        .absolute()
                        .top(-4.)
                        .left(304. * game.charge())
                        .w(10.)
                        .h(22.)
                        .rounded(5.)
                        .bg(rgb(INK)),
                );
            panel = panel.child(track);
        }

        status.child(panel)
    }
}

fn button(id: &'static str, label: &str, path: &'static str, bg: u32, fg: u32) -> Div {
    h_flex()
        .id(id)
        .block_mouse()
        .h(51.)
        .rounded(26.)
        .items_center()
        .justify_center()
        .gap(8.)
        .bg(rgb(bg))
        .cursor_pointer()
        .shadow_md()
        .child(icon(path).size(21.).stroke(2.6).color(rgb(fg)))
        .child(text(label).size(18.).weight(700).color(rgb(fg)))
}
impl Render for Mochi {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (w, h) = window.viewport_size();
        let view = cx.entity();
        let stage = Stage {
            model: &self.model,
            fit: self.fit,
            suit: self.suit,
            angle: self.angle,
            t: self.time,
            game: self.game.as_ref(),
        };
        let down = view.clone();
        let up = view.clone();
        let mut root = div()
            .size_full()
            .bg(rgb(0xade6fc))
            .child(viewport_3d(stage.scene(w / h.max(1.))).id("stage"));
        if let Some(g) = &self.game {
            root = root
                .on_mouse_down(move |ev, _, app| {
                    if ev.button != MouseButton::Left {
                        return false;
                    }
                    down.update(app, |s, _| s.space(true));
                    true
                })
                .on_mouse_up(move |ev, _, app| {
                    if ev.button != MouseButton::Left {
                        return false;
                    }
                    up.update(app, |s, _| s.space(false));
                    true
                })
                .child(self.hud(g, &view, w));
        } else {
            root = root
                .child(
                    h_flex()
                        .absolute()
                        .left(28.)
                        .top(24.)
                        .h(52.)
                        .px(21.)
                        .rounded(26.)
                        .items_center()
                        .gap(9.)
                        .bg(rgb(CREAM))
                        .shadow_md()
                        .child(icon(STAR).size(25.).stroke(3.).color(rgb(0xffac20)))
                        .child(text("跳跳云朵岛").size(22.).weight(800).color(rgb(INK))),
                )
                .child(self.wardrobe(&view, w, h));
        }
        root
    }
}
