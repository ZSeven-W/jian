//! Instance packing, frustum culling helpers, and shadow/color pass encoding
//! for embedded 3D viewports.

use super::{
    arena::{Geometry, GeometryArena, GeometryStorage},
    pipeline, Target,
};
use crate::viewport_material::Material;
use jian_gpu::wgpu;
use jian_widgets::scene3d::{Mat4, Mesh3d, Object3d, Vec3, Vec4};

/// 64-byte per-instance vertex buffer row (transform + capture blend + material table ID).
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct InstanceRow {
    pub(super) x: [f32; 4],
    pub(super) y: [f32; 4],
    pub(super) z: [f32; 4],
    pub(super) params: [f32; 2],
    pub(super) inst_id: u32,
    pub(super) _pad: u32,
}

#[derive(Copy, Clone)]
pub(super) struct ShadowItem {
    pub(super) geo_idx: u32,
    pub(super) slab_key: u32,
    pub(super) pose: Option<usize>,
    pub(super) item_idx: usize,
}

#[derive(Copy, Clone)]
pub(super) struct ColorItem {
    pub(super) geo_idx: u32,
    pub(super) mat_idx: u32,
    pub(super) slab_key: u32,
    pub(super) views: [u64; 2],
    pub(super) optical: bool,
    pub(super) lite: bool,
    pub(super) cutout: bool,
    pub(super) pose: Option<usize>,
    pub(super) item_idx: usize,
}

#[derive(Copy, Clone)]
pub(super) struct ShadowBatch {
    pub(super) geo_idx: u32,
    pub(super) first_instance: u32,
    pub(super) count: u32,
    pub(super) pose: Option<usize>,
}

#[derive(Copy, Clone)]
pub(super) struct ColorBatch {
    pub(super) geo_idx: u32,
    pub(super) mat_idx: u32,
    pub(super) first_instance: u32,
    pub(super) count: u32,
    pub(super) blend: bool,
    pub(super) optical: bool,
    pub(super) lite: bool,
    pub(super) cutout: bool,
    pub(super) pose: Option<usize>,
    pub(super) views: [u64; 2],
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum GeometryBinding {
    Slab(u32),
    Dedicated(u32),
}

#[derive(Clone, Copy)]
pub(super) struct Frustum([Vec4; 6]);

impl Frustum {
    #[inline]
    pub(super) fn from_matrix(clip: Mat4) -> Self {
        let w = clip.row(3);
        let x = clip.row(0);
        let y = clip.row(1);
        let z = clip.row(2);
        // WebGPU NDC z is 0..1.
        Self([w + x, w - x, w + y, w - y, z, w - z])
    }

    #[inline]
    pub(super) fn intersects(self, b: Box3) -> bool {
        // Test the furthest AABB corner, conservatively.
        for plane in self.0 {
            let p = plane.truncate();
            if p.dot(b.center) + plane.w + p.abs().dot(b.radius) < -0.0005 {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct Box3 {
    center: Vec3,
    radius: Vec3,
}

impl Box3 {
    #[inline]
    pub(super) fn new(mesh: &Mesh3d) -> Option<Self> {
        if mesh.joints().is_some() {
            return None;
        }
        let (center, radius) = mesh.local_bounds();
        Some(Self { center, radius })
    }
}

#[inline]
pub(super) fn pack_shadow_row(transform: Mat4) -> InstanceRow {
    let [mut x, mut y, mut z, t] = transform.to_cols_array_2d();
    x[3] = t[0];
    y[3] = t[1];
    z[3] = t[2];
    InstanceRow {
        x,
        y,
        z,
        params: [0.0, 0.0],
        inst_id: 0,
        _pad: 0,
    }
}

/// Pack transform + capture blend into the 64-byte instance vertex row and
/// append 4 `Rgba32Float` texels of per-instance material data into `inst_data`.
#[inline]
pub(super) fn pack_color_row(
    object: &Object3d,
    opacity: f32,
    inst_id: u32,
    inst_data: &mut Vec<[f32; 4]>,
) -> InstanceRow {
    let mesh = &object.mesh;
    let ring = mesh.radiance_views();
    let has_samples = ring.is_some() || mesh.radiance().is_some();
    let normal = mesh.finish().and_then(|f| f.normal_map.as_ref());
    // The bottom row is always [0,0,0,1]. Store translation in the free `.w` slots.
    let [mut x, mut y, mut z, t] = object.transform.to_cols_array_2d();
    x[3] = t[0];
    y[3] = t[1];
    z[3] = t[2];
    // A negative fraction denotes a single map or no capture.
    let params = ring.map_or([if has_samples { -1. } else { -2. }, 0.], |v| v.blend());
    let c = object.color;
    // Negative wrap values select a multiplicative radiance ring.
    let wrap_signed = if mesh.radiance_gain() {
        -1. - mesh.diffusion()
    } else {
        mesh.diffusion()
    };
    let color = [
        c.r,
        c.g,
        c.b,
        mesh.texture()
            .map_or(0., |t| if t.unlit { -1. - t.cutoff } else { t.cutoff }),
    ];
    let finish = mesh.finish().map_or([-1., 0., 0., 0.], |f| {
        [
            f.metallic,
            f.roughness,
            f.emission,
            if normal.is_some() { f.normal_scale } else { 0. },
        ]
    });
    let r = mesh.reflectance();
    let layer = [r.specular, r.clearcoat, r.coat_roughness, r.sheen];
    // Encode `optics` (0..=4) cleanly in increments of 2.0 above `opacity` in [0, 1].
    // Standard surfaces (`optics == 0`) store exact bit-for-bit `opacity`.
    let opacity_optics = opacity.clamp(0.0, 1.0) + 2.0 * f32::from(mesh.optics() as u8);
    let meta = [r.sheen_roughness, r.anisotropy, wrap_signed, opacity_optics];
    inst_data.push(color);
    inst_data.push(finish);
    inst_data.push(layer);
    inst_data.push(meta);
    InstanceRow {
        x,
        y,
        z,
        params,
        inst_id,
        _pad: 0,
    }
}

pub(super) fn grow_instance_capacity(needed: usize, max_instances: u64) -> usize {
    let needed_u64 = needed.max(1) as u64;
    needed_u64
        .next_power_of_two()
        .min(max_instances)
        .max(needed_u64) as usize
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_shadow_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &Target,
    pipe: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    colors: &pipeline::SurfacePipelines,
    arena: &GeometryArena,
    mesh_slots: &[Option<Geometry>],
    batches: &[ShadowBatch],
) {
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
    if batches.is_empty() {
        return;
    }
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, bind, &[]);
    pass.set_vertex_buffer(1, target.instances.slice(..));
    let mut bound_pose = false;
    let mut bound_vb_ib: Option<GeometryBinding> = None;
    let mut bound_weights: Option<GeometryBinding> = None;
    for &ShadowBatch {
        geo_idx,
        first_instance,
        count,
        pose,
    } in batches
    {
        let g = mesh_slots[geo_idx as usize]
            .as_ref()
            .expect("live shadow mesh");
        let binding = g.binding(geo_idx);
        if let Some(i) = pose {
            let rig = colors.rig.as_ref().expect("active rig");
            if !bound_pose {
                pass.set_pipeline(&rig.shadow);
                bound_pose = true;
            }
            pass.set_bind_group(0, target.poses.shadow_bind(), &[target.poses.offset(i)]);
            if bound_weights != Some(binding) {
                let wbuf = match &g.storage {
                    GeometryStorage::Slab { slab_idx, .. } => arena
                        .slab(*slab_idx)
                        .weights
                        .as_ref()
                        .expect("skinned slab weights"),
                    GeometryStorage::Dedicated { weights, .. } => {
                        weights.as_ref().expect("bound weights")
                    }
                };
                pass.set_vertex_buffer(2, wbuf.slice(..));
                bound_weights = Some(binding);
            }
        } else if bound_pose {
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bind, &[]);
            bound_pose = false;
        }
        if bound_vb_ib != Some(binding) {
            let (vbuf, ibuf) = match &g.storage {
                GeometryStorage::Slab { slab_idx, .. } => {
                    let slab = arena.slab(*slab_idx);
                    (&slab.vertices, &slab.indices)
                }
                GeometryStorage::Dedicated {
                    vertices, indices, ..
                } => (vertices, indices),
            };
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
            bound_vb_ib = Some(binding);
        }
        let (base_vertex, first_index) = g.draw_offsets();
        pass.draw_indexed(
            first_index..first_index + g.index_count,
            base_vertex,
            first_instance..first_instance + count,
        );
    }
}

pub(crate) struct ColorTargetViews<'a> {
    pub(crate) render_view: &'a wgpu::TextureView,
    pub(crate) resolve_target: Option<&'a wgpu::TextureView>,
    pub(crate) depth_stencil_view: &'a wgpu::TextureView,
    pub(crate) color_format: wgpu::TextureFormat,
    pub(crate) sample_count: u32,
    pub(crate) clear_color: wgpu::Color,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_color_pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &Target,
    views: ColorTargetViews<'_>,
    colors: &pipeline::SurfacePipelines,
    arena: &GeometryArena,
    mesh_slots: &[Option<Geometry>],
    mat_slots: &[Option<Material>],
    batches: &[ColorBatch],
    draw_sky: bool,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("jian-viewport3d"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: views.render_view,
            depth_slice: None,
            resolve_target: views.resolve_target,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(views.clear_color),
                store: if views.sample_count > 1 && views.resolve_target.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: views.depth_stencil_view,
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
    encode_color_batches(
        &mut pass, target, colors, arena, mesh_slots, mat_slots, batches, draw_sky,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_color_batches<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    target: &'a Target,
    colors: &'a pipeline::SurfacePipelines,
    arena: &'a GeometryArena,
    mesh_slots: &'a [Option<Geometry>],
    mat_slots: &'a [Option<Material>],
    batches: &[ColorBatch],
    draw_sky: bool,
) {
    if batches.is_empty() && !draw_sky {
        return;
    }
    let mut sky_drawn = !draw_sky;
    if !batches.is_empty() {
        pass.set_vertex_buffer(1, target.instances.slice(..));
    }
    let mut bound_pipe: Option<(bool, bool, bool, bool, bool)> = None;
    let mut bound_rig_group: Option<bool> = None;
    let mut bound_mat: Option<u32> = None;
    let mut bound_vb_ib: Option<GeometryBinding> = None;
    let mut bound_rad: Option<(GeometryBinding, [u64; 2])> = None;
    let mut bound_weights: Option<(u32, GeometryBinding)> = None;
    for &ColorBatch {
        geo_idx,
        mat_idx,
        first_instance,
        count,
        blend,
        optical,
        lite,
        cutout,
        pose,
        views,
    } in batches
    {
        if blend && !sky_drawn {
            if let Some(sky_pipe) = colors.skybox() {
                pass.set_pipeline(sky_pipe);
                pass.set_bind_group(0, &target.bind_group, &[]);
                pass.draw(0..3, 0..1);
                bound_pipe = None;
                bound_rig_group = Some(false);
                bound_mat = None;
            }
            sky_drawn = true;
        }
        let g = mesh_slots[geo_idx as usize]
            .as_ref()
            .expect("live color mesh");
        let binding = g.binding(geo_idx);
        let is_rig = pose.is_some();
        let pipe_key = (blend, is_rig, optical, lite, blend || cutout);
        if bound_pipe != Some(pipe_key) {
            let active = if optical {
                colors.optical.get(is_rig, blend)
            } else if is_rig {
                colors
                    .rig
                    .as_ref()
                    .expect("active rig")
                    .get(lite, blend, cutout)
            } else {
                colors.get(lite, blend, cutout)
            };
            pass.set_pipeline(active);
            if bound_rig_group != Some(is_rig) {
                // Rigid and skinned pipelines differ in bind group 0,
                // which invalidates bind group 1 compatibility as well.
                bound_mat = None;
                if !is_rig {
                    pass.set_bind_group(0, &target.bind_group, &[]);
                }
                bound_rig_group = Some(is_rig);
            }
            bound_pipe = Some(pipe_key);
        }
        if let Some(i) = pose {
            pass.set_bind_group(0, target.poses.color_bind(), &[target.poses.offset(i)]);
            let w_slot = if lite { 2 } else { 4 };
            if bound_weights != Some((w_slot, binding)) {
                let wbuf = match &g.storage {
                    GeometryStorage::Slab { slab_idx, .. } => arena
                        .slab(*slab_idx)
                        .weights
                        .as_ref()
                        .expect("skinned slab weights"),
                    GeometryStorage::Dedicated { weights, .. } => {
                        weights.as_ref().expect("bound weights")
                    }
                };
                pass.set_vertex_buffer(w_slot, wbuf.slice(..));
                if w_slot == 2 {
                    bound_rad = None;
                }
                bound_weights = Some((w_slot, binding));
            }
        }
        if bound_mat != Some(mat_idx) {
            let mat_group = &mat_slots[mat_idx as usize]
                .as_ref()
                .expect("live material")
                .group;
            pass.set_bind_group(1, mat_group, &[]);
            bound_mat = Some(mat_idx);
        }
        if bound_vb_ib != Some(binding) {
            let (vbuf, ibuf) = match &g.storage {
                GeometryStorage::Slab { slab_idx, .. } => {
                    let slab = arena.slab(*slab_idx);
                    (&slab.vertices, &slab.indices)
                }
                GeometryStorage::Dedicated {
                    vertices, indices, ..
                } => (vertices, indices),
            };
            pass.set_vertex_buffer(0, vbuf.slice(..));
            pass.set_index_buffer(ibuf.slice(..), wgpu::IndexFormat::Uint32);
            bound_vb_ib = Some(binding);
        }
        if !lite && bound_rad != Some((binding, views)) {
            // Uncalibrated meshes ignore both inputs. Reuse their vertex
            // allocation as a valid binding instead of creating a zero map.
            let samples = match &g.storage {
                GeometryStorage::Slab { slab_idx, .. } => &arena.slab(*slab_idx).vertices,
                GeometryStorage::Dedicated {
                    vertices, radiance, ..
                } => radiance.as_ref().unwrap_or(vertices),
            };
            pass.set_vertex_buffer(2, samples.slice(views[0]..));
            pass.set_vertex_buffer(3, samples.slice(views[1]..));
            if bound_weights.is_some_and(|(s, _)| s == 2) {
                bound_weights = None;
            }
            bound_rad = Some((binding, views));
        }
        let (base_vertex, first_index) = g.draw_offsets();
        pass.draw_indexed(
            first_index..first_index + g.index_count,
            base_vertex,
            first_instance..first_instance + count,
        );
    }
    if !sky_drawn {
        if let Some(sky_pipe) = colors.skybox() {
            pass.set_pipeline(sky_pipe);
            pass.set_bind_group(0, &target.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
