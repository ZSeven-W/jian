use super::*;
use skrifa::color::{Color, ColorStop, Extend};
use skrifa::raw::types::Point;

const PALETTE: [Color; 2] = [
    Color {
        red: 255,
        green: 0,
        blue: 0,
        alpha: 255,
    },
    Color {
        red: 0,
        green: 0,
        blue: 255,
        alpha: 255,
    },
];

fn stops() -> [ColorStop; 2] {
    [
        ColorStop {
            offset: 0.0,
            palette_index: 0,
            alpha: 1.0,
        },
        ColorStop {
            offset: 1.0,
            palette_index: 1,
            alpha: 1.0,
        },
    ]
}

fn linear(stops: &[ColorStop], extend: Extend) -> ColrBrush<'_> {
    ColrBrush::LinearGradient {
        p0: Point::new(0.0, 0.0),
        p1: Point::new(4.0, 0.0),
        color_stops: stops,
        extend,
    }
}

#[test]
fn gradient_uses_inverse_brush_transform_and_preserves_outline() {
    let mut collector = ColrLayerCollector::new(&PALETTE);
    let outline = ColrTransform::from_elements([1.0, 0.0, 0.0, 1.0, 10.0, 5.0]);
    collector.push_transform(outline);
    let brush = ColrTransform::from_elements([0.0, 2.0, -2.0, 0.0, 3.0, 4.0]);
    collector.fill_glyph(GlyphId::new(42), Some(brush), linear(&stops(), Extend::Pad));
    let Draw::Fill { clip, paint } = &collector.layers[0] else {
        panic!("missing gradient")
    };
    assert_eq!(collector.clips[*clip].transform, outline);
    assert_eq!(paint.sample(Vector::new(13.0, 9.0)), [255, 0, 0, 255]);
    assert_eq!(paint.sample(Vector::new(13.0, 13.0)), [128, 0, 128, 255]);
    assert_eq!(paint.sample(Vector::new(13.0, 19.0)), [0, 0, 255, 255]);
}

#[test]
fn transparent_stop_does_not_tint_the_gradient() {
    let mut ramp = stops();
    ramp[1].alpha = 0.0;
    let paint = Paint::new(
        linear(&ramp, Extend::Pad),
        ColrTransform::default(),
        &PALETTE,
    );
    assert_eq!(paint.sample(Vector::new(2.0, 0.0)), [255, 0, 0, 128]);
}

#[test]
fn repeat_and_reflect_wrap_negative_offsets() {
    let sample = |extend| {
        Paint::new(linear(&stops(), extend), ColrTransform::default(), &PALETTE)
            .sample(Vector::new(-1.0, 0.0))
    };
    assert_eq!(sample(Extend::Repeat), [64, 0, 191, 255]);
    assert_eq!(sample(Extend::Reflect), [191, 0, 64, 255]);
}

#[test]
fn radial_gradient_interpolates_both_centers_and_radii() {
    for shift in [0.0, 2.0] {
        let paint = Paint::new(
            ColrBrush::RadialGradient {
                c0: Point::new(0.0, 0.0),
                c1: Point::new(shift, 0.0),
                r0: 1.0,
                r1: 5.0,
                color_stops: &stops(),
                extend: Extend::Pad,
            },
            ColrTransform::default(),
            &PALETTE,
        );
        assert_eq!(
            paint.sample(Vector::new(shift * 0.5, 3.0)),
            [128, 0, 128, 255]
        );
    }
}

#[test]
fn sweep_angles_are_clockwise_in_font_space() {
    let paint = Paint::new(
        ColrBrush::SweepGradient {
            c0: Point::new(0.0, 0.0),
            start_angle: 0.0,
            end_angle: 180.0,
            color_stops: &stops(),
            extend: Extend::Pad,
        },
        ColrTransform::default(),
        &PALETTE,
    );
    assert_eq!(paint.sample(Vector::new(0.0, -1.0)), [128, 0, 128, 255]);
}

#[test]
fn box_only_fill_survives_nested_glyph_clip() {
    let mut collector = ColrLayerCollector::new(&PALETTE);
    collector.push_clip_box(BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 12.0,
        y_max: 12.0,
    });
    collector.push_clip_glyph(GlyphId::new(42));
    collector.fill(ColrBrush::Solid {
        palette_index: 0,
        alpha: 1.0,
    });
    collector.pop_clip();
    collector.fill(ColrBrush::Solid {
        palette_index: 1,
        alpha: 0.6,
    });
    assert_eq!(collector.clips[1].parent, Some(0));
    assert!(matches!(
        collector.layers.as_slice(),
        [Draw::Fill { clip: 1, .. }, Draw::Fill { clip: 0, .. }]
    ));
}

#[test]
fn clip_intersection_uses_baseline_offsets_and_partial_coverage() {
    let parent = Coverage {
        placement: zeno::Placement {
            left: 1,
            top: 2,
            width: 2,
            height: 1,
        },
        mask: vec![255, 128],
    };
    let mut child = Coverage {
        placement: zeno::Placement {
            left: 0,
            top: 3,
            width: 3,
            height: 2,
        },
        mask: vec![128; 6],
    };
    child.intersect(&parent);
    assert_eq!(child.mask, [0, 0, 0, 0, 128, 64]);
}

#[test]
fn source_in_masks_the_isolated_group_before_source_over() {
    let mut group = [0, 0, 255, 153, 0, 0, 255, 0];
    composite(
        &mut group,
        &[255, 0, 0, 255, 255, 0, 0, 255],
        CompositeMode::SrcIn,
    );
    assert_eq!(group, [255, 0, 0, 153, 0, 0, 0, 0]);
    let mut background = [255; 8];
    composite(&mut background, &group, CompositeMode::SrcOver);
    assert_eq!(background, [255, 102, 102, 255, 255, 255, 255, 255]);
}
