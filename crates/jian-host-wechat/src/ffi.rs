//! Raw C-ABI WASM exports compatible with WeChat `WXWebAssembly` (zero
//! `wasm-bindgen`, zero `web-sys`, zero DOM dependencies).

use crate::error::WeChatHostError;
use crate::host::WeChatRuntimeHost;
use crate::protocol::WeChatViewport;
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct Registry {
    next_id: u32,
    hosts: BTreeMap<u32, WeChatRuntimeHost>,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

fn with_host<R>(
    handle: u32,
    f: impl FnOnce(&mut WeChatRuntimeHost) -> Result<R, WeChatHostError>,
) -> Result<R, WeChatHostError> {
    REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        let host = reg
            .hosts
            .get_mut(&handle)
            .ok_or(WeChatHostError::InvalidHandle(handle))?;
        f(host)
    })
}

fn set_host_error(handle: u32, err: &WeChatHostError) {
    REGISTRY.with(|reg| {
        if let Some(host) = reg.borrow_mut().hosts.get_mut(&handle) {
            host.last_error = err.to_string().into_bytes();
        }
    });
}

fn read_utf8<'a>(ptr: *const u8, len: usize) -> Result<&'a str, WeChatHostError> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err(WeChatHostError::NullPointer(len));
    }
    // Safety: caller allocated `[ptr..ptr+len]` via `jian_wx_alloc` (or stack slice) for this call.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    Ok(std::str::from_utf8(bytes)?)
}

/// Allocate `len` zeroed bytes in WASM linear memory for host-to-guest UTF-8 writes.
#[no_mangle]
pub extern "C" fn jian_wx_alloc(len: usize) -> *mut u8 {
    let cap = len.max(1);
    let mut buf = Vec::<u8>::with_capacity(cap);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Reclaim memory previously returned by [`jian_wx_alloc`].
///
/// # Safety
/// `ptr` must have been returned by [`jian_wx_alloc`] with the same `len` and not yet freed.
#[no_mangle]
pub unsafe extern "C" fn jian_wx_dealloc(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let cap = len.max(1);
        drop(Vec::from_raw_parts(ptr, 0, cap));
    }
}

/// Create a new [`WeChatRuntimeHost`] instance and return its non-zero handle.
#[no_mangle]
pub extern "C" fn jian_wx_create(width: f32, height: f32, dpr: f32) -> u32 {
    REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        reg.next_id = reg.next_id.wrapping_add(1).max(1);
        let id = reg.next_id;
        reg.hosts
            .insert(id, WeChatRuntimeHost::new(width, height, dpr));
        id
    })
}

/// Destroy an active [`WeChatRuntimeHost`] handle.
#[no_mangle]
pub extern "C" fn jian_wx_destroy(handle: u32) {
    REGISTRY.with(|reg| {
        reg.borrow_mut().hosts.remove(&handle);
    });
}

/// Parse and mount a `.op` JSON document (`0` on success, `-1` on error).
#[no_mangle]
pub extern "C" fn jian_wx_load_op(handle: u32, ptr: *const u8, len: usize) -> i32 {
    match read_utf8(ptr, len).and_then(|src| with_host(handle, |h| h.load_op_json(src))) {
        Ok(()) => 0,
        Err(err) => {
            set_host_error(handle, &err);
            -1
        }
    }
}

/// Update logical viewport dimensions, DPR, and WeChat safe-area insets.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn jian_wx_set_viewport(
    handle: u32,
    width: f32,
    height: f32,
    dpr: f32,
    safe_top: f32,
    safe_bottom: f32,
    safe_left: f32,
    safe_right: f32,
) -> i32 {
    let vp = WeChatViewport {
        width,
        height,
        dpr,
        safe_top,
        safe_bottom,
        safe_left,
        safe_right,
    };
    match with_host(handle, |h| h.set_viewport(vp)) {
        Ok(()) => 0,
        Err(err) => {
            set_host_error(handle, &err);
            -1
        }
    }
}

/// Toggle dark mode theme (`dark != 0`).
#[no_mangle]
pub extern "C" fn jian_wx_set_theme(handle: u32, dark: u32) {
    let _ = with_host(handle, |h| {
        h.set_dark_mode(dark != 0);
        Ok(())
    });
}

/// Dispatch a touch/pointer event (`kind: 0=Down, 1=Move, 2=Up, 3=Cancel, 4=Hover`).
#[no_mangle]
pub extern "C" fn jian_wx_pointer_event(
    handle: u32,
    kind: u32,
    pointer_id: u32,
    x: f32,
    y: f32,
    now_ms: f64,
) -> u32 {
    let now = now_ms.max(0.0) as u64;
    match with_host(handle, |h| h.dispatch_pointer(kind, pointer_id, x, y, now)) {
        Ok(consumed) => u32::from(consumed),
        Err(err) => {
            set_host_error(handle, &err);
            0
        }
    }
}

/// Dispatch a scroll gesture delta (`(dx, dy)`) at logical `(x, y)`.
#[no_mangle]
pub extern "C" fn jian_wx_scroll_event(
    handle: u32,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    now_ms: f64,
) -> u32 {
    let now = now_ms.max(0.0) as u64;
    match with_host(handle, |h| Ok(h.dispatch_scroll(x, y, dx, dy, now))) {
        Ok(consumed) => u32::from(consumed),
        Err(err) => {
            set_host_error(handle, &err);
            0
        }
    }
}

/// Forward `<input bindinput>` UTF-8 text and UTF-16 cursor index from Mini Program JS.
#[no_mangle]
pub extern "C" fn jian_wx_ime_input(
    handle: u32,
    ptr: *const u8,
    len: usize,
    cursor: i32,
    is_composing: u32,
) -> u32 {
    match read_utf8(ptr, len).and_then(|val| {
        with_host(handle, |h| {
            Ok(h.dispatch_ime_input(val, cursor, is_composing != 0))
        })
    }) {
        Ok(consumed) => u32::from(consumed),
        Err(err) => {
            set_host_error(handle, &err);
            0
        }
    }
}

/// Confirm or cancel active IME composition (`<input bindconfirm>`).
#[no_mangle]
pub extern "C" fn jian_wx_ime_confirm(
    handle: u32,
    request_id: u32,
    ptr: *const u8,
    len: usize,
    cancelled: u32,
) -> u32 {
    match read_utf8(ptr, len).and_then(|val| {
        with_host(handle, |h| {
            Ok(h.dispatch_ime_confirm(request_id, val, cancelled != 0))
        })
    }) {
        Ok(consumed) => u32::from(consumed),
        Err(err) => {
            set_host_error(handle, &err);
            0
        }
    }
}

/// Notify host that the native Mini Program `<input>` lost focus (`bindblur`).
#[no_mangle]
pub extern "C" fn jian_wx_ime_blur(handle: u32) -> u32 {
    match with_host(handle, |h| Ok(h.dispatch_ime_blur())) {
        Ok(consumed) => u32::from(consumed),
        Err(_) => 0,
    }
}

/// Resolve an asynchronous WeChat host service request by `req_id`.
#[no_mangle]
pub extern "C" fn jian_wx_deliver_host_response(
    handle: u32,
    req_id: u32,
    ok: u32,
    ptr: *const u8,
    len: usize,
) -> u32 {
    match read_utf8(ptr, len).and_then(|payload| {
        with_host(handle, |h| {
            Ok(h.deliver_host_response(req_id, ok != 0, payload))
        })
    }) {
        Ok(found) => u32::from(found),
        Err(err) => {
            set_host_error(handle, &err);
            0
        }
    }
}

/// Pump runtime timers/futures and serialize `WeChatFramePayload` JSON into the
/// host output buffer (`>= 0` byte length on success, `-1` on error).
#[no_mangle]
pub extern "C" fn jian_wx_pump_and_render(handle: u32, now_ms: f64) -> i32 {
    let now = now_ms.max(0.0) as u64;
    let res = with_host(handle, |h| {
        let payload = h.pump_and_render(now);
        h.last_output = serde_json::to_vec(&payload)?;
        Ok(h.last_output.len() as i32)
    });
    match res {
        Ok(len) => len,
        Err(err) => {
            set_host_error(handle, &err);
            -1
        }
    }
}

/// Serialize current `$state`, focus, and viewport JSON into the host output buffer.
#[no_mangle]
pub extern "C" fn jian_wx_get_state_json(handle: u32) -> i32 {
    let res = with_host(handle, |h| {
        h.last_output = serde_json::to_vec(&h.state_snapshot())?;
        Ok(h.last_output.len() as i32)
    });
    match res {
        Ok(len) => len,
        Err(err) => {
            set_host_error(handle, &err);
            -1
        }
    }
}

/// Pointer to the latest JSON buffer produced by `jian_wx_pump_and_render` or `jian_wx_get_state_json`.
#[no_mangle]
pub extern "C" fn jian_wx_out_ptr(handle: u32) -> *const u8 {
    REGISTRY.with(|reg| {
        reg.borrow()
            .hosts
            .get(&handle)
            .map_or(std::ptr::null(), |h| h.last_output.as_ptr())
    })
}

/// Byte length of the buffer pointed to by [`jian_wx_out_ptr`].
#[no_mangle]
pub extern "C" fn jian_wx_out_len(handle: u32) -> usize {
    REGISTRY.with(|reg| {
        reg.borrow()
            .hosts
            .get(&handle)
            .map_or(0, |h| h.last_output.len())
    })
}

/// Pointer to the latest UTF-8 error message recorded on `handle`.
#[no_mangle]
pub extern "C" fn jian_wx_err_ptr(handle: u32) -> *const u8 {
    REGISTRY.with(|reg| {
        reg.borrow()
            .hosts
            .get(&handle)
            .map_or(std::ptr::null(), |h| h.last_error.as_ptr())
    })
}

/// Byte length of the error message pointed to by [`jian_wx_err_ptr`].
#[no_mangle]
pub extern "C" fn jian_wx_err_len(handle: u32) -> usize {
    REGISTRY.with(|reg| {
        reg.borrow()
            .hosts
            .get(&handle)
            .map_or(0, |h| h.last_error.len())
    })
}
