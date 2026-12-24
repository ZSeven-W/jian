//! Geometry and material lifetimes are independent. One atlas may be shared
//! by many meshes and by every pose of an animated mesh.
use crate::RenderError;
use jian_gpu::{wgpu, GpuContext};
use jian_widgets::scene3d::{Mesh3d, Texture3d, Wrap3d};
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

pub(crate) struct Material {
    source: Option<Weak<[u8]>>,
    normal: Option<Weak<[u8]>>,
    streamed: bool,
    pub group: wgpu::BindGroup,
    pub used: bool,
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
        self.streamed
            && self
                .source
                .iter()
                .chain(self.normal.iter())
                .all(|w| w.strong_count() > 0)
    }
    pub fn new(
        ctx: &GpuContext,
        pipeline: &wgpu::RenderPipeline,
        source: Option<&Texture3d>,
        normal: Option<&Texture3d>,
    ) -> Result<Self, RenderError> {
        let device = ctx.device();
        let upload = |source: Option<&Texture3d>,
                      fallback: &[u8]|
         -> Result<wgpu::TextureView, RenderError> {
            let [width, height] = source.map_or([1, 1], Texture3d::size);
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
            let levels = if source.is_some_and(|t| t.cutoff > 0. && !t.nearest)
                && width.is_power_of_two()
                && height.is_power_of_two()
            {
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
            let storage = source
                .map(Texture3d::upload_pixels)
                .transpose()
                .map_err(RenderError::ImageDecode)?;
            let mut data = std::borrow::Cow::Borrowed(storage.as_deref().unwrap_or(fallback));
            for level in 0..levels {
                let (w, h) = (width >> level, height >> level);
                let mut copy = texture.as_image_copy();
                copy.mip_level = level;
                ctx.queue().write_texture(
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
                        ..size
                    },
                );
                if level + 1 < levels {
                    data = std::borrow::Cow::Owned(half_rgba(&data, w, h));
                }
            }
            Ok(texture.create_view(&Default::default()))
        };
        let view = upload(source, &[255; 4])?;
        let normal_view = upload(normal, &[128, 128, 255, 255])?;
        let modes = source
            .map_or([Wrap3d::Clamp; 2], |t| t.wrap)
            .map(|mode| match mode {
                Wrap3d::Clamp => wgpu::AddressMode::ClampToEdge,
                Wrap3d::Repeat => wgpu::AddressMode::Repeat,
                Wrap3d::Mirror => wgpu::AddressMode::MirrorRepeat,
            });
        let filter = if source.is_some_and(|t| t.nearest) {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: modes[0],
            address_mode_v: modes[1],
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("jian-3d-material"),
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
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
            streamed: source.is_some_and(Texture3d::is_streamed)
                || normal.is_some_and(Texture3d::is_streamed),
            group,
            used: true,
        })
    }
}

#[cfg(test)]
mod tests {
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
}
