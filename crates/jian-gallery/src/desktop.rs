//! Desktop `winit` + `jian_ui::WgpuWindowHost` runner for Gallery 2.0
//! (`jian-ui` + all 25 `jian-kit` components + live `OpDslView`).

use std::rc::Rc;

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
    let mut app = DesktopGallery::new();
    event_loop.run_app(&mut app)
}

struct DesktopGallery {
    host: Option<WgpuWindowHost>,
    window: Option<Rc<Window>>,
    size: (u32, u32),
    scale: f64,
    cursor: Point2D,
}

impl DesktopGallery {
    fn new() -> Self {
        Self {
            host: None,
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
        let scale = self.scale.max(0.25) as f32;

        if let Some(host) = self.host.as_mut() {
            host.resize(width, height, scale)?;
            return Ok(());
        }

        let mut config = GpuConfig::headless();
        config.label = "jian-gallery2-wgpu".to_owned();
        let mut host = WgpuWindowHost::new_native(config, width, height, scale)?;
        let root = host
            .new_entity(|cx| Gallery2App::new(cx).expect("load built-in Gallery 2.0 .op showcase"));
        host.mount_root_view(&root);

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
        let Some(host) = self.host.as_mut() else {
            return;
        };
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
        let attrs = Window::default_attributes()
            .with_title("Jian Gallery 2.0 (jian-ui + jian-kit + OpDslView)")
            .with_inner_size(LogicalSize::new(1180.0, 820.0));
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
