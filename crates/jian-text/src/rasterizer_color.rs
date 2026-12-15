//! Color glyph (`COLR`/`CPAL`) and embedded bitmap (`sbix`/`CBDT`/`EBDT`)
//! rasterization helpers shared by [`crate::rasterizer::GlyphRasterizer`].

#[cfg(any(not(target_arch = "wasm32"), feature = "bitmap-png"))]
use std::io::Cursor;

use skrifa::bitmap::{BitmapData, BitmapGlyph, Origin as BitmapOrigin};
use skrifa::color::{
    Brush as ColrBrush, ColorGlyph, ColorPainter, CompositeMode, Transform as ColrTransform,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Format, Mask, Origin, Scratch, Transform, Vector};

#[cfg(any(not(target_arch = "wasm32"), feature = "bitmap-png"))]
use crate::error::TextError;
use crate::error::TextResult;
use crate::rasterizer::{GlyphBitmapFormat, RasterRequest, RasterizedGlyph, ZenoOutlinePen};

pub(crate) fn rasterize_colr_glyph(
    font: &FontRef<'_>,
    color_glyph: &ColorGlyph<'_>,
    location: LocationRef<'_>,
    req: &RasterRequest<'_>,
    commands: &mut Vec<Command>,
    scratch: &mut Scratch,
) -> TextResult<Option<RasterizedGlyph>> {
    let Ok(cpal) = font.cpal() else {
        return Ok(None);
    };
    let Ok(records) = cpal.color_records_array().transpose() else {
        return Ok(None);
    };
    let palette = records.unwrap_or(&[]);
    let upem = font.head().map(|h| h.units_per_em()).unwrap_or(1000);
    let scale = Size::new(req.font_size).linear_scale(upem);

    let mut collector = ColrLayerCollector {
        palette,
        transform_stack: vec![ColrTransform::default()],
        clip_glyph: None,
        layers: Vec::new(),
    };
    if color_glyph.paint(location, &mut collector).is_err() || collector.layers.is_empty() {
        return Ok(None);
    }

    let outlines = font.outline_glyphs();
    let mut rendered_layers: Vec<(zeno::Placement, Vec<u8>, [u8; 4])> = Vec::new();
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;

    for layer in collector.layers {
        let Some(outline) = outlines.get(layer.glyph_id) else {
            continue;
        };
        commands.clear();
        let mut pen = ZenoOutlinePen { commands };
        if outline
            .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
            .is_err()
        {
            continue;
        }
        let t = layer.transform;
        let zeno_t = Transform::new(
            t.xx * scale,
            t.yx * scale,
            t.xy * scale,
            t.yy * scale,
            t.dx * scale,
            t.dy * scale,
        );
        let mut mask_buf = Vec::new();
        let offset = Vector::new(req.subpixel_bin.offset_px(), 0.0);
        let pl = Mask::with_scratch(&commands[..], scratch)
            .format(Format::Alpha)
            .origin(Origin::BottomLeft)
            .transform(Some(zeno_t))
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| mask_buf.resize(fmt.buffer_size(w, h), 0))
            .render_into(&mut mask_buf[..], None);

        if pl.width == 0 || pl.height == 0 {
            continue;
        }
        let top_y = -pl.top;
        min_x = min_x.min(pl.left);
        max_x = max_x.max(pl.left + pl.width as i32);
        min_y = min_y.min(top_y);
        max_y = max_y.max(top_y + pl.height as i32);
        rendered_layers.push((pl, mask_buf, layer.rgba));
    }

    if rendered_layers.is_empty() || max_x <= min_x || max_y <= min_y {
        return Ok(None);
    }

    let width = (max_x - min_x) as u32;
    let height = (max_y - min_y) as u32;
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];

    for (pl, mask, color) in rendered_layers {
        let dst_x0 = pl.left - min_x;
        let dst_y0 = (-pl.top) - min_y;
        blit_colored_mask(
            &mask, pl.width, pl.height, dst_x0, dst_y0, color, &mut rgba, width, height,
        );
    }

    Ok(Some(RasterizedGlyph {
        width,
        height,
        left: min_x,
        top: -min_y,
        format: GlyphBitmapFormat::Rgba8Unorm,
        subpixel_bin: req.subpixel_bin,
        data: rgba,
    }))
}

pub(crate) fn rasterize_bitmap_glyph(
    bm: &BitmapGlyph<'_>,
    req: &RasterRequest<'_>,
) -> TextResult<Option<RasterizedGlyph>> {
    let (src_w, src_h, mut rgba, is_color) = match &bm.data {
        #[cfg(any(not(target_arch = "wasm32"), feature = "bitmap-png"))]
        BitmapData::Png(bytes) => {
            let (w, h, data) = decode_png_rgba(bytes)?;
            (w, h, data, true)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "bitmap-png")))]
        BitmapData::Png(_) => return Ok(None),
        BitmapData::Bgra(bytes) => {
            let mut data = Vec::with_capacity(bytes.len());
            for px in bytes.as_chunks::<4>().0 {
                data.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            (bm.width, bm.height, data, true)
        }
        BitmapData::Mask(mask) => {
            let expected = (bm.width as usize).saturating_mul(bm.height as usize);
            let mut alpha = vec![0u8; expected];
            if mask.bpp == 8 && mask.data.len() >= expected {
                alpha.copy_from_slice(&mask.data[..expected]);
            }
            (bm.width, bm.height, alpha, false)
        }
    };

    if src_w == 0 || src_h == 0 {
        return Ok(None);
    }

    let scale = if bm.ppem_y > 0.0 {
        req.font_size / bm.ppem_y
    } else {
        1.0
    };

    let (dst_w, dst_h) = if is_color && (scale - 1.0).abs() > 0.02 {
        let w = ((src_w as f32) * scale).round().max(1.0) as u32;
        let h = ((src_h as f32) * scale).round().max(1.0) as u32;
        rgba = resize_rgba_bilinear(&rgba, src_w, src_h, w, h);
        (w, h)
    } else {
        (src_w, src_h)
    };

    let left = (bm.inner_bearing_x * scale).round() as i32;
    let top = match bm.placement_origin {
        BitmapOrigin::BottomLeft => (bm.inner_bearing_y * scale).round() as i32 + dst_h as i32,
        BitmapOrigin::TopLeft => (bm.inner_bearing_y * scale).round() as i32,
    };

    Ok(Some(RasterizedGlyph {
        width: dst_w,
        height: dst_h,
        left,
        top,
        format: if is_color {
            GlyphBitmapFormat::Rgba8Unorm
        } else {
            GlyphBitmapFormat::R8Unorm
        },
        subpixel_bin: req.subpixel_bin,
        data: rgba,
    }))
}

struct ColrLayer {
    glyph_id: GlyphId,
    transform: ColrTransform,
    rgba: [u8; 4],
}

struct ColrLayerCollector<'a> {
    palette: &'a [skrifa::color::Color],
    transform_stack: Vec<ColrTransform>,
    clip_glyph: Option<(GlyphId, ColrTransform)>,
    layers: Vec<ColrLayer>,
}

impl ColrLayerCollector<'_> {
    fn resolve_palette_color(&self, palette_index: u16, alpha: f32) -> [u8; 4] {
        let a_mult = alpha.clamp(0.0, 1.0);
        if palette_index == u16::MAX {
            return [128, 128, 128, (255.0 * a_mult).round() as u8];
        }
        if let Some(rec) = self.palette.get(usize::from(palette_index)) {
            [
                rec.red,
                rec.green,
                rec.blue,
                (f32::from(rec.alpha) * a_mult).round().clamp(0.0, 255.0) as u8,
            ]
        } else {
            [128, 128, 128, (255.0 * a_mult).round() as u8]
        }
    }

    fn current_transform(&self) -> ColrTransform {
        self.transform_stack.last().copied().unwrap_or_default()
    }
}

impl ColorPainter for ColrLayerCollector<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        let prev = self.current_transform();
        let combined = ColrTransform {
            xx: prev.xx * transform.xx + prev.xy * transform.yx,
            yx: prev.yx * transform.xx + prev.yy * transform.yx,
            xy: prev.xx * transform.xy + prev.xy * transform.yy,
            yy: prev.yx * transform.xy + prev.yy * transform.yy,
            dx: prev.xx * transform.dx + prev.xy * transform.dy + prev.dx,
            dy: prev.yx * transform.dx + prev.yy * transform.dy + prev.dy,
        };
        self.transform_stack.push(combined);
    }

    fn pop_transform(&mut self) {
        if self.transform_stack.len() > 1 {
            self.transform_stack.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        self.clip_glyph = Some((glyph_id, self.current_transform()));
    }

    fn push_clip_box(&mut self, _clip_box: skrifa::raw::types::BoundingBox<f32>) {}

    fn pop_clip(&mut self) {
        self.clip_glyph = None;
    }

    fn fill(&mut self, brush: ColrBrush<'_>) {
        let Some((glyph_id, transform)) = self.clip_glyph else {
            return;
        };
        let rgba = match brush {
            ColrBrush::Solid {
                palette_index,
                alpha,
            } => self.resolve_palette_color(palette_index, alpha),
            ColrBrush::LinearGradient { color_stops, .. }
            | ColrBrush::RadialGradient { color_stops, .. }
            | ColrBrush::SweepGradient { color_stops, .. } => color_stops
                .first()
                .map(|s| self.resolve_palette_color(s.palette_index, s.alpha))
                .unwrap_or([128, 128, 128, 255]),
        };
        self.layers.push(ColrLayer {
            glyph_id,
            transform,
            rgba,
        });
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

#[test]
fn colr_brush_transform_does_not_move_the_glyph_outline() {
    use skrifa::color::Extend;
    use skrifa::raw::types::Point;

    let mut collector = ColrLayerCollector {
        palette: &[],
        transform_stack: vec![ColrTransform::default()],
        clip_glyph: None,
        layers: Vec::new(),
    };
    let outline = ColrTransform::from_elements([1.0, 0.0, 0.0, 1.0, 12.0, -4.0]);
    let brush = ColrTransform::from_elements([0.0, 2.0, -2.0, 0.0, -50.0, 30.0]);
    collector.push_transform(outline);
    collector.fill_glyph(
        GlyphId::new(42),
        Some(brush),
        ColrBrush::LinearGradient {
            p0: Point::new(0.0, 0.0),
            p1: Point::new(1.0, 0.0),
            color_stops: &[],
            extend: Extend::Pad,
        },
    );
    assert_eq!(collector.layers.len(), 1);
    assert_eq!(collector.layers[0].transform, outline);
}

#[cfg(any(not(target_arch = "wasm32"), feature = "bitmap-png"))]
fn decode_png_rgba(bytes: &[u8]) -> TextResult<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|err| TextError::RasterizationFailed(format!("emoji PNG decode failed: {err}")))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| TextError::RasterizationFailed("emoji PNG buffer size overflow".into()))?;
    let mut raw = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut raw)
        .map_err(|err| TextError::RasterizationFailed(format!("emoji PNG frame failed: {err}")))?;
    let slice = &raw[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => slice.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in slice.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in slice.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in slice {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => {
            return Err(TextError::RasterizationFailed(format!(
                "unsupported emoji PNG color type: {other:?}"
            )));
        }
    };
    Ok((info.width, info.height, rgba))
}

fn resize_rgba_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 4];
    let scale_x = sw as f32 / dw as f32;
    let scale_y = sh as f32 / dh as f32;
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;

            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let out_i = ((y * dw + x) * 4) as usize;

            for c in 0..4 {
                let top = f32::from(src[i00 + c]) * (1.0 - fx) + f32::from(src[i10 + c]) * fx;
                let bot = f32::from(src[i01 + c]) * (1.0 - fx) + f32::from(src[i11 + c]) * fx;
                dst[out_i + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

#[allow(clippy::too_many_arguments)]
fn blit_colored_mask(
    mask: &[u8],
    mw: u32,
    mh: u32,
    dx: i32,
    dy: i32,
    color: [u8; 4],
    dst: &mut [u8],
    dw: u32,
    dh: u32,
) {
    let base_a = f32::from(color[3]) / 255.0;
    for y in 0..mh {
        let ty = dy + y as i32;
        if ty < 0 || ty >= dh as i32 {
            continue;
        }
        for x in 0..mw {
            let tx = dx + x as i32;
            if tx < 0 || tx >= dw as i32 {
                continue;
            }
            let cov = mask[(y * mw + x) as usize];
            if cov == 0 {
                continue;
            }
            let sa = (f32::from(cov) / 255.0) * base_a;
            let inv_sa = 1.0 - sa;
            let di = ((ty as u32 * dw + tx as u32) * 4) as usize;
            let da = f32::from(dst[di + 3]) / 255.0;
            let out_a = sa + da * inv_sa;
            if out_a <= 0.0 {
                continue;
            }
            for c in 0..3 {
                let sc = f32::from(color[c]) * sa;
                let dc = f32::from(dst[di + c]) * da * inv_sa;
                dst[di + c] = ((sc + dc) / out_a).round().clamp(0.0, 255.0) as u8;
            }
            dst[di + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}
