//! A pastry archipelago. The gallery uses the same public geometry and
//! model APIs as a downstream game.
use crate::{
    island_world::rgb,
    mochi_game::{plate, Round, STEPS},
};
use jian_ui::scene3d::*;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

pub const SUITS: [u32; 5] = [0xff583e, 0x00bba4, 0xff77ad, 0x9370ed, 0x4396ff];
const ICING: [u32; 4] = [0xff95a9, 0x7feaca, 0xffc263, 0xc9a9ff];
type Objects = Vec<Object3d>;

fn surface(n: usize, m: usize, point: impl Fn(f32, f32) -> (Vec3, Vec3)) -> Mesh3d {
    let (mut v, mut normals, mut idx) = (vec![], vec![], vec![]);
    for j in 0..=m {
        for i in 0..=n {
            let (p, normal) = point(i as f32 / n as f32, j as f32 / m as f32);
            v.push(p.to_array());
            normals.push(normal.to_array());
            if i < n && j < m {
                let a = (j * (n + 1) + i) as u32;
                let b = a + (n + 1) as u32;
                idx.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
    }
    Mesh3d::new(v, idx).unwrap().with_normals(normals).unwrap()
}

fn sphere() -> Mesh3d {
    static BALL: OnceLock<Mesh3d> = OnceLock::new();
    BALL.get_or_init(|| {
        surface(24, 14, |u, v| {
            let (s, c) = (TAU * u).sin_cos();
            let (y, r) = (PI * (v - 0.5)).sin_cos();
            let p = Vec3::new(s * r, y, c * r);
            (p, p)
        })
    })
    .clone()
}
fn ball(objects: &mut Objects, center: Vec3, radius: [f32; 3], color: u32) {
    objects.push(Object3d::new(
        0,
        sphere(),
        Mat4::from_scale_rotation_translation(radius.into(), Quat::IDENTITY, center),
        rgb(color),
    ));
}
fn cake_base() -> Mesh3d {
    static CAKE: OnceLock<Mesh3d> = OnceLock::new();
    CAKE.get_or_init(|| {
        surface(48, 10, |u, v| {
            let (s, c) = (TAU * u).sin_cos();
            let (y, r) = (PI * (v - 0.5)).sin_cos();
            let axis = Vec3::new(s, 0., c);
            let p = axis * (r.max(0.).powf(0.27)) + Vec3::Y * (y.abs().powf(0.27) * y.signum());
            (
                p,
                (axis * r.powi(3) + Vec3::Y * y.powi(3)).normalize_or_zero(),
            )
        })
    })
    .clone()
}
fn layer(objects: &mut Objects, p: Vec3, rx: f32, ry: f32, c: u32) {
    objects.push(Object3d::new(
        0,
        cake_base(),
        Mat4::from_scale_rotation_translation(Vec3::new(rx, ry, rx), Quat::IDENTITY, p),
        rgb(c),
    ));
}
fn cake(objects: &mut Objects, pos: Vec3, r: f32, index: usize) {
    let at = |x, y, z| pos + Vec3::new(x, y, z) * r;
    layer(objects, at(0., -0.5, 0.), r * 0.91, 0.27 * r, 0xee9466);
    layer(objects, at(0., -0.43, 0.), r * 0.93, 0.17 * r, 0xffc97b);
    layer(
        objects,
        at(0., -0.235, 0.),
        r * 0.99,
        0.205 * r,
        ICING[index % 4],
    );
    layer(objects, at(0., -0.089, 0.), r * 1.01, 0.089 * r, 0xfff2da);
    for i in 0..22 {
        let (s, c) = (TAU * i as f32 / 22.).sin_cos();
        ball(
            objects,
            at(0.925 * s, -0.13, 0.925 * c),
            [0.146 * r, 0.108 * r, 0.146 * r],
            0xfff8e6,
        );
        if i % 2 == 0 && c < 0.85 {
            ball(
                objects,
                at(s * 0.84, 0.03, c * 0.84),
                [r * 0.053; 3],
                SUITS[i % 5],
            );
        }
    }
    for d in [-1., 1.] {
        ball(
            objects,
            at(d * 0.28, -0.36, 0.94),
            [r * 0.042, r * 0.053, r * 0.048],
            0x573245,
        );
        ball(
            objects,
            at(d * 0.415, -0.405, 0.85),
            [r * 0.08, r * 0.033, r * 0.055],
            0xff6a77,
        );
    }
    for i in -3..=3 {
        ball(
            objects,
            at(
                i as f32 * 0.021,
                -0.421 + 0.004 * i as f32 * i as f32,
                0.967,
            ),
            [0.018 * r; 3],
            0x573245,
        );
    }
}
fn star(objects: &mut Objects, p: Vec3, k: f32, t: f32) {
    static STAR: OnceLock<Mesh3d> = OnceLock::new();
    let mesh = STAR.get_or_init(|| {
        surface(80, 16, |u, v| {
            let a = u * TAU;
            let (s, c) = a.sin_cos();
            let (z, r) = (PI * (v - 0.5)).sin_cos();
            let f = (0.765 + 0.235 * (5. * a).cos()) * r;
            let radial = Vec3::new(s, c, 0.);
            let n = radial * r + Vec3::Z * z * 1.45
                - Vec3::new(c, -s, 0.) * (-1.175 * (5. * a).sin()) * r;
            (Vec3::new(f * s, f * c, z * 0.44), n.normalize_or_zero())
        })
    });
    let q = Quat::from_rotation_z(t.sin() * 0.16);
    let transform = Mat4::from_scale_rotation_translation(Vec3::splat(k), q, p);
    objects.push(Object3d::new(0, mesh.clone(), transform, rgb(0xffc935)));
    for d in [-1., 1.] {
        let spot = |v: Vec3| p + q * v * k;
        ball(
            objects,
            spot(Vec3::new(d * 0.20, 0., 0.435)),
            [0.046 * k, 0.08 * k, 0.051 * k],
            0x713738,
        );
        ball(
            objects,
            spot(Vec3::new(d * 0.285, -0.117, 0.4)),
            [0.089 * k, 0.05 * k, 0.035 * k],
            0xff7659,
        );
    }
}

fn sky(objects: &mut Objects, cx: f32, t: f32) {
    static SKY: OnceLock<Mesh3d> = OnceLock::new();
    let mesh = SKY.get_or_init(|| {
        let mut tex = Texture3d::from_rgba8(
            1,
            5,
            vec![
                110, 184, 255, 255, 136, 210, 255, 255, 181, 237, 255, 255, 255, 224, 206, 255,
                255, 177, 202, 255,
            ],
        )
        .unwrap();
        tex.wrap = [Wrap3d::Clamp; 2];
        Mesh3d::new(
            vec![
                [-32., -11., 0.],
                [32., -11., 0.],
                [32., 8., 0.],
                [-32., 8., 0.],
            ],
            vec![0, 1, 2, 0, 2, 3],
        )
        .unwrap()
        .with_uvs(vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]])
        .unwrap()
        .with_texture(tex)
        .unwrap()
    });
    objects.push(Object3d::new(
        0,
        mesh.clone(),
        Mat4::from_translation(Vec3::new(cx, 0., -9.)),
        rgb(0xffffff),
    ));
    static ARC: OnceLock<Mesh3d> = OnceLock::new();
    let arc = ARC.get_or_init(|| {
        surface(72, 10, |u, v| {
            let (s, c) = (u * PI).sin_cos();
            let (a, b) = (v * TAU).sin_cos();
            let axis = Vec3::new(c, s, 0.);
            let normal = axis * b + Vec3::Z * a;
            (axis + normal * 0.049, normal)
        })
    });
    for (i, col) in [0xff98a7, 0xffc684, 0xfff399, 0x90f1ce, 0xb6a7ff]
        .iter()
        .enumerate()
    {
        objects.push(Object3d::new(
            0,
            arc.clone(),
            Mat4::from_scale_rotation_translation(
                Vec3::splat(3.45 - i as f32 * 0.237),
                Quat::from_rotation_z(-0.23),
                Vec3::new(cx - 3.44, 0.29, -6.8),
            ),
            rgb(*col),
        ));
    }
    for side in [-1., 1.] {
        let v = Vec3::new(cx - 3.44 + side * 2.89, 0.22 - side * 0.68, -6.4);
        for (x, y, r) in [(-0.59, 0., 0.5), (0., 0.12, 0.73), (0.61, -0.02, 0.45)] {
            ball(objects, v + Vec3::new(x, y, 0.), [r, r * 0.81, r], 0xfffaff);
        }
    }
    for i in 0..24 {
        let x = ((i * 11) % 23) as f32 * 1.04 - 11.5 + cx + 0.14 * (i as f32 + t * 0.51).sin();
        let y = if i < 18 {
            -2.8 + (i % 5) as f32 * 0.37
        } else {
            3.62 - (i % 4) as f32 * 0.83
        };
        let z = -6.35 + (i % 4) as f32 * 0.62;
        let k = if i < 18 { 1.34 } else { 0.6 };
        for (dx, dy, r) in [
            (-0.68, 0., 0.56),
            (0., 0.24, 0.79),
            (0.76, 0., 0.53),
            (0., -0.15, 0.62),
        ] {
            ball(
                objects,
                Vec3::new(x + dx * k, y + dy * k, z),
                [k * r, k * r * 0.81, k * r],
                if i % 3 == 0 { 0xfff4fc } else { 0xffffff },
            );
        }
    }
    for i in 0..29 {
        let x = ((i * 17) % 31) as f32 * 0.48 - 7. + cx;
        let y = ((i * 7) % 13) as f32 * 0.57 - 2. + 0.11 * (t + i as f32).sin();
        let p = Vec3::new(x, y, -3.7);
        for r in [[0.023, 0.105, 0.023], [0.077, 0.024, 0.023]] {
            ball(objects, p, r, 0xfffbd5);
        }
    }
}

pub struct Stage<'a> {
    pub fit: Mat4,
    pub model: &'a Model3d,
    pub suit: usize,
    pub angle: f32,
    pub t: f32,
    pub game: Option<&'a Round>,
}

impl Stage<'_> {
    pub fn scene(&self, aspect: f32) -> Scene3d {
        let (cx, cy, z) = if let Some(g) = self.game {
            (g.camera_x, 1.12, 10.75)
        } else {
            (0., 1.30, 9.25)
        };
        let target = Vec3::new(cx, cy, 0.);
        let camera = Camera3d {
            eye: target + Vec3::new(0., z * 0.22, z) * (1.45 / aspect).max(1.),
            target,
            fov_y: 34_f32.to_radians(),
            ..Default::default()
        };
        let mut scene = Scene3d {
            camera,
            light_direction: Vec3::new(-0.48, 0.75, 1.),
            ambient: 0.75,
            ..Default::default()
        };
        let out = &mut scene.objects;
        sky(out, cx, self.t);
        let (feet, angle, scale, squish, clip) = if let Some(g) = self.game {
            for i in 0..STEPS.len() {
                if (plate(i).x - cx).abs() > 8.8 {
                    continue;
                }
                cake(out, plate(i), 1.13, i);
                if i == g.score + 1 {
                    star(
                        out,
                        plate(i) + Vec3::Y * (1.04 + 0.11 * (3. * self.t).sin()),
                        0.49,
                        self.t * 2.,
                    );
                }
            }
            if g.charging() {
                for i in 1..=14 {
                    let p = g.guide(i as f32 / 14.);
                    ball(
                        out,
                        p,
                        [if i == 14 { 0.13 } else { 0.056 }; 3],
                        if i == 14 { 0xff6148 } else { 0xfffae1 },
                    );
                }
            }
            let elapsed = g.clock - g.landed;
            if elapsed < 0.82 {
                for i in 0..21 {
                    let (s, c) = (i as f32 * 2.4).sin_cos();
                    let p = plate(g.score)
                        + Vec3::new(
                            2. * s * elapsed,
                            0.2 + (5. + (i % 4) as f32) * elapsed - 7. * elapsed * elapsed,
                            c * 1.5 * elapsed,
                        );
                    ball(out, p, [0.045, 0.085, 0.053], SUITS[i % 5]);
                }
            }
            let feet = g.feet();
            let shadow = (0.37 - feet.y * 0.1).max(0.12);
            if STEPS
                .iter()
                .enumerate()
                .any(|(i, _)| (feet - plate(i)).with_y(0.).length() < 0.94)
            {
                ball(
                    out,
                    feet.with_y(0.012),
                    [shadow, 0.018, shadow * 0.57],
                    0xeab998,
                );
            }
            let squish = if g.charging() {
                g.charge() * 0.25
            } else {
                0.16 * (1. - elapsed * 4.7).max(0.)
            };
            (
                feet,
                if g.finished() {
                    0.
                } else if g.airborne() {
                    1.06
                } else {
                    0.45
                },
                0.84,
                squish,
                usize::from(g.airborne()),
            )
        } else {
            let spot = Vec3::new(-1.32, 0., 0.);
            cake(out, spot, 1.76, 0);
            ball(out, spot + Vec3::Y * 0.018, [0.91, 0.024, 0.52], 0xe3b994);
            star(
                out,
                Vec3::new(-3.21, 1.94 + 0.12 * (self.t * 2.).sin(), 0.09),
                0.42,
                self.t * 2.,
            );
            star(
                out,
                Vec3::new(0.42, 2.88 + 0.11 * self.t.sin(), -0.33),
                0.31,
                self.t * 2.2,
            );
            (spot, self.angle, 1.53, 0., 0)
        };
        let size = Vec3::new(1. + squish * 0.5, 1. - squish, 1. + squish * 0.5) * scale;
        let transform =
            Mat4::from_scale_rotation_translation(size, Quat::from_rotation_y(angle), feet);
        let name = if clip == 0 { "wave" } else { "hop" };
        let selected = self
            .model
            .clips()
            .iter()
            .position(|c| c.name == name)
            .or_else(|| (!self.model.clips().is_empty()).then_some(0));
        let Ok(pose) = self
            .model
            .pose(
                100,
                transform * self.fit,
                selected,
                self.t,
                Playback3d::Loop,
            )
            .or_else(|_| {
                self.model
                    .pose(100, transform * self.fit, None, 0., Playback3d::Once)
            })
        else {
            return scene;
        };
        for (mut part, name) in pose.into_iter().zip(self.model.part_names()) {
            match name {
                "body" if self.suit > 0 => part.color = rgb(SUITS[self.suit]),
                "hat" | "flap" if self.suit > 0 => part.color = rgb(SUITS[(self.suit + 2) % 5]),
                _ => {}
            }
            out.push(part);
        }
        scene
    }
}
