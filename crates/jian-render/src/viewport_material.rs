//! Geometry and material lifetimes are independent. One atlas may be shared
//! by many meshes and by every pose of an animated mesh.
use crate::RenderError;
use jian_gpu::{wgpu, GpuContext};
use jian_widgets::scene3d::{Mesh3d, Texture3d, Wrap3d};
use std::collections::{hash_map::Entry, HashMap};
use std::sync::Weak;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GeometryKey(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
);
impl GeometryKey {
    pub fn of(mesh: &Mesh3d) -> Self {
        Self(
            mesh.joints().map_or(0, |(b, _)| b.as_ptr() as usize),
            mesh.positions().as_ptr() as usize,
            mesh.indices().as_ptr() as usize,
            mesh.uvs().map_or(0, |p| p.as_ptr() as usize),
            mesh.normals().map_or(0, |p| p.as_ptr() as usize),
            mesh.occlusion().map_or(0, |p| p.as_ptr() as usize),
            mesh.colors().map_or(0, |p| p.as_ptr() as usize),
            mesh.radiance().map_or(0, |p| p.as_ptr() as usize),
            mesh.radiance_views()
                .map_or(0, |v| v.samples().as_ptr() as usize),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MaterialKey(usize, [Wrap3d; 2], bool, bool, usize);

impl MaterialKey {
    pub fn casts_shadow(self) -> bool {
        self.3
    }
    pub fn of(texture: Option<&Texture3d>, normal: Option<&Texture3d>) -> Self {
        let bump = normal.map_or(0, |n| n.allocation_id());
        texture.map_or(Self(0, [Wrap3d::Clamp; 2], false, true, bump), |t| {
            Self(
                t.allocation_id(),
                t.wrap,
                t.nearest,
                !t.unlit && t.cutoff == 0.,
                bump,
            )
        })
    }
}

struct CachedTexture {
    source: Weak<[u8]>,
    view: wgpu::TextureView,
    used: bool,
}

struct PendingTextureUpload {
    key: (usize, bool),
    texture: wgpu::Texture,
    source: Texture3d,
    mipmapped: bool,
}

pub(crate) struct MaterialResources {
    white_view: wgpu::TextureView,
    flat_normal_view: wgpu::TextureView,
    samplers: HashMap<([Wrap3d; 2], bool), wgpu::Sampler>,
    textures: HashMap<(usize, bool), CachedTexture>,
    pending_uploads: Vec<PendingTextureUpload>,
}

fn upload_1x1(ctx: &GpuContext, label: &str, rgba: [u8; 4]) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    let texture = ctx.device().create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    ctx.queue().write_texture(
        texture.as_image_copy(),
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        size,
    );
    texture.create_view(&Default::default())
}

impl MaterialResources {
    pub fn new(ctx: &GpuContext) -> Self {
        Self {
            white_view: upload_1x1(ctx, "jian-3d-default-white", [255; 4]),
            flat_normal_view: upload_1x1(ctx, "jian-3d-default-normal", [128, 128, 255, 255]),
            samplers: HashMap::new(),
            textures: HashMap::new(),
            pending_uploads: Vec::new(),
        }
    }

    pub fn begin_frame(&mut self) {
        for tex in self.textures.values_mut() {
            tex.used = false;
        }
    }

    pub fn end_frame(&mut self) {
        self.textures
            .retain(|_, tex| tex.used || tex.source.strong_count() > 0);
    }

    /// Upload queued textures after all bind groups have been created so
    /// DX12 permanent sampler-index buffers never interleave with temporary
    /// staging uploads inside the same host `UPLOAD` heap blocks.
    pub fn flush(&mut self, queue: &wgpu::Queue) -> Result<(), RenderError> {
        let mut pending = std::mem::take(&mut self.pending_uploads).into_iter();
        while let Some(item) = pending.next() {
            if let Err(err) = write_texture_mipchain(queue, &item) {
                self.textures.remove(&item.key);
                // Re-queue remaining un-uploaded textures so cached views
                // never stay uninitialized black on a later retry.
                self.pending_uploads.extend(pending);
                return Err(err);
            }
        }
        Ok(())
    }

    /// Flush queued textures in bounded staging batches (used by preload APIs)
    /// so peak host `UPLOAD` working set stays small even for large 3D scenes.
    pub fn flush_batched(&mut self, ctx: &GpuContext) -> Result<(), RenderError> {
        #[cfg(target_arch = "wasm32")]
        {
            self.flush(ctx.queue())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            const MAX_BATCH_BYTES: u64 = 32 * 1024 * 1024;
            let mut pending = std::mem::take(&mut self.pending_uploads).into_iter();
            let Some(first) = pending.next() else {
                return Ok(());
            };
            let mut batch_bytes = 0u64;
            let mut next_item = Some(first);
            while let Some(item) = next_item.take() {
                let [w, h] = item.source.size();
                let mut bytes = u64::from(w) * u64::from(h) * 4;
                if item.mipmapped {
                    bytes = bytes.saturating_add(bytes / 3);
                }
                if batch_bytes > 0 && batch_bytes.saturating_add(bytes) > MAX_BATCH_BYTES {
                    let sub = ctx.queue().submit(std::iter::empty());
                    let _ = ctx.device().poll(wgpu::PollType::Wait {
                        submission_index: Some(sub),
                        timeout: None,
                    });
                    batch_bytes = 0;
                }
                if let Err(err) = write_texture_mipchain(ctx.queue(), &item) {
                    self.textures.remove(&item.key);
                    self.pending_uploads.extend(pending);
                    return Err(err);
                }
                batch_bytes = batch_bytes.saturating_add(bytes);
                next_item = pending.next();
            }
            if batch_bytes > 0 {
                let sub = ctx.queue().submit(std::iter::empty());
                let _ = ctx.device().poll(wgpu::PollType::Wait {
                    submission_index: Some(sub),
                    timeout: None,
                });
            }
            Ok(())
        }
    }

    fn texture_view(
        &mut self,
        ctx: &GpuContext,
        source: Option<&Texture3d>,
        is_normal: bool,
    ) -> Result<wgpu::TextureView, RenderError> {
        let Some(tex) = source else {
            return Ok(if is_normal {
                self.flat_normal_view.clone()
            } else {
                self.white_view.clone()
            });
        };
        let [width, height] = tex.size();
        let mipmapped =
            tex.cutoff > 0. && !tex.nearest && width.is_power_of_two() && height.is_power_of_two();
        let key = (tex.allocation_id(), mipmapped);
        match self.textures.entry(key) {
            Entry::Occupied(mut entry) => {
                let cached = entry.get_mut();
                cached.used = true;
                Ok(cached.view.clone())
            }
            Entry::Vacant(entry) => {
                let device = ctx.device();
                if width.max(height) > device.limits().max_texture_dimension_2d {
                    return Err(RenderError::ImageDecode(
                        "3D texture exceeds device limit".into(),
                    ));
                }
                let size = wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                };
                let levels = if mipmapped {
                    width.min(height).ilog2() + 1
                } else {
                    1
                };
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("jian-3d-albedo"),
                    size,
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                entry.insert(CachedTexture {
                    source: tex.source_handle(),
                    view: view.clone(),
                    used: true,
                });
                self.pending_uploads.push(PendingTextureUpload {
                    key,
                    texture,
                    source: tex.clone(),
                    mipmapped,
                });
                Ok(view)
            }
        }
    }

    fn sampler(
        &mut self,
        device: &wgpu::Device,
        wrap: [Wrap3d; 2],
        nearest: bool,
    ) -> &wgpu::Sampler {
        self.samplers.entry((wrap, nearest)).or_insert_with(|| {
            let modes = wrap.map(|mode| match mode {
                Wrap3d::Clamp => wgpu::AddressMode::ClampToEdge,
                Wrap3d::Repeat => wgpu::AddressMode::Repeat,
                Wrap3d::Mirror => wgpu::AddressMode::MirrorRepeat,
            });
            let filter = if nearest {
                wgpu::FilterMode::Nearest
            } else {
                wgpu::FilterMode::Linear
            };
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: modes[0],
                address_mode_v: modes[1],
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        })
    }
}

pub(crate) struct Material {
    source: Option<Weak<[u8]>>,
    normal: Option<Weak<[u8]>>,
    pub group: wgpu::BindGroup,
    pub used: bool,
}

fn write_texture_mipchain(
    queue: &wgpu::Queue,
    item: &PendingTextureUpload,
) -> Result<(), RenderError> {
    let [width, height] = item.source.size();
    let levels = if item.mipmapped {
        width.min(height).ilog2() + 1
    } else {
        1
    };
    let storage = item
        .source
        .upload_pixels()
        .map_err(RenderError::ImageDecode)?;
    let mut data = std::borrow::Cow::Borrowed(storage.as_ref());
    for level in 0..levels {
        let (w, h) = (width >> level, height >> level);
        let mut copy = item.texture.as_image_copy();
        copy.mip_level = level;
        queue.write_texture(
            copy,
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < levels {
            data = std::borrow::Cow::Owned(half_rgba(&data, w, h));
        }
    }
    Ok(())
}

// Box-filter the area covered by a repeated cutout. The mip chain is
// generated once per cached mask, not once per object or animation frame.
fn half_rgba(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut dst = Vec::with_capacity((w / 2 * (h / 2) * 4) as usize);
    for y in (0..h as usize).step_by(2) {
        for x in (0..w as usize).step_by(2) {
            let a = (y * w as usize + x) * 4;
            let b = a + w as usize * 4;
            for c in 0..4 {
                let sum = src[a + c] as u16
                    + src[a + 4 + c] as u16
                    + src[b + c] as u16
                    + src[b + 4 + c] as u16;
                dst.push(((sum + 2) / 4) as u8);
            }
        }
    }
    dst
}

impl Material {
    pub fn still_referenced(&self) -> bool {
        (self.source.is_some() || self.normal.is_some())
            && self
                .source
                .iter()
                .chain(self.normal.iter())
                .all(|w| w.strong_count() > 0)
    }
    pub fn new(
        ctx: &GpuContext,
        mat_layout: &wgpu::BindGroupLayout,
        resources: &mut MaterialResources,
        source: Option<&Texture3d>,
        normal: Option<&Texture3d>,
    ) -> Result<Self, RenderError> {
        let view = resources.texture_view(ctx, source, false)?;
        let normal_view = resources.texture_view(ctx, normal, true)?;
        let wrap = source.map_or([Wrap3d::Clamp; 2], |t| t.wrap);
        let nearest = source.is_some_and(|t| t.nearest);
        let sampler = resources.sampler(ctx.device(), wrap, nearest);

        let group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-3d-material"),
            layout: mat_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
            ],
        });
        Ok(Self {
            source: source.map(Texture3d::source_handle),
            normal: normal.map(Texture3d::source_handle),
            group,
            used: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn cutout_preserves_covered_area_at_distance() {
        let mut data = [255; 8 * 4 * 4];
        for px in data.as_chunks_mut::<8>().0 {
            px[3] = 0;
        }
        let half = super::half_rgba(&data, 8, 4);
        let quarter = super::half_rgba(&half, 4, 2);
        assert_eq!(quarter, [255, 255, 255, 128].repeat(2));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn flush_error_removes_failed_texture_and_requeues_remaining_uploads() {
        static FAIL_DECODE: AtomicBool = AtomicBool::new(false);
        fn flaky_decode(_: &[u8]) -> Result<Texture3d, String> {
            if FAIL_DECODE.load(Ordering::SeqCst) {
                return Err("injected decode failure".into());
            }
            Texture3d::from_rgba8(2, 2, vec![255; 2 * 2 * 4]).map_err(str::to_owned)
        }

        let Ok(ctx) = GpuContext::new_headless(jian_gpu::GpuConfig::default()) else {
            return;
        };
        FAIL_DECODE.store(false, Ordering::SeqCst);
        let bad = Texture3d::streamed(vec![1, 2, 3], flaky_decode).expect("valid streamed tex");
        let good = Texture3d::from_rgba8(2, 2, vec![128; 2 * 2 * 4]).expect("valid rgba tex");

        let mut resources = MaterialResources::new(&ctx);
        let _ = resources.texture_view(&ctx, Some(&bad), false).unwrap();
        let _ = resources.texture_view(&ctx, Some(&good), false).unwrap();
        assert_eq!(resources.pending_uploads.len(), 2);

        // Fail the first upload and verify the failed texture is evicted while
        // the trailing valid texture stays queued for a subsequent flush.
        FAIL_DECODE.store(true, Ordering::SeqCst);
        let err = resources.flush(ctx.queue());
        FAIL_DECODE.store(false, Ordering::SeqCst);
        assert!(err.is_err());
        assert!(!resources
            .textures
            .contains_key(&(bad.allocation_id(), false)));
        assert!(resources
            .textures
            .contains_key(&(good.allocation_id(), false)));
        assert_eq!(resources.pending_uploads.len(), 1);
        assert_eq!(
            resources.pending_uploads[0].key,
            (good.allocation_id(), false)
        );

        resources
            .flush(ctx.queue())
            .expect("remaining texture flushes cleanly");
        assert!(resources.pending_uploads.is_empty());
    }
}
