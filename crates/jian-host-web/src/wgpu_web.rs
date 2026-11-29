//! Pure-Rust WebGPU/WebGL2 web host backend (`--no-default-features --features wgpu-backend`).
//!
//! Replaces CanvasKit (`canvaskit.wasm` + `ck_bridge.js`) with `jian-gpu`
//! (WebGPU + WebGL2 fallback), `jian-render`, `jian-text` (`JianMeasure` +
//! `FontSystem`), and `jian-platform::web_touch` (multi-pointer gestures, pen
//! palm rejection, 450ms long-press, 2-finger pinch+pan, `VisualViewport`
//! keyboard inset, `Density::Touch`, `16px` IME proxy, and `SpatialAriaMirror`).

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
use jian_gpu::{wgpu, PhysicalSize, SurfaceFormat};
use jian_gpu::{GpuConfig, GpuContext, GpuError};
use jian_platform::web_touch::{
    compute_visual_viewport_keyboard_inset, resolve_density, ImeFocusDecision, SpatialAriaMirror,
    WebImeProxyContract, WebPointerStateMachine, CANVAS_TOUCH_CSS,
};
use jian_platform::{Density, PointerEventData, PointerKind, SizeClass};
use jian_render::{GpuRenderer, JianTextEngine, RenderError, SceneCommandRecorder, TextRasterizer};
use jian_text::JianMeasure;
use thiserror::Error;
use wasm_bindgen::JsValue;
use web_sys::HtmlCanvasElement;

/// Structured errors for the Web `wgpu-backend` host.
#[derive(Debug, Error)]
pub enum WgpuWebError {
    #[error("web wgpu initialization failed: {0}")]
    Gpu(#[from] GpuError),
    #[error("web wgpu render failed: {0}")]
    Render(#[from] RenderError),
    #[error("web wgpu surface creation failed: {0}")]
    Surface(String),
    #[error("font registration failed: {0}")]
    Font(String),
    #[error("document error: {0}")]
    Document(String),
}

impl From<WgpuWebError> for JsValue {
    fn from(value: WgpuWebError) -> Self {
        JsValue::from_str(&value.to_string())
    }
}

/// Pure-Rust font registry for Web `wgpu-backend` (zero CanvasKit).
#[derive(Clone, Default)]
pub struct WgpuWebFontRegistry {
    registered: Rc<RefCell<Vec<String>>>,
}

impl WgpuWebFontRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register TTF/OTF bytes into `jian-text`'s process font registry.
    pub fn register(&self, alias: &str, bytes: &[u8]) -> Result<String, WgpuWebError> {
        let meta = jian_text::register_imported_font(bytes.to_vec())
            .map_err(|err| WgpuWebError::Font(err.to_string()))?;
        let family = if meta.family.is_empty() {
            alias.to_owned()
        } else {
            meta.family
        };
        self.registered.borrow_mut().push(family.clone());
        Ok(family)
    }

    /// Registered family names in registration order.
    pub fn families(&self) -> Vec<String> {
        self.registered.borrow().clone()
    }
}

#[cfg(target_arch = "wasm32")]
struct WebSwapchain {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: SurfaceFormat,
    physical_size: PhysicalSize,
    ds_view: wgpu::TextureView,
    _ds_tex: wgpu::Texture,
}

/// Unified Web `wgpu` rendering, measurement, touch, IME, and spatial ARIA host.
pub struct WgpuWebBackend {
    ctx: GpuContext,
    #[cfg(target_arch = "wasm32")]
    swapchain: Option<WebSwapchain>,
    #[cfg(not(target_arch = "wasm32"))]
    _canvas: HtmlCanvasElement,
    renderer: GpuRenderer,
    fonts: WgpuWebFontRegistry,
    pointer_sm: WebPointerStateMachine,
    ime_proxy: WebImeProxyContract,
    aria_mirror: SpatialAriaMirror,
    text_rasterizer: Box<dyn TextRasterizer>,
    dpr: f32,
}

impl WgpuWebBackend {
    /// Initialize WebGPU / WebGL2 `GpuContext`, apply touch CSS lock to
    /// `canvas`, and configure the swapchain with non-sRGB `*Unorm` views.
    pub async fn load(canvas: HtmlCanvasElement) -> Result<Self, WgpuWebError> {
        #[cfg(target_arch = "wasm32")]
        {
            jian_platform::web_touch::dom::configure_canvas_touch(&canvas);
        }
        let _ = CANVAS_TOUCH_CSS;

        let mut config = GpuConfig::headless();
        config.desired_msaa_samples = 1;
        config.label = "jian-host-web-wgpu".to_owned();
        let ctx = GpuContext::new_headless_async(config).await?;
        let renderer = GpuRenderer::new(&ctx);

        #[cfg(target_arch = "wasm32")]
        let swapchain = {
            let bounds = canvas.get_bounding_client_rect();
            let dpr = web_sys::window()
                .map(|w| w.device_pixel_ratio() as f32)
                .unwrap_or(1.0)
                .max(1.0);
            let width = ((bounds.width() as f32) * dpr).round().max(1.0) as u32;
            let height = ((bounds.height() as f32) * dpr).round().max(1.0) as u32;
            let surface = ctx
                .instance()
                .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
                .map_err(|err| WgpuWebError::Surface(err.to_string()))?;
            let caps = surface.get_capabilities(ctx.adapter());
            let (surface_format, view_format, view_formats) =
                jian_gpu::select_surface_format(&caps)?;
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: surface_format,
                width,
                height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: caps
                    .alpha_modes
                    .first()
                    .copied()
                    .unwrap_or(wgpu::CompositeAlphaMode::Auto),
                view_formats,
            };
            surface.configure(ctx.device(), &config);
            let (ds_tex, ds_view) = create_web_depth_stencil(ctx.device(), width, height);
            Some(WebSwapchain {
                surface,
                config,
                view_format,
                physical_size: PhysicalSize::new(width, height),
                ds_view,
                _ds_tex: ds_tex,
            })
        };

        Ok(Self {
            ctx,
            #[cfg(target_arch = "wasm32")]
            swapchain,
            #[cfg(not(target_arch = "wasm32"))]
            _canvas: canvas,
            renderer,
            fonts: WgpuWebFontRegistry::new(),
            pointer_sm: WebPointerStateMachine::default(),
            ime_proxy: WebImeProxyContract::new(),
            aria_mirror: SpatialAriaMirror::new(),
            text_rasterizer: Box::new(JianTextEngine::bundled_only()),
            dpr: 1.0,
        })
    }

    /// Pure-Rust `jian-text` measurement backend (bundled/registered fonts only
    /// on Web — zero system fonts, zero CanvasKit).
    pub fn measure_backend(&self) -> JianMeasure {
        JianMeasure::bundled_only()
    }

    pub fn font_registry(&self) -> WgpuWebFontRegistry {
        self.fonts.clone()
    }

    pub fn pointer_state_machine_mut(&mut self) -> &mut WebPointerStateMachine {
        &mut self.pointer_sm
    }

    pub fn ime_proxy_mut(&mut self) -> &mut WebImeProxyContract {
        &mut self.ime_proxy
    }

    pub fn aria_mirror_mut(&mut self) -> &mut SpatialAriaMirror {
        &mut self.aria_mirror
    }

    /// Route a unified pointer event through the multi-pointer state machine
    /// and recompute interaction [`Density`].
    pub fn ingest_pointer(
        &mut self,
        event: PointerEventData,
        logical_width: f32,
        coarse_pointer: bool,
    ) -> (Density, Vec<jian_platform::WebGestureOutput>) {
        let (_action, outputs) = self.pointer_sm.on_pointer(event);
        let density = resolve_density(
            SizeClass::from_logical_width(logical_width),
            self.pointer_sm.last_pointer_kind(),
            coarse_pointer,
        );
        (density, outputs)
    }

    /// Compute the soft-keyboard occlusion inset from `VisualViewport` values.
    pub fn keyboard_inset(inner_height: f32, viewport_height: f32, offset_top: f32) -> f32 {
        compute_visual_viewport_keyboard_inset(inner_height, viewport_height, offset_top)
    }

    /// Plan hidden `16px` `<textarea>` focus under iOS Safari user-gesture rules.
    pub fn plan_ime_focus(
        &mut self,
        want_focus: bool,
        dom_focused: bool,
        in_sync_pointer_up: bool,
    ) -> ImeFocusDecision {
        self.ime_proxy
            .plan_focus(want_focus, dom_focused, in_sync_pointer_up)
    }

    /// Resize the WebGPU/WebGL2 swapchain surface.
    pub fn resize(&mut self, width: u32, height: u32, dpr: f32) {
        self.dpr = dpr.max(1.0);
        #[cfg(target_arch = "wasm32")]
        if let Some(sc) = self.swapchain.as_mut() {
            let w = width.max(1);
            let h = height.max(1);
            sc.config.width = w;
            sc.config.height = h;
            sc.physical_size = PhysicalSize::new(w, h);
            sc.surface.configure(self.ctx.device(), &sc.config);
            let (ds_tex, ds_view) = create_web_depth_stencil(self.ctx.device(), w, h);
            sc.ds_view = ds_view;
            sc._ds_tex = ds_tex;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (width, height);
    }

    /// Render a single frame from `runtime` directly onto the WebGPU/WebGL2 canvas.
    pub fn render_runtime_frame(
        &mut self,
        runtime: &mut jian_core::Runtime,
        backend_generation: u64,
    ) -> Result<(), WgpuWebError> {
        let scene = SceneCommandRecorder::record_runtime_scene(
            runtime,
            backend_generation,
            self.dpr,
            0xffff_ffff,
            self.renderer.image_cache_mut(),
            &*self.text_rasterizer,
        );
        #[cfg(target_arch = "wasm32")]
        if let Some(sc) = self.swapchain.as_ref() {
            let output = match sc.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex)
                | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                other => {
                    return Err(WgpuWebError::Surface(format!(
                        "surface acquire failed: {other:?}"
                    )));
                }
            };
            let color_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("jian-web-wgpu-non-srgb"),
                format: Some(sc.view_format.to_wgpu()),
                ..Default::default()
            });
            self.renderer.render_to_views(
                &self.ctx,
                &output.texture,
                &color_view,
                &color_view,
                None,
                &sc.ds_view,
                (sc.physical_size.width, sc.physical_size.height),
                sc.view_format.to_wgpu(),
                1,
                &scene,
            )?;
            output.present();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (&self.ctx, &scene);
        Ok(())
    }

    /// Reference helper verifying `PointerKind::Touch` switches to `Density::Touch`.
    pub fn default_touch_density() -> Density {
        resolve_density(SizeClass::Compact, PointerKind::Touch, true)
    }
}

#[cfg(target_arch = "wasm32")]
fn create_web_depth_stencil(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jian-web-wgpu-ds"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// Pure-`wgpu` wasm-bindgen mount handle (zero CanvasKit).
pub mod wgpu_mount {
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::JSON;
    use wasm_bindgen::prelude::*;
    use web_sys::HtmlCanvasElement;

    use super::{WgpuWebBackend, WgpuWebError};
    use crate::services::{AbortRegistry, WebServices};

    #[wasm_bindgen]
    pub struct JianHandle {
        backend: Rc<RefCell<Option<WgpuWebBackend>>>,
        runtime: Rc<RefCell<jian_core::Runtime>>,
        services: Rc<RefCell<Option<WebServices>>>,
        generation: Rc<RefCell<u64>>,
    }

    #[wasm_bindgen]
    impl JianHandle {
        #[wasm_bindgen(js_name = setDocument)]
        pub fn set_document(&self, document: JsValue) -> Result<(), JsValue> {
            let raw = document_to_json(&document)?;
            let mut rt = self.runtime.borrow_mut();
            rt.load_str_and_relayout(&raw)
                .map_err(|err| WgpuWebError::Document(err.to_string()))?;
            if let Some(backend) = self.backend.borrow_mut().as_mut() {
                backend.render_runtime_frame(&mut rt, *self.generation.borrow())?;
            }
            Ok(())
        }

        pub fn dispose(&self) {
            self.services.borrow_mut().take();
            self.backend.borrow_mut().take();
        }
    }

    #[wasm_bindgen]
    pub async fn mount_jian(
        canvas: HtmlCanvasElement,
        document: JsValue,
        _options: JsValue,
    ) -> Result<JianHandle, JsValue> {
        let raw = document_to_json(&document)?;
        let bounds = canvas.get_bounding_client_rect();
        let width = (bounds.width() as f32).max(1.0);
        let height = (bounds.height() as f32).max(1.0);

        let mut backend = WgpuWebBackend::load(canvas).await?;
        let measure = backend.measure_backend();
        let mut runtime = jian_core::Runtime::new();
        let aborts = AbortRegistry::default();
        let wake: Rc<dyn Fn()> = Rc::new(|| {});
        let services = WebServices::install(&mut runtime, None, aborts, wake)
            .map_err(WgpuWebError::Document)?;
        runtime.enable_standalone_scroll();
        runtime.enable_action_reporting();
        runtime
            .load_str(&raw)
            .map_err(|err| WgpuWebError::Document(err.to_string()))?;
        runtime
            .build_layout_with(Rc::new(measure), (width, height))
            .map_err(|err| WgpuWebError::Document(err.to_string()))?;
        runtime.set_viewport_size((width, height));
        backend.render_runtime_frame(&mut runtime, 0)?;

        Ok(JianHandle {
            backend: Rc::new(RefCell::new(Some(backend))),
            runtime: Rc::new(RefCell::new(runtime)),
            services: Rc::new(RefCell::new(Some(services))),
            generation: Rc::new(RefCell::new(0)),
        })
    }

    fn document_to_json(document: &JsValue) -> Result<String, JsValue> {
        if let Some(text) = document.as_string() {
            return Ok(text);
        }
        JSON::stringify(document)?
            .as_string()
            .ok_or_else(|| JsValue::from_str("document is not JSON-serializable"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgpu_web_font_registry_registers_bundled_roboto_without_canvaskit() {
        let registry = WgpuWebFontRegistry::new();
        let bytes = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
        let family = registry.register("Roboto", bytes).expect("register Roboto");
        assert_eq!(family, "Roboto");
        assert!(registry.families().iter().any(|f| f == "Roboto"));
        assert_eq!(WgpuWebBackend::default_touch_density(), Density::Touch);
        assert_eq!(WgpuWebBackend::keyboard_inset(844.0, 520.0, 0.0), 324.0);
    }
}
