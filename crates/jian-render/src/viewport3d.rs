//! Independent depth per embedded viewport. The color attachment stays on
//! the GPU and is sampled by the existing, clip-aware 2D image pipeline,
//! or rendered directly onto a matching full-viewport root target.
use crate::viewport_material::{GeometryKey, Material, MaterialKey, MaterialResources};
use std::collections::hash_map::Entry;
use std::sync::Weak;

use jian_gpu::{
    wgpu::{self, util::DeviceExt},
    GpuContext, OffscreenTarget,
};
#[cfg(test)]
use jian_widgets::scene3d::Mesh3d;
use jian_widgets::scene3d::{Mat4, Scene3d, Vec3};

use crate::{
    types::{CornerRadii, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, RectF},
    GpuImageCache, RenderError,
};

mod arena;
mod encode;
mod inspection;
mod pipeline;
mod skin;
mod strand_sampling;
mod target;

use arena::{pack_vertices_into, FastMap, Geometry, GeometryArena, GeometryStorage};
pub(crate) use encode::ColorTargetViews;
use encode::{
    encode_color_pass, encode_shadow_pass, grow_instance_capacity, pack_color_row, pack_shadow_row,
    Box3, ColorBatch, ColorItem, Frustum, ShadowBatch, ShadowItem,
};
use pipeline::{color_layout, create_pipeline, FragmentMode};
use target::{instance_buffer, key, Target};

mod layers;
#[cfg(test)]
use layers::blend_depth;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// Position, UV, normal, visibility, then packed tint. Capture views are bound separately.
const VERTEX_BYTES: u64 = 40;
const INSTANCE_FLOATS: usize = 31;
const INSTANCE_BYTES: u64 = (INSTANCE_FLOATS * 4) as u64;

#[derive(Default)]
pub(crate) struct Viewports {
    colors: [pipeline::SurfacePipelines; 2],
    layout: Option<wgpu::PipelineLayout>,
    rig_depth: Option<wgpu::RenderPipeline>,
    depth_pipeline: Option<wgpu::RenderPipeline>,
    targets: Vec<Target>,
    arena: GeometryArena,
    mesh_slots: Vec<Option<Geometry>>,
    mesh_free: Vec<u32>,
    mesh_index: FastMap<GeometryKey, u32>,
    dynamic_indices: FastMap<usize, Weak<[u32]>>,
    retired: Vec<Retired>,
    mat_slots: Vec<Option<Material>>,
    mat_free: Vec<u32>,
    mat_index: FastMap<MaterialKey, u32>,
    material_resources: Option<MaterialResources>,
    vertex_scratch: Vec<[u32; 10]>,
    scratch_instances: Vec<[f32; INSTANCE_FLOATS]>,
    scratch_shadow: Vec<ShadowItem>,
    scratch_opaque: Vec<ColorItem>,
    scratch_blend: Vec<ColorItem>,
    scratch_shadow_batches: Vec<ShadowBatch>,
    scratch_color_batches: Vec<ColorBatch>,
    next: usize,
}

/// Geometry whose positions were replaced while its triangles remain owned
/// (CPU-deformed meshes via `with_positions`). Kept for one frame so the next
/// pose reuses the GPU vertex and index buffers without reallocation.
struct Retired {
    _indices_handle: Weak<[u32]>,
    indices_ptr: usize,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

impl Viewports {
    pub(crate) fn first_target(&self) -> &OffscreenTarget {
        self.targets[0]
            .frame
            .as_ref()
            .expect("offscreen viewport target")
    }

    pub fn begin_frame(&mut self) {
        self.next = 0;
        for mat in self.mat_slots.iter_mut().flatten() {
            mat.used = false;
        }
        if let Some(resources) = &mut self.material_resources {
            resources.begin_frame();
        }
        for geometry in self.mesh_slots.iter_mut().flatten() {
            geometry.used = false;
        }
    }

    pub fn end_frame(&mut self, cache: &mut GpuImageCache) {
        for i in self.next..self.targets.len() {
            cache.release(&key(i));
        }
        self.targets.truncate(self.next);
        // A resident level can switch cameras without re-uploading every
        // texture or mesh. Drop inactive resources once the last owner is gone.
        let mat_slots = &mut self.mat_slots;
        let mat_free = &mut self.mat_free;
        self.mat_index.retain(|_, &mut idx| {
            let keep = mat_slots[idx as usize]
                .as_ref()
                .is_some_and(|m| m.used || m.still_referenced());
            if !keep {
                mat_slots[idx as usize] = None;
                mat_free.push(idx);
            }
            keep
        });
        if let Some(resources) = &mut self.material_resources {
            resources.end_frame();
        }
        // One frame of grace for retired CPU-deformed vertex buffers.
        self.retired.clear();
        self.dynamic_indices.retain(|_, w| w.strong_count() > 0);
        let mesh_slots = &mut self.mesh_slots;
        let mesh_free = &mut self.mesh_free;
        let arena = &mut self.arena;
        let retired = &mut self.retired;
        let dynamic_indices = &mut self.dynamic_indices;
        self.mesh_index.retain(|_, &mut idx| {
            let keep = mesh_slots[idx as usize]
                .as_ref()
                .is_some_and(|g| g.used || g.source.is_alive());
            if !keep {
                if let Some(g) = mesh_slots[idx as usize].take() {
                    mesh_free.push(idx);
                    match g.storage {
                        GeometryStorage::Slab { slab_idx, .. } => {
                            arena.release(slab_idx);
                            if !g.skinned && g.source.indices_alive() {
                                let ptr = g.source.indices_ptr();
                                dynamic_indices.insert(ptr, g.source.into_indices());
                            }
                        }
                        GeometryStorage::Dedicated {
                            vertices,
                            indices,
                            weights,
                            ..
                        } => {
                            if weights.is_none() && g.source.indices_alive() {
                                let indices_ptr = g.source.indices_ptr();
                                retired.push(Retired {
                                    _indices_handle: g.source.into_indices(),
                                    indices_ptr,
                                    vertices,
                                    indices,
                                });
                            }
                        }
                    }
                }
            }
            keep
        });
    }

    pub fn draw(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        cache: &mut GpuImageCache,
        rect: RectF,
        composite_scale: Option<f32>,
        scene: &Scene3d,
    ) -> Result<Option<ImageQuadPrimitive>, RenderError> {
        let Some(slot) = self.draw_inner(
            ctx,
            encoder,
            Some(cache),
            rect,
            composite_scale,
            scene,
            None,
        )?
        else {
            return Ok(None);
        };
        Ok(Some(ImageQuadPrimitive {
            cache_key: key(slot),
            encoded_bytes: None,
            frame: None,
            rect,
            radii: CornerRadii::ZERO,
            mode: ImageFitMode::Stretch,
            uv_transform: None,
            tile_scale: 1.,
            adjustments: ImageColorAdjustments::default(),
            opacity: 1.,
        }))
    }

    /// Render a full-viewport 3D scene directly onto the caller's color/depth
    /// attachments without allocating an intermediate offscreen target or
    /// running a fullscreen 2D composition blit.
    pub fn draw_direct(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        rect: RectF,
        scene: &Scene3d,
        views: ColorTargetViews<'_>,
    ) -> Result<bool, RenderError> {
        Ok(self
            .draw_inner(ctx, encoder, None, rect, None, scene, Some(views))?
            .is_some())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_inner(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        cache: Option<&mut GpuImageCache>,
        rect: RectF,
        composite_scale: Option<f32>,
        scene: &Scene3d,
        direct: Option<ColorTargetViews<'_>>,
    ) -> Result<Option<usize>, RenderError> {
        if scene.objects.is_empty()
            || !(rect.w > 0. && rect.h > 0.)
            || !rect.to_array().iter().all(|x| x.is_finite())
        {
            return Ok(None);
        }
        let Some(vp) = scene.camera.view_projection(rect.w / rect.h) else {
            return Ok(None);
        };
        let device = ctx.device();
        let limits = device.limits();
        // Downsample huge, zoomed viewports without changing their projection.
        let scale = composite_scale
            .unwrap_or(1.)
            .min(limits.max_texture_dimension_2d.min(4096) as f32 / rect.w.max(rect.h));
        let size = strand_sampling::resolution(
            (rect.w * scale).round().max(1.) as u32,
            (rect.h * scale).round().max(1.) as u32,
            limits.max_texture_dimension_2d,
            // Only a compositing quad can downsample a supersampled target.
            // Direct capture must return exactly the requested dimensions.
            composite_scale.is_some()
                && scene
                    .objects
                    .iter()
                    .any(|o| o.mesh.has_strands() && o.mesh.opacity() > 0. && o.is_affine()),
        );
        let max_instances = limits.max_buffer_size / INSTANCE_BYTES;
        if scene.objects.len() as u64 > max_instances {
            return Err(RenderError::GeometryTooLarge);
        }
        let samples = ctx.capabilities().msaa_sample_count;
        let layout = self
            .layout
            .get_or_insert_with(|| color_layout(device, false));
        let opaque =
            inspection::fast_opaque(&scene.objects, scene.camera.orthographic_height.is_some());
        let colors = &mut self.colors[usize::from(scene.clay)];
        let surface = |blend, solid| {
            create_pipeline(
                device,
                samples,
                Some(layout),
                false,
                blend,
                solid,
                false,
                FragmentMode::for_scene(scene.clay),
            )
        };
        if opaque {
            colors
                .opaque_pipe
                .get_or_insert_with(|| surface(false, true));
        } else {
            colors.pipeline.get_or_insert_with(|| surface(false, false));
        }
        let forward = (scene.camera.target - scene.camera.eye).normalize_or_zero();
        // Keep the source objects separate for picking and scene edits.
        // Only the small, homogeneous inspection pass uses a shared draw.
        let joined_surface = inspection::surface(&scene.objects);
        let objects = joined_surface
            .as_ref()
            .map_or(&scene.objects[..], std::slice::from_ref);
        // Calculate sort depths once per transparent instance. Two subjects may
        // share the same rest mesh but have independent joint palettes.
        let mut visible = layers::visible_objects(objects, forward);
        if visible.iter().any(|(_, depth)| depth.is_some()) {
            colors
                .blend_pipeline
                .get_or_insert_with(|| surface(true, false));
            // Stable ties preserve material order within a layer.
            visible.sort_by(|(_, a), (_, b)| match (a, b) {
                (Some(x), Some(y)) => y.total_cmp(x),
                _ => a.is_some().cmp(&b.is_some()),
            });
        }
        let pipeline = if opaque {
            colors.opaque_pipe.as_ref().expect("opaque pipeline")
        } else {
            colors.pipeline.as_ref().expect("color pipeline")
        };
        let light_dir = scene.light_direction.normalize_or_zero();
        let sun = scene.shadow.and_then(|(center, r)| {
            if !center.is_finite() || !r.is_finite() || r <= 0. || light_dir == Vec3::ZERO {
                return None;
            }
            let up = if light_dir.y.abs() > 0.99 {
                Vec3::Z
            } else {
                Vec3::Y
            };
            Some(
                Mat4::orthographic_rh(-r, r, -r, r, 0.01, 4. * r)
                    * Mat4::look_at_rh(center + light_dir * (2. * r), center, up),
            )
        });
        let vp_frustum = Frustum::from_matrix(vp);
        let sun_frustum = sun.map(Frustum::from_matrix);
        let supports_base_vertex = ctx
            .adapter()
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::BASE_VERTEX);

        let mut draw_items: Vec<(&jian_widgets::scene3d::Object3d, f32)> =
            Vec::with_capacity(visible.len());
        let mut poses = Vec::new();
        self.scratch_shadow.clear();
        self.scratch_opaque.clear();
        self.scratch_blend.clear();
        let mut any_visible = false;

        for (object, opacity) in layers::draw_order(&visible) {
            any_visible = true;
            let mesh = &object.mesh;
            let blend = opacity < 1.;
            let normal = mesh.finish().and_then(|f| f.normal_map.as_ref());
            let mat = MaterialKey::of(mesh.texture(), normal);
            let bounds = Box3::new(mesh);
            let in_view = bounds.is_none_or(|b| {
                let f = if object.transform == Mat4::IDENTITY {
                    vp_frustum
                } else {
                    Frustum::from_matrix(vp * object.transform)
                };
                f.intersects(b)
            });
            let in_sun = sun.is_some_and(|s| {
                !blend
                    && mat.casts_shadow()
                    && bounds.is_none_or(|b| {
                        let f = if object.transform == Mat4::IDENTITY {
                            sun_frustum.expect("sun frustum")
                        } else {
                            Frustum::from_matrix(s * object.transform)
                        };
                        f.intersects(b)
                    })
            });
            if !in_view && !in_sun {
                continue;
            }
            let pose = mesh.joints().map(|(_, palette)| {
                let index = poses.len();
                poses.push(palette);
                index
            });
            let id = GeometryKey::of(mesh);
            let ring = mesh.radiance_views();
            let views = ring.map_or([0; 2], |v| v.offsets());
            let samples: Option<&[u8]> = ring
                .map(|v| v.samples())
                .or_else(|| mesh.radiance().map(bytemuck::cast_slice));
            let mat_idx = if in_view {
                match self.mat_index.entry(mat) {
                    Entry::Occupied(entry) => {
                        let idx = *entry.get();
                        self.mat_slots[idx as usize]
                            .as_mut()
                            .expect("live material")
                            .used = true;
                        idx
                    }
                    Entry::Vacant(entry) => {
                        let resources = self
                            .material_resources
                            .get_or_insert_with(|| MaterialResources::new(ctx));
                        let material =
                            Material::new(ctx, pipeline, resources, mesh.texture(), normal)?;
                        let idx = if let Some(free) = self.mat_free.pop() {
                            self.mat_slots[free as usize] = Some(material);
                            free
                        } else {
                            let idx = self.mat_slots.len() as u32;
                            self.mat_slots.push(Some(material));
                            idx
                        };
                        entry.insert(idx);
                        idx
                    }
                }
            } else {
                0
            };
            if mesh.positions().len() as u64 * VERTEX_BYTES > limits.max_buffer_size
                || samples.is_some_and(|s| s.len() as u64 > limits.max_buffer_size)
                || std::mem::size_of_val(mesh.indices()) as u64 > limits.max_buffer_size
            {
                return Err(RenderError::GeometryTooLarge);
            }
            let (geo_idx, slab_key) = if let Some(&idx) = self.mesh_index.get(&id) {
                let geo = self.mesh_slots[idx as usize].as_mut().expect("live mesh");
                geo.used = true;
                (idx, geo.slab_key())
            } else {
                let indices_ptr = mesh.indices().as_ptr() as usize;
                let vertex_byte_len = mesh.positions().len() as u64 * VERTEX_BYTES;
                let previous = self.retired.iter().position(|old| {
                    old.indices_ptr == indices_ptr && old.vertices.size() == vertex_byte_len
                });
                let is_cpu_deformed =
                    previous.is_some() || self.dynamic_indices.contains_key(&indices_ptr);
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
                    if let Some(at) = previous.filter(|_| pose.is_none()) {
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
                (idx, slab_key)
            };
            let item_idx = draw_items.len();
            draw_items.push((object, opacity));
            if in_sun {
                self.scratch_shadow.push(ShadowItem {
                    geo_idx,
                    slab_key,
                    pose,
                    item_idx,
                });
            }
            if in_view {
                let optical =
                    !scene.clay && mesh.optics() != jian_widgets::scene3d::SurfaceOptics::Standard;
                let item = ColorItem {
                    geo_idx,
                    mat_idx,
                    slab_key,
                    views,
                    optical,
                    pose,
                    item_idx,
                };
                if blend {
                    self.scratch_blend.push(item);
                } else {
                    self.scratch_opaque.push(item);
                }
            }
        }
        if !any_visible {
            return Ok(None);
        }

        // Flush any newly added meshes in shared slabs with one write per slab.
        self.arena.flush(ctx.queue());

        // Shadow pass has no fragment stage or materials: sort by
        // (skinned, slab, geometry) so rigid casters coalesce and keep slab binds minimal.
        self.scratch_shadow.sort_unstable_by_key(|item| {
            (
                (u64::from(item.pose.is_some()) << 32) | u64::from(item.slab_key),
                item.geo_idx,
            )
        });
        // Opaque color draws are depth-tested: group by pipeline, slab,
        // material, geometry and radiance offsets while keeping stable tie order.
        self.scratch_opaque.sort_by_key(|item| {
            let bucket = (u64::from(item.optical) << 63)
                | (u64::from(item.pose.is_some()) << 62)
                | ((u64::from(item.slab_key) & 0x3FFF_FFFF) << 32)
                | u64::from(item.mat_idx);
            (bucket, item.geo_idx, item.views)
        });

        let total_instances =
            self.scratch_shadow.len() + self.scratch_opaque.len() + self.scratch_blend.len();
        if total_instances as u64 > max_instances || u32::try_from(total_instances).is_err() {
            return Err(RenderError::GeometryTooLarge);
        }
        self.scratch_instances.clear();
        self.scratch_instances.reserve(total_instances);
        self.scratch_shadow_batches.clear();
        self.scratch_color_batches.clear();

        for &item in &self.scratch_shadow {
            let first_instance = self.scratch_instances.len() as u32;
            let (object, _) = draw_items[item.item_idx];
            self.scratch_instances
                .push(pack_shadow_row(object.transform));
            if let Some(last) = self.scratch_shadow_batches.last_mut().filter(|last| {
                last.geo_idx == item.geo_idx && last.pose.is_none() && item.pose.is_none()
            }) {
                last.count += 1;
            } else {
                self.scratch_shadow_batches.push(ShadowBatch {
                    geo_idx: item.geo_idx,
                    first_instance,
                    count: 1,
                    pose: item.pose,
                });
            }
        }

        for (blend, list) in [(false, &self.scratch_opaque), (true, &self.scratch_blend)] {
            for &item in list {
                let first_instance = self.scratch_instances.len() as u32;
                let (object, opacity) = draw_items[item.item_idx];
                self.scratch_instances.push(pack_color_row(object, opacity));
                if let Some(last) = self.scratch_color_batches.last_mut().filter(|last| {
                    last.geo_idx == item.geo_idx
                        && last.views == item.views
                        && last.mat_idx == item.mat_idx
                        && last.blend == blend
                        && last.optical == item.optical
                        && last.pose.is_none()
                        && item.pose.is_none()
                }) {
                    last.count += 1;
                } else {
                    self.scratch_color_batches.push(ColorBatch {
                        geo_idx: item.geo_idx,
                        mat_idx: item.mat_idx,
                        first_instance,
                        count: 1,
                        blend,
                        optical: item.optical,
                        pose: item.pose,
                        views: item.views,
                    });
                }
            }
        }

        // All passes share a command submission. A different slot per viewport
        // prevents later queue writes from overwriting earlier uniforms.
        let slot = self.next;
        self.next += 1;
        let depth = sun.map(|_| {
            &*self.depth_pipeline.get_or_insert_with(|| {
                create_pipeline(
                    device,
                    1,
                    None,
                    true,
                    false,
                    false,
                    false,
                    FragmentMode::Color,
                )
            })
        });
        let need_frame = direct.is_none();
        let init_cap = grow_instance_capacity(self.scratch_instances.len(), max_instances);
        let needs_new = slot == self.targets.len()
            || self.targets[slot].size != size
            || self.targets[slot].shadow_bind.is_some() != depth.is_some()
            || (need_frame && self.targets[slot].frame.is_none());
        if needs_new {
            let new_target = Target::new(
                ctx, pipeline, cache, slot, size, init_cap, depth, need_frame,
            )?;
            if slot == self.targets.len() {
                self.targets.push(new_target);
            } else {
                self.targets[slot] = new_target;
            }
        }
        let target = &mut self.targets[slot];
        if !poses.is_empty() {
            let rig = colors.rig.get_or_insert_with(|| {
                skin::Pipelines::new(device, samples, scene.clay, &mut self.rig_depth)
            });
            target.update_poses(ctx, rig, &poses)?;
        } else {
            target.poses.clear();
        }
        colors.optical.prepare(
            device,
            samples,
            layout,
            colors.rig.as_ref(),
            &self.scratch_color_batches,
        );
        let pipeline = if opaque {
            colors.opaque_pipe.as_ref().expect("opaque pipeline")
        } else {
            colors.pipeline.as_ref().expect("color pipeline")
        };
        let bytes = bytemuck::cast_slice(&self.scratch_instances);
        if target.instances.size() < bytes.len() as u64 {
            target.instances = instance_buffer(
                device,
                grow_instance_capacity(self.scratch_instances.len(), max_instances),
            );
        }
        let [x, y, z, t] = vp.to_cols_array_2d();
        let light = light_dir.extend(scene.ambient.clamp(0., 1.));
        let [s0, s1, s2, s3] = sun.unwrap_or(Mat4::IDENTITY).to_cols_array_2d();
        let (fog, start, end) = scene
            .fog
            .filter(|(_, s, e)| s.is_finite() && e.is_finite() && e > s)
            .unwrap_or((jian_widgets::Color::BLACK, 0., 0.));
        let camera = [
            x,
            y,
            z,
            t,
            light.to_array(),
            scene
                .camera
                .eye
                .extend(if sun.is_some() { 1. } else { 0. })
                .to_array(),
            s0,
            s1,
            s2,
            s3,
            [fog.r, fog.g, fog.b, start],
            [
                end,
                if scene.softbox { 1. } else { 0. },
                scene.shadow.map_or(0., |(_, radius)| {
                    0.66 * radius / device.limits().max_texture_dimension_2d.min(2048) as f32
                }),
                if scene.camera.orthographic_height.is_some() {
                    1.
                } else {
                    0.
                },
            ],
        ];
        ctx.queue()
            .write_buffer(&target.camera, 0, bytemuck::cast_slice(&camera));
        if !bytes.is_empty() {
            ctx.queue().write_buffer(&target.instances, 0, bytes);
        }
        if let (Some(pipe), Some(bind)) = (depth, &target.shadow_bind) {
            encode_shadow_pass(
                encoder,
                target,
                pipe,
                bind,
                colors,
                &self.arena,
                &self.mesh_slots,
                &self.scratch_shadow_batches,
            );
        }
        let color_views = match direct {
            Some(views) => views,
            None => {
                let frame = target.frame.as_ref().expect("offscreen viewport target");
                ColorTargetViews {
                    render_view: frame.render_view(),
                    resolve_target: frame.resolve_target(),
                    depth_stencil_view: frame.depth_stencil_view(),
                    sample_count: frame.sample_count(),
                }
            }
        };
        encode_color_pass(
            encoder,
            target,
            color_views,
            pipeline,
            colors,
            &self.arena,
            &self.mesh_slots,
            &self.mat_slots,
            &self.scratch_color_batches,
        );
        Ok(Some(slot))
    }
}

#[cfg(test)]
mod blend_tests;
