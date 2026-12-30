//! Native Jian UI window for HarmonyOS PC. The embedding layer owns the draw target.
//! Layout, hit testing, document state and GPU submission run in Rust.
//! Coordinates arriving from ArkUI are logical vp. Only surface sizes are in pixels.

use jian_a11y::OhosArkUiAccessibilityProvider;
use jian_gpu::{wgpu, GpuConfig, PhysicalSize, SurfaceSlot};
use jian_ui::{
    Entity, FrameReport, Modifiers, MouseButton, OpDslView, Point2D, TouchPhase, WgpuWindowHost,
};
use std::ffi::c_void;

#[cfg(feature = "pc-shell")]
mod shell;

pub struct PcWindow {
    ui: WgpuWindowHost,
    suspended: bool,
    accessibility: OhosArkUiAccessibilityProvider,
}

fn validate(w: u32, h: u32, scale: f32) -> Result<(), String> {
    if w == 0
        || h == 0
        || w > 16384
        || h > 16384
        || u64::from(w) * u64::from(h) > 67_108_864
        || !scale.is_finite()
        || !(0.25..=8.).contains(&scale)
    {
        return Err("invalid surface dimensions or density".into());
    }
    Ok(())
}

impl PcWindow {
    fn wrap(mut ui: WgpuWindowHost) -> Self {
        ui.window_mut().set_incremental_layout(true);
        Self {
            ui,
            suspended: false,
            accessibility: OhosArkUiAccessibilityProvider::new(),
        }
    }

    /// Initialize an EGL/GLES swapchain against the actual NativeWindow.
    /// The OHOS handle must participate in adapter selection.
    ///
    /// # Safety
    /// `window` must be a live OHNativeWindow on this UI thread. Keep it alive
    /// until the host is detached or dropped. Never pass an ArkTS object pointer.
    pub unsafe fn from_native_window(
        window: *mut c_void,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Self, String> {
        validate(width, height, scale)?;
        let (window, display) =
            SurfaceSlot::ohos_handles_from_native_window(window).map_err(|e| e.to_string())?;
        let config = GpuConfig {
            backends: Some(wgpu::Backends::GL),
            label: "jian-harmony-pc".into(),
            ..Default::default()
        };
        // SAFETY: caller owns the native window through drop.
        let init = unsafe {
            WgpuWindowHost::new_with_raw_surface_async(
                config,
                window,
                display,
                PhysicalSize::new(width, height),
                scale,
            )
        };
        pollster::block_on(init)
            .map(Self::wrap)
            .map_err(|e| e.to_string())
    }

    /// Render to a native canvas without requiring a swapchain window.
    pub fn offscreen(width: u32, height: u32, scale: f32) -> Result<Self, String> {
        validate(width, height, scale)?;
        WgpuWindowHost::new_offscreen(width, height, scale)
            .map(Self::wrap)
            .map_err(|e| e.to_string())
    }

    /// Copy one complete premultiplied RGBA frame into a tightly packed
    /// NativeDrawing bitmap. Never keep a mapped GPU buffer across callbacks.
    pub fn draw_into(&mut self, rgba: &mut [u8]) -> Result<Option<FrameReport>, String> {
        self.draw_with(rgba.len(), |frame| rgba.copy_from_slice(frame))
    }

    fn draw_with(
        &mut self,
        len: usize,
        write: impl FnOnce(&[u8]),
    ) -> Result<Option<FrameReport>, String> {
        if self.suspended {
            return Ok(None);
        }
        let size = self.ui.physical_size();
        if len != size.width as usize * size.height as usize * 4 {
            return Err("native bitmap size mismatch".into());
        }
        let (report, frame) = self
            .ui
            .render_offscreen_frame()
            .map_err(|e| e.to_string())?;
        write(&frame);
        self.accessibility.apply_tree_update(&report.a11y_tree);
        self.accessibility.drain_async_events();
        Ok(Some(report))
    }

    /// A display-free host for platform input and resize contract tests.
    pub fn scene_only(width: u32, height: u32, scale: f32) -> Result<Self, String> {
        validate(width, height, scale)?;
        Ok(Self::wrap(WgpuWindowHost::new_scene_only(
            width, height, scale,
        )))
    }

    pub fn ui(&self) -> &WgpuWindowHost {
        &self.ui
    }
    pub fn ui_mut(&mut self) -> &mut WgpuWindowHost {
        &mut self.ui
    }
    pub fn accessibility(&self) -> &OhosArkUiAccessibilityProvider {
        &self.accessibility
    }

    /// Keep the mounted view during minimize and display scale changes.
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) -> Result<(), String> {
        if width == 0 || height == 0 {
            self.suspended = true;
            return Ok(());
        }
        validate(width, height, scale)?;
        self.ui
            .resize(width, height, scale)
            .map_err(|e| e.to_string())?;
        self.suspended = false;
        Ok(())
    }

    /// Parse first, so a malformed file never replaces the current document.
    pub fn load(&mut self, src: &str) -> Result<Entity<OpDslView>, String> {
        let view = OpDslView::from_source(src).map_err(|e| e.to_string())?;
        let entity = self.ui.new_entity(|_| view);
        self.focus_lost();
        self.ui.mount_root_view(&entity);
        Ok(entity)
    }
    pub fn focus_lost(&mut self) {
        self.ui.window_mut().blur();
        self.ui.set_ime_preedit(None);
    }

    fn focused_document(&self) -> Option<Entity<OpDslView>> {
        self.ui
            .window()
            .op_views()
            .find(|v| {
                self.ui
                    .window()
                    .is_focused(v.read(self.ui.app()).focus_handle())
                    && v.read(self.ui.app())
                        .runtime()
                        .focused_widget_id()
                        .is_some()
            })
            .cloned()
    }

    pub fn wants_text(&self) -> bool {
        self.ui.wants_text_input() || self.focused_document().is_some()
    }

    /// Deliver a composition update or a committed string once, to the focused
    /// editor. Text generated by the IME must not also go through key_down.
    pub fn text(&mut self, text: &str, preedit: bool) -> bool {
        if !self.wants_text() {
            return false;
        }
        if let Some(host) = self.focused_document() {
            let composing = self.ui.ime_preedit().is_some();
            let result = self.ui.update_entity(&host, |view, cx| {
                use jian_core::gesture::{ImeEvent, ImeKind};
                let rt = view.runtime_mut();
                let handled = if preedit {
                    if !composing {
                        let _ = rt.dispatch_ime(ImeEvent {
                            kind: ImeKind::CompositionStart,
                            text: String::new(),
                        });
                    }
                    rt.dispatch_ime(ImeEvent {
                        kind: ImeKind::CompositionUpdate { selection: None },
                        text: text.to_owned(),
                    })
                } else if composing {
                    rt.dispatch_ime(ImeEvent {
                        kind: ImeKind::CompositionEnd,
                        text: text.to_owned(),
                    })
                } else {
                    rt.dispatch_text_input(text)
                };
                view.sync_dirty_to_notify(cx);
                handled.unwrap_or(false)
            });
            self.ui.set_ime_preedit(preedit.then(|| text.to_owned()));
            return result;
        }
        if preedit {
            self.ui.set_ime_preedit(Some(text.to_owned()));
            true
        } else {
            self.ui.text_input(text)
        }
    }

    pub fn input(&mut self, ev: Input<'_>) -> bool {
        if self.suspended {
            return false;
        }
        match ev {
            Input::Move(p, m) => self.ui.mouse_move(p, m),
            Input::Button(p, b, true, m) => self.ui.mouse_down(p, b, m, 1),
            Input::Button(p, b, false, m) => self.ui.mouse_up(p, b, m),
            Input::Scroll(p, delta, m) => self.ui.scroll_wheel(p, delta.x, delta.y, m),
            Input::Touch(p, phase) => self.ui.touch_event(phase, p),
            Input::Key(key, m, repeat) => self.ui.key_down(key, m, repeat),
            Input::Commit(s) => self.text(s, false),
            Input::Preedit(s) => self.text(s, true),
            Input::Blur => {
                self.focus_lost();
                true
            }
        }
    }

    /// Pump timers in every mounted .op document. Returns whether another
    /// frame is needed and the next requested wake time in milliseconds.
    pub fn pump(&mut self, now: u64) -> (bool, Option<u64>) {
        if self.suspended {
            return (false, None);
        }
        let mut dirty = false;
        let mut wake = None;
        let docs = self.ui.window().op_views().cloned().collect::<Vec<_>>();
        for e in docs {
            let d = self.ui.update_entity(&e, |v, cx| v.pump(now, cx));
            dirty |= d.needs_paint;
            if let Some(at) = d.next_wake_ms {
                wake = Some(wake.map_or(at, |prev: u64| prev.min(at)));
            }
        }
        (dirty, wake)
    }

    pub fn frame(&mut self) -> Result<Option<FrameReport>, String> {
        if self.suspended {
            return Ok(None);
        }
        let report = if self.ui.is_surface_attached() {
            self.ui
                .present_surface_frame(|| {})
                .map_err(|e| e.to_string())?
        } else if !self.ui.is_gpu_ready() {
            self.ui.render_scene().map_err(|e| e.to_string())?.1
        } else {
            return Err("surface detached".into());
        };
        self.accessibility.apply_tree_update(&report.a11y_tree);
        self.accessibility.drain_async_events();
        Ok(Some(report))
    }
}
impl Drop for PcWindow {
    fn drop(&mut self) {
        self.ui.detach_surface();
    }
}

pub enum Input<'a> {
    Move(Point2D, Modifiers),
    Button(Point2D, MouseButton, bool, Modifiers),
    Scroll(Point2D, Point2D, Modifiers),
    Touch(Point2D, TouchPhase),
    Key(&'a str, Modifiers, bool),
    Commit(&'a str),
    Preedit(&'a str),
    Blur,
}
