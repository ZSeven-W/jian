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

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// Position, UV, normal, visibility, then the packed tint.
const VERTEX_BYTES: u64 = 40;
const INSTANCE_BYTES: u64 = 31 * 4;

#[derive(Default)]
pub(crate) struct Viewports {
    pipeline: Option<wgpu::RenderPipeline>,
    layout: Option<wgpu::PipelineLayout>,
    blend_pipeline: Option<wgpu::RenderPipeline>,
    depth_pipeline: Option<wgpu::RenderPipeline>,
    targets: Vec<Target>,
    meshes: HashMap<GeometryKey, Geometry>,
    retired: Vec<Retired>,
    materials: HashMap<MaterialKey, Material>,
    next: usize,
}

struct Geometry {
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
            instances: instance_buffer(device, count),
        })
    }
}

// The two color pipelines share an explicit layout so switching depth writes
// off for translucent surfaces never invalidates the camera or material groups.
fn color_layout(device: &wgpu::Device) -> wgpu::PipelineLayout {
    use wgpu::{BindingType as B, SamplerBindingType as Sampler, ShaderStages as Stages};
    let slot = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let tex = |sample_type| B::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let camera = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-view"),
        entries: &[
            slot(
                0,
                Stages::VERTEX_FRAGMENT,
                B::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            slot(1, Stages::FRAGMENT, tex(wgpu::TextureSampleType::Depth)),
            slot(2, Stages::FRAGMENT, B::Sampler(Sampler::Comparison)),
        ],
    });
    let rgba = tex(wgpu::TextureSampleType::Float { filterable: true });
    let images = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jian-3d-images"),
        entries: &[
            slot(0, Stages::FRAGMENT, rgba),
            slot(1, Stages::FRAGMENT, B::Sampler(Sampler::Filtering)),
            slot(2, Stages::FRAGMENT, rgba),
        ],
    });
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jian-3d-color"),
        bind_group_layouts: &[Some(&camera), Some(&images)],
        immediate_size: 0,
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    samples: u32,
    layout: Option<&wgpu::PipelineLayout>,
    blend: bool,
) -> wgpu::RenderPipeline {
    let depth = layout.is_none();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("jian-3d-shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/viewport3d.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("jian-3d-pipeline"),
        layout,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(if depth {"vs_shadow"}else{"vs_main"}),
            compilation_options: Default::default(),
            buffers: &[
                wgpu::VertexBufferLayout {
                    array_stride: VERTEX_BYTES, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3,6 => Float32x2,7 => Float32x3,8 => Float32,13 => Unorm8x4],
                },
                wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,9=>Float32x4,10=>Float32,11=>Float32x4,12=>Float32x2],
                }
            ],
        },
        fragment: (!depth).then_some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR,
                blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: if depth {wgpu::TextureFormat::Depth24Plus} else {DEPTH},
            depth_write_enabled: Some(!blend),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {count: samples, ..Default::default()},
        multiview_mask: None,
        cache: None,
    })
}

impl Viewports {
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
        self.materials.retain(|_, m| m.used);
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
        scale: f32,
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
        let scale =
            scale.min(limits.max_texture_dimension_2d.min(4096) as f32 / rect.w.max(rect.h));
        let size = (
            (rect.w * scale).round().max(1.) as u32,
            (rect.h * scale).round().max(1.) as u32,
        );
        if scene.objects.len() as u64 > limits.max_buffer_size / INSTANCE_BYTES {
            return Err(RenderError::GeometryTooLarge);
        }
        let samples = ctx.capabilities().msaa_sample_count;
        let layout = self.layout.get_or_insert_with(|| color_layout(device));
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| create_pipeline(device, samples, Some(layout), false));
        let mut visible: Vec<_> = scene
            .objects
            .iter()
            .filter(|o| o.is_affine() && o.mesh.opacity() > 0.)
            .collect();
        let forward = (scene.camera.target - scene.camera.eye).normalize_or_zero();
        let transparent = visible.iter().any(|o| o.mesh.opacity() < 1.);
        if transparent {
            self.blend_pipeline
                .get_or_insert_with(|| create_pipeline(device, samples, Some(layout), true));
            // Opaque surfaces first, then blended objects sorted back to front.
            visible.sort_by(
                |a, b| match (a.mesh.opacity() < 1., b.mesh.opacity() < 1.) {
                    (true, true) => forward
                        .dot(b.transform.w_axis.truncate())
                        .total_cmp(&forward.dot(a.transform.w_axis.truncate())),
                    (a, b) => a.cmp(&b),
                },
            );
        }
        let mut instances = Vec::with_capacity(scene.objects.len());
        let mut batches: Vec<((GeometryKey, MaterialKey), u64, u32, bool)> = Vec::new();
        for object in visible {
            let mesh = &object.mesh;
            let id = GeometryKey::of(mesh);
            let normal = mesh.finish().and_then(|f| f.normal_map.as_ref());
            let mat = MaterialKey::of(mesh.texture(), normal);
            match self.materials.entry(mat) {
                Entry::Occupied(entry) => entry.into_mut().used = true,
                Entry::Vacant(entry) => {
                    entry.insert(Material::new(ctx, pipeline, mesh.texture(), normal)?);
                }
            }
            if mesh.positions().len() as u64 * VERTEX_BYTES > limits.max_buffer_size
                || std::mem::size_of_val(mesh.indices()) as u64 > limits.max_buffer_size
            {
                return Err(RenderError::GeometryTooLarge);
            }
            self.meshes
                .entry(id)
                .or_insert_with(|| {
                    let upload = |contents, usage| {
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("jian-3d-geometry"),
                            contents,
                            usage,
                        })
                    };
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
                            row[..9].copy_from_slice(
                                &[x, y, z, u, v, a, b, c, shade].map(f32::to_bits),
                            );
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
                    if let Some(at) = previous {
                        // Nothing recorded for this frame reads a retired
                        // buffer, so the queued write cannot reach a draw early.
                        let old = self.retired.swap_remove(at);
                        ctx.queue().write_buffer(&old.vertices, 0, contents);
                        return Geometry {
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
                        indices: upload(
                            bytemuck::cast_slice(mesh.indices()),
                            wgpu::BufferUsages::INDEX,
                        ),
                        used: true,
                    }
                })
                .used = true;
            let blend = mesh.opacity() < 1.;
            if let Some(last) = batches
                .last_mut()
                .filter(|last| last.0 == (id, mat) && last.3 == blend)
            {
                last.2 += 1;
            } else {
                batches.push(((id, mat), instances.len() as u64 * INSTANCE_BYTES, 1, blend));
            }
            let [x, y, z, t] = object.transform.to_cols_array_2d();
            let c = object.color;
            let fields = [
                x,
                y,
                z,
                t,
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
            let mut row = [0.0_f32; 31];
            row[..24].copy_from_slice(fields.as_flattened());
            row[24] = mesh.opacity();
            let r = mesh.reflectance();
            row[25..].copy_from_slice(&[
                r.specular,
                r.clearcoat,
                r.coat_roughness,
                r.sheen,
                r.sheen_roughness,
                r.anisotropy,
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
            &*self
                .depth_pipeline
                .get_or_insert_with(|| create_pipeline(device, 1, None, false))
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
            [end, if scene.softbox { 1. } else { 0. }, 0., 0.],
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
            for &((id, mat), offset, count, blend) in &batches {
                let g = &self.meshes[&id];
                if blend || !mat.casts_shadow() {
                    continue;
                }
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &target.bind_group, &[]);
        let mut blending = false;
        for ((id, mat), offset, count, blend) in batches {
            if blend && !blending {
                pass.set_pipeline(self.blend_pipeline.as_ref().expect("blend pass prepared"));
                blending = true;
            }
            pass.set_bind_group(1, &self.materials[&mat].group, &[]);
            let g = &self.meshes[&id];
            pass.set_vertex_buffer(0, g.vertices.slice(..));
            pass.set_vertex_buffer(1, target.instances.slice(offset..));
            pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..g.mesh.indices().len() as u32, 0, 0..count);
        }
        Ok(Some(ImageQuadPrimitive {
            cache_key: key(slot),
            encoded_bytes: None,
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
