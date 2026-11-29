//! Direct-to-window `wgpu` desktop presenter for `jian-host-desktop`
//! (`--features wgpu-backend`).
//!
//! Renders `.op` / `.op.pack` DSL scenes directly onto a `winit::window::Window`
//! swapchain via [`jian_gpu::SurfaceSlot`] + [`jian_render::GpuRenderer`] +
//! [`jian_render::SceneCommandRecorder`] + [`jian_text::JianMeasure`] with zero
//! `softbuffer` CPU pixel copies and zero `skia-safe` / `jian-skia` dependencies.

use jian_gpu::{GpuConfig, GpuContext, GpuError, PhysicalSize, SurfaceSlot};
use jian_render::{
    Color4, GpuRenderer, JianTextEngine, RenderError, RenderScene, SceneCommandRecorder,
    TextRasterizer,
};
use thiserror::Error;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

/// Source-compatible alias for [`jian_render::SceneCommandRecorder`].
pub type WgpuSceneRecorder<'a> = SceneCommandRecorder<'a>;

/// Structured errors emitted by the desktop `wgpu` presenter.
#[derive(Debug, Error)]
pub enum WgpuDesktopError {
    #[error("winit window handle unavailable: {0}")]
    WindowHandle(String),
    #[error("wgpu GPU error: {0}")]
    Gpu(#[from] GpuError),
    #[error("jian-render error: {0}")]
    Render(#[from] RenderError),
    #[error("no swapchain surface is attached")]
    SurfaceNotAttached,
}

/// Direct `winit` swapchain presenter backed by `jian-gpu` + `jian-render`.
pub struct WgpuDesktopPresenter {
    ctx: GpuContext,
    surface_slot: SurfaceSlot,
    renderer: GpuRenderer,
    text_rasterizer: Box<dyn TextRasterizer>,
}

impl WgpuDesktopPresenter {
    /// Initialize a desktop `GpuContext` + `GpuRenderer`.
    pub fn new() -> Result<Self, WgpuDesktopError> {
        let mut config = GpuConfig::headless();
        config.label = "jian-host-desktop-wgpu".to_owned();
        let ctx = GpuContext::new_headless(config)?;
        let renderer = GpuRenderer::new(&ctx);
        Ok(Self {
            ctx,
            surface_slot: SurfaceSlot::new(),
            renderer,
            text_rasterizer: Box::new(JianTextEngine::new()),
        })
    }

    /// Attach a `winit` window's native surface handle directly to `wgpu`.
    pub fn attach_window(
        &mut self,
        window: &Window,
        width: u32,
        height: u32,
        dpr: f32,
    ) -> Result<(), WgpuDesktopError> {
        let win_handle = window
            .window_handle()
            .map_err(|err| WgpuDesktopError::WindowHandle(err.to_string()))?;
        let disp_handle = window
            .display_handle()
            .map_err(|err| WgpuDesktopError::WindowHandle(err.to_string()))?;
        // SAFETY: `RunApp` drops `WgpuDesktopPresenter` (or calls `detach`)
        // before dropping the owning `Rc<Window>`.
        unsafe {
            self.surface_slot.attach_surface(
                &self.ctx,
                win_handle.as_raw(),
                disp_handle.as_raw(),
                PhysicalSize::new(width.max(1), height.max(1)),
                dpr.max(0.25),
            )?;
        }
        Ok(())
    }

    /// Resize the attached swapchain without replacing `GpuContext` or caches.
    pub fn resize(&mut self, width: u32, height: u32, dpr: f32) -> Result<(), WgpuDesktopError> {
        self.surface_slot.resize(
            &self.ctx,
            PhysicalSize::new(width.max(1), height.max(1)),
            dpr.max(0.25),
        )?;
        Ok(())
    }

    /// Whether a swapchain surface is currently attached.
    pub fn is_attached(&self) -> bool {
        self.surface_slot.is_attached()
    }

    /// Synchronously drop the attached swapchain surface while keeping
    /// `GpuContext` and caches alive.
    pub fn detach(&mut self) {
        self.surface_slot.detach_surface();
    }

    /// Recover the GPU device after `DeviceLost` or swapchain failure,
    /// returning the new `device_epoch`.
    pub fn recover_after_context_loss(&mut self) -> Result<u64, WgpuDesktopError> {
        self.surface_slot.detach_surface();
        let epoch = self.ctx.recover()?;
        self.renderer.sync_epoch(&self.ctx);
        Ok(epoch)
    }

    /// Record draw ops through [`SceneCommandRecorder`] and present directly onto
    /// the attached `wgpu` swapchain (zero CPU pixel copies).
    pub fn present_frame<F>(
        &mut self,
        window: Option<&Window>,
        clear_argb: u32,
        record: F,
    ) -> Result<(), WgpuDesktopError>
    where
        F: FnOnce(&mut WgpuSceneRecorder<'_>),
    {
        if !self.surface_slot.is_attached() {
            return Err(WgpuDesktopError::SurfaceNotAttached);
        }

        let mut scene = RenderScene::default();
        scene.clear(Color4::from_argb_u32(clear_argb));
        {
            let mut recorder = SceneCommandRecorder::new(
                &mut scene,
                self.renderer.image_cache_mut(),
                &*self.text_rasterizer,
            );
            record(&mut recorder);
        }

        let frame = self.surface_slot.acquire_frame(&self.ctx)?;
        let render_view = self.surface_slot.msaa_view().unwrap_or(&frame.color_view);
        let resolve_view = if self.surface_slot.msaa_view().is_some() {
            Some(&frame.color_view)
        } else {
            None
        };
        let ds_view = self
            .surface_slot
            .depth_stencil_view()
            .ok_or(WgpuDesktopError::SurfaceNotAttached)?;

        self.renderer.render_to_views(
            &self.ctx,
            &frame.output.texture,
            &frame.color_view,
            render_view,
            resolve_view,
            ds_view,
            (frame.physical_size.width, frame.physical_size.height),
            frame.view_format.to_wgpu(),
            self.surface_slot.sample_count(),
            &scene,
        )?;
        if let Some(window) = window {
            window.pre_present_notify();
        }
        frame.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::scene::collect_draws_with_state;
    use crate::DesktopHost;
    use jian_core::geometry::size;
    use jian_core::render::RenderBackend;
    use jian_core::Runtime;
    use jian_render::GpuRenderBackend;

    #[test]
    fn desktop_wgpu_backend_renders_op_document_with_jian_measure() {
        let src = r##"{
          "formatVersion": "1.0", "version": "1.0.0", "id": "wgpu-smoke",
          "app": { "name": "WgpuSmoke", "version": "1", "id": "wgpu-smoke" },
          "children": [
            { "type": "frame", "id": "root", "width": 160, "height": 120, "x": 0, "y": 0,
              "children": [
                { "type": "rectangle", "id": "box", "x": 16, "y": 16, "width": 80, "height": 48,
                  "fill": [{ "type": "solid", "color": "#2266cc" }] },
                { "type": "text", "id": "label", "x": 16, "y": 76, "content": "Hello wgpu" }
              ]
            }
          ]
        }"##;
        let doc = jian_ops_schema::load_str(src).unwrap().value;
        let rt = Runtime::new_from_document(doc).unwrap();
        let mut host = DesktopHost::new(rt, "wgpu-smoke").with_jian_measure();
        host.runtime.build_layout((160.0, 120.0)).unwrap();
        host.runtime.rebuild_spatial();

        let mut backend = GpuRenderBackend::new_headless().expect("headless wgpu backend");
        let mut surface = backend.new_surface(size(160.0, 120.0));
        let ops = collect_draws_with_state(
            host.runtime.document.as_ref().unwrap(),
            &host.runtime.layout,
            &host.runtime.state,
        );
        backend.begin_frame(&mut surface, 0xffffffff);
        for op in &ops {
            backend.draw(op);
        }
        backend.end_frame(&mut surface);
        assert!(backend.last_error().is_none());
        let px = surface.sample_pixel(40, 40);
        assert!(
            px[2] > 180 && px[0] < 80,
            "expected blue rect pixel, got {px:?}"
        );
    }
}
