//! Regression: `.op` linear-gradient angles follow the canonical CSS-like
//! convention on the native render path (0° = bottom→top, 90° = left→right,
//! 180° = top→bottom, 270° = right→left), the same convention OpenPencil's
//! canvas, SVG / PDF / PPTX export and the WeChat canvas host use.

use jian_core::geometry::rect;
use jian_core::render::{
    op_angle_to_screen_deg, BorderRadii, DrawOp, GradientStop, LinearGradient,
};
use jian_core::scene::Color as JianColor;
use jian_render::{render_draw_ops_rgba8, Color4, OffscreenConfig};

const SIZE: u32 = 64;

fn black_to_white(angle_deg: f32) -> Vec<DrawOp> {
    vec![DrawOp::LinearGradientRect {
        rect: rect(0.0, 0.0, SIZE as f32, SIZE as f32),
        radii: BorderRadii::uniform(0.0),
        gradient: LinearGradient {
            angle_deg,
            stops: vec![
                GradientStop {
                    offset: 0.0,
                    color: JianColor::rgb(0, 0, 0),
                },
                GradientStop {
                    offset: 1.0,
                    color: JianColor::rgb(255, 255, 255),
                },
            ],
            opacity: 1.0,
        },
        stroke: None,
    }]
}

fn luma(px: [u8; 4]) -> u8 {
    px[1]
}

#[test]
fn op_angle_maps_to_screen_angle() {
    assert_eq!(op_angle_to_screen_deg(0.0), -90.0);
    assert_eq!(op_angle_to_screen_deg(90.0), 0.0);
    assert_eq!(op_angle_to_screen_deg(180.0), 90.0);
    assert_eq!(op_angle_to_screen_deg(270.0), 180.0);
}

#[test]
fn linear_gradient_angles_follow_the_op_convention() {
    let cfg = OffscreenConfig::new(SIZE, SIZE).with_clear_color(Color4::new(1.0, 0.0, 0.0, 1.0));
    let (lo, mid, hi) = (4, SIZE / 2, SIZE - 5);
    // (angle, dark sample, light sample) as (x, y): the first stop (black)
    // sits where the gradient starts, the last (white) where it ends.
    let cases = [
        (0.0, (mid, hi), (mid, lo)),   // bottom → top
        (90.0, (lo, mid), (hi, mid)),  // left → right
        (180.0, (mid, lo), (mid, hi)), // top → bottom
        (270.0, (hi, mid), (lo, mid)), // right → left
    ];
    for (angle, (dx, dy), (lx, ly)) in cases {
        let frame = render_draw_ops_rgba8(&cfg, &black_to_white(angle)).expect("render");
        let dark = luma(frame.pixel(dx, dy));
        let light = luma(frame.pixel(lx, ly));
        assert!(
            dark < 60 && light > 195,
            "angle {angle}: dark sample ({dx},{dy}) = {dark}, light sample ({lx},{ly}) = {light}"
        );
    }
}
