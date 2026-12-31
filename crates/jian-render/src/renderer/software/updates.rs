//! Damage for a persistent native pixmap. Compare final pixels so that
//! erasures, text, clipping and overlapping layers need no special rules.
use super::{wgpu, FlatFrame, RenderScene};

/// Tightly packed BGRA8 pixels for a single changed region. Empty pixels
/// mean the existing backing pixmap can be shown without an upload.
pub struct PixmapUpdate<'a> {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub bytes: &'a [u8],
}

/// The surface owner must discard this history if an update fails to reach
/// the server. Swap buffers each frame to avoid a second full-frame copy.
#[derive(Default)]
pub struct PixmapFrames {
    raster: FlatFrame,
    previous: Vec<u32>,
    size: Option<(u32, u32)>,
}

impl PixmapFrames {
    pub fn invalidate(&mut self) {
        self.size = None;
    }

    pub fn fallback(&self) -> Option<(usize, &'static str)> {
        self.raster.fallback()
    }

    pub fn update(&mut self, size: (u32, u32), scene: &RenderScene) -> Option<PixmapUpdate<'_>> {
        let valid = self.size.take() == Some(size);
        self.raster
            .compose(size, wgpu::TextureFormat::Bgra8Unorm, scene)?;
        self.size = Some(size);
        let (width, height) = (size.0 as usize, size.1 as usize);
        std::mem::swap(&mut self.previous, &mut self.raster.pixels);
        let current = &self.previous;
        let scratch = &mut self.raster.pixels;
        let mut left = width;
        let mut right = 0;
        let mut top = height;
        let mut bottom = 0;
        if valid {
            // Scan inward from both ends. Large changes can reach the
            // full-upload threshold without comparing the entire frame.
            for row in 0..height {
                let y = if row % 2 == 0 {
                    row / 2
                } else {
                    height - 1 - row / 2
                };
                let start = y * width;
                let a = &current[start..start + width];
                let b = &scratch[start..start + width];
                if a == b {
                    continue;
                }
                top = top.min(y);
                bottom = bottom.max(y + 1);
                if left > 0 && a[..left] != b[..left] {
                    left = a.iter().zip(b).position(|(x, y)| x != y).unwrap();
                }
                if right < width && a[right..] != b[right..] {
                    right = a.iter().zip(b).rposition(|(x, y)| x != y).unwrap() + 1;
                }
                if (right - left) * (bottom - top) > current.len() / 2 {
                    break;
                }
            }
            if bottom == 0 {
                return Some(PixmapUpdate {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    bytes: &[],
                });
            }
            if (right - left) * (bottom - top) <= current.len() / 2 {
                scratch.clear();
                for y in top..bottom {
                    scratch.extend_from_slice(&current[y * width + left..y * width + right]);
                }
                return Some(PixmapUpdate {
                    x: left as u16,
                    y: top as u16,
                    width: (right - left) as u16,
                    height: (bottom - top) as u16,
                    bytes: bytemuck::cast_slice(scratch),
                });
            }
        }
        Some(PixmapUpdate {
            x: 0,
            y: 0,
            width: width as u16,
            height: height as u16,
            bytes: bytemuck::cast_slice(current),
        })
    }
}

#[test]
fn upload_damage_reconstructs_full_frames_including_erasure_and_resize() {
    use super::{Color4, RectF};
    use crate::{CornerRadii, QuadFill, SdfQuadPrimitive};
    let mut frames = PixmapFrames::default();
    let mut full = FlatFrame::default();
    let mut image = vec![0; 80 * 40 * 4];
    for (i, x) in [None, Some(13.), Some(13.), Some(15.), None, None, None]
        .into_iter()
        .enumerate()
    {
        let size = if i < 5 { (80, 40) } else { (40, 80) };
        let mut scene = RenderScene::new(Color4::WHITE);
        if let Some(x) = x {
            scene.push_sdf_quad(SdfQuadPrimitive {
                rect: RectF::new(x, 8., 6., 4.),
                radii: CornerRadii::ZERO,
                fill: QuadFill::Solid(Color4::BLACK),
                stroke_width: 0.,
                stroke_color: Color4::TRANSPARENT,
                opacity: 1.,
            });
        }
        if i == 6 {
            frames.invalidate();
        }
        let u = frames.update(size, &scene).unwrap();
        assert_eq!(u.bytes.len(), [12800, 96, 0, 128, 96, 12800, 12800][i]);
        if !u.bytes.is_empty() {
            for (line, src) in u.bytes.chunks_exact(u.width as usize * 4).enumerate() {
                let start = ((u.y as usize + line) * size.0 as usize + u.x as usize) * 4;
                image[start..start + src.len()].copy_from_slice(src);
            }
        }
        assert_eq!(image, full.bgra8(size, &scene).unwrap());
    }
}
