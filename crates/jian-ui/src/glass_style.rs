//! Liquid-glass material for [`crate::Div`] (`Styled::glass`).
//!
//! A glass element frosts and refracts whatever was painted behind it
//! (`Painter::push_glass_layer`), then lays a translucent body, a specular
//! sheen across the top, bright and dark rim highlights and a thin rim
//! stroke over it, under its children. The drop shadow comes from the
//! element's ordinary `box_shadows`.

use jian_widgets::{Color, GlassMerge, GlassRefraction, Painter, Rect};

use crate::glass_melt::{melt_outline, GlassMelt};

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
    /// A second shape this glass melts into (see [`GlassStyle::melt_into`]).
    pub melt: Option<GlassMelt>,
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
            melt: None,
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
            melt: None,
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
            melt: None,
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

    /// Melt into a second rounded rect at `rect` (relative to the element's
    /// top-left): within `smooth` px the two rims bridge into one liquid
    /// outline, which refracts, frosts and highlights as a single piece of
    /// glass. Children still lay out and clip to the element's own box.
    pub fn melt_into(mut self, rect: Rect, radius: f32, smooth: f32) -> Self {
        self.melt = Some(GlassMelt {
            rect,
            radii: [radius; 4],
            smooth: smooth.max(0.0),
        });
        self
    }
}

/// What a glass element paints into: its rounded rect, or the traced
/// outline of the rounded rect melted into a second shape.
enum Silhouette {
    RoundRect,
    Path(String, Rect),
}

impl Silhouette {
    fn of(glass: &GlassStyle, bounds: Rect, radii: [f32; 4]) -> (Self, Option<GlassMerge>) {
        let Some(m) = glass.melt else {
            return (Self::RoundRect, None);
        };
        let rect = Rect::xywh(
            bounds.origin.x + m.rect.origin.x,
            bounds.origin.y + m.rect.origin.y,
            m.rect.size.x,
            m.rect.size.y,
        );
        match melt_outline(bounds, radii, rect, m.radii, m.smooth) {
            Some((d, bb)) => (
                Self::Path(d, bb),
                Some(GlassMerge {
                    rect,
                    radii: m.radii,
                    smooth: m.smooth,
                }),
            ),
            None => (Self::RoundRect, None),
        }
    }

    /// The silhouette's bounds and an SVG path that fits them.
    fn path(&self, bounds: Rect, radii: [f32; 4]) -> (String, Rect) {
        match self {
            Self::RoundRect => (rounded_rect_d(bounds.size.x, bounds.size.y, radii), bounds),
            Self::Path(d, bb) => (d.clone(), *bb),
        }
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
    let (shape, merge) = Silhouette::of(glass, bounds, radii);
    let (d, area) = shape.path(bounds, radii);
    painter.save();
    match shape {
        Silhouette::RoundRect => painter.clip_round_rect_per_corner(bounds, radii),
        Silhouette::Path(..) => painter.clip_svg_path_in_rect(&d, area, false),
    }
    let short = bounds.size.x.min(bounds.size.y);
    painter.push_glass_layer(
        (glass.frost * 0.5).max(0.0),
        GlassRefraction {
            rect: bounds,
            radii,
            strength: glass.refraction,
            width: glass.refraction_width.unwrap_or(short / 3.0),
            dispersion: glass.dispersion.clamp(0.0, 1.0),
            merge,
        },
    );
    let body = [(0.0, fold(glass.body.0)), (1.0, fold(glass.body.1))];
    let sheen = [
        (0.0, fold(white(glass.sheen))),
        (0.42, fold(white(0.0))),
        (1.0, fold(white(0.0))),
    ];
    for stops in [&body[..], &sheen[..]] {
        match merge {
            None => {
                painter.fill_round_rect_linear_gradient_per_corner(bounds, radii, stops, 90.0, 1.0)
            }
            Some(_) => painter.fill_svg_path_in_rect_linear_gradient(&d, area, stops, 90.0, 1.0),
        }
    }
    // Hard top highlight, a darker lower lip, and a glow that thickens the rim.
    painter.fill_inner_shadow_svg_path(&d, area, 0.0, 1.5, 0.5, fold(WHITE));
    painter.fill_inner_shadow_svg_path(
        &d,
        area,
        0.0,
        -1.5,
        2.0,
        fold(Color::rgba_u8(0, 0, 0, 0.15)),
    );
    painter.fill_inner_shadow_svg_path(&d, area, 0.0, 0.0, 5.0, fold(glass.rim_glow));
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
    if width <= 0.0 {
        return;
    }
    let color = Color {
        a: (color.a * opacity).clamp(0.0, 1.0),
        ..color
    };
    match Silhouette::of(glass, bounds, radii).0 {
        Silhouette::RoundRect => painter.stroke_round_rect_per_corner(bounds, radii, color, width),
        Silhouette::Path(d, area) => painter.stroke_svg_path_in_rect(&d, area, color, width),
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
