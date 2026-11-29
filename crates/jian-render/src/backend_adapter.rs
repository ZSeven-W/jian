//! `GpuRenderBackend` — implements [`jian_core::render::RenderBackend`] on top
//! of [`jian_gpu::GpuContext`] and [`crate::GpuRenderer`] so `.op` / `.op.pack`
//! DSL scenes run directly on `wgpu`.

use std::sync::Arc;

use jian_core::geometry::{Affine2, Rect, Size};
use jian_core::render::{
    DecodeError, DrawOp, RenderBackend, RichTextPlan, ShadowSpec, TextRun, TextSpan,
};
#[cfg(not(target_arch = "wasm32"))]
use jian_gpu::GpuConfig;
use jian_gpu::{GpuContext, OffscreenTarget};

pub(crate) use crate::command_recorder::{
    append_draw_op_to_scene, classify_shader_source, push_layer_with_effect, PendingLayerEffect,
};
use crate::error::RenderError;
use crate::renderer::GpuRenderer;
use crate::scene::RenderScene;
use crate::text_engine::JianTextEngine;
use crate::text_fallback::TextRasterizer;
use crate::types::{Affine2D, BlendMode, ClipShape, Color4, RectF};

/// Offscreen GPU surface returned by [`GpuRenderBackend::new_surface`].
pub struct GpuSurface {
    target: OffscreenTarget,
    last_rgba8: Vec<u8>,
}

impl GpuSurface {
    pub fn width(&self) -> u32 {
        self.target.width()
    }

    pub fn height(&self) -> u32 {
        self.target.height()
    }

    pub fn target(&self) -> &OffscreenTarget {
        &self.target
    }

    /// Tightly-packed RGBA8 pixels read back after the last `end_frame` call.
    pub fn pixels_rgba8(&self) -> &[u8] {
        &self.last_rgba8
    }

    /// Sample a single pixel `(x, y)` from the last rendered frame.
    pub fn sample_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        OffscreenTarget::sample_pixel(&self.last_rgba8, self.width(), x, y)
    }
}

/// Pure-Rust `wgpu` implementation of [`jian_core::render::RenderBackend`].
pub struct GpuRenderBackend {
    ctx: GpuContext,
    renderer: GpuRenderer,
    scene: RenderScene,
    pending_effect: Option<PendingLayerEffect>,
    text_engine: Arc<JianTextEngine>,
    custom_rasterizer: Option<Box<dyn TextRasterizer>>,
    last_error: Option<RenderError>,
}

impl GpuRenderBackend {
    /// Initialize a headless `GpuRenderBackend` with default [`GpuConfig::headless`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_headless() -> Result<Self, RenderError> {
        let ctx = GpuContext::new_headless(GpuConfig::headless())?;
        Ok(Self::from_context(ctx))
    }

    /// Construct a `GpuRenderBackend` around an existing [`GpuContext`].
    pub fn from_context(ctx: GpuContext) -> Self {
        let renderer = GpuRenderer::new(&ctx);
        Self {
            ctx,
            renderer,
            scene: RenderScene::default(),
            pending_effect: None,
            text_engine: Arc::new(JianTextEngine::new()),
            custom_rasterizer: None,
            last_error: None,
        }
    }

    pub fn with_text_engine(mut self, engine: Arc<JianTextEngine>) -> Self {
        self.text_engine = engine;
        self
    }

    pub fn with_text_rasterizer(mut self, rasterizer: Box<dyn TextRasterizer>) -> Self {
        self.custom_rasterizer = Some(rasterizer);
        self
    }

    pub fn text_engine(&self) -> &Arc<JianTextEngine> {
        &self.text_engine
    }

    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    pub fn renderer(&self) -> &GpuRenderer {
        &self.renderer
    }

    pub fn last_error(&self) -> Option<&RenderError> {
        self.last_error.as_ref()
    }

    fn emit_text_run(&mut self, run: &TextRun) {
        let origin = [run.origin.x, run.origin.y];
        let sprites = if let Some(custom) = &self.custom_rasterizer {
            let color = Color4::from_jian_color(run.color);
            custom.rasterize_line(
                &run.content,
                &run.font_family,
                run.font_size,
                run.font_weight,
                false,
                color,
                origin,
            )
        } else {
            self.text_engine.rasterize_text_run(run, origin, false)
        };
        for sprite in sprites {
            self.scene.push_sprite(sprite);
        }
    }
}

impl RenderBackend for GpuRenderBackend {
    type Surface = GpuSurface;

    fn new_surface(&mut self, size: Size) -> Self::Surface {
        let w = size.width.round().max(1.0) as u32;
        let h = size.height.round().max(1.0) as u32;
        let target = OffscreenTarget::new(&self.ctx, w, h)
            .expect("failed to allocate GpuSurface offscreen target");
        GpuSurface {
            target,
            last_rgba8: vec![0u8; (w * h * 4) as usize],
        }
    }

    fn begin_frame(&mut self, _surface: &mut Self::Surface, clear: u32) {
        self.scene.clear(Color4::from_argb_u32(clear));
        self.pending_effect = None;
        self.last_error = None;
    }

    fn end_frame(&mut self, surface: &mut Self::Surface) {
        match self
            .renderer
            .render_to_offscreen(&self.ctx, &surface.target, &self.scene)
        {
            Ok(()) => match surface.target.readback_rgba8(&self.ctx) {
                Ok(pixels) => surface.last_rgba8 = pixels,
                Err(e) => self.last_error = Some(RenderError::Gpu(e)),
            },
            Err(e) => self.last_error = Some(e),
        }
    }

    fn push_clip(&mut self, rect: Rect) {
        self.scene.save();
        self.scene
            .push_clip(ClipShape::Rect(RectF::from_jian(rect)));
    }

    fn push_transform(&mut self, m: &Affine2) {
        self.scene.save();
        self.scene.concat_transform(Affine2D::from_jian(m));
    }

    fn pop(&mut self) {
        self.scene.restore();
    }

    fn push_layer(&mut self, bounds: Rect) {
        push_layer_with_effect(&mut self.scene, bounds, self.pending_effect.take());
    }

    fn pop_layer(&mut self) {
        self.scene.pop_layer();
    }

    fn push_opacity(&mut self, alpha: f32) {
        self.scene
            .push_composite_layer(None, alpha.clamp(0.0, 1.0), BlendMode::Normal);
    }

    fn apply_blur(&mut self, sigma: f32) {
        self.pending_effect = Some(PendingLayerEffect::Blur(sigma));
    }

    fn apply_shadow(&mut self, shadow: &ShadowSpec) {
        self.pending_effect = Some(PendingLayerEffect::Shadow(shadow.clone()));
    }

    fn draw(&mut self, op: &DrawOp) {
        if let DrawOp::Text(run) = op {
            self.emit_text_run(run);
            return;
        }
        append_draw_op_to_scene(&mut self.scene, &self.text_engine, op);
    }

    fn draw_text_runs(&mut self, run: &TextRun, spans: &[TextSpan]) {
        if self.custom_rasterizer.is_some() {
            self.emit_text_run(run);
            return;
        }
        let origin = [run.origin.x, run.origin.y];
        let sprites = self.text_engine.rasterize_text_spans(run, spans, origin);
        for sprite in sprites {
            self.scene.push_sprite(sprite);
        }
    }

    fn draw_text_plan(&mut self, run: &TextRun, plan: &RichTextPlan) {
        self.draw_text_runs(run, &plan.spans);
    }

    fn register_image(&mut self, url_key: &str, bytes: &[u8]) -> Result<(), DecodeError> {
        jian_core::render::probe_image_bounds(bytes)?;
        self.renderer
            .image_cache_mut()
            .register_encoded(url_key.to_string(), Arc::new(bytes.to_vec()))
            .map_err(|e| DecodeError(e.to_string()))
    }

    fn release_image(&mut self, url_key: &str) {
        self.renderer.image_cache_mut().release(url_key);
    }
}
