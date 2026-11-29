//! Built-in lightweight glyph rasterizer fallback and pluggable [`TextRasterizer`]
//! trait (allowing `jian-text` to supply full HarfBuzz/Parley shaping & subpixel
//! glyphs without adding any hard dependency cycle).

use std::sync::Arc;

use crate::types::{AtlasSpritePrimitive, AtlasUpload, Color4, RectF, SpriteFormat};

/// Pluggable text-to-sprite rasterizer used by [`crate::GpuRenderBackend`] and
/// [`crate::PainterSceneAdapter`].
pub trait TextRasterizer: Send + Sync {
    /// Produce `AtlasSpritePrimitive`s for `text` laid out from top-left `origin`.
    #[allow(clippy::too_many_arguments)]
    fn rasterize_line(
        &self,
        text: &str,
        font_family: &str,
        font_size: f32,
        font_weight: u16,
        italic: bool,
        color: Color4,
        origin: [f32; 2],
    ) -> Vec<AtlasSpritePrimitive>;

    /// Measure advance width of a single line.
    fn measure_width(&self, text: &str, font_size: f32, font_weight: u16) -> f32;
}

/// Pure-Rust minimal procedural coverage glyph rasterizer used when no external
/// `jian-text` engine is attached (guarantees visible, crisp `R8Unorm` glyphs in
/// headless tests and smoke runs).
#[derive(Debug, Default, Clone, Copy)]
pub struct FallbackTextRasterizer;

impl TextRasterizer for FallbackTextRasterizer {
    fn rasterize_line(
        &self,
        text: &str,
        _font_family: &str,
        font_size: f32,
        font_weight: u16,
        _italic: bool,
        color: Color4,
        origin: [f32; 2],
    ) -> Vec<AtlasSpritePrimitive> {
        let mut sprites = Vec::new();
        let mut cursor_x = origin[0];
        let cell_h = font_size.max(6.0);
        let bold = font_weight >= 600;

        for ch in text.chars() {
            let adv = if ch.is_ascii() {
                cell_h * 0.58
            } else {
                cell_h * 0.95
            };
            if !ch.is_whitespace() {
                let gw = (adv * 0.85).ceil().max(4.0) as u32;
                let gh = (cell_h * 0.85).ceil().max(6.0) as u32;
                let key = 0x474c_5950u64
                    ^ ((ch as u64) << 24)
                    ^ ((gw as u64) << 12)
                    ^ (gh as u64)
                    ^ u64::from(bold);
                let bitmap = rasterize_fallback_glyph(ch, gw, gh, bold);
                sprites.push(AtlasSpritePrimitive {
                    key,
                    rect: RectF::new(cursor_x, origin[1] + cell_h * 0.1, gw as f32, gh as f32),
                    color,
                    format: SpriteFormat::AlphaR8,
                    upload: Some(AtlasUpload {
                        width: gw,
                        height: gh,
                        pixels: Arc::new(bitmap),
                    }),
                });
            }
            cursor_x += adv;
        }
        sprites
    }

    fn measure_width(&self, text: &str, font_size: f32, _font_weight: u16) -> f32 {
        let mut w = 0.0;
        for ch in text.chars() {
            w += if ch.is_ascii() {
                font_size * 0.58
            } else {
                font_size * 0.95
            };
        }
        w
    }
}

/// Produce a deterministic anti-aliased `R8Unorm` glyph coverage mask for `ch`.
fn rasterize_fallback_glyph(ch: char, w: u32, h: u32, bold: bool) -> Vec<u8> {
    let mut buf = vec![0u8; (w * h) as usize];
    let stroke = if bold { 2 } else { 1 }.min(w.min(h) / 3).max(1);
    let code = ch as u32;

    for y in 0..h {
        for x in 0..w {
            let border = x < stroke || x + stroke >= w || y < stroke || y + stroke >= h;
            let mid_bar = (y as i32 - (h as i32 / 2)).abs() < stroke as i32;
            let diag =
                (((x * h) as i32 - (y * w) as i32).abs()) < (w.max(h) as i32 * stroke as i32 / 2);
            let on = match code % 4 {
                0 => border || mid_bar,
                1 => border,
                2 => x < stroke || y + stroke >= h || diag,
                _ => border || diag,
            };
            if on {
                buf[(y * w + x) as usize] = 255;
            }
        }
    }
    buf
}
