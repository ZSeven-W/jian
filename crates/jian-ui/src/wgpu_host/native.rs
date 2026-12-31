//! Device and font preparation independent of the OS window and UI thread.
use super::{GpuConfig, GpuContext, GpuError, GpuRenderer, WgpuWindowHost};
use jian_render::JianTextEngine;
use std::sync::Arc;

/// A device, its renderer and its font caches, prepared without any UI objects.
/// Used by native hosts that select their adapter before attaching a surface.
/// A backend requiring a surface for adapter selection should instead use
/// [WgpuWindowHost::new_with_raw_surface_async].
pub struct PreparedWindow {
    gpu: GpuContext,
    renderer: GpuRenderer,
    fonts: Arc<JianTextEngine>,
}

impl PreparedWindow {
    /// Prepare once per window. On macOS the Metal device and CoreText font
    /// collection can be created while AppKit initializes the event loop.
    pub fn new(config: GpuConfig) -> Result<Self, GpuError> {
        Self::prepare(config, None, None)
    }

    /// Prewarm text and shape pipelines for a likely surface format. The
    /// actual window still negotiates its own supported format on attachment.
    pub fn for_surface(
        config: GpuConfig,
        format: jian_gpu::SurfaceFormat,
    ) -> Result<Self, GpuError> {
        Self::prepare(config, Some(format), None)
    }

    /// Prepare another window in the same font domain. Only CPU typography
    /// resources are shared. Each window owns its surface, device and focus.
    pub fn with_text_engine(
        config: GpuConfig,
        fonts: Arc<JianTextEngine>,
    ) -> Result<Self, GpuError> {
        Self::prepare(config, None, Some(fonts))
    }

    fn prepare(
        config: GpuConfig,
        format: Option<jian_gpu::SurfaceFormat>,
        shared: Option<Arc<JianTextEngine>>,
    ) -> Result<Self, GpuError> {
        // Font discovery may run concurrently. GPU initialization stays
        // on the calling thread even for backends with thread affinity.
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let discovery = shared
            .is_none()
            .then(|| {
                std::thread::Builder::new()
                    .name("jian-font-discovery".into())
                    .spawn(|| Arc::new(JianTextEngine::new()))
                    .ok()
            })
            .flatten();

        let trace = std::env::var_os("JIAN_TRACE_PRESENT").map(|_| std::time::Instant::now());
        let device = GpuContext::new_headless(config).map(|gpu| {
            let device_ready = trace.map(|t| t.elapsed().as_micros()).unwrap_or_default();
            let mut renderer = GpuRenderer::new(&gpu);
            if let Some(format) = format {
                renderer.prewarm_ui(&gpu, format);
            }
            (gpu, renderer, device_ready)
        });
        let renderer_ready = trace.map(|t| t.elapsed().as_micros()).unwrap_or_default();
        // Join on both success and failure so no worker outlives this call.
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let fonts = shared.or_else(|| discovery.and_then(|worker| worker.join().ok()));
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let fonts = shared;
        let (gpu, renderer, device_ready) = device?;
        let fonts = fonts.unwrap_or_else(|| Arc::new(JianTextEngine::new()));
        if let Some(start) = trace {
            let total = start.elapsed().as_micros();
            eprintln!("jian-prepare device_us={device_ready} renderer_us={} font_wait_us={} total_us={total}",renderer_ready-device_ready,total-renderer_ready);
        }
        Ok(Self {
            gpu,
            renderer,
            fonts,
        })
    }

    /// Prepare a device for an existing scene-only host whose next views
    /// may contain cached layers. Does not access the native surface.
    pub fn for_layers(
        config: GpuConfig,
        format: jian_gpu::SurfaceFormat,
        fonts: Arc<JianTextEngine>,
    ) -> Result<Self, GpuError> {
        let mut resources = Self::with_text_engine(config, fonts)?;
        resources.renderer.prewarm_layers(&resources.gpu, format);
        Ok(resources)
    }

    /// Install only the prepared device and renderer. A host that already
    /// has a device keeps it. Layout, focus, entities and fonts are unchanged.
    pub fn install_gpu(self, host: &mut WgpuWindowHost) {
        if host.gpu.is_none() {
            host.gpu = Some(self.gpu);
            host.renderer = Some(self.renderer);
        }
    }

    /// Consume the resources on the UI thread after the real window size and
    /// scale are known. The painter and the window share a single font cache.
    pub fn into_host(self, width: u32, height: u32, scale: f32) -> WgpuWindowHost {
        let mut host = WgpuWindowHost::scene_with_fonts(width, height, scale, Some(self.fonts));
        host.gpu = Some(self.gpu);
        host.renderer = Some(self.renderer);
        host
    }
}

impl WgpuWindowHost {
    /// Upgrade a scene-only host without replacing its entity tree, input
    /// focus, layout cache or fonts. Surface attachment remains explicit.
    pub fn initialize_gpu(&mut self, config: GpuConfig) -> Result<(), GpuError> {
        if self.gpu.is_none() {
            let ctx = GpuContext::new_headless(config)?;
            self.renderer = Some(GpuRenderer::new(&ctx));
            self.gpu = Some(ctx);
        }
        Ok(())
    }
}
