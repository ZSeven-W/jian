//! Narrow C ABI for the bundled ArkUI shell. No process-global window or UI thread hopping.
use super::{Input, Modifiers, MouseButton, PcWindow, Point2D, TouchPhase};
use jian_gallery::{island::Island, Gallery2App};
use jian_ui::Entity;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    time::Instant,
};

struct Shell {
    pc: PcWindow,
    epoch: Instant,
    island: Option<Entity<Island>>,
    inactive: bool,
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
    fn draw(&mut self) -> Result<u32, String> {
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
        self.pc.frame()?;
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
            18 => return Ok((self.draw()? as i32) << 2 | i32::from(self.pc.wants_text())),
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
unsafe extern "C" fn jian_pc_open(window: *mut c_void, w: u32, h: u32, dpr: f32) -> *mut c_void {
    let init = catch_unwind(AssertUnwindSafe(|| -> Result<_, String> {
        // SAFETY: native wrapper holds a strong window reference through close.
        let pc = unsafe { PcWindow::from_native_window(window, w, h, dpr) }?;
        let mut shell = Box::new(Shell {
            pc,
            epoch: Instant::now(),
            island: None,
            inactive: false,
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
        // SAFETY: only the native owner calls this once, before releasing OHNativeWindow.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            drop(unsafe { Box::from_raw(handle.cast::<Shell>()) })
        }));
    }
}
