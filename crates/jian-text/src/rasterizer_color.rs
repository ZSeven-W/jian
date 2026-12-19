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
use skrifa::raw::types::BoundingBox;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Command, Format, Mask, Origin, Scratch, Transform, Vector};

#[cfg(any(not(target_arch = "wasm32"), feature = "bitmap-png"))]
use crate::error::TextError;
use crate::error::TextResult;
use crate::rasterizer::{GlyphBitmapFormat, RasterRequest, RasterizedGlyph, ZenoOutlinePen};

#[path = "colr_paint.rs"]
mod colr_paint;
use colr_paint::Paint;

#[cfg(test)]
#[path = "colr_paint_tests.rs"]
mod tests;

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

    let mut collector = ColrLayerCollector::new(palette);
    if color_glyph.paint(location, &mut collector).is_err() || collector.layers.is_empty() {
        return Ok(None);
    }

    let outlines = font.outline_glyphs();
    let mut masks: Vec<Coverage> = Vec::with_capacity(collector.clips.len());
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;

    for clip in collector.clips {
        commands.clear();
        let pixel_bounds = matches!(clip.shape, ClipShape::Box(_))
            && clip.transform.xy == 0.0
            && clip.transform.yx == 0.0;
        match clip.shape {
            ClipShape::Glyph(glyph_id) => {
                let Some(outline) = outlines.get(glyph_id) else {
                    return Ok(None);
                };
                let mut pen = ZenoOutlinePen { commands };
                if outline
                    .draw(DrawSettings::unhinted(Size::unscaled(), location), &mut pen)
                    .is_err()
                {
                    return Ok(None);
                }
            }
            ClipShape::Box(rect) => commands.extend([
                Command::MoveTo(Vector::new(rect.x_min, rect.y_min)),
                Command::LineTo(Vector::new(rect.x_max, rect.y_min)),
                Command::LineTo(Vector::new(rect.x_max, rect.y_max)),
                Command::LineTo(Vector::new(rect.x_min, rect.y_max)),
                Command::Close,
            ]),
        }
        let t = clip.transform;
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

        if pixel_bounds {
            for alpha in &mut mask_buf {
                if *alpha > 0 {
                    *alpha = 255;
                }
            }
        }
        let mut coverage = Coverage {
            placement: pl,
            mask: mask_buf,
        };
        if let Some(parent) = clip.parent {
            coverage.intersect(&masks[parent]);
        }
        masks.push(coverage);
    }
    for operation in &collector.layers {
        let Draw::Fill { clip, .. } = operation else {
            continue;
        };
        let pl = masks[*clip].placement;
        if pl.width == 0 || pl.height == 0 {
            continue;
        }
        let top_y = -pl.top;
        min_x = min_x.min(pl.left);
        max_x = max_x.max(pl.left + pl.width as i32);
        min_y = min_y.min(top_y);
        max_y = max_y.max(top_y + pl.height as i32);
    }

    if max_x <= min_x || max_y <= min_y {
        return Ok(None);
    }

    let width = (max_x - min_x) as u32;
    let height = (max_y - min_y) as u32;
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];

    let mut groups = Vec::new();
    for operation in collector.layers {
        let (clip, paint) = match operation {
            Draw::Push => {
                let group = vec![0; rgba.len()];
                groups.push(std::mem::replace(&mut rgba, group));
                continue;
            }
            Draw::Pop(mode) => {
                let Some(mut backdrop) = groups.pop() else {
                    return Ok(None);
                };
                composite(&mut backdrop, &rgba, mode);
                rgba = backdrop;
                continue;
            }
            Draw::Fill { clip, paint } => (clip, paint),
        };
        let pl = masks[clip].placement;
        let dst_x0 = pl.left - min_x;
        let dst_y0 = (-pl.top) - min_y;
        blit_colored_mask(
            &masks[clip].mask,
            pl,
            dst_x0,
            dst_y0,
            paint,
            scale,
            req.subpixel_bin.offset_px(),
            &mut rgba,
            width,
            height,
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

enum Draw {
    Fill { clip: usize, paint: Paint },
    Push,
    Pop(CompositeMode),
}

enum ClipShape {
    Glyph(GlyphId),
    Box(BoundingBox<f32>),
}

struct Clip {
    shape: ClipShape,
    transform: ColrTransform,
    parent: Option<usize>,
}

struct Coverage {
    placement: zeno::Placement,
    mask: Vec<u8>,
}

impl Coverage {
    fn intersect(&mut self, parent: &Self) {
        let bounds = parent.placement;
        let left = self.placement.left - bounds.left;
        let top = bounds.top - self.placement.top;
        let width = self.placement.width as usize;
        for (index, alpha) in self.mask.iter_mut().enumerate() {
            let column = left + (index % width) as i32;
            let row = top + (index / width) as i32;
            if column < 0 || row < 0 || column >= bounds.width as i32 || row >= bounds.height as i32
            {
                *alpha = 0;
            } else {
                let other = parent.mask[row as usize * bounds.width as usize + column as usize];
                *alpha = ((u16::from(*alpha) * u16::from(other) + 127) / 255) as u8;
            }
        }
    }
}

struct ColrLayerCollector<'a> {
    palette: &'a [skrifa::color::Color],
    transform_stack: Vec<ColrTransform>,
    clips: Vec<Clip>,
    current_clip: Option<usize>,
    layers: Vec<Draw>,
}

impl<'a> ColrLayerCollector<'a> {
    fn new(palette: &'a [skrifa::color::Color]) -> Self {
        Self {
            palette,
            transform_stack: vec![ColrTransform::default()],
            clips: Vec::new(),
            current_clip: None,
            layers: Vec::new(),
        }
    }

    fn push_clip(&mut self, shape: ClipShape) {
        let index = self.clips.len();
        self.clips.push(Clip {
            shape,
            transform: self.current_transform(),
            parent: self.current_clip,
        });
        self.current_clip = Some(index);
    }

    fn current_transform(&self) -> ColrTransform {
        self.transform_stack.last().copied().unwrap_or_default()
    }
}

impl ColorPainter for ColrLayerCollector<'_> {
    fn push_transform(&mut self, transform: ColrTransform) {
        self.transform_stack
            .push(self.current_transform() * transform);
    }

    fn pop_transform(&mut self) {
        if self.transform_stack.len() > 1 {
            self.transform_stack.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        self.push_clip(ClipShape::Glyph(glyph_id));
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        self.push_clip(ClipShape::Box(clip_box));
    }

    fn pop_clip(&mut self) {
        self.current_clip = self.current_clip.and_then(|index| self.clips[index].parent);
    }

    fn fill(&mut self, brush: ColrBrush<'_>) {
        let Some(clip) = self.current_clip else {
            return;
        };
        let paint = Paint::new(brush, self.current_transform(), self.palette);
        self.layers.push(Draw::Fill { clip, paint });
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {
        self.layers.push(Draw::Push);
    }

    fn pop_layer_with_mode(&mut self, mode: CompositeMode) {
        self.layers.push(Draw::Pop(mode));
    }
}

#[test]
fn colr_brush_transform_does_not_move_the_glyph_outline() {
    use skrifa::color::Extend;
    use skrifa::raw::types::Point;

    let mut collector = ColrLayerCollector::new(&[]);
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
    let Draw::Fill { clip, .. } = collector.layers[0] else {
        panic!("missing fill")
    };
    assert_eq!(collector.clips[clip].transform, outline);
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
    placement: zeno::Placement,
    dx: i32,
    dy: i32,
    paint: Paint,
    scale: f32,
    phase: f32,
    dst: &mut [u8],
    dw: u32,
    dh: u32,
) {
    let (mw, mh) = (placement.width, placement.height);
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
            let position = Vector::new(
                placement.left as f32 + x as f32 + 0.5 - phase,
                placement.top as f32 - y as f32 - 0.5,
            ) / scale;
            let color = paint.sample(position);
            let di = ((ty as u32 * dw + tx as u32) * 4) as usize;
            source_over(&mut dst[di..di + 4], &color, cov);
        }
    }
}

fn source_over(dst: &mut [u8], src: &[u8], coverage: u8) {
    let source_alpha = f32::from(src[3]) * f32::from(coverage) / 255.0;
    if source_alpha == 0.0 {
        return;
    }
    let dest_alpha = f32::from(dst[3]) * (1.0 - source_alpha / 255.0);
    let alpha = source_alpha + dest_alpha;
    for channel in 0..3 {
        dst[channel] = ((f32::from(src[channel]) * source_alpha
            + f32::from(dst[channel]) * dest_alpha)
            / alpha)
            .round() as u8;
    }
    dst[3] = alpha.round() as u8;
}

fn composite(backdrop: &mut [u8], source: &[u8], mode: CompositeMode) {
    for (dst, src) in backdrop
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(source.as_chunks::<4>().0)
    {
        if mode == CompositeMode::SrcIn {
            let alpha = (u16::from(dst[3]) * u16::from(src[3]) + 127) / 255;
            if alpha == 0 {
                dst.fill(0);
            } else {
                dst[..3].copy_from_slice(&src[..3]);
                dst[3] = alpha as u8;
            }
        } else {
            source_over(dst, src, 255);
        }
    }
}
