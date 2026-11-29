//! Pure-Rust `wgpu` rendering and surface-lifecycle engine for `jian-engine-ffi`
//! (`--no-default-features --features wgpu-backend`).
//!
//! Attaches platform native handles (`CAMetalLayer*` on macOS/iOS,
//! `ANativeWindow*` on Android, `OHNativeWindow*` on HarmonyOS NEXT) directly
//! to `jian-gpu` + `jian-render` with zero `skia-safe` / `jian-skia`
//! dependencies, and renders CPU readback frames via `jian_gpu::OffscreenTarget`.

use std::ffi::c_void;

use jian_core::runtime::Runtime;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use jian_gpu::{wgpu, SurfaceFormat};
use jian_gpu::{GpuConfig, GpuContext, GpuError, OffscreenTarget, PhysicalSize, SurfaceSlot};
use jian_render::{GpuRenderer, JianTextEngine, RenderScene, SceneCommandRecorder, TextRasterizer};

use crate::error::{FfiError, FfiResult};
use crate::JianStatus;

#[cfg(any(target_os = "macos", target_os = "ios"))]
struct AppleMetalSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: SurfaceFormat,
    physical_size: PhysicalSize,
    msaa_view: Option<wgpu::TextureView>,
    _msaa_tex: Option<wgpu::Texture>,
    ds_view: wgpu::TextureView,
    _ds_tex: wgpu::Texture,
    sample_count: u32,
}

/// Pure-Rust `wgpu` engine owned by [`crate::lifecycle::Lifecycle`].
pub(crate) struct WgpuFfiEngine {
    ctx: GpuContext,
    surface_slot: SurfaceSlot,
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    apple_surface: Option<AppleMetalSurface>,
    renderer: GpuRenderer,
    offscreen: Option<OffscreenTarget>,
    text_rasterizer: Box<dyn TextRasterizer>,
}

impl WgpuFfiEngine {
    /// Initialize a headless `GpuContext` + `GpuRenderer` for FFI rendering.
    pub(crate) fn new() -> FfiResult<Self> {
        let mut config = GpuConfig::headless();
        config.label = "jian-engine-ffi-wgpu".to_owned();
        let ctx = GpuContext::new_headless(config)
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
        let renderer = GpuRenderer::new(&ctx);
        Ok(Self {
            ctx,
            surface_slot: SurfaceSlot::new(),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            apple_surface: None,
            renderer,
            offscreen: None,
            text_rasterizer: Box::new(JianTextEngine::new()),
        })
    }

    /// Attach a borrowed native surface handle (`CAMetalLayer*` on Apple,
    /// `ANativeWindow*` on Android, `OHNativeWindow*` on OHOS).
    ///
    /// # Safety
    ///
    /// `handle` must be a valid platform surface pointer live until
    /// [`Self::detach_surface`] returns.
    pub(crate) unsafe fn attach_surface(
        &mut self,
        handle: *mut c_void,
        physical: (u32, u32),
        dpr: f32,
    ) -> FfiResult<()> {
        if handle.is_null() {
            return Err(FfiError::invalid("surface handle must not be null"));
        }
        self.detach_surface();
        let size = PhysicalSize::new(physical.0.max(1), physical.1.max(1));

        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            let surface = unsafe {
                self.ctx
                    .instance()
                    .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(handle))
            }
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
            let caps = surface.get_capabilities(self.ctx.adapter());
            let (surface_format, view_format, view_formats) =
                jian_gpu::select_surface_format(&caps)
                    .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                format: surface_format,
                width: size.width,
                height: size.height,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: caps
                    .alpha_modes
                    .first()
                    .copied()
                    .unwrap_or(wgpu::CompositeAlphaMode::Auto),
                view_formats,
            };
            surface.configure(self.ctx.device(), &config);
            let sample_count = self.ctx.capabilities().msaa_sample_count;
            let (msaa_tex, msaa_view, ds_tex, ds_view) = create_aux_attachments(
                self.ctx.device(),
                size.width,
                size.height,
                view_format.to_wgpu(),
                sample_count,
            );
            self.apple_surface = Some(AppleMetalSurface {
                surface,
                config,
                view_format,
                physical_size: size,
                msaa_view,
                _msaa_tex: msaa_tex,
                ds_view,
                _ds_tex: ds_tex,
                sample_count,
            });
            let _ = dpr;
            Ok(())
        }

        #[cfg(target_os = "android")]
        {
            use jian_gpu::raw_window_handle::{
                AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
            };
            let ptr = std::ptr::NonNull::new(handle)
                .ok_or_else(|| FfiError::invalid("ANativeWindow pointer is null"))?;
            let win = RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(ptr));
            let disp = RawDisplayHandle::Android(AndroidDisplayHandle::new());
            unsafe {
                self.surface_slot
                    .attach_surface(&self.ctx, win, disp, size, dpr)
            }
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
            Ok(())
        }

        #[cfg(all(target_os = "linux", target_env = "ohos"))]
        {
            unsafe {
                self.surface_slot
                    .attach_ohos_surface(&self.ctx, handle, size, dpr)
            }
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
            Ok(())
        }

        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            all(target_os = "linux", target_env = "ohos")
        )))]
        {
            let _ = (size, dpr);
            Err(FfiError::new(
                JianStatus::GpuError,
                "wgpu native window attachment is only supported on macOS, iOS, Android, and OHOS",
            ))
        }
    }

    /// Synchronously drop any attached GPU swapchain surface while keeping the
    /// shared `GpuContext` alive.
    pub(crate) fn detach_surface(&mut self) {
        self.surface_slot.detach_surface();
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            self.apple_surface = None;
        }
    }

    /// Update swapchain / offscreen dimensions on viewport resize.
    pub(crate) fn resize(&mut self, physical: (u32, u32), dpr: f32) {
        let size = PhysicalSize::new(physical.0.max(1), physical.1.max(1));
        if self.surface_slot.is_attached() {
            let _ = self.surface_slot.resize(&self.ctx, size, dpr);
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(apple) = self.apple_surface.as_mut() {
            apple.config.width = size.width;
            apple.config.height = size.height;
            apple.physical_size = size;
            apple.surface.configure(self.ctx.device(), &apple.config);
            let (msaa_tex, msaa_view, ds_tex, ds_view) = create_aux_attachments(
                self.ctx.device(),
                size.width,
                size.height,
                apple.view_format.to_wgpu(),
                apple.sample_count,
            );
            apple.msaa_view = msaa_view;
            apple._msaa_tex = msaa_tex;
            apple.ds_view = ds_view;
            apple._ds_tex = ds_tex;
        }
        self.offscreen = None;
    }

    /// Render and present one GPU frame onto the attached swapchain.
    pub(crate) fn render_gpu_frame(
        &mut self,
        runtime: &mut Runtime,
        backend_generation: u64,
        dpr: f32,
    ) -> FfiResult<bool> {
        let scene = self.record_scene(runtime, backend_generation, dpr);

        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let Some(apple) = self.apple_surface.as_ref() {
            let output = match apple.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex)
                | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                wgpu::CurrentSurfaceTexture::Timeout => return Ok(false),
                other => {
                    self.apple_surface = None;
                    return Err(FfiError::new(
                        JianStatus::GpuError,
                        format!("wgpu surface acquire failed: {other:?}"),
                    ));
                }
            };
            let color_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("jian-ffi-apple-non-srgb"),
                format: Some(apple.view_format.to_wgpu()),
                ..Default::default()
            });
            let render_view = apple.msaa_view.as_ref().unwrap_or(&color_view);
            let resolve_view = apple.msaa_view.as_ref().map(|_| &color_view);
            self.renderer
                .render_to_views(
                    &self.ctx,
                    &output.texture,
                    &color_view,
                    render_view,
                    resolve_view,
                    &apple.ds_view,
                    (apple.physical_size.width, apple.physical_size.height),
                    apple.view_format.to_wgpu(),
                    apple.sample_count,
                    &scene,
                )
                .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
            output.present();
            return Ok(true);
        }

        if !self.surface_slot.is_attached() {
            return Err(FfiError::new(
                JianStatus::GpuError,
                "wgpu surface is unavailable",
            ));
        }
        let frame = match self.surface_slot.acquire_frame(&self.ctx) {
            Ok(frame) => frame,
            Err(GpuError::SurfaceTimeout) => return Ok(false),
            Err(err) => {
                self.surface_slot.detach_surface();
                return Err(FfiError::new(JianStatus::GpuError, err.to_string()));
            }
        };
        let render_view = self.surface_slot.msaa_view().unwrap_or(&frame.color_view);
        let resolve_view = self.surface_slot.msaa_view().map(|_| &frame.color_view);
        let ds_view = self
            .surface_slot
            .depth_stencil_view()
            .ok_or_else(|| FfiError::new(JianStatus::GpuError, "depth-stencil view missing"))?;
        self.renderer
            .render_to_views(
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
            )
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
        frame.present();
        Ok(true)
    }

    /// Render onto an offscreen `wgpu` target and read back tightly-packed RGBA8
    /// pixels (`jian_frame_cpu` without Skia).
    pub(crate) fn render_cpu_frame(
        &mut self,
        runtime: &mut Runtime,
        backend_generation: u64,
        physical: (u32, u32),
        dpr: f32,
    ) -> FfiResult<Vec<u8>> {
        let (width, height) = (physical.0.max(1), physical.1.max(1));
        let needs_new = match self.offscreen.as_ref() {
            Some(t) => t.width() != width || t.height() != height,
            None => true,
        };
        if needs_new {
            let target = OffscreenTarget::new(&self.ctx, width, height)
                .map_err(|err| FfiError::new(JianStatus::OutOfMemory, err.to_string()))?;
            self.offscreen = Some(target);
        }
        let scene = self.record_scene(runtime, backend_generation, dpr);
        let target = self
            .offscreen
            .as_ref()
            .ok_or_else(|| FfiError::new(JianStatus::GpuError, "offscreen target missing"))?;
        self.renderer
            .render_to_offscreen(&self.ctx, target, &scene)
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))?;
        target
            .readback_rgba8(&self.ctx)
            .map_err(|err| FfiError::new(JianStatus::GpuError, err.to_string()))
    }

    fn record_scene(
        &mut self,
        runtime: &mut Runtime,
        backend_generation: u64,
        dpr: f32,
    ) -> RenderScene {
        SceneCommandRecorder::record_runtime_scene(
            runtime,
            backend_generation,
            dpr,
            0xffff_ffff,
            self.renderer.image_cache_mut(),
            &*self.text_rasterizer,
        )
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn create_aux_attachments(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> (
    Option<wgpu::Texture>,
    Option<wgpu::TextureView>,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let (msaa_tex, msaa_view) = if sample_count > 1 {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-ffi-apple-msaa"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(color_format),
            ..Default::default()
        });
        (Some(tex), Some(view))
    } else {
        (None, None)
    };
    let ds_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jian-ffi-apple-ds"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let ds_view = ds_tex.create_view(&wgpu::TextureViewDescriptor::default());
    (msaa_tex, msaa_view, ds_tex, ds_view)
}
