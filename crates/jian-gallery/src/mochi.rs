//! Mochi's cloud bakery. A GLB produced by jian-model, played with two
//! skeletal clips, a third-person camera and a Rapier capsule.
use crate::{
    island_world::rgb,
    mochi_game::{plate, radius, Round, COUNT},
    mochi_world::{Stage, SUITS},
};
use jian_ui::{
    prelude::*,
    scene3d::{Mat4, Model3d, Playback3d, Vec3},
    Div, MouseButton, Point2D,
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
    paused: Option<Round>,
    drag: Option<Point2D>,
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
            game: Some(Round::default()),
            paused: None,
            drag: None,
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
    pub fn key(&mut self, key: &str, down: bool) {
        if let Some(game) = &mut self.game {
            game.key(key, down);
        }
    }
    pub fn stop_drag(&mut self) {
        self.drag = None;
    }
    pub fn cancel(&mut self) {
        self.stop_drag();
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
                button("play", "回到岛上", ARROW, PINK, 0xffffff)
                    .w(width - 52.)
                    .h(61.)
                    .on_click(move |_, _, app| {
                        start.update(app, |s, cx| {
                            s.game = Some(s.paused.take().unwrap_or_default());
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
            "六颗星都收齐了！去草莓城堡合个影吧"
        } else if game.clock - game.missed < 1.5 {
            "回到上一座岛啦，空中再按空格可以二段跳"
        } else if game.last_star.is_some_and(|(_, t)| game.clock - t < 1.2) {
            "摘到星星啦！"
        } else {
            "WASD 移动     空格二段跳     拖动转视角     滚轮缩放"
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
                            s.cancel();
                            s.paused = s.game.take();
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
                    text(format!("{} / {}", game.score(), COUNT))
                        .size(20.)
                        .weight(800)
                        .color(rgb(INK)),
                )
                .child(
                    text(
                        [
                            "彩虹庭院",
                            "香草岛",
                            "棒糖林",
                            "蜜桃岛",
                            "薄荷岛",
                            "蘑菇屋",
                            "草莓城堡",
                        ][game.checkpoint],
                    )
                    .size(17.)
                    .weight(700)
                    .color(rgb(PINK)),
                ),
        );
        let mut map = div()
            .absolute()
            .left(24.)
            .top(86.)
            .size(146.)
            .rounded(28.)
            .bg(Color::rgba_u8(50, 52, 104, 0.61))
            .border_width(2.)
            .border_color(Color::rgba_u8(255, 255, 255, 0.68))
            .block_mouse();
        let (s, c) = game.yaw.sin_cos();
        let locate = |pos: Vec3| {
            let x = pos.x;
            let z = pos.z + 5.;
            Point2D::new(71. + (x * c - z * s) * 5.32, 71. + (x * s + z * c) * 5.32)
        };
        for (i, &collected) in game.collected.iter().enumerate() {
            let p = locate(plate(i));
            let r = radius(i) * 5.25;
            map = map.child(
                div()
                    .absolute()
                    .left(p.x - r)
                    .top(p.y - r)
                    .size(r * 2.)
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .bg(rgb(if i == 0 || game.collected[i] {
                        0x85e8cd
                    } else {
                        0xfff4d9
                    }))
                    .when(i > 0 && !collected, |d| {
                        d.child(icon(STAR).size(13.).stroke(3.4).color(rgb(0xf09816)))
                    }),
            );
        }
        let p = locate(game.feet());
        map = map.child(
            div()
                .absolute()
                .left(p.x - 6.)
                .top(p.y - 6.)
                .size(12.)
                .rounded_full()
                .bg(rgb(0xec3253))
                .border_color(Color::WHITE)
                .border_width(2.),
        );
        status.child(map).child(
            h_flex()
                .absolute()
                .bottom(20.)
                .left(w * 0.5 - 237.)
                .w(474.)
                .h(44.)
                .justify_center()
                .items_center()
                .rounded(23.)
                .bg(Color::rgba_u8(53, 42, 84, 0.84))
                .child(text(line).size(16.).weight(650).color(Color::WHITE)),
        )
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
        let mov = view.clone();
        let zoom = view.clone();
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
                    down.update(app, |s, _| s.drag = Some(ev.position));
                    true
                })
                .on_mouse_up(move |ev, _, app| {
                    if ev.button != MouseButton::Left {
                        return false;
                    }
                    up.update(app, |s, _| s.stop_drag());
                    true
                })
                .on_mouse_move(move |ev, _, app| {
                    mov.update(app, |s, _| {
                        let Some(from) = s.drag else {
                            return false;
                        };
                        s.drag = Some(ev.position);
                        let d = ev.position - from;
                        if let Some(g) = s.game.as_mut() {
                            g.orbit(d.x, d.y);
                        }
                        true
                    })
                })
                .on_scroll_wheel(move |ev, _, app| {
                    zoom.update(app, |s, _| {
                        if let Some(g) = s.game.as_mut() {
                            g.zoom_by(ev.delta_y);
                        }
                        true
                    })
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
