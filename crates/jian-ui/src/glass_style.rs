//! Liquid-glass material for [`crate::Div`] (`Styled::glass`).
//!
//! A glass element frosts and refracts whatever was painted behind it
//! (`Painter::push_glass_layer`), then lays a translucent body, a specular
//! sheen across the top, bright and dark rim highlights and a thin rim
//! stroke over it, under its children. The drop shadow comes from the
//! element's ordinary `box_shadows`.

use jian_widgets::{Color, GlassRefraction, Painter, Rect};

/// How a glass element bends, frosts and tints its backdrop. Lengths in px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassStyle {
    /// Backdrop blur radius (CSS-style; `0` = no frost).
    pub frost: f32,
    /// How far the rim bends the backdrop; `0` = no refraction.
    pub refraction: f32,
    /// Depth of the bending band from the rim; `None` = a third of the
    /// element's shorter side.
    pub refraction_width: Option<f32>,
    /// 0..1 chromatic split at the rim.
    pub dispersion: f32,
    /// Body fill, top to bottom; translucent so the backdrop shows through.
    pub body: (Color, Color),
    /// Strength (alpha) of the white sheen across the top half.
    pub sheen: f32,
    /// White glow just inside the rim, which makes the glass look thick.
    pub rim_glow: Color,
    /// Rim stroke colour and width.
    pub rim: (Color, f32),
}

const WHITE: Color = Color::rgb_u8(255, 255, 255);

fn white(alpha: f32) -> Color {
    Color::rgba_u8(255, 255, 255, alpha)
}

impl GlassStyle {
    /// The kit's default: white, frosted glass.
    pub fn regular() -> Self {
        Self {
            frost: 3.0,
            refraction: 20.0,
            refraction_width: None,
            dispersion: 0.35,
            body: (white(0.8), white(0.55)),
            sheen: 0.55,
            rim_glow: white(0.5),
            rim: (white(1.0), 1.25),
        }
    }

    /// Clear glass: barely frosted, strongly bending.
    pub fn clear() -> Self {
        Self {
            frost: 0.0,
            refraction: 24.0,
            refraction_width: None,
            dispersion: 0.5,
            body: (white(0.16), white(0.04)),
            sheen: 0.75,
            rim_glow: white(0.7),
            rim: (white(0.85), 1.5),
        }
    }

    /// Tinted glass: the body takes `color` at 75% opacity.
    pub fn tinted(color: Color) -> Self {
        let tint = Color { a: 0.75, ..color };
        Self {
            frost: 8.0,
            refraction: 12.0,
            refraction_width: None,
            dispersion: 0.25,
            body: (tint, tint),
            sheen: 0.5,
            rim_glow: white(0.35),
            rim: (white(0.45), 1.5),
        }
    }

    pub fn with_refraction(mut self, refraction: f32) -> Self {
        self.refraction = refraction;
        self
    }

    pub fn with_frost(mut self, frost: f32) -> Self {
        self.frost = frost;
        self
    }
}

/// SVG path of a rounded rect in its own `0..w, 0..h` space (the painter fits
/// it to the target rect).
fn rounded_rect_d(w: f32, h: f32, r: [f32; 4]) -> String {
    let [tl, tr, br, bl] = r;
    format!(
        "M{tl} 0H{x1}A{tr} {tr} 0 0 1 {w} {tr}V{y2}A{br} {br} 0 0 1 {x2} {h}H{bl}A{bl} {bl} 0 0 1 0 {y3}V{tl}A{tl} {tl} 0 0 1 {tl} 0Z",
        x1 = w - tr,
        y2 = h - br,
        x2 = w - br,
        y3 = h - bl,
    )
}

/// Open a glass element over `bounds`: clip to its silhouette, push the
/// refracting backdrop layer and paint the body and highlights. Children
/// paint next; [`close_glass`] balances the stack and strokes the rim.
pub(crate) fn open_glass(
    painter: &mut dyn Painter,
    glass: &GlassStyle,
    bounds: Rect,
    radii: [f32; 4],
    opacity: f32,
) {
    let fold = |c: Color| Color {
        a: (c.a * opacity).clamp(0.0, 1.0),
        ..c
    };
    painter.save();
    painter.clip_round_rect_per_corner(bounds, radii);
    let short = bounds.size.x.min(bounds.size.y);
    painter.push_glass_layer(
        (glass.frost * 0.5).max(0.0),
        GlassRefraction {
            rect: bounds,
            radii,
            strength: glass.refraction,
            width: glass.refraction_width.unwrap_or(short / 3.0),
            dispersion: glass.dispersion.clamp(0.0, 1.0),
        },
    );
    painter.fill_round_rect_linear_gradient_per_corner(
        bounds,
        radii,
        &[(0.0, fold(glass.body.0)), (1.0, fold(glass.body.1))],
        90.0,
        1.0,
    );
    painter.fill_round_rect_linear_gradient_per_corner(
        bounds,
        radii,
        &[
            (0.0, fold(white(glass.sheen))),
            (0.42, fold(white(0.0))),
            (1.0, fold(white(0.0))),
        ],
        90.0,
        1.0,
    );
    let d = rounded_rect_d(bounds.size.x, bounds.size.y, radii);
    // Hard top highlight, a darker lower lip, and a glow that thickens the rim.
    painter.fill_inner_shadow_svg_path(&d, bounds, 0.0, 1.5, 0.5, fold(WHITE));
    painter.fill_inner_shadow_svg_path(
        &d,
        bounds,
        0.0,
        -1.5,
        2.0,
        fold(Color::rgba_u8(0, 0, 0, 0.15)),
    );
    painter.fill_inner_shadow_svg_path(&d, bounds, 0.0, 0.0, 5.0, fold(glass.rim_glow));
}

/// Close a glass element opened by [`open_glass`]: pop the backdrop layer and
/// the clip, then stroke the rim.
pub(crate) fn close_glass(
    painter: &mut dyn Painter,
    glass: &GlassStyle,
    bounds: Rect,
    radii: [f32; 4],
    opacity: f32,
) {
    painter.restore();
    painter.restore();
    let (color, width) = glass.rim;
    if width > 0.0 {
        let color = Color {
            a: (color.a * opacity).clamp(0.0, 1.0),
            ..color
        };
        painter.stroke_round_rect_per_corner(bounds, radii, color, width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_path_closes_with_every_corner_arc() {
        let d = rounded_rect_d(100.0, 40.0, [20.0, 20.0, 20.0, 20.0]);
        assert!(d.starts_with("M20 0H80A20 20"), "{d}");
        assert_eq!(d.matches('A').count(), 4);
        assert!(d.ends_with('Z'));
    }

    #[test]
    fn presets_differ_in_frost_and_refraction() {
        let (regular, clear) = (GlassStyle::regular(), GlassStyle::clear());
        assert!(clear.frost < regular.frost);
        assert!(clear.refraction > regular.refraction);
        let tint = GlassStyle::tinted(Color::rgb_u8(10, 132, 255));
        assert!((tint.body.0.a - 0.75).abs() < 1e-6);
    }
}
