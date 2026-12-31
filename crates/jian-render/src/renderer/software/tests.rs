use super::*;
use crate::types::{AtlasSpritePrimitive, AtlasUpload, CornerRadii, SdfQuadPrimitive};
use jian_gpu::GpuConfig;
use std::sync::Arc;
use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm};

fn solid(rect: RectF, color: Color4) -> SceneOp {
    SceneOp::SdfQuad(SdfQuadPrimitive {
        rect,
        radii: CornerRadii::ZERO,
        fill: QuadFill::Solid(color),
        stroke_color: Color4::TRANSPARENT,
        stroke_width: 0.,
        opacity: 1.,
    })
}

fn glyph() -> AtlasSpritePrimitive {
    AtlasSpritePrimitive {
        key: 113,
        format: SpriteFormat::AlphaR8,
        rect: RectF::new(-2., 1., 16., 16.),
        color: Color4::new(0.12, 0.54, 0.9, 0.78),
        upload: Some(AtlasUpload {
            width: 16,
            height: 16,
            pixels: Arc::new((0..=255).collect()),
        }),
    }
}

#[test]
fn format_clip_and_state_are_preserved() {
    let mut s = RenderScene::new(Color4::TRANSPARENT);
    let red = Color4::from_rgba_u8(200, 50, 40, 255);
    s.save();
    s.concat_transform(Affine2D::scale(2., 2.));
    s.push_clip(ClipShape::Rect(RectF::new(1., 1., 3., 3.)));
    s.push(solid(RectF::new(-1., -2., 8., 8.), red));
    s.restore();
    s.push(solid(RectF::new(0., 0., 1., 1.), Color4::WHITE));
    let mut frame = FlatFrame::default();
    for (format, sample) in [
        (Rgba8Unorm, [200, 50, 40, 255]),
        (Bgra8Unorm, [40, 50, 200, 255]),
    ] {
        frame.compose((9, 8), format, &s).unwrap();
        assert_eq!(frame.pixels[0].to_ne_bytes(), [255; 4]);
        assert_eq!(frame.pixels[1].to_ne_bytes(), [0; 4]);
        assert_eq!(frame.pixels[20].to_ne_bytes(), sample);
        assert_eq!(
            frame
                .pixels
                .iter()
                .filter(|v| v.to_ne_bytes() == sample)
                .count(),
            36
        );
    }
}

#[test]
fn unsupported_content_rejects_the_whole_pass() {
    let mut s = RenderScene::new(Color4::BLACK);
    let mut frame = FlatFrame::default();
    let square = solid(RectF::new(0., 0., 3., 3.), Color4::WHITE);
    s.push(square.clone());
    let SceneOp::SdfQuad(mut rounded) = square else {
        unreachable!()
    };
    rounded.radii = CornerRadii([f32::NAN; 4]);
    let mut bad = glyph();
    bad.upload.as_mut().unwrap().width = 32;
    let mut missing = glyph();
    missing.upload = None;
    for op in [
        SceneOp::SdfQuad(rounded),
        SceneOp::AtlasSprite(bad),
        SceneOp::AtlasSprite(missing),
        SceneOp::Save,
        SceneOp::Restore,
        SceneOp::PushBackdropBlurLayer {
            sigma: 4.,
            glass: None,
        },
        solid(RectF::new(0., 1., -3., 3.), Color4::WHITE),
        solid(RectF::new(f32::NAN, 0., 1., 1.), Color4::WHITE),
    ] {
        s.push(op);
        assert!(frame.compose((8, 8), Rgba8Unorm, &s).is_none());
        s.ops.pop();
    }
    assert!(frame.compose((8, 8), Rgba8Unorm, &s).is_some());
    assert!(frame.compose((u32::MAX, 32), Rgba8Unorm, &s).is_none());
}

#[test]
fn direct_upload_matches_shaders_for_clipped_glyphs_and_does_not_publish_failed_frames() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).unwrap();
    let mut reference = GpuRenderer::new(&ctx);
    let mut frame = FlatFrame::default();
    let size = (83, 29);
    let dst = jian_gpu::OffscreenTarget::with_sample_count(&ctx, size.0, size.1, 1).unwrap();
    let mut s = RenderScene::new(Color4::new(0.1, 0.2, 0.4, 0.8));
    s.push(solid(
        RectF::new(2., 4., 78., 20.),
        Color4::from_rgba_u8(16, 135, 87, 255),
    ));
    for (i, color) in [Color4::WHITE, Color4::BLACK, glyph().color]
        .into_iter()
        .enumerate()
    {
        let mut g = glyph();
        g.rect.x += i as f32 * 24.;
        g.color = color;
        s.save();
        s.push_clip(ClipShape::Rect(RectF::new(0., 3., 80., 20.)));
        s.push_sprite(g);
        s.restore();
    }
    assert!(frame.upload(&ctx, dst.color_texture(), size, Rgba8Unorm, &s));
    let actual = dst.readback_rgba8(&ctx).unwrap();
    let mut bad = s.clone();
    bad.clear_color = Color4::BLACK;
    bad.push_blur_layer(None, 4.);
    assert!(!frame.upload(&ctx, dst.color_texture(), size, Rgba8Unorm, &bad));
    assert_eq!(actual, dst.readback_rgba8(&ctx).unwrap());
    for samples in [1, 4] {
        let target =
            jian_gpu::OffscreenTarget::with_sample_count(&ctx, size.0, size.1, samples).unwrap();
        let expected = reference.capture_offscreen(&ctx, &target, &s).unwrap();
        let max = expected
            .iter()
            .zip(&actual)
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap();
        assert!(
            max <= 1,
            "sample count {samples}, maximum channel difference {max}"
        );
    }
    assert!(ctx.last_error().is_none());
}

#[test]
fn corner_masks_agree_with_the_shader_at_clips_and_two_densities() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).unwrap();
    let mut renderer = GpuRenderer::new(&ctx);
    let mut frame = FlatFrame::default();
    for dpr in [1, 2] {
        let size = (100 * dpr, 60 * dpr);
        let target = jian_gpu::OffscreenTarget::with_sample_count(&ctx, size.0, size.1, 1).unwrap();
        let mut scene = RenderScene::new(Color4::from_rgba_u8(243, 245, 247, 255));
        scene.save();
        scene.push_clip(ClipShape::Rect(RectF::new(2., 3., 88., 43.)));
        for (rect, radii) in [
            (RectF::new(-2., 1., 23., 39.), [20., 4., 2.5, 8.]),
            (RectF::new(25., 7., 39., 44.), [0., 10., 9., 18.]),
            (RectF::new(70., 20., 24., 20.), [10.; 4]),
        ] {
            let SceneOp::SdfQuad(mut q) = solid(rect, Color4::from_rgba_u8(137, 48, 203, 255))
            else {
                unreachable!()
            };
            q.radii = CornerRadii(radii);
            scene.push_sdf_quad(q);
        }
        scene.restore();
        let s = scene.into_dpi_scaled(dpr as f32);
        let expected = renderer.capture_offscreen(&ctx, &target, &s).unwrap();
        let actual = frame.bgra8(size, &s).unwrap();
        assert_eq!(expected.len(), actual.len());
        for (index, (a, b)) in expected
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0.iter())
            .enumerate()
        {
            let rgba = [b[2], b[1], b[0], b[3]];
            assert!(
                a.iter().zip(rgba).all(|(&v, w)| v.abs_diff(w) <= 1),
                "pixel {index} at {dpr}x: {a:?} vs {rgba:?}"
            );
        }
    }
}

#[test]
fn fractional_controls_match_stroked_translucent_clipped_gpu_quads() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).unwrap();
    let mut gpu = GpuRenderer::new(&ctx);
    let mut flat = FlatFrame::default();
    for scale in [1., 1.25, 1.5, 2.] {
        let size = (160, 120);
        let target = jian_gpu::OffscreenTarget::with_sample_count(&ctx, size.0, size.1, 1).unwrap();
        let mut scene = RenderScene::new(Color4::from_rgba_u8(40, 70, 100, 255));
        scene.push_shadow(crate::types::ShadowPrimitive {
            rect: RectF::new(4., 4., 56., 21.),
            radii: CornerRadii([6.; 4]),
            offset: [1., 2.],
            blur_sigma: 3.,
            spread: 1.,
            kind: crate::types::ShadowKind::Drop,
            color: Color4::from_rgba_u8(12, 21, 50, 80),
        });
        scene.push_line(crate::types::LinePrimitive {
            from: [11., 57.],
            to: [71., 57.],
            color: Color4::WHITE,
            width: 1.75,
            cap: crate::types::StrokeCap::Butt,
            dash_len: 0.,
            gap_len: 0.,
            dash_offset: 0.,
        });
        scene.save();
        scene.push_clip(ClipShape::RoundRect {
            rect: RectF::new(1.25, 2.25, 74., 51.),
            radii: CornerRadii([9., 2., 8., 5.]),
        });
        let SceneOp::SdfQuad(mut q) = solid(
            RectF::new(0.5, 2.75, 70.75, 44.5),
            Color4::from_rgba_u8(225, 127, 7, 155),
        ) else {
            unreachable!()
        };
        q.opacity = 0.8;
        q.radii = CornerRadii([5., 6., 2., 8.]);
        q.stroke_color = Color4::from_rgba_u8(30, 170, 213, 181);
        q.stroke_width = 1.5;
        scene.push_sdf_quad(q.clone());
        q.rect = RectF::new(10.25, 10., 35., 21.);
        q.fill = QuadFill::None;
        scene.push_sdf_quad(q);
        scene.restore();
        let scene = scene.into_dpi_scaled(scale);
        let expected = gpu.capture_offscreen(&ctx, &target, &scene).unwrap();
        let actual = flat.bgra8(size, &scene).unwrap();
        assert_eq!(expected.len(), actual.len());
        let mut worst = 0;
        for (a, b) in expected
            .as_chunks::<4>()
            .0
            .iter()
            .zip(actual.as_chunks::<4>().0)
        {
            for (v, w) in a.iter().zip([b[2], b[1], b[0], b[3]]) {
                worst = worst.max(v.abs_diff(w));
            }
        }
        // Two quantized, premultiplied layers may each round by one code.
        assert!(worst <= 2, "dpr {scale} worst channel delta {worst}");
    }
}
