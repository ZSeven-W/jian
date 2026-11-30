//! Tests for `GlyphRasterizer`: R8Unorm 4-bin subpixel masks and RGBA8Unorm color emoji.

#![cfg(feature = "rasterizer")]

use jian_core::layout::measure::{FontStyleKind, StyledRun};
use jian_text::{
    GlyphBitmapFormat, GlyphRasterizer, JianMeasure, ParagraphSpec, RasterRequest, SubpixelBin,
    TextAlign, TextError,
};

fn shape_single(measure: &JianMeasure, text: &str, size: f32) -> jian_text::ShapedLayout {
    let run = StyledRun {
        text,
        font_family: None,
        font_size: size,
        font_weight: 400,
        font_style: FontStyleKind::Normal,
        letter_spacing: 0.0,
    };
    measure.shape_paragraph(&ParagraphSpec {
        runs: &[run],
        line_height: 0.0,
        max_width: None,
        align: TextAlign::Start,
        quantize: false,
    })
}

#[test]
fn rasterizes_r8unorm_grayscale_across_four_subpixel_bins() {
    let measure = JianMeasure::new();
    let layout = shape_single(&measure, "H", 24.0);
    let run = &layout.lines()[0].runs[0];
    let glyph = run.glyphs[0];

    let mut rasterizer = GlyphRasterizer::new();
    let mut bitmaps = Vec::new();
    let mut keys = Vec::new();

    for bin in SubpixelBin::ALL {
        let req = RasterRequest {
            font: &run.font,
            glyph_id: glyph.id,
            font_size: run.font_size,
            subpixel_bin: bin,
            normalized_coords: &run.normalized_coords,
            synthetic_bold: false,
            synthetic_italic_skew: None,
            hint: false,
        };
        keys.push(req.cache_key());
        let out = rasterizer
            .rasterize(&req)
            .expect("Latin glyph should rasterize");

        assert_eq!(out.format, GlyphBitmapFormat::R8Unorm);
        assert_eq!(out.subpixel_bin, bin);
        assert_eq!(out.bytes_per_pixel(), 1);
        assert!(out.width > 0 && out.height > 0);
        assert_eq!(out.data.len(), (out.width * out.height) as usize);
        assert!(
            out.data.iter().any(|&px| px > 128),
            "expected strong grayscale coverage in bin {bin:?}"
        );
        bitmaps.push(out);
    }

    // All 4 subpixel phase keys must be distinct.
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j]);
        }
    }

    // Shifting by 0.5px horizontally must produce a measurably different
    // coverage mask than 0.0px.
    assert_ne!(
        bitmaps[0].data, bitmaps[2].data,
        "0.0 and 0.5 subpixel phase bins should produce distinct alpha masks"
    );
}

#[test]
fn rasterizes_synthetic_bold_and_italic_and_rejects_invalid_size() {
    let measure = JianMeasure::new();
    let layout = shape_single(&measure, "A", 20.0);
    let run = &layout.lines()[0].runs[0];
    let glyph = run.glyphs[0];

    let mut rasterizer = GlyphRasterizer::new();
    let bad = RasterRequest {
        font: &run.font,
        glyph_id: glyph.id,
        font_size: 0.0,
        subpixel_bin: SubpixelBin::Zero,
        normalized_coords: &[],
        synthetic_bold: false,
        synthetic_italic_skew: None,
        hint: false,
    };
    assert!(matches!(
        rasterizer.rasterize(&bad),
        Err(TextError::InvalidParameter(_))
    ));

    let styled = RasterRequest {
        font: &run.font,
        glyph_id: glyph.id,
        font_size: 20.0,
        subpixel_bin: SubpixelBin::Quarter,
        normalized_coords: &run.normalized_coords,
        synthetic_bold: true,
        synthetic_italic_skew: Some(14.0),
        hint: false,
    };
    let out = rasterizer
        .rasterize(&styled)
        .expect("synthetic bold+italic should rasterize");
    assert_eq!(out.format, GlyphBitmapFormat::R8Unorm);
    assert!(!out.is_empty());
}

#[test]
fn rasterizes_rgba8unorm_color_emoji_when_color_font_available() {
    let measure = JianMeasure::new();
    let layout = shape_single(&measure, "🎨", 32.0);
    let run = &layout.lines()[0].runs[0];
    let glyph = run.glyphs[0];

    let mut rasterizer = GlyphRasterizer::new();
    let out = rasterizer
        .rasterize(&RasterRequest {
            font: &run.font,
            glyph_id: glyph.id,
            font_size: run.font_size,
            subpixel_bin: SubpixelBin::Zero,
            normalized_coords: &run.normalized_coords,
            synthetic_bold: false,
            synthetic_italic_skew: None,
            hint: false,
        })
        .expect("emoji glyph should rasterize");

    assert!(out.width > 0 && out.height > 0);
    assert_eq!(
        out.data.len(),
        (out.width as usize) * (out.height as usize) * out.bytes_per_pixel()
    );

    // On macOS/Windows/Android/iOS/OHOS hosts with a color emoji font, this
    // must produce an RGBA8Unorm bitmap with non-zero color channels.
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        assert_eq!(
            out.format,
            GlyphBitmapFormat::Rgba8Unorm,
            "expected RGBA8Unorm color emoji bitmap on macOS/Windows"
        );
        let has_color = out
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] > 0 && (px[0] != px[1] || px[1] != px[2]));
        assert!(has_color, "expected colored RGBA pixels for palette emoji");
    }
}
