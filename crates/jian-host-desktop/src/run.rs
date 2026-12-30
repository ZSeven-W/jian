//! `DesktopHost::run` — pure-Rust `winit` + `wgpu` event loop.
//!
//! Pipeline:
//!   winit WindowEvent
//!     → `PointerTranslator::translate` → `Runtime::dispatch_standalone_pointer`
//!     → `request_redraw`
//!   winit RedrawRequested
//!     → `scene::collect_draws_with_state` / `standalone_paint_commands`
//!     → `WgpuDesktopPresenter::present_frame` directly onto the `wgpu` swapchain.

use crate::pointer::PointerTranslator;
use crate::scene::collect_draws_with_state;
use crate::wake::WakeCoalescer;
use crate::wgpu_presenter::WgpuDesktopPresenter;
use crate::DesktopHost;
use jian_core::geometry::{point, rect};
use jian_core::render::{DrawOp, Paint, RenderBackend, TextAlign, TextRun};
use jian_core::scene::Color;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

pub(crate) enum DesktopUserEvent {
    Wake,
}

/// Dev-mode poll interval (~5 Hz) when hot-reload, MCP, ASP, or deep-links are active.
const RELOAD_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Convert a winit physical-pixel `PhysicalSize<u32>` into an `(f32, f32)`
/// logical-pixel tuple suitable for `Runtime::build_layout`.
pub(crate) fn logical_size_f32(phys: winit::dpi::PhysicalSize<u32>, scale: f64) -> (f32, f32) {
    let w = (phys.width as f64 / scale).max(1.0) as f32;
    let h = (phys.height as f64 / scale).max(1.0) as f32;
    (w, h)
}

/// Build the developer-overlay draw ops: a black strip at top-left in
/// physical pixel space, white text reporting `<W>×<H> · scale <scale> · <N> ops`.
pub(crate) fn build_debug_overlay(
    width: u32,
    height: u32,
    scale: f32,
    op_count: usize,
) -> Vec<DrawOp> {
    let strip_w = 260.0_f32;
    let strip_h = 24.0_f32;
    let strip_rect = rect(0.0, 0.0, strip_w, strip_h);
    let bg = Paint {
        fill: Some(Color::rgba(0, 0, 0, 0xc0)),
        stroke: None,
        opacity: 1.0,
    };
    let label = format!(
        "{}×{} · scale {:.2} · {} ops",
        width, height, scale, op_count
    );
    vec![
        DrawOp::Rect {
            rect: strip_rect,
            paint: bg,
        },
        DrawOp::Text(TextRun {
            content: label,
            font_family: "system-ui".into(),
            font_size: 12.0,
            font_weight: 500,
            color: Color::rgb(0xff, 0xff, 0xff),
            origin: point(8.0, 6.0),
            max_width: strip_w - 16.0,
            align: TextAlign::Start,
            line_height: 0.0,
        }),
    ]
}

/// Map `HostConfig::fullscreen` to a `winit::window::Fullscreen` value.
pub(crate) fn fullscreen_for_config(on: bool) -> Option<winit::window::Fullscreen> {
    if on {
        Some(winit::window::Fullscreen::Borderless(None))
    } else {
        None
    }
}

/// Initial control flow before the first frame: block in `Wait` when no
/// polling source exists, otherwise wake on the reload poll interval.
pub(crate) fn initial_control_flow(needs_polling: bool) -> ControlFlow {
    if needs_polling {
        ControlFlow::WaitUntil(Instant::now() + RELOAD_POLL_INTERVAL)
    } else {
        ControlFlow::Wait
    }
}

/// Choose the next wake-up: block indefinitely in `Wait` when idle, or
/// `WaitUntil` the earliest known polling/wake deadline.
pub(crate) fn next_control_flow(poll: Option<Instant>, wake: Option<Instant>) -> ControlFlow {
    poll.into_iter()
        .chain(wake)
        .min()
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

impl DesktopHost {
    /// Open a window and run the event loop until the user closes it.
    pub fn run(self) -> Result<(), winit::error::EventLoopError> {
        let event_loop: EventLoop<DesktopUserEvent> = EventLoop::with_user_event().build()?;
        let proxy: EventLoopProxy<DesktopUserEvent> = event_loop.create_proxy();
        let wake = WakeCoalescer::new(move || {
            let _ = proxy.send_event(DesktopUserEvent::Wake);
        });
        let needs_polling = self.reload_rx.is_some()
            || self.has_mcp_drain()
            || self.has_asp_drain()
            || self.pending_deeplinks.is_some();
        event_loop.set_control_flow(initial_control_flow(needs_polling));
        let mut app = RunApp::new(self, Some(wake));
        if let Some(wake) = app.wake.as_ref() {
            let notifier = wake.runtime_notifier();
            if let Some(policy) = app.host.trust_policy.as_ref() {
                policy.wake_on_revoke(&notifier);
            }
            app.host.runtime.set_wake_notifier(Some(notifier));
        }
        event_loop.run_app(&mut app)
    }

    #[cfg(feature = "mcp")]
    fn has_mcp_drain(&self) -> bool {
        self.mcp_drain.is_some()
    }

    #[cfg(not(feature = "mcp"))]
    fn has_mcp_drain(&self) -> bool {
        false
    }

    #[cfg(feature = "prod-asp")]
    fn has_asp_drain(&self) -> bool {
        self.asp_drain.is_some()
    }

    #[cfg(not(feature = "prod-asp"))]
    fn has_asp_drain(&self) -> bool {
        false
    }
}

pub(crate) struct RunApp {
    pub(crate) host: DesktopHost,
    translator: PointerTranslator,
    window: Option<Rc<Window>>,
    wgpu: Option<WgpuDesktopPresenter>,
    pub(crate) last_size: (u32, u32),
    pub(crate) scale_factor: f64,
    #[cfg(feature = "menus")]
    menu: Option<muda::Menu>,
    pending_visual_stage: bool,
    overlay_revision: u64,
    pub(crate) wake: Option<WakeCoalescer>,
}

impl RunApp {
    fn new(host: DesktopHost, wake: Option<WakeCoalescer>) -> Self {
        let initial = host.config.initial_size;
        let pending_visual_stage = !host.startup_report.phases.is_empty();
        let overlay_revision = host.confirm_overlay.revision();
        Self {
            host,
            translator: PointerTranslator::new(),
            window: None,
            wgpu: None,
            last_size: (
                initial.width.max(1.0) as u32,
                initial.height.max(1.0) as u32,
            ),
            scale_factor: 1.0,
            #[cfg(feature = "menus")]
            menu: None,
            pending_visual_stage,
            overlay_revision,
            wake,
        }
    }

    fn ensure_surface(&mut self, width: u32, height: u32) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let dpr = self.scale_factor as f32;
        if self.wgpu.is_none() {
            match WgpuDesktopPresenter::new() {
                Ok(mut presenter) => {
                    if let Err(err) = presenter.attach_window(&window, width, height, dpr) {
                        eprintln!("jian-host-desktop: wgpu surface attach failed: {err}");
                    }
                    self.wgpu = Some(presenter);
                }
                Err(err) => {
                    eprintln!("jian-host-desktop: wgpu init failed: {err}");
                }
            }
        } else if let Some(presenter) = self.wgpu.as_mut() {
            let res = if presenter.is_attached() {
                presenter.resize(width, height, dpr)
            } else {
                presenter.attach_window(&window, width, height, dpr)
            };
            if let Err(err) = res {
                eprintln!("jian-host-desktop: wgpu resize/attach failed: {err}");
            }
        }
    }

    /// Recover from a `wgpu` context loss and bump `backend_generation`.
    fn recover_renderer_after_context_loss(&mut self, width: u32, height: u32) {
        if let Some(presenter) = self.wgpu.as_mut() {
            let _ = presenter.recover_after_context_loss();
        }
        self.host.recreate_backend_after_context_loss();
        self.ensure_surface(width, height);
        if let Some(window) = self.window.as_ref() {
            window.request_redraw();
        }
    }

    fn redraw(&mut self) {
        self.pending_visual_stage = false;
        let (w, h) = self.last_size;
        let scale = self.scale_factor as f32;
        let commands = self
            .host
            .runtime
            .standalone_has_motion_paint()
            .then(|| self.host.runtime.standalone_paint_commands());
        let ops = if let Some(doc) = self
            .host
            .runtime
            .document
            .as_ref()
            .filter(|_| commands.is_none())
        {
            collect_draws_with_state(doc, &self.host.runtime.layout, &self.host.runtime.state)
        } else {
            Vec::new()
        };
        let Some(mut presenter) = self.wgpu.take() else {
            return;
        };
        let debug_overlay = self.host.config.debug_overlay;
        let confirm_ops = self.host.confirm_overlay.draw_ops(w as f32, h as f32);
        let toast_ops = self.host.confirm_overlay.toast_ops(w as f32, h as f32);
        let backend_generation = self.host.backend_generation;
        let window_ref = self.window.as_deref();
        let runtime = &mut self.host.runtime;

        let result = presenter.present_frame(window_ref, 0xffffffff, |backend| {
            runtime.prepare_frame(backend, backend_generation);
            let dpr_scaled = (scale - 1.0).abs() > f32::EPSILON;
            if dpr_scaled {
                backend.push_transform(&jian_core::geometry::Affine2::scale(scale, scale));
            }
            let draw_count = if let Some(commands) = commands {
                let count = commands.len();
                jian_core::render::paint_scene_commands(backend, commands);
                count
            } else {
                for op in &ops {
                    backend.draw(op);
                }
                ops.len()
            };
            if dpr_scaled {
                backend.pop();
            }
            if debug_overlay {
                for hud in build_debug_overlay(w, h, scale, draw_count) {
                    backend.draw(&hud);
                }
            }
            for op in &confirm_ops {
                backend.draw(op);
            }
            for op in &toast_ops {
                backend.draw(op);
            }
        });
        self.wgpu = Some(presenter);
        match result {
            Ok(()) => self.host.runtime.frame_presented(),
            Err(err) => {
                eprintln!("jian-host-desktop: wgpu present failed ({err}); recovering");
                self.recover_renderer_after_context_loss(w, h);
            }
        }
    }
}

/// Consume pending overlay state changes once per event-loop turn so a
/// delayed confirm or toast appearing without input requests exactly one
/// repaint, while an idle overlay never keeps repainting.
pub(crate) fn consume_overlay_change(
    overlay: &crate::confirm_overlay::ConfirmOverlay,
    seen: &mut u64,
) -> bool {
    let revision = overlay.revision();
    if revision == *seen {
        false
    } else {
        *seen = revision;
        true
    }
}

impl ApplicationHandler<DesktopUserEvent> for RunApp {
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: DesktopUserEvent) {
        match event {
            DesktopUserEvent::Wake => {
                if let Some(wake) = self.wake.as_ref() {
                    wake.take();
                }
                // Window may already be gone after a close; waking the loop
                // is harmless and must never panic.
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let initial = self.host.config.initial_size;
        let mut attrs = Window::default_attributes()
            .with_title(&self.host.config.title)
            .with_inner_size(winit::dpi::LogicalSize::new(
                initial.width as f64,
                initial.height as f64,
            ));
        if let Some(icon) = self.host.config.icon.clone() {
            #[cfg(target_os = "macos")]
            if let Some(png) = icon.source_png() {
                if let Err(e) = crate::app_icon::set_macos_dock_icon_from_png(png) {
                    eprintln!("jian-host-desktop: macOS Dock icon update failed: {e}");
                }
            }
            match crate::app_icon::to_winit_icon(icon) {
                Ok(winit_icon) => attrs = attrs.with_window_icon(Some(winit_icon)),
                Err(e) => eprintln!("jian-host-desktop: icon conversion failed: {e}"),
            }
        }
        if let Some(fs) = fullscreen_for_config(self.host.config.fullscreen) {
            attrs = attrs.with_fullscreen(Some(fs));
        }
        let window = event_loop
            .create_window(attrs)
            .expect("jian-host-desktop: failed to create window");
        let phys = window.inner_size();
        self.scale_factor = self
            .host
            .config
            .dpi_override
            .unwrap_or_else(|| window.scale_factor());
        self.last_size = (phys.width.max(1), phys.height.max(1));
        self.window = Some(Rc::new(window));
        self.ensure_surface(self.last_size.0, self.last_size.1);

        #[cfg(feature = "menus")]
        if self.menu.is_none() {
            if let Some(spec) = self.host.config.menu.clone() {
                let built = crate::menus::build_muda_menu(&spec);
                for w in &built.warnings {
                    eprintln!("jian-host-desktop: menu warning: {}", w);
                }
                if let Some(window) = self.window.as_ref() {
                    match crate::menus::init_menu_for_window(&built.menu, window.as_ref()) {
                        Ok(()) => {
                            self.menu = Some(built.menu);
                        }
                        Err(e) => {
                            eprintln!("jian-host-desktop: menu init failed: {}", e);
                        }
                    }
                }
            }
        }
        let logical = logical_size_f32(phys, self.scale_factor);
        if !self.pending_visual_stage {
            let _ = self.host.runtime.build_layout(logical);
            self.host.runtime.rebuild_spatial();
        }
        self.host.runtime.set_viewport_size(logical);

        if self.pending_visual_stage {
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if std::env::var("JIAN_DEBUG_POINTER").is_ok() {
            let name = match &event {
                WindowEvent::ActivationTokenDone { .. } => "ActivationTokenDone",
                WindowEvent::Resized(_) => "Resized",
                WindowEvent::Moved(_) => "Moved",
                WindowEvent::CloseRequested => "CloseRequested",
                WindowEvent::Destroyed => "Destroyed",
                WindowEvent::DroppedFile(_) => "DroppedFile",
                WindowEvent::HoveredFile(_) => "HoveredFile",
                WindowEvent::HoveredFileCancelled => "HoveredFileCancelled",
                WindowEvent::Focused(_) => "Focused",
                WindowEvent::KeyboardInput { .. } => "KeyboardInput",
                WindowEvent::ModifiersChanged(_) => "ModifiersChanged",
                WindowEvent::Ime(_) => "Ime",
                WindowEvent::CursorMoved { .. } => "CursorMoved",
                WindowEvent::CursorEntered { .. } => "CursorEntered",
                WindowEvent::CursorLeft { .. } => "CursorLeft",
                WindowEvent::MouseWheel { .. } => "MouseWheel",
                WindowEvent::MouseInput { state, button, .. } => {
                    eprintln!(
                        "win-event: MouseInput state={:?} button={:?}",
                        state, button
                    );
                    "MouseInput"
                }
                WindowEvent::PinchGesture { .. } => "PinchGesture",
                WindowEvent::PanGesture { .. } => "PanGesture",
                WindowEvent::DoubleTapGesture { .. } => "DoubleTapGesture",
                WindowEvent::RotationGesture { .. } => "RotationGesture",
                WindowEvent::TouchpadPressure { .. } => "TouchpadPressure",
                WindowEvent::AxisMotion { .. } => "AxisMotion",
                WindowEvent::Touch(_) => "Touch",
                WindowEvent::ScaleFactorChanged { .. } => "ScaleFactorChanged",
                WindowEvent::ThemeChanged(_) => "ThemeChanged",
                WindowEvent::Occluded(_) => "Occluded",
                WindowEvent::RedrawRequested => "RedrawRequested",
            };
            if name != "CursorMoved" && name != "RedrawRequested" {
                eprintln!("win-event: {}", name);
            }
        }
        match &event {
            WindowEvent::CloseRequested => {
                self.host.invalidate_trusted_input();
                self.host.dismiss_feedback_for_close();
                if let Some(presenter) = self.wgpu.as_mut() {
                    presenter.detach();
                }
                self.wgpu = None;
                event_loop.exit();
                return;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state.is_pressed() => {
                use winit::keyboard::{Key, NamedKey};
                let key = match &event.logical_key {
                    Key::Named(NamedKey::Enter) => Some("Enter"),
                    Key::Named(NamedKey::Escape) => Some("Escape"),
                    _ => None,
                };
                if key.is_some_and(|key| self.host.confirm_overlay.handle_key(key)) {
                    self.host.invalidate_trusted_input();
                    if let Some(window) = self.window.as_ref() {
                        window.request_redraw();
                    }
                    return;
                }
                if let Some(kind) = crate::trusted_input::classify_key_press(
                    event.state,
                    event.repeat,
                    *is_synthetic,
                ) {
                    let now = self.host.launch_epoch.elapsed().as_millis() as u64;
                    self.host.certify_user_input(kind, now);
                }
            }
            WindowEvent::Resized(new) => {
                self.last_size = (new.width.max(1), new.height.max(1));
                self.ensure_surface(self.last_size.0, self.last_size.1);
                let logical = logical_size_f32(*new, self.scale_factor);
                if !self.pending_visual_stage {
                    if let Some(target) = self.host.runtime.needs_variant_swap(logical.0) {
                        let _ = self.host.runtime.switch_variant(&target);
                    }
                    let _ = self.host.runtime.build_layout(logical);
                    self.host.runtime.rebuild_spatial();
                }
                self.host.runtime.set_viewport_size(logical);
                if let Some(w) = self.window.as_ref() {
                    w.request_redraw();
                }
                return;
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor: new_scale,
                ..
            } => {
                self.scale_factor = self.host.config.dpi_override.unwrap_or(*new_scale);
                self.ensure_surface(self.last_size.0, self.last_size.1);
                if let Some(w) = self.window.as_ref() {
                    w.request_redraw();
                }
                return;
            }
            WindowEvent::Focused(true) => {
                self.host
                    .runtime
                    .set_standalone_reduce_motion(crate::reduced_motion::system_reduced_motion());
            }
            WindowEvent::Focused(false)
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::Occluded(true) => {
                self.host.invalidate_trusted_input();
            }
            WindowEvent::RedrawRequested => {
                let now = self.host.launch_epoch.elapsed().as_millis() as u64;
                self.host.runtime.note_time(now);
                if let Some(hook) = self.host.frame_hook.as_mut() {
                    hook(&mut self.host.runtime);
                }
                self.host.runtime.pump(now);
                self.redraw();
                return;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                use jian_core::gesture::pointer::WheelEvent as JianWheel;
                use winit::event::MouseScrollDelta;
                let pos = self
                    .translator
                    .cursor
                    .unwrap_or(self.translator.last_known_cursor);
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x * 16.0, *y * 16.0),
                    MouseScrollDelta::PixelDelta(p) => {
                        let s = self.scale_factor as f32;
                        ((p.x as f32) / s, (p.y as f32) / s)
                    }
                };
                let logical_pos = if self.scale_factor != 1.0 {
                    let s = self.scale_factor as f32;
                    jian_core::geometry::point(pos.x / s, pos.y / s)
                } else {
                    pos
                };
                self.host.runtime.dispatch_standalone_wheel(JianWheel {
                    position: logical_pos,
                    delta: jian_core::geometry::point(dx, dy),
                    delta_z: 0.0,
                    mode: jian_core::gesture::ScrollMode::Pixel,
                    modifiers: self.translator.modifiers,
                    t_ms: self.host.launch_epoch.elapsed().as_millis() as u64,
                });
                if let Some(w) = self.window.as_ref() {
                    w.request_redraw();
                }
                return;
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.translator.update_modifiers(mods.state());
                return;
            }
            _ => {}
        }

        if matches!(&event, WindowEvent::MouseInput { state, button: winit::event::MouseButton::Left, .. } if state.is_pressed())
            && (self.host.confirm_overlay.is_active()
                || self.host.confirm_overlay.is_alert_active())
        {
            let position = self
                .translator
                .cursor
                .unwrap_or(self.translator.last_known_cursor);
            let logical = (position.x, position.y);
            let size = (self.last_size.0 as f32, self.last_size.1 as f32);
            self.host
                .confirm_overlay
                .handle_click(logical.0, logical.1, size.0, size.1);
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
            return;
        }

        if let Some(mut pe) = self.translator.translate(&event) {
            pe.t_ms = self.host.launch_epoch.elapsed().as_millis() as u64;
            if self.scale_factor != 1.0 {
                let s = self.scale_factor as f32;
                pe.position = jian_core::geometry::point(pe.position.x / s, pe.position.y / s);
            }
            let trace = std::env::var("JIAN_DEBUG_POINTER").is_ok();
            if trace {
                eprintln!(
                    "pointer: phase={:?} kind={:?} pos=({:.1},{:.1}) buttons={:?}",
                    pe.phase, pe.kind, pe.position.x, pe.position.y, pe.buttons
                );
            }
            if let Some(kind) = crate::trusted_input::trusted_input_kind(&event) {
                self.host.certify_user_input(kind, pe.t_ms);
            }
            let emitted = self.host.runtime.dispatch_standalone_pointer(pe);
            if trace && !emitted.is_empty() {
                eprintln!("  emitted {} semantic events:", emitted.len());
                for ev in &emitted {
                    eprintln!("    {:?}", ev);
                }
            }
            if let Some(w) = self.window.as_ref() {
                w.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let directive = self
            .host
            .runtime
            .pump(self.host.launch_epoch.elapsed().as_millis() as u64);
        let mut needs_redraw = directive.needs_paint;
        if self.host.drain_desktop_effects() {
            needs_redraw = true;
        }
        if self.host.confirm_overlay.tick_toast() {
            needs_redraw = true;
        }

        if let Some(queue) = self.host.pending_deeplinks.clone() {
            let drained: Vec<crate::deeplink::JianUrl> = queue.borrow_mut().drain(..).collect();
            let expected_app_id =
                crate::deeplink::drain_expected_app_id(self.host.runtime.document.as_ref());
            for url in drained {
                match crate::deeplink::dispatch_url_into_runtime(
                    &url,
                    &mut self.host.runtime,
                    expected_app_id.as_deref(),
                ) {
                    crate::deeplink::DispatchOutcome::Applied { .. } => {
                        needs_redraw = true;
                    }
                    crate::deeplink::DispatchOutcome::AppIdMismatch {
                        url_app_id,
                        expected,
                    } => {
                        eprintln!(
                            "jian-host-desktop: deep-link app_id `{url_app_id}` doesn't \
                             match runtime app `{expected}` — URL dropped"
                        );
                    }
                }
            }
        }

        if self.host.reload_rx.is_some() {
            let mut latest: Option<jian_ops_schema::document::PenDocument> = None;
            if let Some(ref rx) = self.host.reload_rx {
                while let Ok(doc) = rx.try_recv() {
                    latest = Some(doc);
                }
            }
            if let Some(schema) = latest {
                if let Err(e) = self.apply_reload(schema) {
                    eprintln!("jian dev: reload failed: {}", e);
                } else {
                    needs_redraw = true;
                }
            }
        }

        #[cfg(feature = "mcp")]
        if self.drain_mcp_requests() {
            needs_redraw = true;
        }

        #[cfg(feature = "prod-asp")]
        if self.drain_asp_requests() {
            needs_redraw = true;
        }

        #[cfg(feature = "menus")]
        if self.drain_menu_events(event_loop) {
            needs_redraw = true;
        }

        let now = self.host.launch_epoch.elapsed().as_millis() as u64;
        if self.host.desktop_diagnostics_enabled() {
            for line in self.host.drain_desktop_diagnostics(now) {
                eprintln!("{line}");
            }
        }
        let needs_polling = self.host.reload_rx.is_some()
            || self.has_mcp_drain()
            || self.has_asp_drain()
            || self.host.pending_deeplinks.is_some();
        let poll = needs_polling.then(|| Instant::now() + RELOAD_POLL_INTERVAL);
        let wake = directive.next_wake_ms.and_then(|ms| {
            self.host
                .launch_epoch
                .checked_add(Duration::from_millis(ms))
        });
        let toast_wake = self
            .host
            .confirm_overlay
            .toast_deadline_ms()
            .map(|deadline| {
                let remaining = deadline.saturating_sub(crate::confirm_overlay::desktop_now_ms());
                Instant::now() + Duration::from_millis(remaining)
            });
        let scheduled = poll.into_iter().chain(wake).min();
        event_loop.set_control_flow(next_control_flow(scheduled, toast_wake));

        if consume_overlay_change(&self.host.confirm_overlay, &mut self.overlay_revision) {
            needs_redraw = true;
        }

        if needs_redraw {
            if let Some(w) = self.window.as_ref() {
                w.request_redraw();
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(presenter) = self.wgpu.as_mut() {
            presenter.detach();
        }
        self.wgpu = None;
        if self.host.desktop_diagnostics_enabled() {
            let now = self.host.launch_epoch.elapsed().as_millis() as u64;
            for line in self.host.drain_desktop_diagnostics(now) {
                eprintln!("{line}");
            }
        }
        if let Some(hook) = self.host.shutdown_hook.take() {
            hook(&mut self.host.runtime);
        }
    }
}
