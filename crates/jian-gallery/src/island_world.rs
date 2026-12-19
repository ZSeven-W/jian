//! Procedural scenery for the 3D example. All cuboids share one mesh.
//! The small colored gate is built directly from a pixel pattern.
use jian_ui::{scene3d::*, Color};

pub const GEMS: [(f32, f32); 3] = [(-3.55, 1.15), (3.5, 0.92), (1.7, 3.58)];
pub const GATE_Z: f32 = -1.15;
pub const GATE: [&str; 10] = [
    "....rr.rr....",
    "...rpprppr...",
    "...rwppppr...",
    "....rpppr....",
    "..cccrprccc..",
    ".cbbbyrybbbc.",
    ".cbyyyyyyybc.",
    ".cbyw...wybc.",
    ".cbyw...wybc.",
    "wwwww...wwwww",
];

pub fn rgb(value: u32) -> Color {
    Color::rgb_u8((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn block(out: &mut Vec<Object3d>, p: [f32; 3], size: [f32; 3], color: u32) {
    out.push(Object3d::cuboid(0, p.into(), size.into(), rgb(color)));
}

fn tree(out: &mut Vec<Object3d>, x: f32, z: f32, s: f32, pink: bool) {
    let [dark, mid, light] = if pink {
        [0xef7293, 0xff96af, 0xffc9cb]
    } else {
        [0x188d75, 0x31bd71, 0x89e76c]
    };
    block(
        out,
        [x + 0.23, 0.022, z - 0.1],
        [1.95 * s, 0.04, 1.45 * s],
        0x60b765,
    );
    let mut add = |dx: f32, y: f32, dz: f32, w: f32, h: f32, d: f32, c: u32| {
        block(
            out,
            [x + s * dx, s * y, z + s * dz],
            [s * w, s * h, s * d],
            c,
        )
    };
    add(0., 0.72, 0., 0.38, 1.44, 0.38, 0x995442);
    add(-0.3, 0.98, 0., 0.48, 0.18, 0.22, 0xb16546);
    add(0., 1.67, 0., 1.72, 1.14, 1.46, dark);
    add(-0.43, 1.86, 0.29, 1.22, 0.98, 1.18, mid);
    add(0.42, 2.02, -0.17, 1.16, 1.17, 1.29, mid);
    add(0., 2.46, 0., 1.21, 0.82, 1.08, light);
    add(-0.41, 2.34, 0.51, 0.77, 0.57, 0.58, light);
    for (dx, y, dz) in [(-0.73, 1.85, 0.92), (0.41, 1.52, 0.76), (0.98, 2.22, 0.19)] {
        add(
            dx,
            y,
            dz,
            0.19,
            0.21,
            0.19,
            if pink { 0xffefe6 } else { 0xff5837 },
        );
    }
}

fn shore(x: i32, z: i32) -> bool {
    x * x * 3 + z * z * 4 <= 105 && x.abs() + z.abs() < 8
}

pub fn scenery() -> Vec<Object3d> {
    let mut out = Vec::new();
    block(&mut out, [0., -1.22, 0.], [210., 0.24, 210.], 0x2dc8e1);
    // Shallow water, sand, turf, and the stepping stones in the center.
    for z in -6_i32..=6 {
        for x in -7_i32..=7 {
            let px = x as f32;
            let pz = z as f32;
            if !shore(x, z) {
                if x * x * 3 + z * z * 4 <= 164 {
                    block(&mut out, [px, -1.11, pz], [1., 0.07, 1.], 0x61e3df);
                }
                continue;
            }
            let hash = (x * 29 + z * 13 + x * z * 7).rem_euclid(17) as usize;
            block(
                &mut out,
                [px, -0.71, pz],
                [1., 0.87, 1.],
                [0xffbc75, 0xffd388, 0xffca84][hash % 3],
            );
            block(
                &mut out,
                [px, -0.15, pz],
                [1., 0.3, 1.],
                [0x99df61, 0xa0e364, 0x99e668, 0x91de59][hash % 4],
            );
            if x == 0 {
                block(
                    &mut out,
                    [0., 0.005, pz],
                    [1.13, 0.02, 0.94],
                    if z % 2 == 0 { 0xffdd95 } else { 0xffecb4 },
                );
            } else if hash < 7 {
                for i in 0..3 {
                    let a = i as f32;
                    block(
                        &mut out,
                        [px - 0.28 + a * 0.17, 0.02, pz + 0.26 - a * 0.07],
                        [0.079, 0.08 + a * 0.049, 0.07],
                        0x52af55,
                    );
                }
            }
        }
    }
    for i in 1..300 {
        let x = ((i * 137) % 211) as f32 * 0.18 - 19.;
        let z = ((i * 57) % 137) as f32 * 0.25 - 22.;
        if x * x + z * z > 39. {
            block(
                &mut out,
                [x, -1.064, z],
                [0.18 + (i % 5) as f32 * 0.1, 0.024, 0.066],
                if i % 3 == 0 { 0xa4fbf3 } else { 0x5de6ed },
            );
        }
    }
    for (x, z, s, pink) in [
        (-4.1, -1.7, 1.12, true),
        (-3.1, -3.53, 0.87, false),
        (3.82, -2.29, 1.26, false),
        (4.72, -0.52, 0.74, true),
        (1.9, -3.86, 0.63, true),
    ] {
        tree(&mut out, x, z, s, pink);
    }
    for i in 0..45 {
        let x = ((i * 47) % 97) as f32 / 10. - 4.8;
        let z = ((i * 29) % 83) as f32 / 10. - 4.1;
        if !shore(x.round() as i32, z.round() as i32)
            || x.abs() < 1.
            || GEMS.iter().any(|&(gx, gz)| (gx - x).hypot(gz - z) < 0.86)
        {
            continue;
        }
        let c = [0xff5781, 0xffad23, 0xfff9eb][i % 3];
        block(&mut out, [x, 0.14, z], [0.065, 0.28, 0.065], 0x268356);
        block(&mut out, [x, 0.32, z], [0.24, 0.12, 0.16], c);
        block(&mut out, [x, 0.32, z], [0.14, 0.23, 0.16], c);
        block(&mut out, [x, 0.32, z + 0.09], [0.08, 0.08, 0.06], 0xffdb42);
    }
    for x in [-1.85, 1.85] {
        block(
            &mut out,
            [x + 0.14, 0.014, GATE_Z - 0.16],
            [2.42, 0.025, 0.87],
            0x68b969,
        );
    }
    for (row, line) in GATE.iter().enumerate() {
        for (col, v) in line.chars().enumerate() {
            let color = match v {
                'r' => 0xff4169,
                'p' => 0xff86ab,
                'w' => 0xfffce6,
                'b' => 0x2bd9bf,
                'c' => 0x3f9cfc,
                'y' => 0xffda38,
                _ => continue,
            };
            block(
                &mut out,
                [(col as f32 - 6.) * 0.48, (9.5 - row as f32) * 0.48, GATE_Z],
                [0.48, 0.48, 0.48],
                color,
            );
        }
    }
    for (x, z) in GEMS {
        for (y, s, c) in [
            (0.08, 1.05, 0x217782),
            (0.2, 0.94, 0xfff6ce),
            (0.295, 0.71, 0xffb238),
        ] {
            block(&mut out, [x, y, z], [s, 0.15, s], c);
        }
    }
    out
}

/// A beveled gem. Unlike the scenery this uses an indexed custom triangle mesh.
pub fn gem() -> Mesh3d {
    let mut positions = vec![[0., -0.57, 0.], [0., 0.49, 0.]];
    let mut indices = Vec::new();
    for i in 0..6 {
        let (s, c) = (i as f32 * std::f32::consts::TAU / 6.).sin_cos();
        positions.push([0.47 * s, 0.11, 0.47 * c]);
        positions.push([0.27 * s, 0.44, 0.27 * c]);
        let a = 2 + 2 * i;
        let b = 2 + 2 * ((i + 1) % 6);
        indices.extend([0, b, a, a, b, b + 1, a, b + 1, a + 1, a + 1, b + 1, 1]);
    }
    Mesh3d::new(positions, indices).unwrap()
}

pub fn rabbit(out: &mut Vec<Object3d>, t: f32, progress: f32) {
    let z = 2.42 - 5.94 * progress;
    let hop = (progress * 6. * std::f32::consts::PI).sin().abs() * 0.14;
    let turn = Quat::from_rotation_y(if progress == 0. {
        0.18
    } else {
        std::f32::consts::PI
    });
    let center = Vec3::new(0., hop + 0.028, z);
    block(out, [0.035, 0.024, z], [0.72, 0.014, 0.62], 0xc99450);
    let mut part = |x: f32, y: f32, d: f32, w: f32, h: f32, l: f32, c: u32| {
        out.push(Object3d::new(
            0,
            Mesh3d::cube(),
            Mat4::from_scale_rotation_translation(
                Vec3::new(w, h, l),
                turn,
                center + turn * Vec3::new(x, y, d),
            ),
            rgb(c),
        ));
    };
    let fur = 0xfff9e4;
    part(0., 0.32, 0., 0.52, 0.46, 0.43, 0xeb4862);
    part(0., 0.32, -0.24, 0.38, 0.37, 0.18, 0xe49037);
    part(0., 0.68, 0., 0.7, 0.5, 0.55, fur);
    part(0., 0.6, 0.29, 0.074, 0.053, 0.04, 0x934233);
    for d in [-1., 1.] {
        part(d * 0.17, 0.088, 0.04, 0.21, 0.17, 0.37, fur);
        part(d * 0.29, 0.317, 0.039, 0.14, 0.23, 0.21, fur);
        part(d * 0.17, 0.691, 0.286, 0.065, 0.089, 0.039, 0x3a2430);
        part(d * 0.252, 0.59, 0.281, 0.11, 0.056, 0.032, 0xff98a7);
        let ear = 1.047 + 0.018 * (4. * t + d).sin();
        part(d * 0.17, ear, 0., 0.15, 0.36, 0.14, fur);
        part(d * 0.17, ear, 0.07, 0.075, 0.25, 0.022, 0xff93a0);
    }
}
