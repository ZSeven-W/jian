//! Immutable, shared, top-left-origin RGBA8 textures.
use std::sync::Arc;

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Wrap3d {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Texture3d {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
    pub wrap: [Wrap3d; 2],
    pub nearest: bool,
    /// Preserve authored colors on sky domes and emissive surfaces.
    pub unlit: bool,
    /// Zero ignores the alpha channel. Higher values cut out transparent texels.
    pub cutoff: f32,
}

impl Texture3d {
    pub fn from_rgba8(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, &'static str> {
        if width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || pixels.len() != width as usize * height as usize * 4
        {
            return Err("expected an RGBA8 image with edges of 1..8192 pixels");
        }
        Ok(Self {
            width,
            height,
            rgba: pixels.into(),
            wrap: [Wrap3d::Repeat; 2],
            nearest: false,
            unlit: false,
            cutoff: 0.,
        })
    }
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }
    pub fn pixels(&self) -> &[u8] {
        &self.rgba
    }
    pub(crate) fn visible(&self, uv: [f32; 2]) -> bool {
        if self.cutoff <= 0. {
            return true;
        }
        let coord = |i: i32, len: i32, mode| match mode {
            Wrap3d::Clamp => i.clamp(0, len - 1),
            Wrap3d::Repeat => i.rem_euclid(len),
            Wrap3d::Mirror => {
                let k = i.rem_euclid(len * 2);
                k.min(len * 2 - 1 - k)
            }
        };
        let read = |x: i32, y: i32| {
            let x = coord(x, self.width as i32, self.wrap[0]);
            let y = coord(y, self.height as i32, self.wrap[1]);
            self.rgba[((y * self.width as i32 + x) * 4 + 3) as usize] as f32 / 255.
        };
        let x = uv[0] * self.width as f32;
        let y = uv[1] * self.height as f32;
        if self.nearest {
            return read(x.floor() as i32, y.floor() as i32) >= self.cutoff;
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (u, v) = (x - x.floor(), y - y.floor());
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let mix = |j| read(i, j) * (1. - u) + read(i.saturating_add(1), j) * u;
        mix(j) * (1. - v) + mix(j.saturating_add(1)) * v >= self.cutoff
    }
}
