use skrifa::color::{Brush, Color, Extend, Transform};
use zeno::Vector;

pub(super) enum Paint {
    Solid([u8; 4]),
    Gradient {
        inverse: Transform,
        shape: Shape,
        extend: Extend,
        stops: Vec<(f32, [u8; 4])>,
    },
}

pub(super) enum Shape {
    Linear {
        origin: Vector,
        axis: Vector,
    },
    Radial {
        center: Vector,
        radius: f32,
        shift: Vector,
        growth: f32,
    },
    Sweep {
        center: Vector,
        start: f32,
        span: f32,
    },
}

fn inverse(matrix: Transform) -> Option<Transform> {
    let det = matrix.xx * matrix.yy - matrix.xy * matrix.yx;
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    Some(Transform {
        xx: matrix.yy / det,
        xy: -matrix.xy / det,
        yx: -matrix.yx / det,
        yy: matrix.xx / det,
        dx: (matrix.xy * matrix.dy - matrix.yy * matrix.dx) / det,
        dy: (matrix.yx * matrix.dx - matrix.xx * matrix.dy) / det,
    })
}

impl Paint {
    pub(super) fn new(brush: Brush<'_>, transform: Transform, palette: &[Color]) -> Self {
        let resolve = |index: u16, alpha: f32| {
            let color = palette
                .get(usize::from(index))
                .filter(|_| index != u16::MAX);
            let [red, green, blue, opacity] = color.map_or([128, 128, 128, 255], |entry| {
                [entry.red, entry.green, entry.blue, entry.alpha]
            });
            [
                red,
                green,
                blue,
                (f32::from(opacity) * alpha.clamp(0.0, 1.0)).round() as u8,
            ]
        };
        let (shape, extend, stops) = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => return Self::Solid(resolve(palette_index, alpha)),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => {
                let origin = Vector::new(p0.x, p0.y);
                let axis = Vector::new(p1.x, p1.y) - origin;
                (
                    Shape::Linear {
                        origin,
                        axis: axis / axis.length_squared(),
                    },
                    extend,
                    color_stops,
                )
            }
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
            } => {
                let center = Vector::new(c0.x, c0.y);
                (
                    Shape::Radial {
                        center,
                        radius: r0,
                        shift: Vector::new(c1.x, c1.y) - center,
                        growth: r1 - r0,
                    },
                    extend,
                    color_stops,
                )
            }
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                extend,
            } => (
                Shape::Sweep {
                    center: Vector::new(c0.x, c0.y),
                    start: start_angle,
                    span: end_angle - start_angle,
                },
                extend,
                color_stops,
            ),
        };
        let Some(inverse) = inverse(transform) else {
            return Self::Solid([0; 4]);
        };
        if stops.is_empty() {
            return Self::Solid([0; 4]);
        }
        let stops = stops
            .iter()
            .map(|stop| (stop.offset, resolve(stop.palette_index, stop.alpha)))
            .collect();
        Self::Gradient {
            inverse,
            shape,
            extend,
            stops,
        }
    }

    pub(super) fn sample(&self, position: Vector) -> [u8; 4] {
        match self {
            Self::Solid(color) => *color,
            Self::Gradient {
                inverse,
                shape,
                extend,
                stops,
            } => {
                let (local_x, local_y) = inverse.transform(position.x, position.y);
                let Some(offset) = shape
                    .offset(Vector::new(local_x, local_y))
                    .filter(|offset| offset.is_finite())
                else {
                    return [0; 4];
                };
                let offset = match extend {
                    Extend::Repeat => offset.rem_euclid(1.0),
                    Extend::Reflect => 1.0 - (offset.rem_euclid(2.0) - 1.0).abs(),
                    _ => offset,
                };
                let index = stops.partition_point(|(stop, _)| *stop <= offset);
                if index == 0 {
                    return stops[0].1;
                }
                let (start, first) = stops[index - 1];
                let Some(&(end, last)) = stops.get(index) else {
                    return first;
                };
                let weight = (offset - start) / (end - start);
                let left = f32::from(first[3]) * (1.0 - weight);
                let right = f32::from(last[3]) * weight;
                let alpha = left + right;
                if alpha == 0.0 {
                    return [0; 4];
                }
                let mut color = [0; 4];
                for channel in 0..3 {
                    color[channel] = ((left * f32::from(first[channel])
                        + right * f32::from(last[channel]))
                        / alpha)
                        .round() as u8;
                }
                color[3] = alpha.round() as u8;
                color
            }
        }
    }
}

impl Shape {
    fn offset(&self, point: Vector) -> Option<f32> {
        match *self {
            Self::Linear { origin, axis } => Some((point - origin).dot(axis)),
            Self::Sweep {
                center,
                start,
                span,
            } => {
                let delta = point - center;
                let angle = (-delta.y).atan2(delta.x).to_degrees().rem_euclid(360.0);
                if span == 0.0 {
                    return Some(if angle < start { 0.0 } else { 1.0 });
                }
                Some((angle - start) / span)
            }
            Self::Radial {
                center,
                radius,
                shift,
                growth,
            } => {
                let delta = point - center;
                if shift == Vector::ZERO {
                    return Some((delta.length() - radius) / growth);
                }
                let quadratic = shift.length_squared() - growth * growth;
                let projection = delta.dot(shift) + radius * growth;
                let constant = delta.length_squared() - radius * radius;
                let valid = |offset: &f32| radius + growth * offset >= 0.0;
                if quadratic == 0.0 {
                    return Some(constant / (2.0 * projection)).filter(valid);
                }
                let discriminant = projection * projection - quadratic * constant;
                if discriminant < 0.0 {
                    return None;
                }
                let root = discriminant.sqrt().copysign(quadratic);
                [
                    (projection + root) / quadratic,
                    (projection - root) / quadratic,
                ]
                .into_iter()
                .find(valid)
            }
        }
    }
}
