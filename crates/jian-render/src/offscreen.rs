//! Public offscreen RGBA8 rasterization helper API (`jian_render::offscreen`).
//!
//! Designed as the clean plug-in target for `op-render-export`'s
//! `OffscreenSceneRasterizer` and `pdf_krilla::LocalRasterCallback` (Wave 3b),
//! backed by `jian_gpu::OffscreenTarget` (`4x MSAA`, non-linear `Rgba8Unorm`).

use std::sync::Arc;

use jian_core::render::DrawOp;
#[cfg(not(target_arch = "wasm32"))]
use jian_gpu::GpuConfig;
use jian_gpu::{validate_dimensions, GpuContext, GpuError, OffscreenTarget};
use thiserror::Error;

use crate::error::RenderError;
use crate::painter_adapter::PainterSceneAdapter;
use crate::renderer::GpuRenderer;
use crate::scene::RenderScene;
use crate::text_engine::JianTextEngine;
use crate::types::{Affine2D, Color4};

/// Structured errors returned by [`OffscreenRenderer`] and offscreen helpers.
#[derive(Debug, Error)]
pub enum OffscreenRenderError {
    #[error("invalid offscreen export dimensions {width}x{height} (dpr={dpr})")]
    InvalidDimensions { width: u32, height: u32, dpr: f32 },

    #[error("GPU offscreen error: {0}")]
    Gpu(#[from] GpuError),

    #[error("scene render error: {0}")]
    Render(#[from] RenderError),
}

/// Configuration for one offscreen RGBA8 rasterization pass.
#[derive(Debug, Clone, Copy)]
pub struct OffscreenConfig {
    /// Logical width in design pixels.
    pub width: u32,
    /// Logical height in design pixels.
    pub height: u32,
    /// Device pixel ratio (`1.0` for `@1x`, `2.0` for `@2x` / `300 DPI` PDF local raster).
    pub dpr: f32,
    /// Background clear color (straight sRGB RGBA).
    pub clear_color: Color4,
    /// Desired MSAA sample count (default: `4`).
    pub sample_count: u32,
}

impl OffscreenConfig {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            dpr: 1.0,
            clear_color: Color4::TRANSPARENT,
            sample_count: 4,
        }
    }

    pub fn with_dpr(mut self, dpr: f32) -> Self {
        self.dpr = dpr;
        self
    }

    pub fn with_clear_color(mut self, color: Color4) -> Self {
        self.clear_color = color;
        self
    }

    pub fn with_sample_count(mut self, sample_count: u32) -> Self {
        self.sample_count = sample_count;
        self
    }

    /// Physical pixel dimensions `(width * dpr, height * dpr)`.
    pub fn physical_size(&self) -> Result<(u32, u32), OffscreenRenderError> {
        if self.width == 0 || self.height == 0 || !self.dpr.is_finite() || self.dpr <= 0.0 {
            return Err(OffscreenRenderError::InvalidDimensions {
                width: self.width,
                height: self.height,
                dpr: self.dpr,
            });
        }
        let pw = (f64::from(self.width) * f64::from(self.dpr)).round() as u32;
        let ph = (f64::from(self.height) * f64::from(self.dpr)).round() as u32;
        validate_dimensions(pw, ph)?;
        Ok((pw, ph))
    }
}

/// Tightly-packed premultiplied sRGB RGBA8 frame read back from the GPU.
#[derive(Debug, Clone)]
pub struct OffscreenFrame {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

impl OffscreenFrame {
    /// Sample pixel `(x, y)` as `[r, g, b, a]`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        OffscreenTarget::sample_pixel(&self.rgba8, self.width, x, y)
    }
}

/// Reusable headless `wgpu` offscreen renderer (shares GPU device, pipelines,
/// text engine, glyph atlas, and cached target across repeated export calls).
pub struct OffscreenRenderer {
    ctx: GpuContext,
    renderer: GpuRenderer,
    text_engine: Arc<JianTextEngine>,
    cached_target: Option<OffscreenTarget>,
}

impl OffscreenRenderer {
    /// Initialize a headless `OffscreenRenderer` using [`GpuConfig::headless`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_headless() -> Result<Self, OffscreenRenderError> {
        let ctx = GpuContext::new_headless(GpuConfig::headless())?;
        Ok(Self::from_context(ctx))
    }

    /// Build an `OffscreenRenderer` around an existing [`GpuContext`].
    pub fn from_context(ctx: GpuContext) -> Self {
        let renderer = GpuRenderer::new(&ctx);
        Self {
            ctx,
            renderer,
            text_engine: Arc::new(JianTextEngine::new()),
            cached_target: None,
        }
    }

    pub fn with_text_engine(mut self, engine: Arc<JianTextEngine>) -> Self {
        self.text_engine = engine;
        self
    }

    /// Synchronize the adapter with this device before recording retained layers.
    pub fn prepare_layers(&self, adapter: &mut PainterSceneAdapter) {
        adapter.set_resident_cached_layers(self.renderer.cached_layer_keys());
        adapter.set_max_cached_layer_edge_px(self.renderer.max_cached_layer_edge_px(&self.ctx));
    }

    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    pub fn text_engine(&self) -> &Arc<JianTextEngine> {
        &self.text_engine
    }

    /// Return the active `1px` analytical AA Fringe policy for vector paths.
    pub fn aa_fringe_policy(&self) -> crate::AaFringePolicy {
        self.renderer.aa_fringe_policy()
    }

    /// Override the `1px` analytical AA Fringe policy (default: `AutoWhenNoMsaa`).
    pub fn set_aa_fringe_policy(&mut self, policy: crate::AaFringePolicy) {
        self.renderer.set_aa_fringe_policy(policy);
    }

    /// Render a [`RenderScene`] offscreen and read back tightly-packed RGBA8 pixels.
    pub fn render_scene(
        &mut self,
        config: &OffscreenConfig,
        scene: &RenderScene,
    ) -> Result<OffscreenFrame, OffscreenRenderError> {
        let (pw, ph) = config.physical_size()?;
        let effective_samples = if config.sample_count <= 1 {
            1
        } else {
            self.ctx
                .capabilities()
                .msaa_sample_count
                .min(config.sample_count)
        };

        let needs_new_target = self.cached_target.as_ref().is_none_or(|t| {
            t.width() != pw
                || t.height() != ph
                || t.sample_count() != effective_samples
                || t.device_epoch() != self.ctx.device_epoch()
        });
        if needs_new_target {
            self.cached_target = Some(OffscreenTarget::with_sample_count(
                &self.ctx,
                pw,
                ph,
                effective_samples,
            )?);
        }

        let target = self.cached_target.as_ref().expect("target ensured");
        let pixels = if (config.dpr - 1.0).abs() > 1e-4 {
            let mut scaled = RenderScene::new(scene.clear_color);
            scaled.save();
            scaled.concat_transform(Affine2D::scale(config.dpr, config.dpr));
            scaled.ops.extend(scene.ops.iter().cloned());
            scaled.restore();
            self.renderer
                .capture_offscreen(&self.ctx, target, &scaled)?
        } else {
            self.renderer.capture_offscreen(&self.ctx, target, scene)?
        };
        let rgba8 = match pixels {
            jian_gpu::offscreen::CaptureFrame::Owned(bytes) => bytes,
            frame => frame.to_vec(),
        };
        Ok(OffscreenFrame {
            width: pw,
            height: ph,
            rgba8,
        })
    }

    /// Record commands via [`PainterSceneAdapter`] and render offscreen to RGBA8.
    pub fn render_painter<F>(
        &mut self,
        config: &OffscreenConfig,
        paint_fn: F,
    ) -> Result<OffscreenFrame, OffscreenRenderError>
    where
        F: FnOnce(&mut PainterSceneAdapter),
    {
        let mut adapter = PainterSceneAdapter::with_shared_text_engine(
            config.width,
            config.height,
            config.dpr,
            Arc::clone(&self.text_engine),
        );
        adapter.set_clear_color(jian_widgets::Color {
            r: config.clear_color.r,
            g: config.clear_color.g,
            b: config.clear_color.b,
            a: config.clear_color.a,
        });
        jian_widgets::Painter::begin_frame(&mut adapter);
        paint_fn(&mut adapter);
        jian_widgets::Painter::end_frame(&mut adapter);
        let scene = adapter.take_scene();
        self.render_scene(config, &scene)
    }

    /// Render a slice of [`jian_core::render::DrawOp`]s offscreen to RGBA8.
    pub fn render_draw_ops(
        &mut self,
        config: &OffscreenConfig,
        ops: &[DrawOp],
    ) -> Result<OffscreenFrame, OffscreenRenderError> {
        let mut scene = RenderScene::new(config.clear_color);
        for op in ops {
            crate::backend_adapter::append_draw_op_to_scene(&mut scene, &self.text_engine, op);
        }
        self.render_scene(config, &scene)
    }
}

/// One-shot helper: paint via [`PainterSceneAdapter`] and return RGBA8 pixels.
#[cfg(not(target_arch = "wasm32"))]
pub fn render_painter_rgba8<F>(
    config: &OffscreenConfig,
    paint_fn: F,
) -> Result<OffscreenFrame, OffscreenRenderError>
where
    F: FnOnce(&mut PainterSceneAdapter),
{
    let mut renderer = OffscreenRenderer::new_headless()?;
    renderer.render_painter(config, paint_fn)
}

/// One-shot helper: render [`DrawOp`]s and return RGBA8 pixels.
#[cfg(not(target_arch = "wasm32"))]
pub fn render_draw_ops_rgba8(
    config: &OffscreenConfig,
    ops: &[DrawOp],
) -> Result<OffscreenFrame, OffscreenRenderError> {
    let mut renderer = OffscreenRenderer::new_headless()?;
    renderer.render_draw_ops(config, ops)
}
