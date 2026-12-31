//! Some software Vulkan drivers defer code generation to the first draw.
//! Exercise both the retained layer and the surface format on private,
//! tiny attachments. Only pipelines survive this optional startup step.
use super::{wgpu, GpuContext, GpuRenderer, OffscreenTarget, RenderError};
use crate::{
    AtlasSpritePrimitive, AtlasUpload, Color4, JianTextEngine, PainterSceneAdapter, RectF,
    SpriteFormat,
};
use jian_widgets::{Color, Painter, Rect};
use std::sync::Arc;

impl GpuRenderer {
    pub(super) fn prime_layer_draw(
        &mut self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<(), RenderError> {
        // Keep warmup keys, upload storage and retained textures completely
        // separate from the application's atlas and layer cache.
        let mut scratch = GpuRenderer::new(ctx);
        std::mem::swap(&mut scratch.pipelines, &mut self.pipelines);
        let result = scratch.draw_sample_layer(ctx, format, samples);
        std::mem::swap(&mut scratch.pipelines, &mut self.pipelines);
        result
    }

    fn draw_sample_layer(
        &mut self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<(), RenderError> {
        const EDGE: u32 = 16;
        let aux = OffscreenTarget::with_sample_count(ctx, EDGE, EDGE, samples)?;
        let target = |sample_count| {
            ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("jian-warmup-ui"),
                size: wgpu::Extent3d {
                    width: EDGE,
                    height: EDGE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let color = target(1);
        let view = color.create_view(&Default::default());
        let msaa = (samples > 1).then(|| target(samples).create_view(&Default::default()));
        let mut paint = PainterSceneAdapter::with_shared_text_engine(
            EDGE,
            EDGE,
            1.,
            Arc::new(JianTextEngine::bundled_only()),
        );
        let paint_content = |paint: &mut PainterSceneAdapter, x: f32| {
            paint.fill_round_rect(Rect::xywh(x, 0., 8., 8.), 2., Color::BLACK);
            paint.push_sprite(AtlasSpritePrimitive {
                key: 1,
                rect: RectF::new(x + 2., 2., 2., 2.),
                color: Color4::WHITE,
                format: SpriteFormat::AlphaR8,
                upload: Some(AtlasUpload {
                    width: 2,
                    height: 2,
                    pixels: Arc::new(vec![32, 64, 128, 255]),
                }),
            });
        };
        paint_content(&mut paint, 0.);
        let bounds = Rect::xywh(8., 0., 8., 8.);
        if paint.begin_cached_layer(1, bounds) {
            paint_content(&mut paint, 8.);
            paint.end_cached_layer();
            paint.draw_cached_layer(1, bounds);
        }
        self.render_to_views(
            ctx,
            &color,
            &view,
            msaa.as_ref().unwrap_or(&view),
            msaa.as_ref().map(|_| &view),
            aux.depth_stencil_view(),
            (EDGE, EDGE),
            format,
            samples,
            paint.scene(),
        )
    }
}

#[cfg(test)]
#[test]
fn priming_layers_never_populates_the_application_cache() {
    let ctx = GpuContext::new_headless(jian_gpu::GpuConfig::headless()).unwrap();
    let mut renderer = GpuRenderer::new(&ctx);
    let format = wgpu::TextureFormat::Bgra8Unorm;
    let samples =
        jian_gpu::select_sample_count(ctx.adapter(), format, ctx.capabilities().msaa_sample_count);
    renderer.prime_layer_draw(&ctx, format, samples).unwrap();
    assert!(renderer.pipelines.contains_key(&(format, samples)));
    assert!(renderer.cached_layer_keys().is_empty());
    assert!(renderer
        .glyph_atlas_mut()
        .get(SpriteFormat::AlphaR8, 1)
        .is_none());
    assert!(ctx.last_error().is_none());
}
