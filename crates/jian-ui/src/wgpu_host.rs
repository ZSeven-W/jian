//! Cross-platform `WgpuWindowHost` connecting `jian-ui` (`App`, `Window`, `Render`
//! root view) directly to `jian-gpu` (`GpuContext`, `SurfaceSlot`, `OffscreenTarget`),
//! `jian-render` (`GpuRenderer`, `PainterSceneAdapter`), and `jian-a11y` (`TreeUpdate`).
//!
//! Supports:
//! - Live swapchain presentation (`attach_surface` / `attach_ohos_surface` /
//!   `detach_surface` / `present_surface_frame`).
//! - Headless offscreen `wgpu` rendering (`new_offscreen` / `render_offscreen_rgba8`)
//!   on native platforms.
//! - Synchronous scene-only hosting (`new_scene_only` / `render_scene`) on all
//!   targets including `wasm32-unknown-unknown` and `aarch64-unknown-linux-ohos`.
//! - Automatic `DeviceLost` recovery (`recover_device` / `recover_device_async`),
//!   recreating `GpuContext`, `GpuRenderer`, and offscreen/auxiliary targets cleanly.

use std::ffi::c_void;
use std::sync::Arc;

use jian_a11y::accesskit::TreeUpdate;
use jian_gpu::raw_window_handle::{RawDisplayHandle, RawWindowHandle};
#[cfg(not(target_arch = "wasm32"))]
use jian_gpu::OffscreenTarget;
use jian_gpu::{GpuConfig, GpuContext, GpuError, PhysicalSize, SurfaceSlot};
use jian_render::{GpuRenderer, PainterSceneAdapter, RenderError, RenderScene};
use jian_widgets::{Color, Painter, Point2D};
use thiserror::Error;

use crate::action::{Action, KeyBinding, Keystroke, Modifiers};
use crate::element::Render;
use crate::entity::{AnyView, App, Context, Entity};
use crate::error::UiError;
use crate::window::{
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollWheelEvent,
    Window,
};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::PreparedWindow;

mod intents;
mod present;
pub use intents::{AgentControl, AgentError, AgentFrame, AgentOperation};

/// Structured error enum for [`WgpuWindowHost`].
#[derive(Debug, Error)]
pub enum WgpuHostError {
    /// Framework layout/view error from `jian-ui`.
    #[error("jian-ui error: {0}")]
    Ui(#[from] UiError),
    /// GPU context, swapchain, or offscreen target error from `jian-gpu`.
    #[error("wgpu context/surface error: {0}")]
    Gpu(#[from] GpuError),
    /// Scene rendering error from `jian-render`.
    #[error("jian-render error: {0}")]
    Render(#[from] RenderError),
    /// Attempted to present or attach a surface before a `GpuContext` was initialized.
    #[error("wgpu context is not initialized on this host")]
    GpuNotInitialized,
    /// Attempted to present to a swapchain surface before attaching one.
    #[error("window swapchain surface is not attached")]
    SurfaceNotAttached,
    /// Attempted offscreen readback without an initialized offscreen target.
    #[error("offscreen render target is not initialized on this host")]
    OffscreenNotInitialized,
}

/// Convenience result alias for [`WgpuWindowHost`].
pub type WgpuHostResult<T> = Result<T, WgpuHostError>;

/// Metadata returned after rendering or presenting a frame through [`WgpuWindowHost`].
#[derive(Debug, Clone)]
pub struct FrameReport {
    /// Monotonic count of frames rendered by this host.
    pub frame_index: u64,
    /// Physical framebuffer dimensions used for this frame.
    pub physical_size: PhysicalSize,
    /// Display scale factor (DPI ratio).
    pub scale_factor: f32,
    /// Number of deferred Portal overlays painted during this frame.
    pub deferred_portal_count: usize,
    /// Current `jian-gpu` device epoch (`0` when running in scene-only mode).
    pub device_epoch: u64,
    /// `true` if a `DeviceLost` recovery occurred immediately prior to rendering.
    pub recovered_device: bool,
    /// Unified `accesskit::TreeUpdate` emitted by `Window` (including embedded `OpDslView`).
    pub a11y_tree: TreeUpdate,
}

/// Cross-platform window host binding a `jian-ui` `App` + `Window` directly to
/// `jian-gpu` and `jian-render`.
pub struct WgpuWindowHost {
    app: App,
    window: Window,
    painter: PainterSceneAdapter,
    physical_size: PhysicalSize,
    scale_factor: f32,
    clear_color: Color,
    gpu: Option<GpuContext>,
    renderer: Option<GpuRenderer>,
    surface_slot: SurfaceSlot,
    #[cfg(not(target_arch = "wasm32"))]
    offscreen_target: Option<OffscreenTarget>,
    device_recovery_count: u64,
    frame_count: u64,
    intents_current: bool,
}

impl WgpuWindowHost {
    /// Create a scene-only host without initializing a GPU device yet.
    ///
    /// Works synchronously on every platform (including `wasm32` and `ohos`),
    /// allowing full `jian-ui` layout, input dispatch, `RenderScene` recording,
    /// and `accesskit::TreeUpdate` emission before or alongside async WebGPU init.
    pub fn new_scene_only(physical_width: u32, physical_height: u32, scale_factor: f32) -> Self {
        Self::scene_with_fonts(physical_width, physical_height, scale_factor, None)
    }

    /// Share a typography cache across independent scene-only windows.
    pub fn new_scene_with_text_engine(
        width: u32,
        height: u32,
        scale: f32,
        fonts: Arc<jian_render::JianTextEngine>,
    ) -> Self {
        Self::scene_with_fonts(width, height, scale, Some(fonts))
    }

    fn scene_with_fonts(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
        fonts: Option<Arc<jian_render::JianTextEngine>>,
    ) -> Self {
        let clamped_scale = scale_factor.max(0.25);
        let size = PhysicalSize::new(physical_width.max(1), physical_height.max(1));
        let logical_w = size.width as f32 / clamped_scale;
        let logical_h = size.height as f32 / clamped_scale;
        let mut window = Window::new(logical_w, logical_h, clamped_scale);
        if let Some(fonts) = fonts {
            window.set_text_engine(fonts);
        }
        let painter = PainterSceneAdapter::with_shared_text_engine(
            size.width,
            size.height,
            clamped_scale,
            Arc::clone(window.text_engine()),
        );
        Self {
            app: App::new(),
            window,
            painter,
            physical_size: size,
            scale_factor: clamped_scale,
            clear_color: Color::rgb_u8(15, 20, 30),
            gpu: None,
            renderer: None,
            surface_slot: SurfaceSlot::new(),
            #[cfg(not(target_arch = "wasm32"))]
            offscreen_target: None,
            device_recovery_count: 0,
            frame_count: 0,
            intents_current: false,
        }
    }

    /// Asynchronously initialize a GPU-backed host (works on both native and `wasm32`).
    pub async fn new_async(
        config: GpuConfig,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        let ctx = GpuContext::new_headless_async(config).await?;
        let renderer = GpuRenderer::new(&ctx);
        let mut host = Self::new_scene_only(physical_width, physical_height, scale_factor);
        host.gpu = Some(ctx);
        host.renderer = Some(renderer);
        Ok(host)
    }

    /// Choose the GPU adapter against the actual window and return a ready-to-present host.
    ///
    /// On the web, use this instead of opening a headless adapter and attaching
    /// a canvas later. WebGL2 requires a compatible surface during adapter
    /// selection. The WebGPU probe leaves the canvas untouched for that fallback.
    ///
    /// # Safety
    /// The window and display must meet the lifetime requirements of
    /// [`GpuContext::new_with_raw_surface_async`].
    pub async unsafe fn new_with_raw_surface_async(
        config: GpuConfig,
        window: RawWindowHandle,
        display: RawDisplayHandle,
        physical_size: PhysicalSize,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        let mut host =
            Self::new_scene_only(physical_size.width, physical_size.height, scale_factor);
        // SAFETY: the caller keeps both handles valid as required above.
        let (ctx, surface) = unsafe {
            GpuContext::new_with_raw_surface_async(
                config,
                window,
                display,
                host.physical_size,
                host.scale_factor,
            )
            .await?
        };
        host.renderer = Some(GpuRenderer::new(&ctx));
        host.gpu = Some(ctx);
        host.surface_slot = surface;
        Ok(host)
    }

    /// Synchronously initialize a GPU-backed native host ready for `attach_surface`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_native(
        config: GpuConfig,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        Ok(PreparedWindow::new(config)?.into_host(physical_width, physical_height, scale_factor))
    }

    /// Synchronously initialize a headless offscreen `wgpu` host for deterministic
    /// rendering, PNG export, or automated visual tests.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_offscreen(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        let mut config = GpuConfig::headless();
        config.label = "jian-ui-wgpu-offscreen".to_owned();
        let mut host = Self::new_native(config, physical_width, physical_height, scale_factor)?;
        let target = {
            let ctx = host.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
            OffscreenTarget::new(ctx, host.physical_size.width, host.physical_size.height)?
        };
        host.offscreen_target = Some(target);
        Ok(host)
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut App {
        self.intents_current = false;
        &mut self.app
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn window_mut(&mut self) -> &mut Window {
        self.intents_current = false;
        &mut self.window
    }

    pub fn physical_size(&self) -> PhysicalSize {
        self.physical_size
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    pub fn clear_color(&self) -> Color {
        self.clear_color
    }

    pub fn set_clear_color(&mut self, color: Color) {
        self.clear_color = color;
    }

    /// Selected graphics backend, or `None` for a scene-only host.
    pub fn graphics_backend(&self) -> Option<jian_gpu::wgpu::Backend> {
        self.gpu
            .as_ref()
            .map(|ctx| ctx.adapter().get_info().backend)
    }

    /// Actual multisampling of the offscreen color target, after device negotiation.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn offscreen_sample_count(&self) -> Option<u32> {
        self.offscreen_target
            .as_ref()
            .map(OffscreenTarget::sample_count)
    }

    pub fn is_gpu_ready(&self) -> bool {
        self.gpu.is_some() && self.renderer.is_some()
    }

    pub fn is_surface_attached(&self) -> bool {
        self.surface_slot.is_attached()
    }

    pub fn device_epoch(&self) -> u64 {
        self.gpu.as_ref().map_or(0, GpuContext::device_epoch)
    }

    pub fn is_device_lost(&self) -> bool {
        self.gpu.as_ref().is_some_and(GpuContext::is_device_lost)
    }

    pub fn device_recovery_count(&self) -> u64 {
        self.device_recovery_count
    }

    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    /// Allocate a typed entity inside the hosted [`App`].
    pub fn new_entity<T: 'static>(
        &mut self,
        build: impl FnOnce(&mut Context<T>) -> T,
    ) -> Entity<T> {
        self.app.new_entity(build)
    }

    pub fn read_entity<T: 'static, R>(&self, entity: &Entity<T>, f: impl FnOnce(&T) -> R) -> R {
        f(entity.read(&self.app))
    }

    pub fn update_entity<T: 'static, R>(
        &mut self,
        entity: &Entity<T>,
        f: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> R {
        self.intents_current = false;
        entity.update(&mut self.app, f)
    }

    pub fn bind_keys(&mut self, bindings: impl IntoIterator<Item = KeyBinding>) {
        self.app.bind_keys(bindings);
    }

    /// Mount `view` as the root [`Render`] view for this window host.
    pub fn mount_root_view<V: Render + 'static>(&mut self, view: &Entity<V>) {
        self.intents_current = false;
        self.window.set_root_view(AnyView::new(view.clone()));
    }

    /// Attach a platform swapchain surface from raw window and display handles.
    ///
    /// # Safety
    /// The caller must guarantee `raw_window_handle` and `raw_display_handle`
    /// remain valid until [`Self::detach_surface`] or [`Drop`] is called.
    pub unsafe fn attach_surface(
        &mut self,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        physical_size: PhysicalSize,
        scale_factor: f32,
    ) -> WgpuHostResult<()> {
        let clamped_scale = scale_factor.max(0.25);
        let size = PhysicalSize::new(physical_size.width.max(1), physical_size.height.max(1));
        {
            let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
            // SAFETY: upheld by the caller of `attach_surface`.
            unsafe {
                self.surface_slot.attach_surface(
                    ctx,
                    raw_window_handle,
                    raw_display_handle,
                    size,
                    clamped_scale,
                )?;
            }
        }
        self.sync_viewport_and_painter(size, clamped_scale);
        Ok(())
    }

    /// Attach an OpenHarmony `OHNativeWindow*` swapchain surface.
    ///
    /// # Safety
    /// `native_window` must remain valid until [`Self::detach_surface`] completes.
    pub unsafe fn attach_ohos_surface(
        &mut self,
        native_window: *mut c_void,
        physical_size: PhysicalSize,
        scale_factor: f32,
    ) -> WgpuHostResult<()> {
        let clamped_scale = scale_factor.max(0.25);
        let size = PhysicalSize::new(physical_size.width.max(1), physical_size.height.max(1));
        {
            let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
            // SAFETY: upheld by the caller of `attach_ohos_surface`.
            unsafe {
                self.surface_slot
                    .attach_ohos_surface(ctx, native_window, size, clamped_scale)?;
            }
        }
        self.sync_viewport_and_painter(size, clamped_scale);
        Ok(())
    }

    /// Detach the active swapchain surface while keeping the underlying [`GpuContext`] alive.
    pub fn detach_surface(&mut self) {
        if let Some(r) = &mut self.renderer {
            r.forget_frame();
        }
        self.surface_slot.detach_surface();
    }

    /// Resize physical dimensions and DPI scale factor across `Window`,
    /// `PainterSceneAdapter`, attached `SurfaceSlot`, and any offscreen target.
    pub fn resize(
        &mut self,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<()> {
        let clamped_scale = scale_factor.max(0.25);
        let size = PhysicalSize::new(physical_width.max(1), physical_height.max(1));
        // Window creation and display transitions often emit duplicate resizes.
        // Lost/outdated swapchains reconfigure through SurfaceSlot directly.
        if size == self.physical_size
            && clamped_scale == self.scale_factor
            && !self.is_device_lost()
        {
            return Ok(());
        }
        self.intents_current = false;
        if self.surface_slot.is_attached() {
            if let Some(ctx) = self.gpu.as_ref() {
                self.surface_slot.resize(ctx, size, clamped_scale)?;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.offscreen_target.is_some() {
            if let Some(ctx) = self.gpu.as_ref() {
                self.offscreen_target = Some(OffscreenTarget::new(ctx, size.width, size.height)?);
            }
        }
        self.sync_viewport_and_painter(size, clamped_scale);
        Ok(())
    }

    fn sync_viewport_and_painter(&mut self, size: PhysicalSize, scale: f32) {
        self.physical_size = size;
        self.scale_factor = scale;
        self.window
            .resize(size.width as f32 / scale, size.height as f32 / scale, scale);
        if (self.painter.dpi_scale() - scale).abs() > f32::EPSILON {
            let text_engine = Arc::clone(self.painter.text_engine());
            self.painter = PainterSceneAdapter::with_shared_text_engine(
                size.width,
                size.height,
                scale,
                text_engine,
            );
        } else {
            self.painter.resize(size.width, size.height);
        }
    }

    // --- Input & Accessibility Dispatch ---

    pub fn mouse_move(&mut self, position: Point2D, modifiers: Modifiers) -> bool {
        self.intents_current = false;
        self.window.dispatch_mouse_move(
            MouseMoveEvent {
                position,
                modifiers,
            },
            &mut self.app,
        )
    }

    /// Dispatch a pointer move and report whether hover or a listener may
    /// have changed the image. A listener may mutate state even when bubbling.
    pub fn pointer_moved(&mut self, position: Point2D, modifiers: Modifiers) -> bool {
        let changed = self
            .window
            .move_and_damage(
                MouseMoveEvent {
                    position,
                    modifiers,
                },
                &mut self.app,
            )
            .1;
        if changed {
            self.intents_current = false;
        }
        changed
    }

    pub fn mouse_down(
        &mut self,
        position: Point2D,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: u32,
    ) -> bool {
        self.intents_current = false;
        self.window.dispatch_mouse_down(
            MouseDownEvent {
                position,
                button,
                modifiers,
                click_count,
            },
            &mut self.app,
        )
    }

    pub fn mouse_up(
        &mut self,
        position: Point2D,
        button: MouseButton,
        modifiers: Modifiers,
    ) -> bool {
        self.intents_current = false;
        self.window.dispatch_mouse_up(
            MouseUpEvent {
                position,
                button,
                modifiers,
            },
            &mut self.app,
        )
    }

    pub fn click(&mut self, position: Point2D) -> bool {
        let down = self.mouse_down(position, MouseButton::Left, Modifiers::empty(), 1);
        let up = self.mouse_up(position, MouseButton::Left, Modifiers::empty());
        down || up
    }

    pub fn scroll_wheel(
        &mut self,
        position: Point2D,
        delta_x: f32,
        delta_y: f32,
        modifiers: Modifiers,
    ) -> bool {
        self.intents_current = false;
        self.window.dispatch_scroll_wheel(
            ScrollWheelEvent {
                position,
                delta_x,
                delta_y,
                modifiers,
            },
            &mut self.app,
        )
    }

    pub fn touch_event(&mut self, phase: crate::TouchPhase, position: Point2D) -> bool {
        self.intents_current = false;
        self.window.dispatch_touch(phase, position, &mut self.app)
    }

    pub fn set_display_metrics(&mut self, metrics: crate::DisplayMetrics) {
        self.intents_current = false;
        self.window.set_display_metrics(metrics);
    }

    pub fn wants_text_input(&self) -> bool {
        self.window.wants_text_input()
    }

    pub fn ime_cursor_rect(&self) -> Option<crate::Rect> {
        self.window.ime_cursor_rect()
    }

    pub fn set_ime_preedit(&mut self, text: Option<String>) {
        self.intents_current = false;
        self.window.set_ime_preedit(text);
    }

    pub fn ime_preedit(&self) -> Option<&str> {
        self.window.ime_preedit()
    }

    pub fn text_input(&mut self, text: &str) -> bool {
        self.intents_current = false;
        self.window.dispatch_text_input(text, &mut self.app)
    }

    pub fn key_down(&mut self, key: &str, modifiers: Modifiers, repeat: bool) -> bool {
        self.intents_current = false;
        self.window.dispatch_key_down(
            KeyDownEvent {
                keystroke: Keystroke::new(key, modifiers),
                raw_key: key.to_owned(),
                repeat,
            },
            &mut self.app,
        )
    }

    pub fn dispatch_action(&mut self, action: &dyn Action) -> bool {
        self.intents_current = false;
        self.window.dispatch_action(action, &mut self.app)
    }

    pub fn build_a11y_tree_update(&mut self) -> TreeUpdate {
        self.window.build_a11y_tree_update()
    }

    // --- DeviceLost Recovery ---

    /// Mark the underlying GPU device as lost (for driver resets, `webglcontextlost`,
    /// or deterministic recovery tests).
    pub fn mark_device_lost(&self, reason: impl Into<String>) {
        if let Some(ctx) = self.gpu.as_ref() {
            ctx.mark_device_lost(reason);
        }
    }

    /// Recover from a `DeviceLost` state on native platforms by recreating the
    /// `wgpu` device, `GpuRenderer`, and offscreen target (detaching stale surfaces).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn recover_device(&mut self) -> WgpuHostResult<u64> {
        let ctx = self.gpu.as_mut().ok_or(WgpuHostError::GpuNotInitialized)?;
        let new_epoch = ctx.recover()?;
        self.renderer = Some(GpuRenderer::new(ctx));
        if self.surface_slot.is_attached() {
            let _ = self
                .surface_slot
                .resize(ctx, self.physical_size, self.scale_factor);
        }
        if self.offscreen_target.is_some() {
            self.offscreen_target = Some(OffscreenTarget::new(
                ctx,
                self.physical_size.width,
                self.physical_size.height,
            )?);
        }
        self.device_recovery_count += 1;
        Ok(new_epoch)
    }

    /// Asynchronously recover from a `DeviceLost` state (works on `wasm32` and native).
    pub async fn recover_device_async(&mut self) -> WgpuHostResult<u64> {
        let ctx = self.gpu.as_mut().ok_or(WgpuHostError::GpuNotInitialized)?;
        let new_epoch = ctx.recover_async().await?;
        self.renderer = Some(GpuRenderer::new(ctx));
        if self.surface_slot.is_attached() {
            let _ = self
                .surface_slot
                .resize(ctx, self.physical_size, self.scale_factor);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.offscreen_target.is_some() {
            self.offscreen_target = Some(OffscreenTarget::new(
                ctx,
                self.physical_size.width,
                self.physical_size.height,
            )?);
        }
        self.device_recovery_count += 1;
        Ok(new_epoch)
    }

    // --- Frame Recording & Presentation ---

    /// Run `jian-ui`'s 3-phase pipeline (`request_layout -> prepaint -> paint`)
    /// into a [`RenderScene`] and return the scene plus [`FrameReport`].
    pub fn render_scene(&mut self) -> WgpuHostResult<(RenderScene, FrameReport)> {
        let (scene, portals) = self.record_scene()?;
        Ok((scene, self.frame_report(portals, false)))
    }

    fn record_scene(&mut self) -> WgpuHostResult<(RenderScene, usize)> {
        self.intents_current = false;
        if let (Some(renderer), Some(gpu)) = (&self.renderer, &self.gpu) {
            self.painter
                .set_resident_cached_layers(renderer.cached_layer_keys());
            self.painter
                .set_max_cached_layer_edge_px(renderer.max_cached_layer_edge_px(gpu));
        } else {
            self.painter.set_resident_cached_layers([]);
        }
        self.painter.set_clear_color(self.clear_color);
        let deferred_portal_count = self
            .window
            .render_root_view(&mut self.app, &mut self.painter)?;
        // Views lay out and paint in logical px; the targets are physical.
        let scene = self.painter.take_scene().into_dpi_scaled(self.scale_factor);
        self.frame_count += 1;
        self.intents_current = self.window.agent_bindings.is_some();
        Ok((scene, deferred_portal_count))
    }

    fn frame_report(&self, deferred_portal_count: usize, recovered_device: bool) -> FrameReport {
        FrameReport {
            frame_index: self.frame_count,
            physical_size: self.physical_size,
            scale_factor: self.scale_factor,
            deferred_portal_count,
            device_epoch: self.device_epoch(),
            recovered_device,
            a11y_tree: self.window.build_a11y_tree_update(),
        }
    }

    /// Render an entire 3D view with no 2D overlay. Keep the
    /// premultiplied, CPU-readable frame alive until the consumer is done.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_viewport_rgba8(
        &mut self,
        scene: &crate::scene3d::Scene3d,
    ) -> WgpuHostResult<jian_gpu::offscreen::CaptureFrame> {
        if self.is_device_lost() {
            let _ = self.recover_device()?;
        }
        let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
        let renderer = self
            .renderer
            .as_mut()
            .ok_or(WgpuHostError::GpuNotInitialized)?;
        Ok(renderer.render_viewport_rgba8(
            ctx,
            scene,
            self.physical_size.width,
            self.physical_size.height,
        )?)
    }
    /// Render the mounted root view to the headless [`OffscreenTarget`] and read
    /// back tightly-packed RGBA8 pixels (auto-recovering if `DeviceLost` is set).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_offscreen_rgba8(&mut self) -> WgpuHostResult<(FrameReport, Vec<u8>)> {
        let (report, pixels) = self.render_offscreen_frame()?;
        let owned = match pixels {
            jian_gpu::offscreen::CaptureFrame::Owned(v) => v,
            mapped => mapped.to_vec(),
        };
        Ok((report, owned))
    }
    /// Capture a full UI frame. A mapped row-aligned frame can be consumed
    /// directly by an encoder without allocating a second image.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_offscreen_frame(
        &mut self,
    ) -> WgpuHostResult<(FrameReport, jian_gpu::offscreen::CaptureFrame)> {
        let mut recovered = false;
        if self.is_device_lost() {
            let _ = self.recover_device()?;
            recovered = true;
        }
        if self.offscreen_target.is_none() {
            return Err(WgpuHostError::OffscreenNotInitialized);
        }

        let (scene, mut report) = self.render_scene()?;
        report.recovered_device = recovered;
        report.device_epoch = self.device_epoch();

        let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
        let renderer = self
            .renderer
            .as_mut()
            .ok_or(WgpuHostError::GpuNotInitialized)?;
        let target = self
            .offscreen_target
            .as_ref()
            .ok_or(WgpuHostError::OffscreenNotInitialized)?;

        let rgba8 = renderer.capture_ui(ctx, target, scene)?;
        Ok((report, rgba8))
    }
}
