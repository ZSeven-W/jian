//! `TransformTable` and `ClipScopeTable` backed by `Rgba32Float` data textures
//! (100% compatible with WebGL2 / GLES3 without fragment storage buffers).

use jian_gpu::wgpu;

use crate::types::{Affine2D, CornerRadii, RectF};

/// Table entries packed side by side on one texture row. Entry `id` lives at
/// texel `(col + (id % ENTRIES_PER_LINE) * texels_per_entry, id / ENTRIES_PER_LINE)`,
/// which every shader mirrors. 512 keeps the widest table (4 texels per
/// entry) at 2048 texels, the WebGL2 minimum texture edge.
pub const TABLE_ENTRIES_PER_LINE: usize = 512;

/// Maximum entries per table per frame. A text-dense page pushes one clip
/// scope per clipped run, so the former one-entry-per-texture-row layout
/// (2048 entries) overflowed and every later draw reused the last entry's
/// clip and transform.
pub const MAX_TABLE_ROWS: usize = TABLE_ENTRIES_PER_LINE * 256;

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
        let capacity_rows = TABLE_ENTRIES_PER_LINE as u32;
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
        write_table_rows(queue, &self.texture, 2, start, bytemuck::cast_slice(&data));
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
        let capacity_rows = TABLE_ENTRIES_PER_LINE as u32;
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
        write_table_rows(queue, &self.texture, 4, start, bytemuck::cast_slice(&data));
        self.uploaded_rows = total_rows;
        resized
    }
}

/// Upload `data` (`texels_per_entry` `Rgba32Float` texels per entry) for the
/// entries starting at `start`, split at texture-row boundaries.
fn write_table_rows(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    texels_per_entry: u32,
    start: usize,
    data: &[u8],
) {
    let entry_bytes = texels_per_entry as usize * 16;
    let count = data.len() / entry_bytes;
    let mut done = 0;
    while done < count {
        let id = start + done;
        let col = id % TABLE_ENTRIES_PER_LINE;
        let line = id / TABLE_ENTRIES_PER_LINE;
        let run = (TABLE_ENTRIES_PER_LINE - col).min(count - done);
        let bytes = &data[done * entry_bytes..(done + run) * entry_bytes];
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: col as u32 * texels_per_entry,
                    y: line as u32,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(run as u32 * texels_per_entry * 16),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: run as u32 * texels_per_entry,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        done += run;
    }
}

/// Allocate a table texture holding `capacity` entries of `texels_per_entry`.
fn create_table_texture(
    device: &wgpu::Device,
    label: &str,
    texels_per_entry: u32,
    capacity: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let lines = (capacity as usize).div_ceil(TABLE_ENTRIES_PER_LINE).max(1) as u32;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: texels_per_entry * TABLE_ENTRIES_PER_LINE as u32,
            height: lines,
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
