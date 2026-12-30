//! Independent depth per embedded viewport. The color attachment stays on
//! the GPU and is sampled by the existing, clip-aware 2D image pipeline.
use crate::viewport_material::{GeometryKey, Material, MaterialKey};
use std::collections::{hash_map::Entry, HashMap};

use jian_gpu::{
    wgpu::{self, util::DeviceExt},
    GpuContext, OffscreenTarget,
};
use jian_widgets::scene3d::{Mat4, Mesh3d, Scene3d, Vec3};

use crate::{
    types::{CornerRadii, ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, RectF},
    GpuImageCache, RenderError,
};

mod inspection;
mod pipeline;
mod skin;
mod strand_sampling;
use pipeline::{color_layout, create_pipeline, FragmentMode};

mod layers;
#[cfg(test)]
use layers::blend_depth;

#[derive(Copy, Clone)]
struct Batch {
    id: GeometryKey,
    material: MaterialKey,
    offset: u64,
    count: u32,
    blend: bool,
    optical: bool,
    model: Mat4,
    pose: Option<usize>,
    views: [u64; 2],
}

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
    meshes: HashMap<GeometryKey, Geometry>,
    retired: Vec<Retired>,
    materials: HashMap<MaterialKey, Material>,
    next: usize,
}

#[derive(Clone, Copy)]
struct Box3 {
    center: Vec3,
    radius: Vec3,
}
impl Box3 {
    fn new(mesh: &Mesh3d) -> Option<Self> {
        if mesh.joints().is_some() {
            return None;
        }
        let (center, radius) = mesh.local_bounds();
        Some(Self { center, radius })
    }
    fn intersects(self, clip: Mat4) -> bool {
        let w = clip.row(3);
        let x = clip.row(0);
        let y = clip.row(1);
        let z = clip.row(2);
        // WebGPU NDC z is 0..1. Test the furthest AABB corner, conservatively.
        for plane in [w + x, w - x, w + y, w - y, z, w - z] {
            let p = plane.truncate();
            if p.dot(self.center) + plane.w + p.abs().dot(self.radius) < -0.0005 {
                return false;
            }
        }
        true
    }
}
struct Geometry {
    bounds: Option<Box3>,
    weights: Option<wgpu::Buffer>,
    radiance: Option<wgpu::Buffer>,
    // Keeping the shared allocation alive makes its address a stable cache key.
    mesh: Mesh3d,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    used: bool,
}

/// Geometry no longer drawn. An animated mesh replaces its vertices on every
/// frame while its triangles stay, so both buffers serve the next pose.
/// Holding the mesh keeps the triangle allocation, and so its address, alive.
struct Retired {
    mesh: Mesh3d,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

struct Target {
    size: (u32, u32),
    frame: OffscreenTarget,
    camera: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    shadow_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    poses: Vec<skin::Pose>,
    shadow_bind: Option<wgpu::BindGroup>,
}

fn key(slot: usize) -> String {
    format!("jian:viewport3d:{slot}")
}

fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("jian-3d-instances"),
        size: INSTANCE_BYTES * count.max(1) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Target {
    fn new(
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        cache: &mut GpuImageCache,
        slot: usize,
        size: (u32, u32),
        count: usize,
        depth: Option<&wgpu::RenderPipeline>,
    ) -> Result<Self, RenderError> {
        let (width, height) = size;
        let device = ctx.device();
        let frame = OffscreenTarget::new(ctx, width, height)?;
        cache.insert_external(
            key(slot),
            frame.color_texture().clone(),
            frame.color_view().clone(),
            width,
            height,
        );
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("jian-3d-camera"),
            size: 12 * 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let edge = if depth.is_some() {
            device.limits().max_texture_dimension_2d.min(2048)
        } else {
            1
        };
        let shadow_view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-shadow-depth"),
                size: wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth24Plus,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow_bind = depth.map(|pipe| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("jian-sun"),
                layout: &pipe.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                }],
            })
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-3d-camera"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Ok(Self {
            size,
            frame,
            camera,
            bind_group,
            shadow_bind,
            shadow_view,
            sampler,
            poses: Vec::new(),
            instances: instance_buffer(device, count),
        })
    }
}

impl Viewports {
    pub(crate) fn first_target(&self) -> &OffscreenTarget {
        &self.targets[0].frame
    }
    pub fn begin_frame(&mut self) {
        self.next = 0;
        for mat in self.materials.values_mut() {
            mat.used = false;
        }
        for geometry in self.meshes.values_mut() {
            geometry.used = false;
        }
    }

    pub fn end_frame(&mut self, cache: &mut GpuImageCache) {
        for i in self.next..self.targets.len() {
            cache.release(&key(i));
        }
        self.targets.truncate(self.next);
        // A resident level can switch cameras without reopening every texture.
        // Drop inactive materials once the last scene owner is gone.
        self.materials.retain(|_, m| m.used || m.still_referenced());
        // One frame of grace: whatever the next frame does not pick up goes.
        self.retired.clear();
        let unused: Vec<_> = self
            .meshes
            .iter()
            .filter(|(_, g)| !g.used)
            .map(|(key, _)| *key)
            .collect();
        for key in unused {
            if let Some(g) = self.meshes.remove(&key) {
                if g.weights.is_some() {
                    continue;
                }
                self.retired.push(Retired {
                    mesh: g.mesh,
                    vertices: g.vertices,
                    indices: g.indices,
                });
            }
        }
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
        if scene.objects.len() as u64 > limits.max_buffer_size / INSTANCE_BYTES {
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
                blend,
                solid,
                false,
                FragmentMode::for_scene(scene.clay),
            )
        };
        let pipeline: &wgpu::RenderPipeline = if opaque {
            &mut colors.opaque_pipe
        } else {
            &mut colors.pipeline
        }
        .get_or_insert_with(|| surface(false, opaque));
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
        let mut instances = Vec::with_capacity(scene.objects.len());
        let mut batches: Vec<Batch> = Vec::new();
        let mut poses = Vec::new();
        for (object, opacity) in layers::draw_order(&visible) {
            if instances.len() as u64 >= limits.max_buffer_size / INSTANCE_BYTES {
                return Err(RenderError::GeometryTooLarge);
            }
            let mesh = &object.mesh;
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
            let normal = mesh.finish().and_then(|f| f.normal_map.as_ref());
            let mat = MaterialKey::of(mesh.texture(), normal);
            match self.materials.entry(mat) {
                Entry::Occupied(entry) => entry.into_mut().used = true,
                Entry::Vacant(entry) => {
                    entry.insert(Material::new(ctx, pipeline, mesh.texture(), normal)?);
                }
            }
            if mesh.positions().len() as u64 * VERTEX_BYTES > limits.max_buffer_size
                || samples.is_some_and(|s| s.len() as u64 > limits.max_buffer_size)
                || std::mem::size_of_val(mesh.indices()) as u64 > limits.max_buffer_size
            {
                return Err(RenderError::GeometryTooLarge);
            }
            let geo = self.meshes.entry(id).or_insert_with(|| {
                let upload = |contents, usage| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("jian-3d-geometry"),
                        contents,
                        usage,
                    })
                };
                let radiance = samples.map(|data| upload(data, wgpu::BufferUsages::VERTEX));
                let vertices: Vec<[u32; 10]> = mesh
                    .positions()
                    .iter()
                    .enumerate()
                    .map(|(i, &[x, y, z])| {
                        let [u, v] = mesh.uvs().map_or([0.; 2], |uv| uv[i]);
                        let [a, b, c] = mesh.normals().map_or([0.; 3], |n| n[i]);
                        let shade = mesh.occlusion().map_or(1., |s| s[i]);
                        let tint = mesh.colors().map_or([255, 255, 255, 0], |c| c[i]);
                        let mut row = [0; 10];
                        row[..9]
                            .copy_from_slice(&[x, y, z, u, v, a, b, c, shade].map(f32::to_bits));
                        // Bytes keep their order on either endianness.
                        row[9] = u32::from_ne_bytes(tint);
                        row
                    })
                    .collect();
                let contents: &[u8] = bytemuck::cast_slice(&vertices);
                let previous = self.retired.iter().position(|old| {
                    std::ptr::eq(old.mesh.indices(), mesh.indices())
                        && old.vertices.size() == contents.len() as u64
                });
                if let Some(at) = previous.filter(|_| pose.is_none()) {
                    // Nothing recorded for this frame reads a retired
                    // buffer, so the queued write cannot reach a draw early.
                    let old = self.retired.swap_remove(at);
                    ctx.queue().write_buffer(&old.vertices, 0, contents);
                    return Geometry {
                        bounds: Box3::new(mesh),
                        weights: None,
                        radiance,
                        mesh: mesh.clone(),
                        vertices: old.vertices,
                        indices: old.indices,
                        used: true,
                    };
                }
                Geometry {
                    mesh: mesh.clone(),
                    vertices: upload(
                        contents,
                        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    ),
                    radiance,
                    weights: mesh.joints().map(|(w, _)| skin::attributes(device, w)),
                    bounds: Box3::new(mesh),
                    indices: upload(
                        bytemuck::cast_slice(mesh.indices()),
                        wgpu::BufferUsages::INDEX,
                    ),
                    used: true,
                }
            });
            geo.used = true;
            let blend = opacity < 1.;
            let optical =
                !scene.clay && mesh.optics() != jian_widgets::scene3d::SurfaceOptics::Standard;
            if let Some(last) = batches.last_mut().filter(|last| {
                last.id == id
                    && last.views == views
                    && last.material == mat
                    && last.blend == blend
                    && last.optical == optical
                    && last.pose.is_none()
                    && pose.is_none()
            }) {
                last.count += 1;
            } else {
                batches.push(Batch {
                    id,
                    material: mat,
                    offset: instances.len() as u64 * INSTANCE_BYTES,
                    count: 1,
                    blend,
                    optical,
                    views,
                    model: object.transform,
                    pose,
                });
            }
            // The bottom row is always [0,0,0,1]. Store translation in the
            // three free components, leaving a whole attribute for material data.
            let [mut x, mut y, mut z, t] = object.transform.to_cols_array_2d();
            x[3] = t[0];
            y[3] = t[1];
            z[3] = t[2];
            // A negative fraction denotes a single map or no capture.
            let [fraction, weight] = ring
                .map_or([if samples.is_some() { -1. } else { -2. }, 0.], |v| {
                    v.blend()
                });
            let c = object.color;
            // Negative wrap values select a multiplicative radiance ring.
            // Keep the instance stride and all vertex locations unchanged.
            let wrap = if mesh.radiance_gain() {
                -1. - mesh.diffusion()
            } else {
                mesh.diffusion()
            };
            let fields = [
                x,
                y,
                z,
                [fraction, weight, opacity, wrap],
                [
                    c.r,
                    c.g,
                    c.b,
                    mesh.texture()
                        .map_or(0., |t| if t.unlit { -1. - t.cutoff } else { t.cutoff }),
                ],
                mesh.finish().map_or([-1., 0., 0., 0.], |f| {
                    [
                        f.metallic,
                        f.roughness,
                        f.emission,
                        if normal.is_some() { f.normal_scale } else { 0. },
                    ]
                }),
            ];
            let mut row = [0.0_f32; INSTANCE_FLOATS];
            row[..24].copy_from_slice(fields.as_flattened());
            let r = mesh.reflectance();
            row[24..].copy_from_slice(&[
                r.specular,
                r.clearcoat,
                r.coat_roughness,
                r.sheen,
                r.sheen_roughness,
                r.anisotropy,
                mesh.optics() as u8 as f32,
            ]);
            instances.push(row);
        }
        if instances.is_empty() {
            return Ok(None);
        }
        // All passes share a command submission. A different slot per viewport
        // prevents later queue writes from overwriting earlier uniforms.
        let slot = self.next;
        self.next += 1;
        let light = scene.light_direction.normalize_or_zero();
        let sun = scene.shadow.and_then(|(center, r)| {
            if !center.is_finite() || !r.is_finite() || r <= 0. || light == Vec3::ZERO {
                return None;
            }
            let up = if light.y.abs() > 0.99 {
                Vec3::Z
            } else {
                Vec3::Y
            };
            Some(
                Mat4::orthographic_rh(-r, r, -r, r, 0.01, 4. * r)
                    * Mat4::look_at_rh(center + light * (2. * r), center, up),
            )
        });
        let depth = sun.map(|_| {
            &*self.depth_pipeline.get_or_insert_with(|| {
                create_pipeline(device, 1, None, false, false, false, FragmentMode::Color)
            })
        });
        let mut allocate = || Target::new(ctx, pipeline, cache, slot, size, instances.len(), depth);
        if slot == self.targets.len() {
            self.targets.push(allocate()?);
        } else if self.targets[slot].size != size
            || self.targets[slot].shadow_bind.is_some() != depth.is_some()
        {
            self.targets[slot] = allocate()?;
        }
        let target = &mut self.targets[slot];
        if !poses.is_empty() {
            let rig = colors.rig.get_or_insert_with(|| {
                skin::Pipelines::new(device, samples, scene.clay, &mut self.rig_depth)
            });
            target.update_poses(ctx, rig, &poses);
        } else {
            target.poses.clear();
        }
        colors
            .optical
            .prepare(device, samples, layout, colors.rig.as_ref(), &batches);
        let bytes = bytemuck::cast_slice(&instances);
        if target.instances.size() < bytes.len() as u64 {
            target.instances = instance_buffer(device, instances.len());
        }
        let [x, y, z, t] = vp.to_cols_array_2d();
        let light = scene
            .light_direction
            .normalize_or_zero()
            .extend(scene.ambient.clamp(0., 1.));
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
        ctx.queue().write_buffer(&target.instances, 0, bytes);
        if let (Some(pipe), Some(bind)) = (depth, &target.shadow_bind) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("jian-shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bind, &[]);
            let mut bound_pose = false;
            for &Batch {
                id,
                material: mat,
                offset,
                count,
                blend,
                model: xf,
                pose,
                ..
            } in &batches
            {
                let g = &self.meshes[&id];
                if blend
                    || !mat.casts_shadow()
                    || (count == 1 && g.bounds.is_some_and(|b| !b.intersects(sun.unwrap() * xf)))
                {
                    continue;
                }
                if let Some(i) = pose {
                    let rig = colors.rig.as_ref().expect("active rig");
                    if !bound_pose {
                        pass.set_pipeline(&rig.shadow);
                    }
                    pass.set_bind_group(0, &target.poses[i].shadow, &[]);
                    pass.set_vertex_buffer(2, g.weights.as_ref().expect("bound weights").slice(..));
                } else if bound_pose {
                    pass.set_pipeline(pipe);
                    pass.set_bind_group(0, bind, &[]);
                }
                bound_pose = pose.is_some();
                pass.set_vertex_buffer(0, g.vertices.slice(..));
                pass.set_vertex_buffer(1, target.instances.slice(offset..));
                pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.mesh.indices().len() as u32, 0, 0..count);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("jian-viewport3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.frame.render_view(),
                depth_slice: None,
                resolve_target: target.frame.resolve_target(),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: if target.frame.sample_count() > 1 {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.frame.depth_stencil_view(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut bound = None;
        for Batch {
            id,
            material,
            offset,
            count,
            blend,
            optical,
            model,
            pose,
            views,
        } in batches
        {
            let g = &self.meshes[&id];
            if count == 1 && g.bounds.is_some_and(|b| !b.intersects(vp * model)) {
                continue;
            }
            if bound != Some((blend, pose.is_some(), optical)) {
                let active = if optical {
                    colors.optical.get(pose.is_some(), blend)
                } else if pose.is_some() {
                    let rig = colors.rig.as_ref().expect("active rig");
                    if blend {
                        &rig.blend
                    } else {
                        &rig.solid
                    }
                } else if blend {
                    colors.blend_pipeline.as_ref().expect("blend prepared")
                } else {
                    pipeline
                };
                pass.set_pipeline(active);
                if pose.is_none() {
                    pass.set_bind_group(0, &target.bind_group, &[]);
                }
                bound = Some((blend, pose.is_some(), optical));
            }
            if let Some(i) = pose {
                pass.set_bind_group(0, &target.poses[i].color, &[]);
                pass.set_vertex_buffer(4, g.weights.as_ref().expect("bound weights").slice(..));
            }
            // Uncalibrated meshes ignore both inputs. Reuse their vertex
            // allocation as a valid binding instead of creating a zero map.
            let samples = g.radiance.as_ref().unwrap_or(&g.vertices);
            pass.set_vertex_buffer(2, samples.slice(views[0]..));
            pass.set_vertex_buffer(3, samples.slice(views[1]..));
            pass.set_bind_group(1, &self.materials[&material].group, &[]);
            pass.set_vertex_buffer(0, g.vertices.slice(..));
            pass.set_vertex_buffer(1, target.instances.slice(offset..));
            pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..g.mesh.indices().len() as u32, 0, 0..count);
        }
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
}

#[cfg(test)]
mod blend_tests;
