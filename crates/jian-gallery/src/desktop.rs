//! Desktop `winit` + `jian_ui::WgpuWindowHost` runner for Gallery 2.0
//! (`jian-ui` + all 25 `jian-kit` components + live `OpDslView`).

#[cfg(target_os = "linux")]
mod x11;
use std::rc::Rc;
use std::time::Instant;

use jian_gpu::GpuConfig;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use jian_ui::wgpu_host::PreparedWindow;
use jian_ui::{Modifiers, MouseButton as UiMouseButton, Point2D, WgpuHostError, WgpuWindowHost};
use thiserror::Error;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::gallery_shell::Gallery2App;
use crate::mobile_demo::{self, MobileDemo};
use jian_ui::Entity;

#[derive(Debug, Error)]
enum DesktopGalleryError {
    #[error("winit window handle unavailable: {0}")]
    WindowHandle(String),
    #[error("wgpu window host error: {0}")]
    Host(#[from] WgpuHostError),
}

/// Launch the interactive desktop Gallery 2.0 window backed by [`WgpuWindowHost`].
pub fn run() -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.warm_layers = true;
    app.launch()
}

/// Launch the Liquid Glass mobile demo in a phone-sized window, looping its tour.
pub fn run_mobile() -> Result<(), winit::error::EventLoopError> {
    DesktopGallery::new(Some(Instant::now())).launch()
}

/// Launch the interactive 3D island with the same host as the rest of the gallery.
pub fn run_island() -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.island = Some((Instant::now(), None));
    app.launch()
}

pub fn run_mochi() -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.mochi = Some((Instant::now(), None));
    let mut args = std::env::args_os().skip_while(|s| s != "--mochi");
    app.model_file = args.nth(1).map(std::path::PathBuf::from);
    app.launch()
}

/// Launch an application root with the same desktop integration as Gallery.
/// On software X11, mounting can precede GPU initialization. Layout, input
/// and fonts are available immediately. Non-raster content activates wgpu.
pub fn run_view(
    title: impl Into<String>,
    mount: fn(&mut WgpuWindowHost),
) -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.custom = Some((title.into(), mount));
    app.launch()
}

/// Launch a view that expects to use GPU layers. On software X11, start
/// preparing Vulkan after the first raster presentation. Other platforms
/// already prepare the graphics device at launch.
pub fn run_view_with_gpu_warmup(
    title: impl Into<String>,
    mount: fn(&mut WgpuWindowHost),
) -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.custom = Some((title.into(), mount));
    app.warm_layers = true;
    app.launch()
}

type CustomRoot = (String, fn(&mut WgpuWindowHost));

struct DesktopGallery {
    #[cfg(target_os = "macos")]
    metal_transactions: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    preparing: Option<std::thread::JoinHandle<Result<PreparedWindow, jian_gpu::GpuError>>>,
    #[cfg(target_os = "linux")]
    display: Option<x11::LocalDisplay>,
    #[cfg(target_os = "linux")]
    raster: Option<x11::Presenter>,
    warm_layers: bool,
    custom: Option<CustomRoot>,
    mochi: Option<(Instant, Option<Entity<crate::mochi::Mochi>>)>,
    island: Option<(Instant, Option<Entity<crate::island::Island>>)>,
    model_file: Option<std::path::PathBuf>,
    model_modified: Option<std::time::SystemTime>,
    next_poll: Instant,
    occluded: bool,
    host: Option<WgpuWindowHost>,
    /// Mobile demo mode: when its tour started, and the mounted demo.
    mobile: Option<(Instant, Option<Entity<MobileDemo>>)>,
    window: Option<Rc<Window>>,
    size: (u32, u32),
    scale: f64,
    cursor: Point2D,
    ime_enabled: bool,
    ime_rect: Option<jian_ui::Rect>,
    modifiers: Modifiers,
}

impl DesktopGallery {
    fn new(mobile_since: Option<Instant>) -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            preparing: None,
            #[cfg(target_os = "macos")]
            metal_transactions: false,
            host: None,
            island: None,
            #[cfg(target_os = "linux")]
            display: None,
            #[cfg(target_os = "linux")]
            raster: None,
            warm_layers: false,
            custom: None,
            mochi: None,
            model_file: None,
            model_modified: None,
            next_poll: Instant::now(),
            occluded: false,
            mobile: mobile_since.map(|start| (start, None)),
            window: None,
            size: (1180, 820),
            scale: 1.0,
            ime_enabled: false,
            ime_rect: None,
            cursor: Point2D::new(0.0, 0.0),
            modifiers: Modifiers::empty(),
        }
    }

    fn gpu_config() -> GpuConfig {
        GpuConfig {
            label: "jian-gallery2-wgpu".to_owned(),
            ..GpuConfig::headless()
        }
    }

    fn launch(mut self) -> Result<(), winit::error::EventLoopError> {
        #[cfg(target_os = "macos")]
        if std::env::var_os("WGPU_BACKEND").is_none() {
            // Only the default Metal path gets a worker. No OS handles, App,
            // user closures, or event-loop objects are sent to another thread.
            self.preparing = std::thread::Builder::new()
                .name("jian-window-prep".into())
                .spawn(|| {
                    PreparedWindow::for_surface(
                        Self::gpu_config(),
                        jian_gpu::SurfaceFormat::Bgra8Unorm,
                    )
                })
                .ok();
        }
        #[cfg(target_os = "linux")]
        if self.event_driven() {
            self.display = x11::LocalDisplay::software();
        }
        #[cfg(target_os = "linux")]
        if let Some(config) =
            vulkan_preparation(Self::gpu_config()).filter(|_| self.display.is_none())
        {
            // Vulkan can open a device without a display. Start loading the
            // driver and fonts while winit opens X11/Wayland. No OS handles
            // cross threads, and an EGL fallback must stay on the UI thread.
            self.preparing = std::thread::Builder::new()
                .name("jian-vulkan-prep".into())
                .spawn(move || PreparedWindow::new(config))
                .ok();
        }
        let event_loop = EventLoop::new()?;
        event_loop.set_control_flow(ControlFlow::Wait);
        #[cfg(target_os = "linux")]
        if let Some(display) = self.display.as_mut() {
            display.wake = Some(event_loop.create_proxy());
        }
        #[cfg(target_os = "macos")]
        {
            // winit 0.30's AppKit backend explicitly activates pre-existing
            // windows in applicationDidFinishLaunching. Keep this one early
            // call Mac-only, on the main thread. Retry in resumed on failure.
            #[allow(
                deprecated,
                reason = "overlap AppKit launch with first-window setup on macOS"
            )]
            if let Ok(window) = event_loop.create_window(self.attributes().with_visible(false)) {
                show_first_window(&window);
                self.install_window(window);
            }
        }
        event_loop.run_app(&mut self)
    }

    fn attributes(&self) -> WindowAttributes {
        if let Some((title, _)) = &self.custom {
            Window::default_attributes()
                .with_title(title)
                .with_inner_size(LogicalSize::new(900., 640.))
        } else if self.mochi.is_some() {
            Window::default_attributes()
                .with_title("跳跳云朵岛 · Jian UI")
                .with_min_inner_size(LogicalSize::new(830., 540.))
                .with_inner_size(LogicalSize::new(1120., 740.))
        } else if self.island.is_some() {
            Window::default_attributes()
                .with_title("爱心门 · Jian UI 3D")
                .with_min_inner_size(LogicalSize::new(440., 420.))
                .with_inner_size(LogicalSize::new(1120., 770.))
        } else if self.mobile.is_some() {
            Window::default_attributes()
                .with_title("Liquid Glass — Jian mobile demo")
                .with_inner_size(LogicalSize::new(
                    f64::from(mobile_demo::SCREEN.0),
                    f64::from(mobile_demo::SCREEN.1),
                ))
                .with_resizable(false)
        } else {
            Window::default_attributes()
                .with_title("Jian Gallery 2.0 (jian-ui + jian-kit + OpDslView)")
                .with_inner_size(LogicalSize::new(1180.0, 820.0))
        }
    }

    fn install_window(&mut self, window: Window) {
        self.scale = window.scale_factor();
        let size = window.inner_size();
        self.size = (size.width.max(1), size.height.max(1));
        self.window = Some(Rc::new(window));
    }

    fn create_host(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<WgpuWindowHost, WgpuHostError> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(worker) = self.preparing.take() {
            if let Ok(Ok(resources)) = worker.join() {
                return Ok(resources.into_host(width, height, scale));
            }
            // A worker failure must not prevent the existing synchronous
            // initialization path from trying the device on its owning thread.
        }
        WgpuWindowHost::new_native(Self::gpu_config(), width, height, scale)
    }

    fn logical_point(&self, p: PhysicalPosition<f64>) -> Point2D {
        Point2D::new((p.x / self.scale) as f32, (p.y / self.scale) as f32)
    }

    fn init_or_resize_host(&mut self) -> Result<(), DesktopGalleryError> {
        let Some(window) = self.window.clone() else {
            return Ok(());
        };
        let width = self.size.0.max(1);
        let height = self.size.1.max(1);
        // The mobile demo is a fixed 390 x 844 screen: scale it to fit the window
        // macOS actually gave us (it shrinks windows taller than the display).
        let scale = if self.mobile.is_some() {
            let (sw, sh) = mobile_demo::SCREEN;
            (width as f32 / sw).min(height as f32 / sh).max(0.25)
        } else {
            self.scale.max(0.25) as f32
        };

        if let Some(host) = self.host.as_mut() {
            host.resize(width, height, scale)?;
            return Ok(());
        }

        let init = std::env::var_os("JIAN_TRACE_PRESENT").map(|_| Instant::now());
        #[cfg(target_os = "linux")]
        if let Some(display) = self.display.take() {
            self.raster = x11::Presenter::open(display, &window, self.warm_layers);
            if std::env::var_os("JIAN_TRACE_PRESENT").is_some() {
                eprintln!("jian-display native_x11={}", self.raster.is_some());
            }
        }
        #[cfg(target_os = "linux")]
        let raster = self.raster.is_some();
        #[cfg(not(target_os = "linux"))]
        let raster = false;
        #[cfg(target_os = "linux")]
        let mut host = match self.raster.as_mut() {
            Some(presenter) => presenter.create_host(width, height, scale),
            None => self.create_host(width, height, scale)?,
        };
        #[cfg(not(target_os = "linux"))]
        let mut host = self.create_host(width, height, scale)?;
        let ready = init.map(|t| t.elapsed().as_micros()).unwrap_or_default();
        // Reuse unchanged layout nodes by default. Custom roots can opt out at mount.
        host.window_mut().set_incremental_layout(true);
        if let Some((_, mount)) = &self.custom {
            mount(&mut host);
        } else if let Some((_, demo)) = self.mochi.as_mut() {
            let root = host.new_entity(|_| crate::mochi::Mochi::default());
            host.mount_root_view(&root);
            *demo = Some(root);
        } else if let Some((_, demo)) = self.island.as_mut() {
            let root = host.new_entity(|_| crate::island::Island::default());
            host.mount_root_view(&root);
            *demo = Some(root);
        } else if let Some((_, demo)) = self.mobile.as_mut() {
            let root = host.new_entity(|_| MobileDemo::default());
            host.mount_root_view(&root);
            host.set_clear_color(jian_ui::Color::rgb_u8(248, 248, 249));
            *demo = Some(root);
        } else {
            let root = host.new_entity(|cx| {
                Gallery2App::new(cx).expect("load built-in Gallery 2.0 .op showcase")
            });
            host.mount_root_view(&root);
        }

        host.set_event_driven_surface(self.event_driven());
        if !raster {
            Self::attach(&window, &mut host)?;
        }
        #[cfg(target_os = "macos")]
        {
            // SAFETY: called by winit on the AppKit thread after attachment,
            // before the first draw. Our window owns its CAMetalLayer.
            self.metal_transactions =
                self.event_driven() && unsafe { host.enable_metal_transactions() };
        }
        if let Some(t) = init {
            let elapsed = t.elapsed().as_micros();
            eprintln!(
                "jian-init host_us={ready} mount_attach_us={} total_us={elapsed}",
                elapsed - ready
            );
        }
        self.host = Some(host);
        Ok(())
    }

    fn attach(window: &Window, host: &mut WgpuWindowHost) -> Result<(), DesktopGalleryError> {
        let win_handle = window
            .window_handle()
            .map_err(|err| DesktopGalleryError::WindowHandle(err.to_string()))?;
        let disp_handle = window
            .display_handle()
            .map_err(|err| DesktopGalleryError::WindowHandle(err.to_string()))?;
        // SAFETY: `DesktopGallery` drops `host` (which detaches the surface) before `window`.
        unsafe {
            host.attach_surface(
                win_handle.as_raw(),
                disp_handle.as_raw(),
                host.physical_size(),
                host.scale_factor(),
            )?;
        }
        Ok(())
    }

    fn event_driven(&self) -> bool {
        self.mochi.is_none() && self.island.is_none() && self.mobile.is_none()
    }

    fn request_redraw(&self) {
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    fn redraw(&mut self) {
        if self.occluded {
            return;
        }
        let Some(host) = self.host.as_mut() else {
            return;
        };
        let mut animate = false;
        if let Some((start, Some(game))) = self.mochi.as_ref() {
            if Instant::now() >= self.next_poll {
                self.next_poll = Instant::now() + std::time::Duration::from_millis(500);
                if let Some(path) = &self.model_file {
                    let modified = Some(
                        path.metadata()
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH),
                    );
                    if self.model_modified != modified {
                        let loaded = std::fs::read(path)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| host.update_entity(game, |g, _| g.load_glb(&bytes)));
                        if let Err(e) = loaded {
                            eprintln!("Jian model {}: {e}", path.display());
                        }
                        self.model_modified = modified;
                    }
                }
            }
            host.update_entity(game, |game, cx| {
                game.tick(start.elapsed().as_secs_f32());
                cx.notify();
            });
            animate = true;
        }
        if let Some((start, Some(game))) = self.island.as_ref() {
            host.update_entity(game, |game, cx| {
                game.set_time(start.elapsed().as_secs_f32());
                cx.notify();
            });
            animate = true;
        }
        // The mobile demo plays on the clock and keeps asking for frames.
        if let Some((start, Some(demo))) = self.mobile.as_ref() {
            let t = start.elapsed().as_secs_f32() % mobile_demo::duration();
            host.update_entity(demo, |d, cx| {
                d.t = t;
                cx.notify();
            });
            animate = true;
        }
        let window_ref = self.window.as_deref();
        let notify = || {
            if let Some(win) = window_ref {
                win.pre_present_notify();
            }
        };
        #[cfg(target_os = "linux")]
        let result = match (self.raster.as_mut(), window_ref) {
            (Some(raster), Some(window)) => {
                let draw = raster.draw(host, window);
                if host.is_surface_attached() {
                    self.raster = None;
                }
                draw
            }
            _ => host
                .draw_if_visible(notify)
                .map_err(DesktopGalleryError::from),
        };
        #[cfg(not(target_os = "linux"))]
        let result = host.draw_if_visible(notify);
        match result {
            // Wait for the OS to expose the window instead of spinning on
            // a swapchain that cannot produce a drawable yet.
            Ok(false) => return,
            Err(err) => eprintln!("jian-gallery: WgpuWindowHost present failed: {err}"),
            Ok(true) => {
                if let Some(win) = window_ref {
                    let enabled = host.wants_text_input();
                    if enabled != self.ime_enabled {
                        win.set_ime_allowed(enabled);
                        self.ime_enabled = enabled;
                        self.ime_rect = None;
                    }
                    if enabled {
                        if let Some(rect) =
                            host.ime_cursor_rect().filter(|r| Some(*r) != self.ime_rect)
                        {
                            win.set_ime_cursor_area(
                                winit::dpi::LogicalPosition::new(rect.origin.x, rect.origin.y),
                                LogicalSize::new(rect.size.x.max(1.), rect.size.y.max(1.)),
                            );
                            self.ime_rect = Some(rect);
                        }
                    }
                }
                // Commit the frame now rather than queueing another redraw.
                // Avoid flushing work for skipped frames and continuous demos.
                #[cfg(target_os = "macos")]
                if self.metal_transactions {
                    objc2_quartz_core::CATransaction::flush();
                }
            }
        }
        if animate {
            self.request_redraw();
        }
    }
}

impl ApplicationHandler for DesktopGallery {
    #[cfg(target_os = "linux")]
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, (): ()) {
        if self
            .raster
            .as_mut()
            .is_some_and(x11::Presenter::worker_finished)
        {
            self.request_redraw();
        }
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let window = event_loop
                .create_window(self.attributes())
                .expect("create jian-gallery window");
            self.install_window(window);
        }
        if self.host.is_some() {
            // AppKit may deliver a resize before the first Resumed event.
            self.request_redraw();
            return;
        }
        if let Err(err) = self.init_or_resize_host() {
            eprintln!("jian-gallery: WgpuWindowHost init failed: {err}");
        }
        self.request_redraw();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: winit::event::WindowEvent,
    ) {
        match event {
            winit::event::WindowEvent::CloseRequested => {
                if let Some(mut host) = self.host.take() {
                    host.detach_surface();
                }
                event_loop.exit();
            }
            winit::event::WindowEvent::Resized(size) => {
                self.size = (size.width.max(1), size.height.max(1));
                if let Err(err) = self.init_or_resize_host() {
                    eprintln!("jian-gallery: resize failed: {err}");
                }
                self.request_redraw();
            }
            winit::event::WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor;
                if let Err(err) = self.init_or_resize_host() {
                    eprintln!("jian-gallery: scale change failed: {err}");
                }
                self.request_redraw();
            }
            winit::event::WindowEvent::Occluded(hidden) => {
                self.occluded = hidden;
                if !hidden {
                    self.request_redraw();
                }
            }
            winit::event::WindowEvent::RedrawRequested => self.redraw(),
            winit::event::WindowEvent::CursorMoved { position, .. } => {
                self.cursor = self.logical_point(position);
                if self
                    .host
                    .as_mut()
                    .is_some_and(|host| host.pointer_moved(self.cursor, self.modifiers))
                {
                    self.request_redraw();
                }
            }
            winit::event::WindowEvent::MouseInput { state, button, .. } => {
                let ui_btn = match button {
                    MouseButton::Left => UiMouseButton::Left,
                    MouseButton::Right => UiMouseButton::Right,
                    MouseButton::Middle => UiMouseButton::Middle,
                    _ => return,
                };
                if let Some(host) = self.host.as_mut() {
                    match state {
                        ElementState::Pressed => {
                            host.mouse_down(self.cursor, ui_btn, self.modifiers, 1);
                        }
                        ElementState::Released => {
                            if let Some((_, Some(game))) = &self.mochi {
                                host.update_entity(game, |g, _| g.stop_drag());
                            }
                            host.mouse_up(self.cursor, ui_btn, self.modifiers);
                        }
                    }
                }
                self.request_redraw();
            }
            winit::event::WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 28.0, -y * 28.0),
                    MouseScrollDelta::PixelDelta(p) => {
                        ((p.x / self.scale) as f32, -(p.y / self.scale) as f32)
                    }
                };
                if let Some(host) = self.host.as_mut() {
                    host.scroll_wheel(self.cursor, dx, dy, self.modifiers);
                }
                self.request_redraw();
            }
            winit::event::WindowEvent::DroppedFile(path) if self.mochi.is_some() => {
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
                {
                    self.model_file = Some(path);
                    self.model_modified = None;
                    self.next_poll = Instant::now();
                    self.request_redraw();
                }
            }
            winit::event::WindowEvent::ModifiersChanged(event) => {
                self.modifiers = ui_modifiers(event.state());
            }
            winit::event::WindowEvent::Ime(event) => {
                use winit::event::Ime;
                if let Some(host) = self.host.as_mut() {
                    match event {
                        Ime::Preedit(value, _) if self.ime_enabled => {
                            let value = (!value.is_empty()).then_some(value);
                            if host.ime_preedit() == value.as_deref() {
                                return;
                            }
                            host.set_ime_preedit(value);
                        }
                        Ime::Commit(text) if self.ime_enabled => {
                            host.text_input(&text);
                        }
                        Ime::Disabled if host.ime_preedit().is_some() => host.set_ime_preedit(None),
                        _ => return,
                    }
                    self.request_redraw();
                }
            }
            winit::event::WindowEvent::Focused(false) => {
                if let Some(host) = self
                    .host
                    .as_mut()
                    .filter(|host| host.ime_preedit().is_some())
                {
                    host.set_ime_preedit(None);
                    self.request_redraw();
                }
                self.modifiers = Modifiers::empty();
                if let (Some(host), Some((_, Some(game)))) = (&mut self.host, &self.mochi) {
                    host.update_entity(game, |g, _| g.cancel());
                }
            }
            winit::event::WindowEvent::KeyboardInput { event, .. }
                if self.mochi.is_some() && !event.repeat =>
            {
                use winit::keyboard::{KeyCode::*, PhysicalKey};
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let key = match code {
                    KeyW | ArrowUp => "w",
                    KeyS | ArrowDown => "s",
                    KeyA | ArrowLeft => "a",
                    KeyD | ArrowRight => "d",
                    KeyQ => "q",
                    KeyE => "e",
                    Space => "space",
                    KeyR => "r",
                    KeyV => "v",
                    _ => return,
                };
                if let (Some(host), Some((_, Some(game)))) = (&mut self.host, &self.mochi) {
                    host.update_entity(game, |g, _| {
                        g.key(key, event.state == ElementState::Pressed)
                    });
                    self.request_redraw();
                }
            }
            winit::event::WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed =>
            {
                if let (Some(key), Some(host)) = (ui_key(&event.logical_key), self.host.as_mut()) {
                    let handled = host.key_down(key, self.modifiers, event.repeat);
                    let immediate = cfg!(target_os = "linux") && handled && !event.repeat;
                    if immediate && !host.is_surface_attached() {
                        self.redraw();
                    } else {
                        self.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}

// Limit speculative initialization to Vulkan. If another backend was
// selected explicitly or preparation fails, create_host uses the full
// original configuration on the window thread, including GL fallback.
#[cfg(any(target_os = "linux", test))]
fn vulkan_preparation(mut config: GpuConfig) -> Option<GpuConfig> {
    use jian_gpu::wgpu::Backends;
    let (primary, force_fallback) = config.adapter_attempts().into_iter().next()?;
    if force_fallback || !primary.contains(Backends::VULKAN) {
        return None;
    }
    config.backends = Some(Backends::VULKAN);
    config.allow_software_fallback = false;
    Some(config)
}

#[test]
fn vulkan_worker_never_creates_a_gl_context() {
    use jian_gpu::wgpu::Backends;
    let mut config = GpuConfig {
        backends: Some(Backends::GL),
        ..GpuConfig::headless()
    };
    assert!(vulkan_preparation(config.clone()).is_none());
    config.backends = Some(Backends::GL | Backends::VULKAN);
    let worker = vulkan_preparation(config.clone()).unwrap();
    assert_eq!(worker.adapter_attempts(), vec![(Backends::VULKAN, false)]);
    config.force_fallback_adapter = true;
    assert!(vulkan_preparation(config).is_none());
}

// Set the behavior before ordering the real, decorated window on screen.
// A missing native handle must never leave the winit window hidden.
#[cfg(target_os = "macos")]
fn show_first_window(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowAnimationBehavior};
    use winit::raw_window_handle::RawWindowHandle;
    if let Ok(handle) = window.window_handle() {
        if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
            // SAFETY: the borrowed AppKit handle is a live NSView owned by
            // the window, and this runs on the main thread only.
            let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
            if let Some(native) = view.window() {
                // SAFETY: the window is not yet visible. No layer or view is replaced.
                unsafe { native.setAnimationBehavior(NSWindowAnimationBehavior::None) };
            }
        }
    }
    window.set_visible(true);
}

fn ui_modifiers(state: ModifiersState) -> Modifiers {
    let mut result = Modifiers::empty();
    result.set(Modifiers::SHIFT, state.shift_key());
    result.set(Modifiers::CONTROL, state.control_key());
    result.set(Modifiers::ALT, state.alt_key());
    result.set(Modifiers::META, state.super_key());
    result
}

// Keep the original character for text entry. Keystroke normalizes the lookup key.
fn ui_key(key: &Key) -> Option<&str> {
    match key {
        Key::Named(key) => Some(match key {
            NamedKey::Tab => "tab",
            NamedKey::Enter => "enter",
            NamedKey::Escape => "escape",
            NamedKey::Space => "space",
            NamedKey::Backspace => "backspace",
            NamedKey::Delete => "delete",
            NamedKey::ArrowUp => "arrowup",
            NamedKey::ArrowDown => "arrowdown",
            NamedKey::ArrowLeft => "arrowleft",
            NamedKey::ArrowRight => "arrowright",
            NamedKey::Home => "home",
            NamedKey::End => "end",
            NamedKey::PageUp => "pageup",
            NamedKey::PageDown => "pagedown",
            _ => return None,
        }),
        Key::Character(text) if !text.is_empty() => Some(text.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use jian_ui::Keystroke;

    #[test]
    fn shortcut_modifiers_and_whitespace_survive_the_desktop_bridge() {
        for key in [Key::Named(NamedKey::Space), Key::Character(" ".into())] {
            let mods = ui_modifiers(ModifiersState::SHIFT | ModifiersState::SUPER);
            let stroke = Keystroke::new(ui_key(&key).unwrap(), mods);
            assert_eq!(stroke, Keystroke::parse("cmd-shift-space").unwrap());
        }
        assert_eq!(ui_key(&Key::Character("A".into())), Some("A"));
        assert_eq!(ui_key(&Key::Named(NamedKey::Delete)), Some("delete"));
        assert_eq!(ui_key(&Key::Named(NamedKey::Home)), Some("home"));
        assert_eq!(ui_key(&Key::Named(NamedKey::Shift)), None);
        assert_eq!(
            ui_modifiers(ModifiersState::ALT | ModifiersState::CONTROL),
            Modifiers::ALT | Modifiers::CONTROL
        );
    }
}
