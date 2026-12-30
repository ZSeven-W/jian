//! Desktop `winit` + `jian_ui::WgpuWindowHost` runner for Gallery 2.0
//! (`jian-ui` + all 25 `jian-kit` components + live `OpDslView`).

use std::rc::Rc;
use std::time::Instant;

use jian_gpu::{GpuConfig, PhysicalSize};
use jian_ui::{Modifiers, MouseButton as UiMouseButton, Point2D, WgpuHostError, WgpuWindowHost};
use thiserror::Error;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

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
    let event_loop = EventLoop::new()?;
    let mut app = DesktopGallery::new(None);
    event_loop.run_app(&mut app)
}

/// Launch the Liquid Glass mobile demo in a phone-sized window, looping its tour.
pub fn run_mobile() -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    let mut app = DesktopGallery::new(Some(Instant::now()));
    event_loop.run_app(&mut app)
}

/// Launch the interactive 3D island with the same host as the rest of the gallery.
pub fn run_island() -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    let mut app = DesktopGallery::new(None);
    app.island = Some((Instant::now(), None));
    event_loop.run_app(&mut app)
}

pub fn run_mochi() -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    let mut app = DesktopGallery::new(None);
    app.mochi = Some((Instant::now(), None));
    let mut args = std::env::args_os().skip_while(|s| s != "--mochi");
    app.model_file = args.nth(1).map(std::path::PathBuf::from);
    event_loop.run_app(&mut app)
}

/// Launch an application root with the same desktop integration as Gallery.
pub fn run_view(
    title: impl Into<String>,
    mount: fn(&mut WgpuWindowHost),
) -> Result<(), winit::error::EventLoopError> {
    let mut app = DesktopGallery::new(None);
    app.custom = Some((title.into(), mount));
    EventLoop::new()?.run_app(&mut app)
}
type CustomRoot = (String, fn(&mut WgpuWindowHost));

struct DesktopGallery {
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
}

impl DesktopGallery {
    fn new(mobile_since: Option<Instant>) -> Self {
        Self {
            host: None,
            island: None,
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
            cursor: Point2D::new(0.0, 0.0),
        }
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

        let mut config = GpuConfig::headless();
        config.label = "jian-gallery2-wgpu".to_owned();
        let mut host = WgpuWindowHost::new_native(config, width, height, scale)?;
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
                PhysicalSize::new(width, height),
                scale,
            )?;
        }
        self.host = Some(host);
        Ok(())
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
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        if let Some((start, Some(game))) = self.island.as_ref() {
            host.update_entity(game, |game, cx| {
                game.set_time(start.elapsed().as_secs_f32());
                cx.notify();
            });
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        // The mobile demo plays on the clock and keeps asking for frames.
        if let Some((start, Some(demo))) = self.mobile.as_ref() {
            let t = start.elapsed().as_secs_f32() % mobile_demo::duration();
            host.update_entity(demo, |d, cx| {
                d.t = t;
                cx.notify();
            });
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
        }
        let window_ref = self.window.as_deref();
        if let Err(err) = host.present_surface_frame(|| {
            if let Some(win) = window_ref {
                win.pre_present_notify();
            }
        }) {
            eprintln!("jian-gallery: WgpuWindowHost present failed: {err}");
        }
    }
}

impl ApplicationHandler for DesktopGallery {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Wait);
        let attrs = if let Some((title, _)) = &self.custom {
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
        };
        let window = event_loop
            .create_window(attrs)
            .expect("create jian-gallery window");
        self.scale = window.scale_factor();
        let size = window.inner_size();
        self.size = (size.width.max(1), size.height.max(1));
        self.window = Some(Rc::new(window));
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
                if let Some(host) = self.host.as_mut() {
                    host.mouse_move(self.cursor, Modifiers::empty());
                }
                self.request_redraw();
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
                            host.mouse_down(self.cursor, ui_btn, Modifiers::empty(), 1);
                        }
                        ElementState::Released => {
                            if let Some((_, Some(game))) = &self.mochi {
                                host.update_entity(game, |g, _| g.stop_drag());
                            }
                            host.mouse_up(self.cursor, ui_btn, Modifiers::empty());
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
                    host.scroll_wheel(self.cursor, dx, dy, Modifiers::empty());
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
            winit::event::WindowEvent::Focused(false) => {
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
                let key_str = match event.logical_key {
                    Key::Named(NamedKey::Tab) => Some("tab".to_owned()),
                    Key::Named(NamedKey::Enter) => Some("enter".to_owned()),
                    Key::Named(NamedKey::Escape) => Some("escape".to_owned()),
                    Key::Named(NamedKey::Backspace) => Some("backspace".to_owned()),
                    Key::Named(NamedKey::ArrowUp) => Some("arrowup".to_owned()),
                    Key::Named(NamedKey::ArrowDown) => Some("arrowdown".to_owned()),
                    Key::Named(NamedKey::ArrowLeft) => Some("arrowleft".to_owned()),
                    Key::Named(NamedKey::ArrowRight) => Some("arrowright".to_owned()),
                    Key::Character(ref s) if !s.is_empty() => Some(s.to_string()),
                    _ => None,
                };
                if let (Some(key), Some(host)) = (key_str, self.host.as_mut()) {
                    host.key_down(&key, Modifiers::empty(), event.repeat);
                    self.request_redraw();
                }
            }
            _ => {}
        }
    }
}
