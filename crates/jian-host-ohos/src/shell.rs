//! Narrow C ABI for the bundled ArkUI shell. No process-global window or UI thread hopping.
use super::{Input, Modifiers, MouseButton, PcWindow, Point2D, TouchPhase};
use jian_gallery::{island::Island, Gallery2App};
use jian_ui::{prelude::*, WebViewPlacement};
use serde_json::json;
use std::{
    ffi::{c_char, c_void, CString},
    panic::{catch_unwind, AssertUnwindSafe},
    time::Instant,
};

struct BrowserDemo;

impl Render for BrowserDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = r#"<!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
<style>body{font:17px/1.6 system-ui;color:#233453;margin:8%}summary{cursor:pointer;color:#18684b}
details{padding:16px 0;border-top:1px solid #d0d8e2}input{font:inherit;padding:6px}</style>
<h1>Jian UI × ArkWeb</h1>
<details open><summary>WebView</summary><p>Local HTML · 本地网页</p>
<input aria-label="Preview" placeholder="Type here · 输入文字"></details>
<details><summary>Jian UI</summary><p>Rust · wgpu · NativeDrawing</p></details>"#;
        div()
            .size_full()
            .p(16.)
            .child(web_view("preview", WebContent::Html(page.into())))
    }
}

struct Shell {
    pc: PcWindow,
    epoch: Instant,
    island: Option<Entity<Island>>,
    inactive: bool,
    views: Vec<WebViewPlacement>,
    payload: CString,
}

impl Shell {
    fn gallery(&mut self) {
        self.pc.focus_lost();
        self.island = None;
        let ui = self.pc.ui_mut();
        let root = ui.new_entity(|cx| Gallery2App::new(cx).expect("bundled Gallery"));
        ui.mount_root_view(&root);
    }
    fn scene(&mut self) {
        self.pc.focus_lost();
        let ui = self.pc.ui_mut();
        let root = ui.new_entity(|_| Island::default());
        ui.mount_root_view(&root);
        self.island = Some(root);
    }
    fn draw(&mut self, len: usize, write: impl FnOnce(&[u8])) -> Result<u32, String> {
        if self.inactive {
            return Ok(0);
        }
        let now = self.epoch.elapsed().as_millis() as u64;
        if let Some(root) = &self.island {
            self.pc.ui_mut().update_entity(root, |island, cx| {
                island.set_time(now as f32 / 1000.);
                cx.notify();
            });
        }
        let (_, wake) = self.pc.pump(now);
        if self.pc.draw_with(len, write)?.is_none() {
            return Ok(0);
        }
        let mut interval = if self.island.is_some() {
            16
        } else if self.pc.wants_text() {
            jian_ui::caret_blink_next_toggle_ms() as u32
        } else {
            0
        };
        let next = self
            .pc
            .ui()
            .window()
            .op_views()
            .filter_map(|v| v.read(self.pc.ui().app()).runtime().next_wake_ms())
            .chain(wake)
            .min();
        if let Some(time) = next {
            let dt = time.saturating_sub(now).clamp(16, 1000) as u32;
            interval = if interval == 0 { dt } else { dt.min(interval) };
        }
        Ok(interval)
    }

    fn event(&mut self, event: &PcEvent, text: &str) -> Result<i32, String> {
        let PcEvent {
            kind,
            x,
            y,
            a,
            b,
            mods,
            ..
        } = *event;
        if ![x, y, a, b].iter().all(|x| x.is_finite()) {
            return Err("nonfinite event".into());
        }
        let pos = Point2D::new(x, y);
        let flags = Modifiers::from_bits_truncate(mods as u8);
        let input = match kind {
            1 => {
                self.pc.resize(x as u32, y as u32, a)?;
                None
            }
            2 => Some(Input::Move(pos, flags)),
            3 | 4 => Some(Input::Button(
                pos,
                match a as u32 {
                    0 => MouseButton::Left,
                    1 => MouseButton::Right,
                    2 => MouseButton::Middle,
                    _ => return Err("unsupported button".into()),
                },
                kind == 3,
                flags,
            )),
            5 => Some(Input::Scroll(pos, Point2D::new(a, b), flags)),
            6 => Some(Input::Key(text, flags, a != 0.)),
            7 => Some(Input::Commit(text)),
            8 => Some(Input::Preedit(text)),
            9 => Some(Input::Blur),
            10..=13 => Some(Input::Touch(
                pos,
                match kind {
                    10 => TouchPhase::Began,
                    11 => TouchPhase::Moved,
                    12 => TouchPhase::Ended,
                    _ => TouchPhase::Cancelled,
                },
            )),
            14 => {
                self.gallery();
                None
            }
            15 => {
                self.scene();
                None
            }
            16 => {
                self.pc.load(text)?;
                self.island = None;
                None
            }
            17 => {
                self.inactive = a == 0.;
                if self.inactive {
                    self.pc.focus_lost();
                }
                None
            }
            20 => {
                self.pc.focus_lost();
                self.island = None;
                let ui = self.pc.ui_mut();
                let root = ui.new_entity(|_| BrowserDemo);
                ui.mount_root_view(&root);
                None
            }
            21 if !text.is_empty() && text.len() <= 128 => {
                let command = DesktopCommand {
                    id: text.to_owned(),
                };
                let handled = self.pc.ui_mut().dispatch_action(&command);
                return Ok((i32::from(handled) << 1) | i32::from(self.pc.wants_text()));
            }
            _ => return Err("unsupported event".into()),
        };
        let handled = input.is_some_and(|ev| self.pc.input(ev));
        Ok((i32::from(handled) << 1) | i32::from(self.pc.wants_text()))
    }
}

#[repr(C)]
struct PcEvent {
    kind: u32,
    x: f32,
    y: f32,
    a: f32,
    b: f32,
    mods: u32,
    text: *const u8,
    len: usize,
}

// The N-API module owns one opaque pointer per live native surface, used and
// dropped once on the same UI thread. No pointers are returned to ArkTS.
#[no_mangle]
unsafe extern "C" fn jian_pc_open_canvas(w: u32, h: u32, dpr: f32) -> *mut c_void {
    let init = catch_unwind(AssertUnwindSafe(|| -> Result<_, String> {
        let pc = PcWindow::offscreen(w, h, dpr)?;
        let mut shell = Box::new(Shell {
            pc,
            epoch: Instant::now(),
            island: None,
            inactive: false,
            views: Vec::new(),
            payload: CString::default(),
        });
        shell.gallery();
        Ok(Box::into_raw(shell).cast::<c_void>())
    }));
    match init {
        Ok(Ok(handle)) => handle,
        Ok(Err(e)) => {
            eprintln!("Jian PC initialization failed: {e}");
            std::ptr::null_mut()
        }
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
unsafe extern "C" fn jian_pc_event(handle: *mut c_void, ev: *const PcEvent) -> i32 {
    if handle.is_null() || ev.is_null() {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the native wrapper serializes callbacks and passes an initialized event.
        let (shell, e) = unsafe { (&mut *handle.cast::<Shell>(), &*ev) };
        if e.len > 16 * 1024 * 1024 || e.len > 0 && e.text.is_null() {
            return -2;
        }
        let data = if e.len == 0 {
            &[][..]
        } else {
            // SAFETY: N-API owns these validated bytes until the synchronous call returns.
            unsafe { std::slice::from_raw_parts(e.text, e.len) }
        };
        let Ok(text) = std::str::from_utf8(data) else {
            return -2;
        };
        match shell.event(e, text) {
            Ok(code) => code,
            Err(_) if e.kind == 16 => -3,
            Err(e) => {
                eprintln!("Jian PC frame/input error: {e}");
                -4
            }
        }
    }))
    .unwrap_or(-5)
}

#[no_mangle]
unsafe extern "C" fn jian_pc_close(handle: *mut c_void) {
    if !handle.is_null() {
        // SAFETY: only the native owner calls this once, after unregistering draw callbacks.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(handle.cast::<Shell>()) })
        }));
    }
}

#[no_mangle]
unsafe extern "C" fn jian_pc_draw(handle: *mut c_void, pixels: *mut u8, len: usize) -> i32 {
    if handle.is_null() || pixels.is_null() || len == 0 || len > 67_108_864 * 4 {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the UI thread owns the shell and a distinct writable
        // bitmap of len bytes. Its allocation need not be initialized.
        let shell = unsafe { &mut *handle.cast::<Shell>() };
        match shell.draw(len, |frame| {
            assert_eq!(frame.len(), len);
            unsafe { std::ptr::copy_nonoverlapping(frame.as_ptr(), pixels, len) };
        }) {
            Ok(ms) => (ms as i32) << 2 | i32::from(shell.pc.wants_text()),
            Err(e) => {
                eprintln!("Jian PC draw failed: {e}");
                -4
            }
        }
    }))
    .unwrap_or(-5)
}

// The N-API bridge copies the string synchronously. Null means unchanged.
// Geometry updates never pass the pixels of the native canvas to ArkTS.
#[no_mangle]
unsafe extern "C" fn jian_pc_web_views(handle: *mut c_void) -> *const c_char {
    if handle.is_null() {
        return std::ptr::null();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: same UI-thread lifetime as jian_pc_event.
        let shell = unsafe { &mut *handle.cast::<Shell>() };
        let views = shell.pc.ui().window().web_views();
        if views == shell.views {
            return std::ptr::null();
        }
        let payload = views
            .iter()
            .map(|view| {
                let (remote, source) = match &view.content {
                    WebContent::Html(html) => (false, html.as_ref()),
                    WebContent::Https(url) => (true, url.as_ref()),
                };
                let b = view.bounds;
                let c = view.clip;
                json!({"id":view.id.as_ref(), "remote":remote, "source":source,
                   "x":b.origin.x-c.origin.x, "y":b.origin.y-c.origin.y, "w":b.size.x, "h":b.size.y,
                   "left":c.origin.x, "top":c.origin.y, "width":c.size.x, "height":c.size.y})
            })
            .collect::<Vec<_>>();
        shell.payload = CString::new(serde_json::to_vec(&payload).expect("valid WebView geometry"))
            .expect("JSON escapes NUL");
        shell.views.clear();
        shell.views.extend_from_slice(views);
        shell.payload.as_ptr()
    }))
    .unwrap_or(std::ptr::null())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn web_view_bridge_sends_only_changed_geometry_then_removes_the_controller() {
        let mut shell = Shell {
            pc: PcWindow::scene_only(1000, 600, 2.).unwrap(),
            epoch: Instant::now(),
            island: None,
            inactive: false,
            views: Vec::new(),
            payload: CString::default(),
        };
        let mut event = PcEvent {
            kind: 20,
            x: 0.,
            y: 0.,
            a: 0.,
            b: 0.,
            mods: 0,
            text: std::ptr::null(),
            len: 0,
        };
        fn read(shell: &mut Shell) -> Option<serde_json::Value> {
            // SAFETY: the pointer is copied before the next call on this shell.
            unsafe {
                let data = jian_pc_web_views(std::ptr::from_mut(shell).cast());
                (!data.is_null())
                    .then(|| serde_json::from_slice(CStr::from_ptr(data).to_bytes()).unwrap())
            }
        }
        shell.event(&event, "").unwrap();
        shell.pc.frame().unwrap();
        let views = read(&mut shell).unwrap();
        assert_eq!(views[0]["id"], "preview");
        assert_eq!(views[0]["remote"], false);
        assert_eq!(views[0]["width"], 468.);
        assert_eq!(views[0]["left"], 16.);
        shell.pc.frame().unwrap();
        assert!(read(&mut shell).is_none());
        shell.pc.resize(1200, 800, 2.).unwrap();
        shell.pc.frame().unwrap();
        assert_eq!(read(&mut shell).unwrap()[0]["width"], 568.);
        struct Editor;
        impl Render for Editor {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .on_action::<DesktopCommand>(|command, _, _| command.id == "compose")
            }
        }
        let editor = shell.pc.ui_mut().new_entity(|_| Editor);
        shell.pc.ui_mut().mount_root_view(&editor);
        shell.pc.frame().unwrap();
        event.kind = 21;
        assert_eq!(shell.event(&event, "compose").unwrap() & 2, 2);
        assert_eq!(shell.event(&event, "unknown").unwrap() & 2, 0);
        assert!(shell.event(&event, "").is_err());
        event.kind = 16;
        shell
            .event(
                &event,
                r#"{"formatVersion":"1.2","version":"1.2","id":"empty","children":[]}"#,
            )
            .unwrap();
        shell.pc.frame().unwrap();
        assert_eq!(read(&mut shell), Some(json!([])));
    }
}
