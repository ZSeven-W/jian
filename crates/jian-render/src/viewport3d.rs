//! Independent depth per embedded viewport. The color attachment stays on
//! the GPU and is sampled by the existing, clip-aware 2D image pipeline,
//! or rendered directly onto a matching full-viewport root target.
use crate::viewport_material::{GeometryKey, Material, MaterialKey, MaterialResources};
use std::sync::Weak;

use jian_gpu::{wgpu, GpuContext, OffscreenTarget};
#[cfg(test)]
use jian_widgets::scene3d::Mesh3d;
use jian_widgets::scene3d::{Mat4, Scene3d, SurfaceOptics, Tonemap3d, Vec3};

use crate::{
    types::{CornerRadii, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, RectF},
    GpuImageCache, RenderError,
};

mod arena;
mod assets;
mod encode;
mod inspection;
mod pipeline;
mod skin;
mod strand_sampling;
mod target;

use arena::{FastMap, Geometry, GeometryArena, GeometryStorage};
pub(crate) use encode::ColorTargetViews;
use encode::{
    encode_color_batches, encode_color_pass, encode_shadow_pass, grow_instance_capacity,
    pack_color_row, pack_shadow_row, Box3, ColorBatch, ColorItem, Frustum, InstanceRow,
    ShadowBatch, ShadowItem,
};
use pipeline::{color_layout, create_pipeline, ColorLayoutBundle, FragmentMode, ShaderModules};
use target::{instance_buffer, key, Target, INST_PER_ROW, INST_TEXELS, INST_TEX_WIDTH};

mod layers;
#[cfg(test)]
use layers::blend_depth;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// Position, UV, normal, visibility, then packed tint. Capture views are bound separately.
const VERTEX_BYTES: u64 = 40;
const INSTANCE_BYTES: u64 = std::mem::size_of::<InstanceRow>() as u64;

/// Prepared full-viewport 3D draw state whose shadow pass and GPU uploads have
/// already completed, ready to encode its color batches directly at the start
/// of the fused 2D+3D root render pass.
pub(crate) struct PreparedDirect3d {
    slot: usize,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
    clay: bool,
    draw_sky: bool,
    batches: Vec<ColorBatch>,
}

#[derive(Default)]
pub(crate) struct Viewports {
    shaders: Option<ShaderModules>,
    colors: FastMap<(wgpu::TextureFormat, u32, bool), pipeline::SurfacePipelines>,
    layout: Option<ColorLayoutBundle>,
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
    scratch_instances: Vec<InstanceRow>,
    scratch_inst_data: Vec<[f32; 4]>,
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

    fn invalidate_material_bind_groups(&mut self) {
        self.mat_index.clear();
        self.mat_slots.clear();
        self.mat_free.clear();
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
            COLOR,
            ctx.capabilities().msaa_sample_count,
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
        let color_format = views.color_format;
        let sample_count = views.sample_count;
        Ok(self
            .draw_inner(
                ctx,
                encoder,
                None,
                rect,
                None,
                scene,
                color_format,
                sample_count,
                Some(views),
            )?
            .is_some())
    }

    /// Prepare GPU buffers, textures, pipelines, and the shadow pass for a
    /// full-viewport 3D scene that will be fused into the start of the root
    /// 2D+3D render pass (avoiding both offscreen target allocation and a
    /// second MSAA store/load pass).
    pub(crate) fn prepare_direct(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        rect: RectF,
        scene: &Scene3d,
        color_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Result<Option<PreparedDirect3d>, RenderError> {
        let Some(slot) = self.prepare_inner(
            ctx,
            encoder,
            None,
            rect,
            None,
            scene,
            color_format,
            sample_count,
            false,
        )?
        else {
            return Ok(None);
        };
        let batches = std::mem::take(&mut self.scratch_color_batches);
        Ok(Some(PreparedDirect3d {
            slot,
            color_format,
            sample_count,
            clay: scene.clay,
            draw_sky: scene.sky.is_some(),
            batches,
        }))
    }

    /// Encode color batches for a previously prepared direct 3D scene into an
    /// active root render pass whose depth buffer was cleared to `1.0`.
    pub(crate) fn encode_prepared_color<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        prepared: &PreparedDirect3d,
    ) {
        let target = &self.targets[prepared.slot];
        let colors = self
            .colors
            .get(&(prepared.color_format, prepared.sample_count, prepared.clay))
            .expect("prepared 3D color pipelines");
        encode_color_batches(
            pass,
            target,
            colors,
            &self.arena,
            &self.mesh_slots,
            &self.mat_slots,
            &prepared.batches,
            prepared.draw_sky,
        );
    }

    /// Return scratch batch capacity from a consumed [`PreparedDirect3d`] to
    /// keep steady-state frames allocation-free.
    pub(crate) fn recycle_prepared(&mut self, mut prepared: PreparedDirect3d) {
        if prepared.batches.capacity() > self.scratch_color_batches.capacity() {
            prepared.batches.clear();
            self.scratch_color_batches = prepared.batches;
        }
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
        color_format: wgpu::TextureFormat,
        sample_count: u32,
        direct: Option<ColorTargetViews<'_>>,
    ) -> Result<Option<usize>, RenderError> {
        let need_frame = direct.is_none();
        let Some(slot) = self.prepare_inner(
            ctx,
            encoder,
            cache,
            rect,
            composite_scale,
            scene,
            color_format,
            sample_count,
            need_frame,
        )?
        else {
            return Ok(None);
        };
        let target = &self.targets[slot];
        let colors = self
            .colors
            .get(&(color_format, sample_count, scene.clay))
            .expect("3D color pipelines");
        let color_views = match direct {
            Some(views) => views,
            None => {
                let frame = target.frame.as_ref().expect("offscreen viewport target");
                ColorTargetViews {
                    render_view: frame.render_view(),
                    resolve_target: frame.resolve_target(),
                    depth_stencil_view: frame.depth_stencil_view(),
                    color_format: COLOR,
                    sample_count: frame.sample_count(),
                    clear_color: wgpu::Color::TRANSPARENT,
                }
            }
        };
        encode_color_pass(
            encoder,
            target,
            color_views,
            colors,
            &self.arena,
            &self.mesh_slots,
            &self.mat_slots,
            &self.scratch_color_batches,
            scene.sky.is_some(),
        );
        Ok(Some(slot))
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_inner(
        &mut self,
        ctx: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        cache: Option<&mut GpuImageCache>,
        rect: RectF,
        composite_scale: Option<f32>,
        scene: &Scene3d,
        color_format: wgpu::TextureFormat,
        samples: u32,
        need_frame: bool,
    ) -> Result<Option<usize>, RenderError> {
        if (scene.objects.is_empty() && scene.sky.is_none())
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
        let orthographic = scene.camera.orthographic_height.is_some();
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
            // Stable ties preserve material order within a layer.
            visible.sort_by(|(_, a), (_, b)| match (a, b) {
                (Some(x), Some(y)) => y.total_cmp(x),
                _ => a.is_some().cmp(&b.is_some()),
            });
        }
        let _ = self
            .shaders
            .get_or_insert_with(|| ShaderModules::new(device));
        let mat_layout = self
            .layout
            .get_or_insert_with(|| color_layout(device, false))
            .mat_bgl
            .clone();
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
            let ring = mesh.radiance_views();
            let views = ring.map_or([0; 2], |v| v.offsets());
            let samples: Option<&[u8]> = ring
                .map(|v| v.samples())
                .or_else(|| mesh.radiance().map(bytemuck::cast_slice));
            let mat_idx = if in_view {
                self.ensure_material(ctx, &mat_layout, mat, mesh.texture(), normal)?
            } else {
                0
            };
            let (geo_idx, slab_key) =
                self.ensure_geometry(ctx, mesh, samples, supports_base_vertex, true)?;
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
                let optical = !scene.clay && mesh.optics() != SurfaceOptics::Standard;
                let lite = !scene.clay && !optical && mesh.colors().is_none() && samples.is_none();
                let cutout = blend || inspection::needs_alpha_test(mesh, orthographic);
                let item = ColorItem {
                    geo_idx,
                    mat_idx,
                    slab_key,
                    views,
                    optical,
                    lite,
                    cutout,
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
        if !any_visible && scene.sky.is_none() {
            return Ok(None);
        }

        // Shadow pass has no fragment stage or materials: sort by
        // (skinned, slab, geometry) so rigid casters coalesce and keep slab binds minimal.
        self.scratch_shadow.sort_unstable_by_key(|item| {
            (
                (u64::from(item.pose.is_some()) << 32) | u64::from(item.slab_key),
                item.geo_idx,
            )
        });
        // Opaque color draws are depth-tested: draw non-cutout (`!cutout`) geometry
        // first so Early-Z / TBDR HSR stays active before any discard shader runs,
        // grouping by pipeline, slab, material, geometry, and radiance offsets.
        self.scratch_opaque.sort_by_key(|item| {
            let bucket = (u64::from(item.optical) << 63)
                | (u64::from(item.cutout) << 62)
                | (u64::from(item.pose.is_some()) << 61)
                | (u64::from(!item.lite) << 60)
                | ((u64::from(item.slab_key) & 0x0FFF_FFFF) << 32)
                | u64::from(item.mat_idx);
            (bucket, item.geo_idx, item.views)
        });

        let color_instance_count = self.scratch_opaque.len() + self.scratch_blend.len();
        let total_instances = self.scratch_shadow.len() + color_instance_count;
        if total_instances as u64 > max_instances || u32::try_from(total_instances).is_err() {
            return Err(RenderError::GeometryTooLarge);
        }
        self.scratch_instances.clear();
        self.scratch_instances.reserve(total_instances);
        self.scratch_inst_data.clear();
        let used_rows = color_instance_count.div_ceil(INST_PER_ROW).max(1);
        self.scratch_inst_data
            .reserve(used_rows * INST_PER_ROW * INST_TEXELS);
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

        let mut next_inst_id = 0u32;
        for (blend, list) in [(false, &self.scratch_opaque), (true, &self.scratch_blend)] {
            for &item in list {
                let first_instance = self.scratch_instances.len() as u32;
                let (object, opacity) = draw_items[item.item_idx];
                self.scratch_instances.push(pack_color_row(
                    object,
                    opacity,
                    next_inst_id,
                    &mut self.scratch_inst_data,
                ));
                next_inst_id += 1;
                if let Some(last) = self.scratch_color_batches.last_mut().filter(|last| {
                    last.geo_idx == item.geo_idx
                        && last.views == item.views
                        && last.mat_idx == item.mat_idx
                        && last.blend == blend
                        && last.optical == item.optical
                        && last.lite == item.lite
                        && last.cutout == item.cutout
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
                        lite: item.lite,
                        cutout: item.cutout,
                        pose: item.pose,
                        views: item.views,
                    });
                }
            }
        }
        // Pad to full 1024-texel rows for `queue.write_texture`.
        let padded_texels = used_rows * (INST_TEX_WIDTH as usize);
        self.scratch_inst_data.resize(padded_texels, [0.0; 4]);

        // All passes share a command submission. A different slot per viewport
        // prevents later queue writes from overwriting earlier uniforms.
        let slot = self.next;
        self.next += 1;
        let has_depth = sun.is_some();
        if has_depth {
            let shaders = self.shaders.as_mut().expect("3D shaders initialized");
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
        let init_cap = grow_instance_capacity(self.scratch_instances.len(), max_instances);
        let needs_new = slot == self.targets.len()
            || self.targets[slot].size != size
            || self.targets[slot].shadow_bind.is_some() != has_depth;
        if needs_new {
            let view_bgl = &self.layout.as_ref().expect("color layout").view_bgl;
            let depth = has_depth.then(|| self.depth_pipeline.as_ref().expect("shadow pipeline"));
            let new_target = Target::new(
                ctx,
                view_bgl,
                cache,
                slot,
                size,
                init_cap,
                color_instance_count,
                depth,
                need_frame,
            )?;
            if slot == self.targets.len() {
                self.targets.push(new_target);
            } else {
                self.targets[slot] = new_target;
            }
        } else {
            if need_frame && self.targets[slot].frame.is_none() {
                self.targets[slot].ensure_frame(ctx, cache, slot)?;
            }
            let view_bgl = &self.layout.as_ref().expect("color layout").view_bgl;
            self.targets[slot].ensure_inst_capacity(device, view_bgl, color_instance_count)?;
        }
        let shaders = self.shaders.as_mut().expect("3D shaders initialized");
        let layout_bundle = self.layout.as_ref().expect("color layout");
        let layout = &layout_bundle.pipeline_layout;
        let view_bgl = &layout_bundle.view_bgl;
        let colors = self
            .colors
            .entry((color_format, samples, scene.clay))
            .or_default();
        if scene.sky.is_some() {
            colors.prepare_skybox(device, shaders, color_format, samples, view_bgl);
        }
        let target = &mut self.targets[slot];
        if !poses.is_empty() {
            let rig = colors
                .rig
                .get_or_insert_with(|| skin::Pipelines::new(device, shaders, &mut self.rig_depth));
            target.update_poses(ctx, rig, &poses)?;
        } else {
            target.poses.clear();
        }
        for batch in &self.scratch_color_batches {
            if batch.optical {
                colors.optical.prepare_variant(
                    device,
                    shaders,
                    color_format,
                    samples,
                    layout,
                    colors.rig.as_ref(),
                    batch.pose.is_some(),
                    batch.blend,
                );
            } else if batch.pose.is_some() {
                colors.rig.as_mut().expect("active rig").prepare_variant(
                    device,
                    shaders,
                    color_format,
                    samples,
                    scene.clay,
                    batch.lite,
                    batch.blend,
                    batch.cutout,
                );
            } else {
                colors.prepare_variant(
                    device,
                    shaders,
                    color_format,
                    samples,
                    layout,
                    scene.clay,
                    batch.lite,
                    batch.blend,
                    batch.cutout,
                );
            }
        }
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
        let mut camera = [[0.0_f32; 4]; 53];
        camera[0] = x;
        camera[1] = y;
        camera[2] = z;
        camera[3] = t;
        camera[4] = light.to_array();
        camera[5] = scene
            .camera
            .eye
            .extend(if sun.is_some() { 1. } else { 0. })
            .to_array();
        camera[6] = s0;
        camera[7] = s1;
        camera[8] = s2;
        camera[9] = s3;
        camera[10] = [fog.r, fog.g, fog.b, start];
        camera[11] = [
            end,
            if scene.softbox { 1. } else { 0. },
            scene.shadow.map_or(0., |(_, radius)| {
                0.66 * radius / device.limits().max_texture_dimension_2d.min(2048) as f32
            }),
            if orthographic { 1. } else { 0. },
        ];
        let mut light_count = 0usize;
        for pl in &scene.point_lights {
            if light_count >= 8 {
                break;
            }
            if !pl.position.is_finite()
                || !pl.radius.is_finite()
                || pl.radius <= 0.
                || !pl.intensity.is_finite()
                || pl.intensity <= 0.
            {
                continue;
            }
            let (dir, outer, inner) = match pl.direction {
                Some(d) if d.is_finite() && d.length_squared() > 1e-8 && pl.outer_cos > -1.5 => {
                    let nd = d.normalize();
                    (
                        [nd.x, nd.y, nd.z],
                        pl.outer_cos.clamp(-1.0, 0.999),
                        pl.inner_cos.clamp(-1.0, 1.0),
                    )
                }
                _ => ([0., -1., 0.], -2.0, -2.0),
            };
            camera[21 + light_count] = [pl.position.x, pl.position.y, pl.position.z, pl.radius];
            camera[29 + light_count] = [
                pl.color.r.max(0.0).powf(2.2),
                pl.color.g.max(0.0).powf(2.2),
                pl.color.b.max(0.0).powf(2.2),
                pl.intensity,
            ];
            camera[37 + light_count] = [dir[0], dir[1], dir[2], outer];
            camera[45 + light_count] = [inner, 0., 0., 0.];
            light_count += 1;
        }
        let ibl_intensity = scene
            .sky
            .map(|s| s.ibl_intensity.clamp(0.0, 8.0))
            .filter(|v| v.is_finite())
            .unwrap_or(0.0);
        let exposure = if scene.exposure.is_finite() && scene.exposure > 0. {
            scene.exposure
        } else {
            1.0
        };
        let tonemap = match scene.tonemap {
            Tonemap3d::Legacy => 0.0,
            Tonemap3d::Aces => 1.0,
        };
        camera[12] = [light_count as f32, exposure, tonemap, ibl_intensity];
        if let Some(sky) = scene.sky {
            camera[13] = [
                sky.top.r.max(0.0).powf(2.2),
                sky.top.g.max(0.0).powf(2.2),
                sky.top.b.max(0.0).powf(2.2),
                sky.sun_size.clamp(0.0, 0.5),
            ];
            camera[14] = [
                sky.horizon.r.max(0.0).powf(2.2),
                sky.horizon.g.max(0.0).powf(2.2),
                sky.horizon.b.max(0.0).powf(2.2),
                1.0,
            ];
            camera[15] = [
                sky.ground.r.max(0.0).powf(2.2),
                sky.ground.g.max(0.0).powf(2.2),
                sky.ground.b.max(0.0).powf(2.2),
                if scene.time.is_finite() {
                    scene.time
                } else {
                    0.0
                },
            ];
            camera[16] = [
                sky.sun_color.r.max(0.0).powf(2.2),
                sky.sun_color.g.max(0.0).powf(2.2),
                sky.sun_color.b.max(0.0).powf(2.2),
                0.0,
            ];
        } else {
            camera[15][3] = if scene.time.is_finite() {
                scene.time
            } else {
                0.0
            };
        }
        let inv_vp = vp.inverse();
        let [iv0, iv1, iv2, iv3] = if inv_vp.is_finite() {
            inv_vp.to_cols_array_2d()
        } else {
            Mat4::IDENTITY.to_cols_array_2d()
        };
        camera[17] = iv0;
        camera[18] = iv1;
        camera[19] = iv2;
        camera[20] = iv3;
        // Flush queued geometry slab and texture uploads after all bind groups
        // (materials, target, pose pool) are created so DX12 permanent sampler
        // index buffers never interleave with temporary staging heap blocks.
        self.arena.flush(ctx.queue());
        if let Some(resources) = &mut self.material_resources {
            if let Err(err) = resources.flush(ctx.queue()) {
                self.invalidate_material_bind_groups();
                return Err(err);
            }
        }
        let target = &self.targets[slot];
        let colors = self
            .colors
            .get(&(color_format, samples, scene.clay))
            .expect("3D color pipelines");
        let depth = has_depth.then(|| self.depth_pipeline.as_ref().expect("shadow pipeline"));
        ctx.queue()
            .write_buffer(&target.camera, 0, bytemuck::cast_slice(&camera));
        if !bytes.is_empty() {
            ctx.queue().write_buffer(&target.instances, 0, bytes);
        }
        if color_instance_count > 0 {
            ctx.queue().write_texture(
                target.inst_data.as_image_copy(),
                bytemuck::cast_slice(&self.scratch_inst_data),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(INST_TEX_WIDTH * 16),
                    rows_per_image: Some(used_rows as u32),
                },
                wgpu::Extent3d {
                    width: INST_TEX_WIDTH,
                    height: used_rows as u32,
                    depth_or_array_layers: 1,
                },
            );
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
        Ok(Some(slot))
    }
}

#[cfg(test)]
mod blend_tests;
