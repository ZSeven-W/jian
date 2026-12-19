//! All scenery is placed in world space. Only the gradient sky dome follows
//! the eye. The horizon, balloons, cake islands and player move in parallax.
use super::*;
use crate::mochi_game::{plate, prize, radius, GATE, ISLANDS, PROPS};

fn bead(out: &mut Objects, p: Vec3, r: f32, color: u32) {
    ball(out, p, [r; 3], color);
}
fn box_at(out: &mut Objects, p: Vec3, size: [f32; 3], c: u32) {
    out.push(Object3d::cuboid(0, p, size.into(), rgb(c)));
}

fn dome(out: &mut Objects, eye: Vec3) {
    static MESH: OnceLock<Mesh3d> = OnceLock::new();
    let sky = MESH.get_or_init(|| {
        let mut tex = Texture3d::from_rgba8(
            1,
            7,
            vec![
                70, 143, 249, 255, 86, 183, 255, 255, 138, 216, 255, 255, 186, 235, 255, 255, 244,
                234, 252, 255, 255, 217, 224, 255, 198, 178, 248, 255,
            ],
        )
        .unwrap();
        tex.wrap = [Wrap3d::Clamp; 2];
        tex.unlit = true;
        let mut uv = vec![];
        for j in 0..=48 {
            let y = (PI * (j as f32 / 48. - 0.5)).sin();
            for _ in 0..=64 {
                uv.push([0.5, (0.46 - y * 0.9).clamp(0., 1.)]);
            }
        }
        surface(64, 48, |u, v| {
            let (s, c) = (TAU * u).sin_cos();
            let (y, r) = (PI * (v - 0.5)).sin_cos();
            let p = Vec3::new(s * r, y, c * r);
            (p * 90., Vec3::Y)
        })
        .with_uvs(uv)
        .unwrap()
        .with_texture(tex)
        .unwrap()
    });
    out.push(Object3d::new(
        0,
        sky.clone(),
        Mat4::from_translation(eye),
        rgb(0xffffff),
    ));
}

fn cloud(out: &mut Objects, p: Vec3, k: f32, color: u32) {
    for (x, y, z, r) in [
        (-0.76, 0., 0., 0.56),
        (0., 0.18, 0., 0.82),
        (0.68, -0.04, 0., 0.61),
        (0.18, -0.1, 0.45, 0.56),
    ] {
        ball(
            out,
            p + Vec3::new(x, y, z) * k,
            [k * r, k * r * 0.68, k * r],
            color,
        );
    }
}
fn balloon(out: &mut Objects, p: Vec3, k: f32, col: u32) {
    let at = |x, y, z| p + Vec3::new(x, y, z) * k;
    for i in 0..12 {
        let (s, c) = (TAU * i as f32 / 12.).sin_cos();
        ball(
            out,
            at(s * 0.43, 0., c * 0.43),
            [0.39 * k, 0.97 * k, 0.39 * k],
            if i % 2 == 0 { col } else { 0xfff8d6 },
        );
        if i % 3 == 0 {
            box_at(
                out,
                at(s * 0.215, -1.14, c * 0.215),
                [0.023 * k, 0.63 * k, 0.023 * k],
                0x915742,
            );
        }
    }
    layer(out, at(0., -0.84, 0.), 0.38 * k, 0.13 * k, col);
    layer(out, at(0., -1.57, 0.), 0.32 * k, 0.24 * k, 0xd58b4c);
    layer(out, at(0., -1.4, 0.), 0.355 * k, 0.062 * k, 0xffba58);
    bead(out, at(0., 0.97, 0.), 0.1 * k, 0xffcc68);
}
fn candy_tree(out: &mut Objects, p: Vec3, k: f32, index: usize) {
    let col = [0xff7396, 0x5ce4bf, 0xffc447, 0xad91ff][index % 4];
    layer(out, p + Vec3::Y * k * 0.68, k * 0.119, k * 0.68, 0xa45648);
    for i in 0..4 {
        layer(
            out,
            p + Vec3::Y * k * (0.22 + i as f32 * 0.215),
            k * 0.127,
            k * 0.054,
            0xffe3b9,
        );
    }
    let center = p + Vec3::Y * 1.65 * k;
    ball(out, center, [0.6 * k, 0.76 * k, 0.61 * k], col);
    for i in 0..9 {
        let (s, c) = (TAU * i as f32 / 9.).sin_cos();
        bead(
            out,
            center + Vec3::new(0.55 * s, 0.25 * ((i % 3) as f32 - 1.), 0.55 * c) * k,
            0.063 * k,
            0xfff7d3,
        );
    }
    bead(out, center + Vec3::Y * 0.75 * k, 0.135 * k, 0xff4254);
    ball(
        out,
        p + Vec3::Y * 0.04,
        [0.31 * k, 0.17 * k, 0.32 * k],
        0x57d49a,
    );
}
fn cottage(out: &mut Objects, p: Vec3, k: f32, castle: bool) {
    let at = |x, y, z| p + Vec3::new(x, y, z) * k;
    layer(out, at(0., 0.66, 0.), 0.91 * k, 0.68 * k, 0xffdb91);
    layer(out, at(0., 1.36, 0.), 1.14 * k, 0.27 * k, 0xfff2dd);
    ball(
        out,
        at(0., 1.52, 0.),
        [1.07 * k, 0.78 * k, 1.07 * k],
        0xff5878,
    );
    for i in 0..14 {
        let (s, c) = (TAU * i as f32 / 14.).sin_cos();
        bead(out, at(s, 1.36, c), 0.169 * k, 0xfff4d9);
        bead(out, at(s * 0.89, 1.93, c * 0.89), 0.079 * k, 0xffce8d);
    }
    for d in [-1., 1.] {
        ball(
            out,
            at(0.23 * d, 2.27, 0.),
            [k * 0.42, k * 0.125, k * 0.18],
            0x50bf82,
        );
        for a in [-1., 1.] {
            let w = at(0.66 * d, 0.78, 0.57 * a);
            bead(out, w, 0.23 * k, 0x9e5448);
            bead(
                out,
                w + Vec3::new(0.048 * d, 0., 0.048 * a) * k,
                0.19 * k,
                0x86edfc,
            );
        }
    }
    box_at(
        out,
        at(0., 0.31, 0.903),
        [0.53 * k, 0.62 * k, 0.11 * k],
        0x9e5448,
    );
    ball(
        out,
        at(0., 0.62, 0.903),
        [0.265 * k, 0.27 * k, 0.063 * k],
        0x9e5448,
    );
    bead(out, at(0.12, 0.36, 0.986), 0.05 * k, 0xffce54);
    if castle {
        layer(out, at(0., 2.7, 0.), 0.04 * k, 0.58 * k, 0x774250);
        star(out, at(0., 3.34, 0.), 0.45 * k, 0.);
        for d in [-1., 1.] {
            layer(out, at(d * 0.83, 1.2, -0.4), 0.4 * k, 1.2 * k, 0xffab99);
            layer(out, at(d * 0.83, 2.42, -0.4), 0.47 * k, 0.17 * k, 0xfff3d3);
            ball(
                out,
                at(d * 0.83, 2.61, -0.4),
                [0.42 * k, 0.52 * k, 0.42 * k],
                0xab75ea,
            );
            bead(out, at(d * 0.83, 3.11, -0.4), 0.11 * k, 0xffce4d);
        }
    }
}
fn gate(out: &mut Objects) {
    static ARC: OnceLock<Mesh3d> = OnceLock::new();
    let arc = ARC.get_or_init(|| {
        surface(52, 12, |u, v| {
            let (s, c) = (PI * u).sin_cos();
            let (a, b) = (TAU * v).sin_cos();
            let dir = Vec3::new(c, s, 0.);
            let normal = dir * b + Vec3::Z * a;
            (dir + normal * 0.065, normal)
        })
    });
    let center = Vec3::new((GATE[0].0 + GATE[1].0) * 0.5, 1.18, GATE[0].1);
    for (i, col) in [0xff607f, 0xffad41, 0xffed70, 0x52dcad, 0x50b5ff]
        .iter()
        .enumerate()
    {
        let r = 2.32 - i as f32 * 0.196;
        out.push(Object3d::new(
            0,
            arc.clone(),
            Mat4::from_scale_rotation_translation(Vec3::splat(r), Quat::IDENTITY, center),
            rgb(*col),
        ));
        for d in [-1., 1.] {
            layer(
                out,
                center + Vec3::new(r * d, -0.59, 0.),
                r * 0.066,
                0.60,
                *col,
            );
        }
    }
    for (x, z) in GATE {
        cloud(out, Vec3::new(x, 0.25, z), 0.60, 0xfffaff);
    }
}

pub(super) fn landscape(out: &mut Objects, g: &Round, eye: Vec3) {
    let t = g.clock;
    dome(out, eye);
    for i in 0..42 {
        let a = i as f32 * 2.39996;
        let (s, c) = a.sin_cos();
        let r = if i < 16 {
            13. + (i % 4) as f32 * 2.2
        } else {
            23. + (i % 6) as f32 * 1.75
        };
        let y = if i < 16 {
            -4.3 - (i % 4) as f32 * 0.6
        } else {
            -4. + (i % 7) as f32 * 1.5
        };
        cloud(
            out,
            Vec3::new(r * s, y + 0.24 * (t * 0.5 + a).sin(), r * c - 4.),
            2.25 + (i % 4) as f32 * 0.56,
            if i % 3 == 0 { 0xfff4f9 } else { 0xffffff },
        );
    }
    for (i, (x, y, z, k)) in [
        (-10., 5.2, -13.5, 1.2),
        (9.7, 5., -9.4, 1.),
        (0.4, 7., -22., 1.7),
        (-14., 3.65, 6., 1.3),
        (10., 2.8, 10., 1.5),
    ]
    .into_iter()
    .enumerate()
    {
        balloon(
            out,
            Vec3::new(x, y + (t * 0.78 + i as f32).sin() * 0.29, z),
            k,
            SUITS[i],
        );
    }
    for (i, &collected) in g.collected.iter().enumerate() {
        let p = plate(i);
        let r = radius(i);
        cake(out, p, r, i);
        // Sprinkles, small daisies and vanilla stepping stones on the tops.
        for j in 0..15 {
            let a = j as f32 * 2.39996 + i as f32;
            let (s, c) = a.sin_cos();
            let center = p + Vec3::new(s, 0., c) * r * (0.53 + (j % 5) as f32 * 0.07);
            if j % 4 == 0 {
                for b in 0..5 {
                    let (sx, sz) = (b as f32 * TAU / 5.).sin_cos();
                    bead(
                        out,
                        center + Vec3::new(sx * 0.13, 0.056, sz * 0.13),
                        0.089,
                        0xfffafa,
                    );
                }
                bead(out, center + Vec3::Y * 0.11, 0.086, 0xffad31);
            } else {
                out.push(Object3d::new(
                    0,
                    sphere(),
                    Mat4::from_scale_rotation_translation(
                        Vec3::new(0.115, 0.039, 0.045),
                        Quat::from_rotation_y(a * 2.),
                        center + Vec3::Y * 0.027,
                    ),
                    rgb(SUITS[j % 5]),
                ));
            }
        }
        if i != 0 && !collected {
            let mut stars = Vec::new();
            let location = prize(i) + Vec3::Y * (1.04 + (t * 2.4 + i as f32).sin() * 0.135);
            star(&mut stars, Vec3::ZERO, 0.56, t * 1.65);
            let dir = eye - location;
            let spin = Mat4::from_rotation_translation(
                Quat::from_rotation_y(dir.x.atan2(dir.z)),
                location,
            );
            for mut o in stars {
                o.transform = spin * o.transform;
                out.push(o);
            }
        }
    }
    // Cut away scenery that crosses the eye-to-avatar segment. The physical
    // obstacles stay put, including during a jump through the arch.
    let focus = g.feet() + Vec3::Y * 0.91;
    let ray = eye - focus;
    let fraction = (GATE[0].1 - focus.z) / ray.z;
    let crossing = focus + ray * fraction;
    if !(0.0..1.0).contains(&fraction) || crossing.x.abs() > 2.85 || crossing.y > 4.35 {
        gate(out);
    }
    for (j, &(i, x, z, r)) in PROPS.iter().enumerate() {
        let pos = plate(i) + Vec3::new(x, 0., z);
        let d = pos - focus;
        let f = d.with_y(0.).dot(ray.with_y(0.)) / ray.with_y(0.).length_squared().max(1e-4);
        let near = focus + ray * f - pos;
        if (0.0..1.).contains(&f)
            && near.with_y(0.).length() < r + 0.75
            && near.y < if r > 0.7 { 4.50 } else { 2.95 }
        {
            continue;
        }
        if r > 0.7 {
            cottage(out, pos, r / 0.88, i == 6);
        } else {
            candy_tree(out, pos, 0.66 + r * 2., j);
        }
    }
    let feet = g.feet();
    for i in 0..ISLANDS.len() {
        let d = feet - plate(i);
        if d.y >= -0.05 && d.with_y(0.).length() < radius(i) * 0.94 {
            let r = (0.33 - 0.042 * d.y).max(0.14);
            ball(
                out,
                feet.with_y(plate(i).y + 0.019),
                [r, 0.012, r],
                if d.y > 0.15 { 0xff8b69 } else { 0xe6bc9b },
            );
        }
    }
    if let Some((spot, time)) = g.last_star {
        let age = t - time;
        if age < 1.1 {
            for i in 0..30 {
                let (x, z) = (i as f32 * 2.4).sin_cos();
                let p = spot
                    + Vec3::new(
                        x * 2. * age,
                        0.78 + (4. + (i % 6) as f32) * age - 7. * age * age,
                        z * 2. * age,
                    );
                ball(out, p, [0.065, 0.103, 0.051], SUITS[i % 5]);
            }
        }
    }
}
