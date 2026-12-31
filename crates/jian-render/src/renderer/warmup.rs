//! Composite retained UI layers with a small single-sample pass on CPU
//! Vulkan. The source texture already contains premultiplied, antialiased
//! pixels. No stencil, filtering, color correction or shape shaders are
//! needed for unmodified, pixel-aligned, one-to-one placements.
use super::{
    wgpu, GpuContext, GpuRenderer, OffscreenTarget, RectF, RenderError, RenderScene, SceneOp,
};
use crate::cached_layers::parse_cached_layer_image_key;
use crate::types::ImageFitMode;

pub(super) struct Blitter {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
}

type Placement = (u64, RectF);

impl Blitter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("jian-layer-blit"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var source: texture_2d<f32>;
struct Vertex { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex fn vertex(@builtin(vertex_index) i: u32) -> Vertex {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Vertex(vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), uv);
}
@fragment fn fragment(v: Vertex) -> @location(0) vec4f {
    return textureLoad(source, vec2i(v.uv * vec2f(textureDimensions(source))), 0);
}
"#
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("jian-layer-blit"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(jian_gpu::PREMULTIPLIED_SRGB_BLEND),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { format, pipeline }
    }

    fn draw(
        &self,
        ctx: &GpuContext,
        target: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
        layers: &[(&wgpu::TextureView, RectF)],
    ) {
        let device = ctx.device();
        let layout = self.pipeline.get_bind_group_layout(0);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("jian-layer-composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            for (image, rect) in layers {
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("jian-layer-source"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(image),
                    }],
                });
                pass.set_bind_group(0, &bind, &[]);
                pass.set_viewport(rect.x, rect.y, rect.w, rect.h, 0., 1.);
                pass.draw(0..3, 0..1);
            }
        }
        ctx.queue().submit([encoder.finish()]);
    }
}

// Move cached images to a final pass only when no subsequent ordinary
// primitive can cover those pixels. Retain the relative order of the images.
fn split(scene: &RenderScene, size: (u32, u32)) -> Option<(RenderScene, Vec<Placement>)> {
    if !scene
        .ops
        .iter()
        .any(|op| matches!(op, SceneOp::ImageQuad(_)))
    {
        return None;
    }
    let mut base = RenderScene::new(scene.clear_color);
    let mut layers = Vec::<Placement>::new();
    for op in &scene.ops {
        let r = match op {
            SceneOp::RenderLayer(_) => continue,
            SceneOp::ImageQuad(img) => {
                let key = parse_cached_layer_image_key(&img.cache_key)?;
                let r = img.rect;
                if layers.len() >= 16
                    || !r
                        .to_array()
                        .iter()
                        .all(|n| n.is_finite() && n.fract() == 0.)
                    || r.x < 0.
                    || r.y < 0.
                    || r.w <= 0.
                    || r.h <= 0.
                    || r.x + r.w > size.0 as f32
                    || r.y + r.h > size.1 as f32
                    || img.frame.is_some()
                    || img.encoded_bytes.is_some()
                    || img.uv_transform.is_some()
                    || img.adjustments != Default::default()
                    || img.opacity != 1.
                    || !img.radii.is_zero()
                    || img.mode != ImageFitMode::Stretch
                {
                    return None;
                }
                layers.push((key, r));
                continue;
            }
            SceneOp::SdfQuad(q) => {
                let pad = q.stroke_width * 0.5 + 1.;
                RectF::new(
                    q.rect.x - pad,
                    q.rect.y - pad,
                    q.rect.w + pad * 2.,
                    q.rect.h + pad * 2.,
                )
            }
            SceneOp::AtlasSprite(s) => s.rect,
            _ => return None,
        };
        if layers.iter().any(|(_, b)| {
            let overlap = r.intersect(*b);
            overlap.w > 0. && overlap.h > 0.
        }) {
            return None;
        }
        base.push(op.clone());
    }
    Some((base, layers))
}

impl GpuRenderer {
    pub(crate) fn upload_layer(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: &RenderScene,
    ) -> bool {
        self.software.queue_upload(
            ctx,
            target.color_texture(),
            (target.width(), target.height()),
            target.format().to_wgpu(),
            scene,
        )
    }

    pub(super) fn compose_layers(
        &mut self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        target: &wgpu::TextureView,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        scene: &RenderScene,
    ) -> Result<bool, RenderError> {
        let Some((base, placements)) = split(scene, size) else {
            return Ok(false);
        };
        if !matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
        ) || !texture.usage().contains(wgpu::TextureUsages::COPY_DST)
        {
            return Ok(false);
        }
        self.render_pending_layers(ctx, scene, true)?;
        if self.blitter.as_ref().is_none_or(|b| b.format != format) {
            self.blitter = Some(Blitter::new(ctx.device(), format));
        }
        let mut images = Vec::with_capacity(placements.len());
        for (key, r) in placements {
            let Some(view) = self.cached_layers.layer_view(key, (r.w as u32, r.h as u32)) else {
                return Ok(false);
            };
            images.push((view, r));
        }
        if !self
            .software
            .queue_upload(ctx, texture, size, format, &base)
        {
            return Ok(false);
        }
        self.blitter
            .as_ref()
            .unwrap()
            .draw(ctx, target, wgpu::LoadOp::Load, &images);
        Ok(true)
    }

    pub(super) fn prime_layer_draw(&mut self, ctx: &GpuContext, format: wgpu::TextureFormat) {
        let device = ctx.device();
        let pipeline = Blitter::new(device, format);
        let make = |format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("jian-prime-layer"),
                    size: wgpu::Extent3d {
                        width: 16,
                        height: 16,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let target = make(format, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let image = make(
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        pipeline.draw(
            ctx,
            &target,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            &[(&image, RectF::new(0., 0., 16., 16.))],
        );
        self.blitter = Some(pipeline);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PainterSceneAdapter, SpriteFormat};
    use jian_gpu::GpuConfig;
    use jian_widgets::{Color, Painter, Rect};

    #[test]
    fn cached_overlay_matches_normal_rendering_and_rejects_occlusion() {
        let ctx = GpuContext::new_headless(GpuConfig::headless()).unwrap();
        let mut renderer = GpuRenderer::new(&ctx);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        renderer.prime_layer_draw(&ctx, format);
        assert!(renderer.cached_layer_keys().is_empty());
        assert!(renderer
            .glyph_atlas_mut()
            .get(SpriteFormat::AlphaR8, 1)
            .is_none());
        let target = OffscreenTarget::with_sample_count(&ctx, 64, 48, 1).unwrap();
        let mut painter = PainterSceneAdapter::new(64, 48, 1.);
        painter.fill_rect(Rect::xywh(0., 0., 64., 48.), Color::WHITE);
        let bounds = Rect::xywh(5., 7., 24., 16.);
        assert!(painter.begin_cached_layer(23, bounds));
        painter.fill_round_rect(bounds, 3., Color::rgba_u8(33, 50, 91, 0.7));
        painter.end_cached_layer();
        assert!(painter.draw_cached_layer(23, bounds));
        painter.fill_rect(Rect::xywh(38., 22., 14., 14.), Color::BLACK);
        let mut scene = painter.take_scene();
        let mut reference = GpuRenderer::new(&ctx);
        let expected = reference
            .capture_offscreen(&ctx, &target, &scene)
            .unwrap()
            .to_vec();
        let mut direct = PainterSceneAdapter::new(64, 48, 1.);
        direct.fill_rect(Rect::xywh(0., 0., 64., 48.), Color::WHITE);
        direct.fill_round_rect(bounds, 3., Color::rgba_u8(33, 50, 91, 0.7));
        direct.fill_rect(Rect::xywh(38., 22., 14., 14.), Color::BLACK);
        let uncached = reference
            .capture_offscreen(&ctx, &target, direct.scene())
            .unwrap()
            .to_vec();
        assert!(expected
            .iter()
            .zip(&uncached)
            .all(|(&x, &y)| x.abs_diff(y) <= 2));
        for _ in 0..2 {
            assert!(renderer
                .compose_layers(
                    &ctx,
                    target.color_texture(),
                    target.color_view(),
                    (64, 48),
                    format,
                    &scene
                )
                .unwrap());
            let actual = target.readback_rgba8(&ctx).unwrap();
            assert_eq!(ctx.last_error(), None);
            assert!(actual
                .iter()
                .zip(&expected)
                .all(|(&x, &y)| x.abs_diff(y) <= 2));
            scene
                .ops
                .retain(|op| !matches!(op, SceneOp::RenderLayer(_)));
        }
        let mut overlap = scene.clone();
        let Some(SceneOp::SdfQuad(q)) = overlap.ops.last_mut() else {
            panic!()
        };
        q.rect.x = 11.;
        assert!(split(&overlap, (64, 48)).is_none());
        assert!(ctx.last_error().is_none());
    }
}
