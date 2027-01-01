//! Shared vertex/index/weight slab arena and fast internal maps for 3D viewports.
//!
//! Coalescing resident meshes into a handful of GPU slabs reduces per-frame
//! `wgpu` buffer binds and resource tracking from thousands of buffers to ~2–6
//! slabs, and eliminates per-mesh buffer creation stalls when new assets stream in.

use super::{encode::GeometryBinding, skin, VERTEX_BYTES};
use jian_gpu::{wgpu, GpuContext};
use jian_widgets::scene3d::{Mesh3d, MeshSource, VertexWeights};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

const WEIGHT_BYTES: u64 = 20;

#[derive(Default)]
pub(super) struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rem) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            self.write_u64(u64::from_ne_bytes(chunk));
        }
        for &b in rem {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517cc1b727220a95);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
}

pub(super) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

pub(super) struct SlabAlloc {
    pub(super) slab_idx: u32,
    pub(super) base_vertex: i32,
    pub(super) first_index: u32,
}

pub(super) enum GeometryStorage {
    Slab {
        slab_idx: u32,
        base_vertex: i32,
        first_index: u32,
    },
    Dedicated {
        vertices: wgpu::Buffer,
        indices: wgpu::Buffer,
        weights: Option<wgpu::Buffer>,
        radiance: Option<wgpu::Buffer>,
    },
}

pub(super) struct Geometry {
    pub(super) storage: GeometryStorage,
    pub(super) skinned: bool,
    // Weak handles keep cache addresses unique while allowing immediate
    // release once the last external scene owner drops the mesh.
    pub(super) source: MeshSource,
    pub(super) index_count: u32,
    pub(super) used: bool,
}

impl Geometry {
    #[inline]
    pub(super) fn slab_key(&self) -> u32 {
        match self.storage {
            GeometryStorage::Slab { slab_idx, .. } => slab_idx,
            GeometryStorage::Dedicated { .. } => u32::MAX,
        }
    }

    #[inline]
    pub(super) fn binding(&self, geo_idx: u32) -> GeometryBinding {
        match self.storage {
            GeometryStorage::Slab { slab_idx, .. } => GeometryBinding::Slab(slab_idx),
            GeometryStorage::Dedicated { .. } => GeometryBinding::Dedicated(geo_idx),
        }
    }

    #[inline]
    pub(super) fn draw_offsets(&self) -> (i32, u32) {
        match self.storage {
            GeometryStorage::Slab {
                base_vertex,
                first_index,
                ..
            } => (base_vertex, first_index),
            GeometryStorage::Dedicated { .. } => (0, 0),
        }
    }
}

pub(super) struct GeometrySlab {
    pub(super) vertices: wgpu::Buffer,
    pub(super) indices: wgpu::Buffer,
    pub(super) weights: Option<wgpu::Buffer>,
    v_cap: u32,
    v_used: u32,
    i_cap: u32,
    i_used: u32,
    live: u32,
    skinned: bool,
    pending_v_start: u32,
    pending_i_start: u32,
    pending_v: Vec<[u32; 10]>,
    pending_i: Vec<u32>,
    pending_w: Vec<[u32; 5]>,
}

impl GeometrySlab {
    fn new(device: &wgpu::Device, v_cap: u32, i_cap: u32, skinned: bool) -> Self {
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(if skinned {
                "jian-3d-skinned-slab-vb"
            } else {
                "jian-3d-rigid-slab-vb"
            }),
            size: u64::from(v_cap) * VERTEX_BYTES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(if skinned {
                "jian-3d-skinned-slab-ib"
            } else {
                "jian-3d-rigid-slab-ib"
            }),
            size: u64::from(i_cap) * 4,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let weights = skinned.then(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("jian-3d-skinned-slab-weights"),
                size: u64::from(v_cap) * WEIGHT_BYTES,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        Self {
            vertices,
            indices,
            weights,
            v_cap,
            v_used: 0,
            i_cap,
            i_used: 0,
            live: 0,
            skinned,
            pending_v_start: 0,
            pending_i_start: 0,
            pending_v: Vec::new(),
            pending_i: Vec::new(),
            pending_w: Vec::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pending_bytes(&self) -> u64 {
        (self.pending_v.len() as u64) * VERTEX_BYTES
            + (self.pending_i.len() as u64) * 4
            + (self.pending_w.len() as u64) * WEIGHT_BYTES
    }

    fn flush(&mut self, queue: &wgpu::Queue) {
        if self.pending_v.is_empty() {
            return;
        }
        queue.write_buffer(
            &self.vertices,
            u64::from(self.pending_v_start) * VERTEX_BYTES,
            bytemuck::cast_slice(&self.pending_v),
        );
        queue.write_buffer(
            &self.indices,
            u64::from(self.pending_i_start) * 4,
            bytemuck::cast_slice(&self.pending_i),
        );
        if let Some(wbuf) = &self.weights {
            queue.write_buffer(
                wbuf,
                u64::from(self.pending_v_start) * WEIGHT_BYTES,
                bytemuck::cast_slice(&self.pending_w),
            );
        }
        self.pending_v.clear();
        self.pending_i.clear();
        self.pending_w.clear();
        // Return temporary spike staging capacity after burst uploads.
        if self.pending_v.capacity() > 32_768 {
            self.pending_v.shrink_to_fit();
        }
        if self.pending_i.capacity() > 131_072 {
            self.pending_i.shrink_to_fit();
        }
        if self.pending_w.capacity() > 32_768 {
            self.pending_w.shrink_to_fit();
        }
    }
}

pub(super) fn pack_vertices_into(mesh: &Mesh3d, out: &mut Vec<[u32; 10]>) {
    let positions = mesh.positions();
    let uvs = mesh.uvs();
    let normals = mesh.normals();
    let occlusion = mesh.occlusion();
    let colors = mesh.colors();
    out.reserve(positions.len());
    for (i, &[x, y, z]) in positions.iter().enumerate() {
        let [u, v] = uvs.map_or([0.; 2], |s| s[i]);
        let [a, b, c] = normals.map_or([0.; 3], |s| s[i]);
        let shade = occlusion.map_or(1., |s| s[i]);
        let tint = colors.map_or([255, 255, 255, 0], |s| s[i]);
        out.push([
            x.to_bits(),
            y.to_bits(),
            z.to_bits(),
            u.to_bits(),
            v.to_bits(),
            a.to_bits(),
            b.to_bits(),
            c.to_bits(),
            shade.to_bits(),
            u32::from_ne_bytes(tint),
        ]);
    }
}

fn pack_weights_into(weights: &[VertexWeights], out: &mut Vec<[u32; 5]>) {
    out.reserve(weights.len());
    for w in weights {
        out.push(skin::pack_weight(w));
    }
}

#[derive(Default)]
pub(super) struct GeometryArena {
    slabs: Vec<Option<GeometrySlab>>,
}

impl GeometryArena {
    pub(super) fn slab(&self, idx: u32) -> &GeometrySlab {
        self.slabs[idx as usize]
            .as_ref()
            .expect("live geometry slab")
    }

    pub(super) fn allocate(
        &mut self,
        device: &wgpu::Device,
        mesh: &Mesh3d,
        weights: Option<&[VertexWeights]>,
    ) -> Option<SlabAlloc> {
        let nv = u32::try_from(mesh.positions().len()).ok()?;
        let ni = u32::try_from(mesh.indices().len()).ok()?;
        let skinned = weights.is_some();
        let limits = device.limits();
        let max_v_limit = (limits.max_buffer_size / VERTEX_BYTES).min(i32::MAX as u64) as u32;
        let max_i_limit = (limits.max_buffer_size / 4).min(u32::MAX as u64) as u32;
        let (max_slab_v, max_slab_i) = if skinned {
            (131_072u32.min(max_v_limit), 524_288u32.min(max_i_limit))
        } else {
            (524_288u32.min(max_v_limit), 2_097_152u32.min(max_i_limit))
        };
        if nv > max_slab_v || ni > max_slab_i {
            return None;
        }

        // Reuse the first slab of matching kind with sufficient room.
        let mut chosen = None;
        let mut same_kind_count = 0usize;
        for (idx, slot) in self.slabs.iter().enumerate() {
            if let Some(slab) = slot {
                if slab.skinned == skinned {
                    same_kind_count += 1;
                    if slab.v_cap - slab.v_used >= nv && slab.i_cap - slab.i_used >= ni {
                        chosen = Some(idx);
                        break;
                    }
                }
            }
        }

        let slab_idx = match chosen {
            Some(idx) => idx,
            None => {
                // Progressive sizing: keep tiny UI/test scenes light while
                // large 3D levels pack into just a few slabs.
                let (base_v, base_i) = match (skinned, same_kind_count) {
                    (false, 0) => (65_536u32, 262_144u32),
                    (false, 1) => (262_144u32, 1_048_576u32),
                    (false, _) => (524_288u32, 2_097_152u32),
                    (true, 0) => (32_768u32, 131_072u32),
                    (true, _) => (131_072u32, 524_288u32),
                };
                let v_cap = base_v.max(nv).min(max_slab_v);
                let i_cap = base_i.max(ni).min(max_slab_i);
                let slab = GeometrySlab::new(device, v_cap, i_cap, skinned);
                if let Some(empty_idx) = self.slabs.iter().position(Option::is_none) {
                    self.slabs[empty_idx] = Some(slab);
                    empty_idx
                } else {
                    let idx = self.slabs.len();
                    self.slabs.push(Some(slab));
                    idx
                }
            }
        };

        let slab = self.slabs[slab_idx].as_mut().expect("allocated slab");
        if slab.pending_v.is_empty() {
            slab.pending_v_start = slab.v_used;
            slab.pending_i_start = slab.i_used;
        }
        let base_vertex = i32::try_from(slab.v_used).ok()?;
        let first_index = slab.i_used;
        pack_vertices_into(mesh, &mut slab.pending_v);
        slab.pending_i.extend_from_slice(mesh.indices());
        if let Some(w) = weights {
            pack_weights_into(w, &mut slab.pending_w);
        }
        slab.v_used += nv;
        slab.i_used += ni;
        slab.live += 1;

        Some(SlabAlloc {
            slab_idx: slab_idx as u32,
            base_vertex,
            first_index,
        })
    }

    pub(super) fn flush(&mut self, queue: &wgpu::Queue) {
        for slab in self.slabs.iter_mut().flatten() {
            slab.flush(queue);
        }
    }

    /// Flush queued slab uploads in bounded staging batches (used by preload APIs)
    /// so peak host `UPLOAD` working set stays small on DX12/Vulkan.
    pub(super) fn flush_batched(&mut self, ctx: &GpuContext) {
        #[cfg(target_arch = "wasm32")]
        {
            self.flush(ctx.queue());
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const MAX_BATCH_BYTES: u64 = 32 * 1024 * 1024;
            let mut batch_bytes = 0u64;
            for slab in self.slabs.iter_mut().flatten() {
                let bytes = slab.pending_bytes();
                if bytes == 0 {
                    continue;
                }
                if batch_bytes > 0 && batch_bytes.saturating_add(bytes) > MAX_BATCH_BYTES {
                    let sub = ctx.queue().submit(std::iter::empty());
                    let _ = ctx.device().poll(wgpu::PollType::Wait {
                        submission_index: Some(sub),
                        timeout: None,
                    });
                    batch_bytes = 0;
                }
                slab.flush(ctx.queue());
                batch_bytes = batch_bytes.saturating_add(bytes);
            }
            if batch_bytes > 0 {
                let sub = ctx.queue().submit(std::iter::empty());
                let _ = ctx.device().poll(wgpu::PollType::Wait {
                    submission_index: Some(sub),
                    timeout: None,
                });
            }
        }
    }

    pub(super) fn release(&mut self, slab_idx: u32) {
        let idx = slab_idx as usize;
        let emptied_skinned = {
            let Some(slab) = self.slabs.get_mut(idx).and_then(Option::as_mut) else {
                return;
            };
            slab.live = slab.live.saturating_sub(1);
            if slab.live > 0 {
                return;
            }
            slab.skinned
        };
        let same_kind = self
            .slabs
            .iter()
            .flatten()
            .filter(|s| s.skinned == emptied_skinned)
            .count();
        if same_kind > 1 {
            // Free surplus slabs immediately on level unload.
            self.slabs[idx] = None;
        } else if let Some(slab) = self.slabs[idx].as_mut() {
            // Reset the single remaining slab for instant reuse.
            slab.v_used = 0;
            slab.i_used = 0;
            slab.pending_v.clear();
            slab.pending_i.clear();
            slab.pending_w.clear();
        }
    }
}
