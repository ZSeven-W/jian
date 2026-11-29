//! `TransformTable` and `ClipScopeTable` backed by `Rgba32Float` data textures
//! (100% compatible with WebGL2 / GLES3 without fragment storage buffers).

use jian_gpu::wgpu;

use crate::types::{Affine2D, CornerRadii, RectF};

/// Maximum rows per table texture (WebGL2 guarantees >= 2048).
pub const MAX_TABLE_ROWS: usize = 2048;

/// Analytic single/orthogonal rounded-rect clip entry in `ClipScopeTable`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyticClipScope {
    pub inv_transform: Affine2D,
    pub rect: RectF,
    pub radii: CornerRadii,
    pub active: bool,
}

impl AnalyticClipScope {
    pub const NONE: Self = Self {
        inv_transform: Affine2D::IDENTITY,
        rect: RectF::ZERO,
        radii: CornerRadii::ZERO,
        active: false,
    };
}

/// CPU + GPU `Rgba32Float` table storing `Affine2D` transforms (2 texels per row).
pub struct TransformTable {
    entries: Vec<Affine2D>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    capacity_rows: u32,
    uploaded_rows: usize,
    generation: u64,
}

impl TransformTable {
    pub fn new(device: &wgpu::Device) -> Self {
        let capacity_rows = 256u32;
        let (texture, view) =
            create_table_texture(device, "jian-transform-table", 2, capacity_rows);
        Self {
            entries: vec![Affine2D::IDENTITY],
            texture,
            view,
            capacity_rows,
            uploaded_rows: 0,
            generation: 1,
        }
    }

    pub fn reset(&mut self) {
        self.entries.clear();
        self.entries.push(Affine2D::IDENTITY);
        self.uploaded_rows = 0;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn push(&mut self, affine: Affine2D) -> u32 {
        if let Some(last) = self.entries.last() {
            if *last == affine {
                return (self.entries.len() - 1) as u32;
            }
        }
        if self.entries.len() >= MAX_TABLE_ROWS {
            return (MAX_TABLE_ROWS - 1) as u32;
        }
        let id = self.entries.len() as u32;
        self.entries.push(affine);
        id
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Incrementally upload newly added transforms to the `Rgba32Float` texture.
    /// Returns `true` if the texture was reallocated (bind group needs refresh).
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let needed = (self.entries.len() as u32).max(1);
        let mut resized = false;
        if needed > self.capacity_rows {
            self.capacity_rows = needed.next_power_of_two().min(MAX_TABLE_ROWS as u32);
            let (tex, view) =
                create_table_texture(device, "jian-transform-table", 2, self.capacity_rows);
            self.texture = tex;
            self.view = view;
            self.uploaded_rows = 0;
            self.generation += 1;
            resized = true;
        }

        let total_rows = self.entries.len().min(self.capacity_rows as usize);
        if self.uploaded_rows >= total_rows {
            return resized;
        }
        let start = self.uploaded_rows;
        let count = total_rows - start;
        let mut data = Vec::with_capacity(count * 8);
        for a in &self.entries[start..total_rows] {
            let [m11, m12, m21, m22, m31, m32] = a.0;
            data.extend_from_slice(&[m11, m12, m21, m22, m31, m32, 0.0, 0.0]);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: start as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(2 * 16),
                rows_per_image: Some(count as u32),
            },
            wgpu::Extent3d {
                width: 2,
                height: count as u32,
                depth_or_array_layers: 1,
            },
        );
        self.uploaded_rows = total_rows;
        resized
    }
}

/// CPU + GPU `Rgba32Float` table storing analytic `ClipScope` entries (4 texels per row).
pub struct ClipScopeTable {
    entries: Vec<AnalyticClipScope>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    capacity_rows: u32,
    uploaded_rows: usize,
    generation: u64,
}

impl ClipScopeTable {
    pub fn new(device: &wgpu::Device) -> Self {
        let capacity_rows = 256u32;
        let (texture, view) = create_table_texture(device, "jian-clip-table", 4, capacity_rows);
        Self {
            entries: vec![AnalyticClipScope::NONE],
            texture,
            view,
            capacity_rows,
            uploaded_rows: 0,
            generation: 1,
        }
    }

    pub fn reset(&mut self) {
        self.entries.clear();
        self.entries.push(AnalyticClipScope::NONE);
        self.uploaded_rows = 0;
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn push(&mut self, scope: AnalyticClipScope) -> u32 {
        if !scope.active {
            return 0;
        }
        if let Some(last) = self.entries.last() {
            if *last == scope {
                return (self.entries.len() - 1) as u32;
            }
        }
        if self.entries.len() >= MAX_TABLE_ROWS {
            return (MAX_TABLE_ROWS - 1) as u32;
        }
        let id = self.entries.len() as u32;
        self.entries.push(scope);
        id
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Incrementally upload newly added analytic clip scopes to the `Rgba32Float` texture.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let needed = (self.entries.len() as u32).max(1);
        let mut resized = false;
        if needed > self.capacity_rows {
            self.capacity_rows = needed.next_power_of_two().min(MAX_TABLE_ROWS as u32);
            let (tex, view) =
                create_table_texture(device, "jian-clip-table", 4, self.capacity_rows);
            self.texture = tex;
            self.view = view;
            self.uploaded_rows = 0;
            self.generation += 1;
            resized = true;
        }

        let total_rows = self.entries.len().min(self.capacity_rows as usize);
        if self.uploaded_rows >= total_rows {
            return resized;
        }
        let start = self.uploaded_rows;
        let count = total_rows - start;
        let mut data = Vec::with_capacity(count * 16);
        for c in &self.entries[start..total_rows] {
            let [m11, m12, m21, m22, m31, m32] = c.inv_transform.0;
            let active = if c.active { 1.0 } else { 0.0 };
            let cx = c.rect.x + c.rect.w * 0.5;
            let cy = c.rect.y + c.rect.h * 0.5;
            let hx = c.rect.w * 0.5;
            let hy = c.rect.h * 0.5;
            let [tl, tr, br, bl] = c.radii.0;
            data.extend_from_slice(&[
                m11, m12, m21, m22, // texel 0
                m31, m32, active, 0.0, // texel 1
                cx, cy, hx, hy, // texel 2
                tl, tr, br, bl, // texel 3
            ]);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: start as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * 16),
                rows_per_image: Some(count as u32),
            },
            wgpu::Extent3d {
                width: 4,
                height: count as u32,
                depth_or_array_layers: 1,
            },
        );
        self.uploaded_rows = total_rows;
        resized
    }
}

fn create_table_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}
