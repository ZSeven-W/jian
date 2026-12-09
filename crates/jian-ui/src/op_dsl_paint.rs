//! Replay `jian_core::render::ScenePaintCommand` / `DrawOp` streams onto any
//! `jian_widgets::Painter` (such as `jian_render::PainterSceneAdapter`),
//! enabling [`crate::OpDslView`] to render `.op` documents directly on `wgpu`.

use jian_core::render::{
    BorderRadii, DrawOp, ImageSource, PathCommand, ScenePaintCommand, ShadowSpec, StrokeOp, TextRun,
};
use jian_widgets::{Color, Painter, Point2D, Rect, TextLayout};

/// Replay a balanced `ScenePaintCommand` stream translated by `origin`.
pub(crate) fn paint_op_scene_commands(
    painter: &mut dyn Painter,
    origin: Point2D,
    commands: &[ScenePaintCommand],
) {
    painter.save();
    if origin.x != 0.0 || origin.y != 0.0 {
        painter.translate(origin);
    }

    let mut pending_blur: Option<f32> = None;
    let mut pending_shadow: Option<ShadowSpec> = None;

    for cmd in commands {
        match cmd {
            ScenePaintCommand::PushClip(rect) => {
                painter.save();
                painter.clip_rect(to_widget_rect(*rect));
            }
            ScenePaintCommand::PushTransform(affine) => {
                painter.save();
                if affine.m31 != 0.0 || affine.m32 != 0.0 {
                    painter.translate(Point2D::new(affine.m31, affine.m32));
                }
                let sx = (affine.m11 * affine.m11 + affine.m12 * affine.m12).sqrt();
                let sy = (affine.m21 * affine.m21 + affine.m22 * affine.m22).sqrt();
                if (sx - 1.0).abs() > 1e-4 || (sy - 1.0).abs() > 1e-4 {
                    painter.scale(Point2D::new(sx, sy), Point2D::ZERO);
                }
                let angle = affine.m12.atan2(affine.m11);
                if angle.abs() > 1e-4 {
                    painter.rotate(angle, Point2D::ZERO);
                }
            }
            ScenePaintCommand::Pop => {
                painter.restore();
            }
            ScenePaintCommand::ApplyBlur(sigma) => {
                pending_blur = Some(*sigma);
            }
            ScenePaintCommand::ApplyShadow(spec) => {
                pending_shadow = Some(spec.clone());
            }
            ScenePaintCommand::PushLayer(bounds) => {
                if let Some(sigma) = pending_blur.take() {
                    painter.push_blur_layer(sigma);
                } else {
                    painter.push_composite_layer(
                        to_widget_rect(*bounds),
                        1.0,
                        jian_widgets::ImageBlendMode::Normal,
                    );
                }
            }
            ScenePaintCommand::PushOpacity(alpha) => {
                painter.push_composite_layer(
                    Rect::xywh(0.0, 0.0, 4096.0, 4096.0),
                    *alpha,
                    jian_widgets::ImageBlendMode::Normal,
                );
            }
            ScenePaintCommand::PopLayer => {
                pending_shadow = None;
                painter.restore();
            }
            ScenePaintCommand::Draw(op) => {
                if let Some(shadow) = pending_shadow.take() {
                    paint_op_with_pending_shadow(painter, op, &shadow);
                }
                paint_draw_op(painter, op);
            }
            ScenePaintCommand::RichText { run, .. } => {
                paint_text_run(painter, run);
            }
        }
    }

    painter.restore();
}

fn paint_op_with_pending_shadow(painter: &mut dyn Painter, op: &DrawOp, shadow: &ShadowSpec) {
    let (rect, radii) = match op {
        DrawOp::Rect { rect, .. } => (*rect, BorderRadii::zero()),
        DrawOp::RoundedRect { rect, radii, .. }
        | DrawOp::LinearGradientRect { rect, radii, .. }
        | DrawOp::RadialGradientRect { rect, radii, .. }
        | DrawOp::MeshGradientRect { rect, radii, .. }
        | DrawOp::ShaderRect { rect, radii, .. } => (*rect, *radii),
        _ => return,
    };
    let wrect = to_widget_rect(rect);
    let shadow_rect = Rect::xywh(
        wrect.origin.x + shadow.dx - shadow.spread,
        wrect.origin.y + shadow.dy - shadow.spread,
        wrect.size.x + shadow.spread * 2.0,
        wrect.size.y + shadow.spread * 2.0,
    );
    let max_r = radii.tl.max(radii.tr).max(radii.br).max(radii.bl);
    painter.fill_drop_shadow(
        shadow_rect,
        max_r,
        shadow.blur,
        to_widget_color(shadow.color, 1.0),
    );
}

fn paint_draw_op(painter: &mut dyn Painter, op: &DrawOp) {
    match op {
        DrawOp::Rect { rect, paint } => {
            let wrect = to_widget_rect(*rect);
            if let Some(fill) = paint.fill {
                painter.fill_rect(wrect, to_widget_color(fill, paint.opacity));
            }
            if let Some(stroke) = &paint.stroke {
                painter.stroke_rect(
                    wrect,
                    to_widget_color(stroke.color, paint.opacity),
                    stroke.width,
                );
            }
        }
        DrawOp::RoundedRect { rect, radii, paint } => {
            let wrect = to_widget_rect(*rect);
            let r = [radii.tl, radii.tr, radii.br, radii.bl];
            if let Some(fill) = paint.fill {
                painter.fill_round_rect_per_corner(wrect, r, to_widget_color(fill, paint.opacity));
            }
            if let Some(stroke) = &paint.stroke {
                paint_stroke(painter, wrect, r, stroke, paint.opacity);
            }
        }
        DrawOp::LinearGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            let wrect = to_widget_rect(*rect);
            let r = [radii.tl, radii.tr, radii.br, radii.bl];
            let stops: Vec<(f32, Color)> = gradient
                .stops
                .iter()
                .map(|s| (s.offset, to_widget_color(s.color, 1.0)))
                .collect();
            painter.fill_round_rect_linear_gradient_per_corner(
                wrect,
                r,
                &stops,
                gradient.screen_angle_deg(),
                gradient.opacity,
            );
            if let Some(st) = stroke {
                paint_stroke(painter, wrect, r, st, gradient.opacity);
            }
        }
        DrawOp::RadialGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            let wrect = to_widget_rect(*rect);
            let r = [radii.tl, radii.tr, radii.br, radii.bl];
            let stops: Vec<(f32, Color)> = gradient
                .stops
                .iter()
                .map(|s| (s.offset, to_widget_color(s.color, 1.0)))
                .collect();
            painter.fill_round_rect_radial_gradient_per_corner(
                wrect,
                r,
                &stops,
                gradient.cx,
                gradient.cy,
                gradient.radius,
                gradient.opacity,
            );
            if let Some(st) = stroke {
                paint_stroke(painter, wrect, r, st, gradient.opacity);
            }
        }
        DrawOp::MeshGradientRect {
            rect,
            radii,
            gradient,
            stroke,
        } => {
            let wrect = to_widget_rect(*rect);
            let r = [radii.tl, radii.tr, radii.br, radii.bl];
            let colors: Vec<Color> = gradient
                .colors
                .iter()
                .map(|c| to_widget_color(*c, 1.0))
                .collect();
            painter.fill_round_rect_mesh_gradient_per_corner(
                wrect,
                r,
                gradient.rows,
                gradient.cols,
                &colors,
                gradient.opacity,
            );
            if let Some(st) = stroke {
                paint_stroke(painter, wrect, r, st, gradient.opacity);
            }
        }
        DrawOp::ShaderRect {
            rect,
            radii,
            shader,
            stroke,
        } => {
            let wrect = to_widget_rect(*rect);
            let r = [radii.tl, radii.tr, radii.br, radii.bl];
            let uniforms: Vec<(&str, &[f32])> = shader
                .uniforms
                .iter()
                .map(|u| (u.name.as_str(), u.values.as_slice()))
                .collect();
            painter.fill_round_rect_shader_per_corner(
                wrect,
                r,
                &shader.sksl,
                &uniforms,
                shader.opacity,
                to_widget_color(shader.fallback, 1.0),
            );
            if let Some(st) = stroke {
                paint_stroke(painter, wrect, r, st, shader.opacity);
            }
        }
        DrawOp::ShadowedRect {
            rect,
            radii,
            shadow,
        } => {
            let wrect = to_widget_rect(*rect);
            let shadow_rect = Rect::xywh(
                wrect.origin.x + shadow.dx - shadow.spread,
                wrect.origin.y + shadow.dy - shadow.spread,
                wrect.size.x + shadow.spread * 2.0,
                wrect.size.y + shadow.spread * 2.0,
            );
            let max_r = radii.tl.max(radii.tr).max(radii.br).max(radii.bl);
            painter.fill_drop_shadow(
                shadow_rect,
                max_r,
                shadow.blur,
                to_widget_color(shadow.color, 1.0),
            );
        }
        DrawOp::Text(run) => paint_text_run(painter, run),
        DrawOp::Path { commands, paint } => {
            let (svg_d, bounds) = path_commands_to_svg(commands);
            if let Some(fill) = paint.fill {
                painter.fill_svg_path_in_rect(&svg_d, bounds, to_widget_color(fill, paint.opacity));
            }
            if let Some(st) = &paint.stroke {
                painter.stroke_svg_path_in_rect(
                    &svg_d,
                    bounds,
                    to_widget_color(st.color, paint.opacity),
                    st.width,
                );
            }
        }
        DrawOp::Image {
            source,
            dst,
            opacity,
        } => {
            let wrect = to_widget_rect(*dst);
            match source {
                ImageSource::Bytes(bytes) | ImageSource::KeyedBytes { bytes, .. } => {
                    let key_hash = fnv1a_hash(source.cache_key().as_bytes());
                    painter.draw_image_with_options(
                        wrect,
                        key_hash,
                        bytes.as_slice(),
                        jian_widgets::ImageDrawMode::Fill,
                        jian_widgets::ImageAdjustments::default(),
                        *opacity,
                        0.0,
                    );
                }
                _ => {
                    painter.fill_rect(wrect, Color::rgba_u8(128, 128, 128, *opacity));
                }
            }
        }
        DrawOp::Icon {
            rect,
            name,
            family,
            color,
        } => paint_icon(painter, *rect, name, family.as_deref(), *color),
    }
}

/// Icon fonts paint their resolved glyph (or the dimmed "missing icon" box
/// when the family or glyph is unavailable); SVG-catalog families keep the
/// rounded-square stand-in.
fn paint_icon(
    painter: &mut dyn Painter,
    rect: jian_core::geometry::Rect,
    name: &str,
    family: Option<&str>,
    color: jian_core::scene::Color,
) {
    let wrect = to_widget_rect(rect);
    if jian_ops_schema::node::icon_font::is_svg_catalog_icon_family(family) {
        painter.fill_round_rect(wrect, 2.0, to_widget_color(color, 1.0));
        return;
    }
    let (x, y, side) =
        jian_text::icon_square(wrect.origin.x, wrect.origin.y, wrect.size.x, wrect.size.y);
    if side <= 0.0 {
        return;
    }
    let lookup = jian_text::resolve_icon_glyph(family.unwrap_or_default(), name);
    let (d, viewbox, alpha) = lookup.paint_path();
    painter.fill_svg_path(
        d,
        Point2D::new(x, y),
        side,
        viewbox,
        to_widget_color(color, alpha),
    );
}

fn paint_stroke(
    painter: &mut dyn Painter,
    rect: Rect,
    radii: [f32; 4],
    stroke: &StrokeOp,
    opacity: f32,
) {
    if stroke.width <= 0.0 {
        return;
    }
    painter.stroke_round_rect_per_corner(
        rect,
        radii,
        to_widget_color(stroke.color, opacity),
        stroke.width,
    );
}

fn paint_text_run(painter: &mut dyn Painter, run: &TextRun) {
    let layout = TextLayout::single_run(
        &run.content,
        &run.font_family,
        run.font_size,
        run.color,
        Point2D::ZERO,
    )
    .with_font_weight(run.font_weight);
    let mut draw_origin = Point2D::new(run.origin.x, run.origin.y);
    if painter.text_origin_is_baseline() {
        draw_origin.y += painter.text_first_baseline(&jian_widgets::TextBaselineRequest {
            text: &run.content,
            font_family: &run.font_family,
            font_size: run.font_size,
            font_weight: run.font_weight,
            italic: false,
            line_height: 0.0,
        });
    }
    painter.draw_text(&layout, draw_origin);
}

fn to_widget_rect(r: jian_core::geometry::Rect) -> Rect {
    Rect::xywh(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

fn to_widget_color(c: jian_core::scene::Color, opacity: f32) -> Color {
    Color {
        r: f32::from(c.r()) / 255.0,
        g: f32::from(c.g()) / 255.0,
        b: f32::from(c.b()) / 255.0,
        a: (f32::from(c.a()) / 255.0 * opacity).clamp(0.0, 1.0),
    }
}

fn path_commands_to_svg(commands: &[PathCommand]) -> (String, Rect) {
    use std::fmt::Write as _;

    let mut d = String::new();
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut note = |x: f32, y: f32| {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };

    for cmd in commands {
        match *cmd {
            PathCommand::MoveTo(p) => {
                note(p.x, p.y);
                let _ = write!(d, "M{} {} ", p.x, p.y);
            }
            PathCommand::LineTo(p) => {
                note(p.x, p.y);
                let _ = write!(d, "L{} {} ", p.x, p.y);
            }
            PathCommand::QuadTo(c, p) => {
                note(c.x, c.y);
                note(p.x, p.y);
                let _ = write!(d, "Q{} {} {} {} ", c.x, c.y, p.x, p.y);
            }
            PathCommand::CubicTo(c1, c2, p) => {
                note(c1.x, c1.y);
                note(c2.x, c2.y);
                note(p.x, p.y);
                let _ = write!(d, "C{} {} {} {} {} {} ", c1.x, c1.y, c2.x, c2.y, p.x, p.y);
            }
            PathCommand::Close => {
                d.push_str("Z ");
            }
        }
    }

    let bounds = if min_x.is_finite() && min_y.is_finite() {
        Rect::xywh(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        )
    } else {
        Rect::xywh(0.0, 0.0, 1.0, 1.0)
    };
    (d, bounds)
}

fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}
