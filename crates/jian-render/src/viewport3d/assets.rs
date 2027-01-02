//! Resident 3D material/geometry registration and batch preload helpers.

use super::{
    arena::{pack_vertices_into, Geometry, GeometryStorage},
    inspection,
    pipeline::{color_layout, create_pipeline, FragmentMode, ShaderModules},
    skin, Viewports, COLOR, VERTEX_BYTES,
};
use crate::{
    viewport_material::{GeometryKey, Material, MaterialKey, MaterialResources},
    RenderError,
};
use jian_gpu::{
    wgpu::{self, util::DeviceExt},
    GpuContext,
};
use jian_widgets::scene3d::{Mesh3d, SurfaceOptics, Texture3d};
use std::collections::hash_map::Entry;

impl Viewports {
    pub(super) fn ensure_material(
        &mut self,
        ctx: &GpuContext,
        mat_layout: &wgpu::BindGroupLayout,
        mat: MaterialKey,
        texture: Option<&Texture3d>,
        normal: Option<&Texture3d>,
    ) -> Result<u32, RenderError> {
        match self.mat_index.entry(mat) {
            Entry::Occupied(entry) => {
                let idx = *entry.get();
                self.mat_slots[idx as usize]
                    .as_mut()
                    .expect("live material")
                    .used = true;
                Ok(idx)
            }
            Entry::Vacant(entry) => {
                let resources = self
                    .material_resources
                    .get_or_insert_with(|| MaterialResources::new(ctx));
                let material = Material::new(ctx, mat_layout, resources, texture, normal)?;
                let idx = if let Some(free) = self.mat_free.pop() {
                    self.mat_slots[free as usize] = Some(material);
                    free
                } else {
                    let idx = self.mat_slots.len() as u32;
                    self.mat_slots.push(Some(material));
                    idx
                };
                entry.insert(idx);
                Ok(idx)
            }
        }
    }

    pub(super) fn ensure_geometry(
        &mut self,
        ctx: &GpuContext,
        mesh: &Mesh3d,
        samples: Option<&[u8]>,
        supports_base_vertex: bool,
        allow_retired: bool,
    ) -> Result<(u32, u32), RenderError> {
        let device = ctx.device();
        let max_buf = device.limits().max_buffer_size;
        if mesh.positions().len() as u64 * VERTEX_BYTES > max_buf
            || samples.is_some_and(|s| s.len() as u64 > max_buf)
            || std::mem::size_of_val(mesh.indices()) as u64 > max_buf
        {
            return Err(RenderError::GeometryTooLarge);
        }
        let id = GeometryKey::of(mesh);
        if let Some(&idx) = self.mesh_index.get(&id) {
            let geo = self.mesh_slots[idx as usize].as_mut().expect("live mesh");
            geo.used = true;
            return Ok((idx, geo.slab_key()));
        }
        let indices_ptr = mesh.indices().as_ptr() as usize;
        let vertex_byte_len = mesh.positions().len() as u64 * VERTEX_BYTES;
        let previous = if allow_retired {
            self.retired.iter().position(|old| {
                old.indices_ptr == indices_ptr && old.vertices.size() == vertex_byte_len
            })
        } else {
            None
        };
        let is_cpu_deformed = previous.is_some() || self.dynamic_indices.contains_key(&indices_ptr);
        let skin_weights = mesh.joints().map(|(w, _)| w);
        let slab_alloc = if supports_base_vertex && samples.is_none() && !is_cpu_deformed {
            self.arena.allocate(device, mesh, skin_weights)
        } else {
            None
        };
        let storage = if let Some(alloc) = slab_alloc {
            GeometryStorage::Slab {
                slab_idx: alloc.slab_idx,
                base_vertex: alloc.base_vertex,
                first_index: alloc.first_index,
            }
        } else {
            let upload = |contents, usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("jian-3d-geometry"),
                    contents,
                    usage,
                })
            };
            let radiance = samples.map(|data| upload(data, wgpu::BufferUsages::VERTEX));
            self.vertex_scratch.clear();
            pack_vertices_into(mesh, &mut self.vertex_scratch);
            let contents: &[u8] = bytemuck::cast_slice(&self.vertex_scratch);
            if let Some(at) = previous.filter(|_| skin_weights.is_none()) {
                // Nothing recorded for this frame reads a retired
                // buffer, so the queued write cannot reach a draw early.
                let old = self.retired.swap_remove(at);
                ctx.queue().write_buffer(&old.vertices, 0, contents);
                GeometryStorage::Dedicated {
                    vertices: old.vertices,
                    indices: old.indices,
                    weights: None,
                    radiance,
                }
            } else {
                GeometryStorage::Dedicated {
                    vertices: upload(
                        contents,
                        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    ),
                    indices: upload(
                        bytemuck::cast_slice(mesh.indices()),
                        wgpu::BufferUsages::INDEX,
                    ),
                    weights: skin_weights.map(|w| skin::attributes(device, w)),
                    radiance,
                }
            }
        };
        let geo = Geometry {
            storage,
            skinned: skin_weights.is_some(),
            source: mesh.source_handle(),
            index_count: mesh.indices().len() as u32,
            used: true,
        };
        let slab_key = geo.slab_key();
        let idx = if let Some(free) = self.mesh_free.pop() {
            self.mesh_slots[free as usize] = Some(geo);
            free
        } else {
            let idx = self.mesh_slots.len() as u32;
            self.mesh_slots.push(Some(geo));
            idx
        };
        self.mesh_index.insert(id, idx);
        Ok((idx, slab_key))
    }

    pub(crate) fn preload_meshes<'a>(
        &mut self,
        ctx: &GpuContext,
        meshes: impl IntoIterator<Item = &'a Mesh3d>,
        clay: bool,
        with_shadow: bool,
    ) -> Result<(), RenderError> {
        let device = ctx.device();
        let samples = ctx.capabilities().msaa_sample_count;
        let shaders = self
            .shaders
            .get_or_insert_with(|| ShaderModules::new(device));
        let mat_layout = self
            .layout
            .get_or_insert_with(|| color_layout(device, false))
            .mat_bgl
            .clone();
        if with_shadow {
            self.depth_pipeline.get_or_insert_with(|| {
                create_pipeline(
                    device,
                    shaders,
                    COLOR,
                    1,
                    None,
                    true,
                    false,
                    false,
                    false,
                    false,
                    FragmentMode::Color,
                )
            });
        }
        let supports_base_vertex = ctx
            .adapter()
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::BASE_VERTEX);

        // Track exact pipeline variants referenced by this mesh set:
        // [skinned][lite][blend][cutout] and optical [skinned][blend].
        let mut needed = [[[[false; 2]; 2]; 2]; 2];
        let mut any_rig = false;
        let mut optical_variants = [[false; 2]; 2];
        for mesh in meshes {
            let blend = mesh.opacity() < 1.0;
            let skinned = mesh.joints().is_some();
            let optical = !clay && mesh.optics() != SurfaceOptics::Standard;
            any_rig |= skinned;
            let normal = mesh.finish().and_then(|f| f.normal_map.as_ref());
            let mat = MaterialKey::of(mesh.texture(), normal);
            let _ = self.ensure_material(ctx, &mat_layout, mat, mesh.texture(), normal)?;
            let ring = mesh.radiance_views();
            let rad_samples: Option<&[u8]> = ring
                .map(|v| v.samples())
                .or_else(|| mesh.radiance().map(bytemuck::cast_slice));
            let _ = self.ensure_geometry(ctx, mesh, rad_samples, supports_base_vertex, false)?;
            if optical {
                optical_variants[usize::from(skinned)][usize::from(blend)] = true;
            } else {
                let lite = !clay && mesh.colors().is_none() && rad_samples.is_none();
                let cutout = blend || inspection::needs_alpha_test(mesh, false);
                needed[usize::from(skinned)][usize::from(lite)][usize::from(blend)]
                    [usize::from(cutout)] = true;
            }
        }

        let shaders = self.shaders.as_mut().expect("preload shaders");
        let layout = &self
            .layout
            .as_ref()
            .expect("preload color layout")
            .pipeline_layout;
        let colors = self.colors.entry((COLOR, samples, clay)).or_default();
        if any_rig {
            colors
                .rig
                .get_or_insert_with(|| skin::Pipelines::new(device, shaders, &mut self.rig_depth));
        }
        for (lite_idx, by_blend) in needed[0].iter().enumerate() {
            for (blend_idx, by_cutout) in by_blend.iter().enumerate() {
                for (cutout_idx, &used) in by_cutout.iter().enumerate() {
                    if used {
                        colors.prepare_variant(
                            device,
                            shaders,
                            COLOR,
                            samples,
                            layout,
                            clay,
                            lite_idx == 1,
                            blend_idx == 1,
                            cutout_idx == 1,
                        );
                    }
                }
            }
        }
        if let Some(rig) = &mut colors.rig {
            for (lite_idx, by_blend) in needed[1].iter().enumerate() {
                for (blend_idx, by_cutout) in by_blend.iter().enumerate() {
                    for (cutout_idx, &used) in by_cutout.iter().enumerate() {
                        if used {
                            rig.prepare_variant(
                                device,
                                shaders,
                                COLOR,
                                samples,
                                clay,
                                lite_idx == 1,
                                blend_idx == 1,
                                cutout_idx == 1,
                            );
                        }
                    }
                }
            }
        }
        for (skin_idx, row) in optical_variants.iter().enumerate() {
            for (blend_idx, &used) in row.iter().enumerate() {
                if used {
                    colors.optical.prepare_variant(
                        device,
                        shaders,
                        COLOR,
                        samples,
                        layout,
                        colors.rig.as_ref(),
                        skin_idx == 1,
                        blend_idx == 1,
                    );
                }
            }
        }

        // Flush slab and texture uploads in bounded batches after all bind
        // groups are created so DX12 staging blocks recycle without pinning.
        self.arena.flush_batched(ctx);
        if let Some(resources) = &mut self.material_resources {
            if let Err(err) = resources.flush_batched(ctx) {
                self.invalidate_material_bind_groups();
                return Err(err);
            }
        }
        Ok(())
    }
}
