//! Run with `cargo run -p jian-gallery -- --island`. The scene and the HUD
//! share a single Jian window. Only the desktop host supplies the clock.
use crate::island_world::{gem, rabbit, rgb, scenery, GATE_Z, GEMS};
use jian_ui::{prelude::*, scene3d::*};

pub struct Island {
    terrain: Vec<Object3d>,
    gem: Mesh3d,
    collected: [Option<f32>; 3],
    tick: f32,
    unlocked: Option<f32>,
    angle: f32,
}

impl Default for Island {
    fn default() -> Self {
        Self {
            terrain: scenery(),
            gem: gem(),
            collected: [None; 3],
            tick: 0.,
            unlocked: None,
            angle: 0.35,
        }
    }
}

impl Island {
    pub fn set_time(&mut self, seconds: f32) {
        self.tick = seconds;
    }

    fn collect(&mut self, id: u64) {
        if !(1..=3).contains(&id) || self.unlocked.is_some() {
            return;
        }
        self.collected[id as usize - 1].get_or_insert(self.tick);
        if self.collected.iter().all(Option::is_some) {
            self.unlocked = Some(self.tick);
        }
    }

    fn elapsed(&self) -> f32 {
        self.unlocked.map_or(0., |t| (self.tick - t).max(0.))
    }

    fn gem_center(&self, i: usize) -> Vec3 {
        let (x, z) = GEMS[i];
        Vec3::new(x, 1.23 + 0.085 * (self.tick * 2.8 + i as f32).sin(), z)
    }

    fn scene(&self, aspect: f32) -> Scene3d {
        // Follow the rabbit through the arch, then frame it from the far side.
        let phase = ((self.elapsed() - 1.5) / 2.1).clamp(0., 1.);
        let orbit = phase * phase * (3. - 2. * phase);
        let (s, c) = (self.angle + std::f32::consts::PI * orbit).sin_cos();
        let target = Vec3::new(0., 0.56, -1.2 * orbit);
        let camera = Camera3d {
            eye: target + Vec3::new(17.4 * s, 10.1, 17.4 * c) * (1.38 / aspect).max(1.),
            target,
            fov_y: 34_f32.to_radians(),
            ..Default::default()
        };
        let mut scene = Scene3d {
            camera,
            objects: self.terrain.clone(),
            light_direction: Vec3::new(-0.46, 1., 0.54),
            ambient: 0.56,
            ..Default::default()
        };
        let dt = self.elapsed();
        // Each collected crystal removes one of the three bars.
        for (i, &taken) in self.collected.iter().enumerate() {
            if taken.is_none() {
                scene.objects.push(Object3d::cuboid(
                    0,
                    Vec3::new((i as f32 - 1.) * 0.45, 0.72, GATE_Z),
                    Vec3::new(0.14, 1.44, 0.16),
                    rgb(0x5a3f73),
                ));
            }
        }
        rabbit(
            &mut scene.objects,
            self.tick,
            ((dt - 0.24) / 2.8).clamp(0., 1.),
        );
        for (i, &taken) in self.collected.iter().enumerate() {
            if taken.is_none() {
                let transform = Mat4::from_scale_rotation_translation(
                    Vec3::ONE,
                    Quat::from_rotation_y(self.tick * 1.65 + i as f32),
                    self.gem_center(i),
                );
                scene.objects.push(Object3d::new(
                    i as u64 + 1,
                    self.gem.clone(),
                    transform,
                    rgb(0xffb000),
                ));
            } else if let Some(start) = taken {
                let f = (self.tick - start) / 0.55;
                if (0.0..1.0).contains(&f) {
                    for j in 0..12 {
                        let (x, z) = (j as f32 * std::f32::consts::TAU / 12.).sin_cos();
                        let offset = Vec3::new(x, 1.6 + z - f, z) * f;
                        scene.objects.push(Object3d::cuboid(
                            0,
                            self.gem_center(i) + offset,
                            Vec3::splat(0.13 * (1. - f)),
                            if j % 2 == 0 {
                                Color::WHITE
                            } else {
                                rgb(0xffd326)
                            },
                        ));
                    }
                }
            }
        }
        // A short burst of confetti once the rabbit reaches the other side.
        if (2.9..4.8).contains(&dt) {
            let t = dt - 2.9;
            for i in 0..44 {
                let (u, v) = (i as f32 * 2.4).sin_cos();
                let y = 0.5 + (5. + (i % 7) as f32 * 0.52) * t - 4.3 * t * t;
                if y > 0. {
                    let center = Vec3::new(u * (0.7 + t * 2.5), y, -3.5 + v * t);
                    let color = [0xff4477, 0x00cacc, 0xffda16, 0xfffcdb][i % 4];
                    scene.objects.push(Object3d::cuboid(
                        0,
                        center,
                        Vec3::new(0.09, 0.17, 0.08),
                        rgb(color),
                    ));
                }
            }
        }
        scene
    }
}

impl Render for Island {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(time) = window.virtual_time_ms() {
            self.set_time(time as f32 / 1000.);
        }
        let (w, h) = window.viewport_size();
        let view = cx.entity();
        let turn = view.clone();
        let reset = view.clone();
        let count = self
            .collected
            .iter()
            .filter(|taken| taken.is_some())
            .count();
        let ink = rgb(0x19395b);
        let cream = rgb(0xfffbeb);
        let tip = if self.elapsed() >= 3.04 {
            "过关啦！小兔已经到家"
        } else if self.unlocked.is_some() {
            "爱心门开了！"
        } else {
            "收集三颗宝石，帮小兔打开爱心门"
        };
        let pill = || {
            h_flex()
                .items_center()
                .justify_center()
                .rounded(22.)
                .bg(cream)
                .h(44.)
                .shadow_md()
        };
        div()
            .size_full()
            .bg(rgb(0x32ccdf))
            .child(viewport_3d(self.scene(w / h.max(1.))).id("island").on_pick(
                move |hit, _, app| {
                    view.update(app, |game, cx| {
                        game.collect(hit.id);
                        cx.notify();
                    });
                },
            ))
            .child(
                pill()
                    .absolute()
                    .left(22.)
                    .top(20.)
                    .w(154.)
                    .gap(12.)
                    .block_mouse()
                    .child(text("爱心门").size(19.).weight(800).color(ink))
                    .child(
                        text(format!("{count} / 3"))
                            .size(17.)
                            .weight(700)
                            .color(rgb(0xc84937)),
                    ),
            )
            .child(
                h_flex()
                    .absolute()
                    .right(22.)
                    .top(20.)
                    .gap(10.)
                    .child(
                        pill()
                            .id("rotate")
                            .w(86.)
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                turn.update(app, |s, cx| {
                                    s.angle = (s.angle + std::f32::consts::FRAC_PI_4)
                                        % std::f32::consts::TAU;
                                    cx.notify();
                                })
                            })
                            .child(text("转视角").size(16.).color(ink).weight(700)),
                    )
                    .child(
                        pill()
                            .id("reset")
                            .w(70.)
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                reset.update(app, |s, cx| {
                                    s.collected = [None; 3];
                                    s.unlocked = None;
                                    s.angle = 0.35;
                                    cx.notify();
                                })
                            })
                            .child(text("重来").size(16.).color(ink).weight(700)),
                    ),
            )
            .child(
                pill()
                    .absolute()
                    .bottom(20.)
                    .left((w - 322.) * 0.5)
                    .w(322.)
                    .bg(ink)
                    .block_mouse()
                    .child(text(tip).size(17.).weight(600).color(cream)),
            )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use jian_ui::WgpuWindowHost;

    #[test]
    fn play_through() {
        let mut host = WgpuWindowHost::new_offscreen(1600, 1100, 1.25).unwrap();
        let root = host.new_entity(|_| Island::default());
        host.mount_root_view(&root);
        let frame = |host: &mut WgpuWindowHost, name: &str| {
            let (_, pixels) = host.render_offscreen_rgba8().unwrap();
            if let Ok(dir) = std::env::var("JIAN_ISLAND_FRAMES") {
                image::save_buffer(
                    format!("{dir}/{name}.png"),
                    &pixels,
                    1600,
                    1100,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        };
        frame(&mut host, "island");
        let bounds = host.window().element_bounds(&"island".into()).unwrap();
        for i in 0..3 {
            let point = host.read_entity(&root, |game| {
                game.scene(bounds.size.x / bounds.size.y)
                    .camera
                    .project(bounds, game.gem_center(i))
                    .unwrap()
            });
            assert!(host.click(point));
            assert!(host.read_entity(&root, |game| game.collected[i].is_some()));
            frame(&mut host, &format!("gem-{}", i + 1));
        }
        assert!(host.read_entity(&root, |game| game.unlocked.is_some()));
        host.update_entity(&root, |game, cx| {
            game.set_time(1.92);
            cx.notify();
        });
        frame(&mut host, "gate");
        host.update_entity(&root, |game, cx| {
            game.set_time(4.);
            cx.notify();
        });
        frame(&mut host, "won");
        for id in ["rotate", "reset"] {
            let b = host.window().element_bounds(&id.into()).unwrap();
            assert!(host.click(b.origin + b.size * 0.5));
            frame(&mut host, id);
            if id == "rotate" {
                assert!(host.read_entity(&root, |g| g.angle > 1.));
            }
        }
        assert!(host.read_entity(&root, |g| g.unlocked.is_none() && g.collected == [None; 3]));
    }
}
