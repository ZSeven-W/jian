//! Pure-Rust glyph rasterizer built directly on `skrifa 0.49` + `zeno 0.3`
//! (sharing the exact same `skrifa` / `read-fonts` instance used by `parley`,
//! eliminating duplicate OpenType parsing crates on `wasm32`).
//!
//! Produces two orthogonal bitmap formats per Program I §4.2:
//! - [`GlyphBitmapFormat::R8Unorm`]: 8-bit grayscale alpha coverage masks with
//!   4 horizontal subpixel phase bins (`0.0, 0.25, 0.5, 0.75` px). RGB LCD
//!   subpixel masks are intentionally not used because they break under rotated
//!   canvases, transparent compositing layers, and WebGL2.
//! - [`GlyphBitmapFormat::Rgba8Unorm`]: 32-bit color RGBA bitmaps for color
//!   emoji (`COLR`/`CPAL`, `sbix`, `CBDT`/`CBLC`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use skrifa::bitmap::BitmapStrikes;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
#[cfg(not(target_arch = "wasm32"))]
use skrifa::outline::{HintingInstance, HintingOptions};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use zeno::{Angle, Command, Fill, Format, Mask, Origin, Point, Scratch, Style, Transform, Vector};

use crate::error::{TextError, TextResult};
use crate::font_system::FontFaceRef;
use crate::rasterizer_color::{rasterize_bitmap_glyph, rasterize_colr_glyph};

/// Four horizontal subpixel positioning phase bins (`0.0, 0.25, 0.5, 0.75` px).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum SubpixelBin {
    #[default]
    Zero = 0,
    Quarter = 1,
    Half = 2,
    ThreeQuarters = 3,
}

impl SubpixelBin {
    /// All four horizontal subpixel phase bins in ascending order.
    pub const ALL: [Self; 4] = [Self::Zero, Self::Quarter, Self::Half, Self::ThreeQuarters];

    /// Horizontal subpixel offset in pixels (`0.0`, `0.25`, `0.5`, or `0.75`).
    pub const fn offset_px(self) -> f32 {
        match self {
            Self::Zero => 0.0,
            Self::Quarter => 0.25,
            Self::Half => 0.5,
            Self::ThreeQuarters => 0.75,
        }
    }

    /// Quantize a floating-point horizontal position into `(integer_pixel, bin)`.
    ///
    /// Rounds to the nearest quarter-pixel and uses Euclidean division so
    /// negative coordinates wrap cleanly into `[0.0, 0.75]`.
    pub fn from_position(x: f32) -> (i32, Self) {
        if !x.is_finite() {
            return (0, Self::Zero);
        }
        let quarters = (x * 4.0).round() as i64;
        let pixel = quarters.div_euclid(4) as i32;
        let bin = match quarters.rem_euclid(4) {
            0 => Self::Zero,
            1 => Self::Quarter,
            2 => Self::Half,
            _ => Self::ThreeQuarters,
        };
        (pixel, bin)
    }
}

/// Pixel storage format of a [`RasterizedGlyph`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GlyphBitmapFormat {
    /// 1 byte per pixel grayscale coverage (`wgpu::TextureFormat::R8Unorm`).
    R8Unorm,
    /// 4 bytes per pixel color RGBA (`wgpu::TextureFormat::Rgba8Unorm`).
    Rgba8Unorm,
}

impl GlyphBitmapFormat {
    /// Number of bytes per pixel for this format.
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8Unorm => 1,
            Self::Rgba8Unorm => 4,
        }
    }
}

/// Hashable atlas cache key describing one rasterized glyph variant.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RasterKey {
    pub blob_id: u64,
    pub face_index: u32,
    pub glyph_id: u16,
    /// Font size quantized to 1/16 px for deterministic cache lookups.
    pub size_px_q4: u32,
    pub subpixel_bin: SubpixelBin,
    pub synthetic_bold: bool,
    /// Italic skew in degrees quantized to 1/16 deg (`0` = none).
    pub italic_skew_q4: i16,
    /// Hash of normalized variation coordinates (`0` when empty).
    pub coords_hash: u64,
}

/// Input parameters for rasterizing one shaped glyph.
#[derive(Clone, Debug)]
pub struct RasterRequest<'a> {
    pub font: &'a FontFaceRef,
    pub glyph_id: u16,
    pub font_size: f32,
    pub subpixel_bin: SubpixelBin,
    pub normalized_coords: &'a [i16],
    pub synthetic_bold: bool,
    pub synthetic_italic_skew: Option<f32>,
    pub hint: bool,
}

impl<'a> RasterRequest<'a> {
    /// Compute the corresponding [`RasterKey`] for glyph atlas caching.
    pub fn cache_key(&self) -> RasterKey {
        let size_px_q4 = if self.font_size.is_finite() && self.font_size > 0.0 {
            (self.font_size * 16.0).round().clamp(1.0, u32::MAX as f32) as u32
        } else {
            0
        };
        let italic_skew_q4 = self
            .synthetic_italic_skew
            .filter(|s| s.is_finite())
            .map(|s| (s * 16.0).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16)
            .unwrap_or(0);
        let coords_hash = if self.normalized_coords.is_empty() {
            0
        } else {
            let mut hasher = DefaultHasher::new();
            self.normalized_coords.hash(&mut hasher);
            hasher.finish()
        };
        RasterKey {
            blob_id: self.font.blob_id(),
            face_index: self.font.face_index(),
            glyph_id: self.glyph_id,
            size_px_q4,
            subpixel_bin: self.subpixel_bin,
            synthetic_bold: self.synthetic_bold,
            italic_skew_q4,
            coords_hash,
        }
    }
}

/// Output bitmap and bearing metrics for one rasterized glyph.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RasterizedGlyph {
    pub width: u32,
    pub height: u32,
    /// Horizontal bearing from glyph origin to bitmap left edge (pixels).
    pub left: i32,
    /// Vertical bearing from baseline up to bitmap top edge (pixels).
    pub top: i32,
    pub format: GlyphBitmapFormat,
    pub subpixel_bin: SubpixelBin,
    pub data: Vec<u8>,
}

impl RasterizedGlyph {
    /// Returns `true` for whitespace or empty-outline glyphs with zero area.
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.data.is_empty()
    }

    /// Bytes per pixel for this bitmap's format.
    pub const fn bytes_per_pixel(&self) -> usize {
        self.format.bytes_per_pixel()
    }
}

/// Stateful pure-Rust glyph rasterizer built on `skrifa 0.49` + `zeno 0.3`.
pub struct GlyphRasterizer {
    scratch: Scratch,
    commands: Vec<Command>,
    coords_buf: Vec<NormalizedCoord>,
}

impl GlyphRasterizer {
    /// Create a new `GlyphRasterizer` with reusable path/mask scratch buffers.
    pub fn new() -> Self {
        Self {
            scratch: Scratch::new(),
            commands: Vec::with_capacity(128),
            coords_buf: Vec::new(),
        }
    }

    /// Rasterize a glyph into either an [`GlyphBitmapFormat::R8Unorm`] coverage
    /// mask (with horizontal subpixel phase shift) or an
    /// [`GlyphBitmapFormat::Rgba8Unorm`] color emoji bitmap.
    pub fn rasterize(&mut self, req: &RasterRequest<'_>) -> TextResult<RasterizedGlyph> {
        if !req.font_size.is_finite() || req.font_size <= 0.0 {
            return Err(TextError::InvalidParameter(format!(
                "font_size must be finite and > 0, got {}",
                req.font_size
            )));
        }

        let font = FontRef::from_index(req.font.bytes(), req.font.face_index()).map_err(|err| {
            TextError::InvalidFontData(format!(
                "skrifa failed to open face index {} for blob {}: {err}",
                req.font.face_index(),
                req.font.blob_id()
            ))
        })?;

        self.coords_buf.clear();
        self.coords_buf.extend(
            req.normalized_coords
                .iter()
                .copied()
                .map(NormalizedCoord::from_bits),
        );
        let glyph_id = GlyphId::from(req.glyph_id);

        // 1. Layered vector color outlines (COLRv0 / COLRv1 + CPAL) -> RGBA8Unorm.
        if let Some(color_glyph) = font.color_glyphs().get(glyph_id) {
            let location = LocationRef::new(&self.coords_buf);
            if let Some(raster) = rasterize_colr_glyph(
                &font,
                &color_glyph,
                location,
                req,
                &mut self.commands,
                &mut self.scratch,
            )? {
                return Ok(raster);
            }
        }

        // 2. Embedded color/grayscale bitmaps (sbix, CBDT/CBLC, EBDT/EBLC).
        let strikes = BitmapStrikes::new(&font);
        if let Some(bm_glyph) = strikes.glyph_for_size(Size::new(req.font_size), glyph_id) {
            if let Some(raster) = rasterize_bitmap_glyph(&bm_glyph, req)? {
                return Ok(raster);
            }
        }

        // 3. Scalable TrueType/CFF/VARC outline -> R8Unorm 4-bin subpixel mask.
        self.rasterize_outline(&font, glyph_id, req)
    }

    fn rasterize_outline(
        &mut self,
        font: &FontRef<'_>,
        glyph_id: GlyphId,
        req: &RasterRequest<'_>,
    ) -> TextResult<RasterizedGlyph> {
        let outlines = font.outline_glyphs();
        let outline = outlines.get(glyph_id).ok_or(TextError::GlyphNotFound {
            glyph_id: req.glyph_id,
        })?;

        let size = Size::new(req.font_size);
        let location = LocationRef::new(&self.coords_buf);

        // Hinting bytecode VM + autohinter tables add ~12 KiB gzip on wasm32
        // while GPU subpixel positioning uses unhinted outlines per §4.2.
        #[cfg(not(target_arch = "wasm32"))]
        let hinting = if req.hint {
            HintingInstance::new(&outlines, size, location, HintingOptions::default()).ok()
        } else {
            None
        };
        #[cfg(not(target_arch = "wasm32"))]
        let settings = match hinting.as_ref() {
            Some(inst) => DrawSettings::hinted(inst, false),
            None => DrawSettings::unhinted(size, location),
        };
        #[cfg(target_arch = "wasm32")]
        let settings = DrawSettings::unhinted(size, location);

        self.commands.clear();
        let mut pen = ZenoOutlinePen {
            commands: &mut self.commands,
        };
        outline.draw(settings, &mut pen).map_err(|err| {
            TextError::RasterizationFailed(format!(
                "outline draw failed for glyph {}: {err}",
                req.glyph_id
            ))
        })?;

        let transform = req
            .synthetic_italic_skew
            .filter(|s| s.is_finite() && *s != 0.0)
            .map(|deg| Transform::skew(Angle::from_degrees(deg), Angle::ZERO));

        let offset = Vector::new(req.subpixel_bin.offset_px(), 0.0);
        let mut data = Vec::new();
        let placement = Mask::with_scratch(&self.commands[..], &mut self.scratch)
            .format(Format::Alpha)
            .origin(Origin::BottomLeft)
            .style(Style::Fill(Fill::NonZero))
            .transform(transform)
            .offset(offset)
            .render_offset(offset)
            .inspect(|fmt, w, h| {
                data.resize(fmt.buffer_size(w, h), 0);
            })
            .render_into(&mut data[..], None);

        // Apply subtle faux-bold horizontal thickening when synthetic_bold is
        // requested on an unemboldened face.
        if req.synthetic_bold && placement.width > 0 && placement.height > 0 {
            let (bold_w, bold_data) = embolden_alpha_mask(
                &data,
                placement.width,
                placement.height,
                (req.font_size * 0.03).clamp(0.5, 2.0),
            );
            return Ok(RasterizedGlyph {
                width: bold_w,
                height: placement.height,
                left: placement.left,
                top: placement.top,
                format: GlyphBitmapFormat::R8Unorm,
                subpixel_bin: req.subpixel_bin,
                data: bold_data,
            });
        }

        Ok(RasterizedGlyph {
            width: placement.width,
            height: placement.height,
            left: placement.left,
            top: placement.top,
            format: GlyphBitmapFormat::R8Unorm,
            subpixel_bin: req.subpixel_bin,
            data,
        })
    }
}

impl Default for GlyphRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) struct ZenoOutlinePen<'a> {
    pub(crate) commands: &'a mut Vec<Command>,
}

impl OutlinePen for ZenoOutlinePen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::MoveTo(Point::new(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::LineTo(Point::new(x, y)));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.commands
            .push(Command::QuadTo(Point::new(cx0, cy0), Point::new(x, y)));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.commands.push(Command::CurveTo(
            Point::new(cx0, cy0),
            Point::new(cx1, cy1),
            Point::new(x, y),
        ));
    }

    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

fn embolden_alpha_mask(src: &[u8], w: u32, h: u32, strength: f32) -> (u32, Vec<u8>) {
    let extra = strength.ceil().max(1.0) as u32;
    let dst_w = w + extra;
    let mut dst = vec![0u8; (dst_w as usize) * (h as usize)];
    let weight = strength.fract();
    let shift_blend = if weight == 0.0 { 1.0 } else { weight };
    for y in 0..h {
        for x in 0..w {
            let a = src[(y * w + x) as usize];
            let base_i = (y * dst_w + x) as usize;
            dst[base_i] = dst[base_i].max(a);
            let shifted_i = (y * dst_w + x + extra) as usize;
            let s_val = (f32::from(a) * shift_blend).round().clamp(0.0, 255.0) as u8;
            dst[shifted_i] = dst[shifted_i].max(s_val);
        }
    }
    (dst_w, dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subpixel_bin_quantization_covers_all_four_bins_and_negatives() {
        assert_eq!(SubpixelBin::from_position(10.0), (10, SubpixelBin::Zero));
        assert_eq!(
            SubpixelBin::from_position(10.24),
            (10, SubpixelBin::Quarter)
        );
        assert_eq!(SubpixelBin::from_position(10.50), (10, SubpixelBin::Half));
        assert_eq!(
            SubpixelBin::from_position(10.76),
            (10, SubpixelBin::ThreeQuarters)
        );
        assert_eq!(SubpixelBin::from_position(10.95), (11, SubpixelBin::Zero));
        assert_eq!(
            SubpixelBin::from_position(-0.25),
            (-1, SubpixelBin::ThreeQuarters)
        );
        assert_eq!(SubpixelBin::Zero.offset_px(), 0.0);
        assert_eq!(SubpixelBin::Quarter.offset_px(), 0.25);
        assert_eq!(SubpixelBin::Half.offset_px(), 0.5);
        assert_eq!(SubpixelBin::ThreeQuarters.offset_px(), 0.75);
    }
}
