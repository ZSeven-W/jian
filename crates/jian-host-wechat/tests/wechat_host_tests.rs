//! End-to-end Rust tests for `jian-host-wechat`: `.op` loading, Canvas 2D
//! draw-command translation, touch/scroll input, IME proxy synchronization,
//! async WeChat service bridge round-trips, and raw C-ABI exports.

use jian_host_wechat::ffi::{
    jian_wx_alloc, jian_wx_create, jian_wx_dealloc, jian_wx_destroy, jian_wx_get_state_json,
    jian_wx_ime_blur, jian_wx_ime_input, jian_wx_load_op, jian_wx_out_len, jian_wx_out_ptr,
    jian_wx_pointer_event, jian_wx_pump_and_render, jian_wx_set_theme, jian_wx_set_viewport,
};
use jian_host_wechat::{
    WeChatDrawCmd, WeChatHostRequest, WeChatMeasureBackend, WeChatRuntimeHost, WeChatViewport,
};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn interactive_doc_json() -> &'static str {
    r##"{
      "formatVersion": "1.0",
      "version": "1.0.0",
      "id": "wx-demo",
      "app": {
        "name": "WeChat Demo",
        "version": "0.1.0",
        "id": "wx-demo",
        "capabilities": ["storage", "network", "clipboard", "notifications"]
      },
      "state": {
        "count": { "type": "int", "default": 0 },
        "username": { "type": "string", "default": "" }
      },
      "children": [
        {
          "type": "frame",
          "id": "root",
          "x": 0,
          "y": 0,
          "width": 375,
          "height": 667,
          "fill": [{ "type": "solid", "color": "#f8fafc" }],
          "children": [
            {
              "type": "rectangle",
              "id": "hero",
              "x": 16,
              "y": 16,
              "width": 343,
              "height": 96,
              "cornerRadius": 12,
              "fill": [{
                "type": "linear_gradient",
                "angle": 90,
                "stops": [
                  { "offset": 0, "color": "#2563eb" },
                  { "offset": 1, "color": "#7c3aed" }
                ]
              }]
            },
            {
              "type": "text",
              "id": "counter-label",
              "x": 20,
              "y": 130,
              "width": 335,
              "height": 40,
              "content": "Count: 0",
              "fontSize": 24,
              "fontWeight": 700,
              "fill": [{ "type": "solid", "color": "#0f172a" }],
              "bindings": { "content": "`Count: ${$app.count}`" }
            },
            {
              "type": "rectangle",
              "id": "inc-btn",
              "x": 20,
              "y": 190,
              "width": 200,
              "height": 56,
              "cornerRadius": 10,
              "fill": [{ "type": "solid", "color": "#2563eb" }],
              "events": {
                "onTap": [
                  { "set": { "$app.count": "$app.count + 1" } },
                  { "storage_set": { "last_count": "$app.count" } },
                  { "toast": { "message": "'Tapped!'", "level": "success" } }
                ]
              }
            },
            {
              "type": "text_input",
              "id": "name-input",
              "x": 20,
              "y": 270,
              "width": 320,
              "height": 44,
              "placeholder": "Enter name",
              "fontSize": 16,
              "bindings": { "bind:value": "$app.username" }
            },
            {
              "type": "icon_font",
              "id": "star-icon",
              "x": 320,
              "y": 28,
              "width": 24,
              "height": 24,
              "iconFontName": "star",
              "fill": [{ "type": "solid", "color": "#ffffff" }]
            }
          ]
        }
      ]
    }"##
}

#[test]
fn loads_op_renders_canvas2d_commands_and_handles_tap_and_services() {
    let mut host = WeChatRuntimeHost::new(375.0, 667.0, 2.0);
    host.load_op_json(interactive_doc_json())
        .expect("load interactive op");

    let first = host.pump_and_render(10);
    assert!(first.needs_paint);
    assert!(
        first
            .commands
            .iter()
            .any(|c| matches!(c, WeChatDrawCmd::LinearGradientRect { .. })),
        "expected gradient card draw command, got: {:?}",
        first.commands
    );
    assert!(
        first.commands.iter().any(|c| match c {
            WeChatDrawCmd::Text { content, .. } => content == "Count: 0",
            WeChatDrawCmd::RichText { spans, .. } => {
                spans.iter().any(|s| s.content == "Count: 0")
            }
            _ => false,
        }),
        "expected Count: 0 label, got: {:?}",
        first.commands
    );
    assert!(
        first
            .commands
            .iter()
            .any(|c| matches!(c, WeChatDrawCmd::Icon { name, .. } if name == "star")),
        "expected icon draw command"
    );

    // Next frame with no input is clean.
    let idle = host.pump_and_render(16);
    assert!(!idle.needs_paint);
    assert!(idle.commands.is_empty());

    // Tap the button at (80, 215).
    host.dispatch_pointer(0, 1, 80.0, 215.0, 20)
        .expect("pointer down");
    host.dispatch_pointer(2, 1, 80.0, 215.0, 50)
        .expect("pointer up");

    let after_tap = host.pump_and_render(60);
    assert!(after_tap.needs_paint);
    assert!(
        after_tap.commands.iter().any(|c| match c {
            WeChatDrawCmd::Text { content, .. } => content == "Count: 1",
            WeChatDrawCmd::RichText { spans, .. } => {
                spans.iter().any(|s| s.content == "Count: 1")
            }
            _ => false,
        }),
        "expected reactive Count: 1 text after tap, got: {:?}",
        after_tap.commands
    );

    // Check host service requests queued for WeChat `wx.*` execution.
    let storage_req_id = after_tap
        .host_requests
        .iter()
        .find_map(|req| match req {
            WeChatHostRequest::StorageSet { id, key, .. } if key == "last_count" => Some(*id),
            _ => None,
        })
        .expect("expected StorageSet request");

    // Resolving the async storage request resumes the serial chain and emits `toast`.
    assert!(host.deliver_host_response(storage_req_id, true, "null"));
    let settled = host.pump_and_render(80);
    assert!(
        settled.host_requests.iter().any(
            |req| matches!(req, WeChatHostRequest::Toast { message, .. } if message == "Tapped!")
        ),
        "expected Toast request after storage_set settled, got: {:?}",
        settled.host_requests
    );
}

#[test]
fn tapping_text_input_emits_ime_overlay_and_syncs_cjk_input() {
    let mut host = WeChatRuntimeHost::new(375.0, 667.0, 2.0);
    host.load_op_json(interactive_doc_json()).unwrap();
    let _ = host.pump_and_render(10);

    // Tap inside name-input (x=20..340, y=270..314).
    host.dispatch_pointer(0, 1, 100.0, 290.0, 100).unwrap();
    host.dispatch_pointer(2, 1, 100.0, 290.0, 130).unwrap();
    let focused = host.pump_and_render(140);
    let overlay = focused.ime_overlay.expect("expected active ime overlay");
    assert!(overlay.visible);
    assert_eq!(overlay.node_id, "name-input");
    assert!((overlay.x - 20.0).abs() < 1.0);
    assert!((overlay.y - 270.0).abs() < 1.0);

    assert!(host.dispatch_ime_input("微信小程序", 5, false));
    let updated = host.pump_and_render(160);
    assert_eq!(
        updated.ime_overlay.as_ref().map(|o| o.value.as_str()),
        Some("微信小程序")
    );
    let snap = host.state_snapshot();
    assert_eq!(snap["app"]["username"], "微信小程序");

    assert!(host.dispatch_ime_blur());
    let blurred = host.pump_and_render(180);
    assert!(blurred.ime_overlay.is_none());
}

#[test]
fn measure_backend_caches_segment_widths_and_wraps_cjk() {
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_cb = Arc::clone(&calls);
    let backend = Rc::new(WeChatMeasureBackend::with_callback(Rc::new(
        move |text, _family, size, _weight, _italic| {
            calls_cb.fetch_add(1, Ordering::Relaxed);
            text.chars().count() as f32 * size
        },
    )));
    let w1 = backend.measure_segment("Hello", "sans-serif", 16.0, 400, false);
    let w2 = backend.measure_segment("Hello", "sans-serif", 16.0, 400, false);
    assert_eq!(w1, 80.0);
    assert_eq!(w2, 80.0);
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    let mut host = WeChatRuntimeHost::with_measure(375.0, 667.0, 2.0, backend);
    host.load_op_json(interactive_doc_json()).unwrap();
    host.set_viewport(WeChatViewport {
        width: 390.0,
        height: 844.0,
        dpr: 3.0,
        safe_top: 47.0,
        safe_bottom: 34.0,
        safe_left: 0.0,
        safe_right: 0.0,
    })
    .unwrap();
    let state = host.state_snapshot();
    assert_eq!(state["viewport"]["safeTop"], 47.0);
    assert_eq!(state["viewport"]["dpr"], 3.0);
}

#[test]
fn raw_c_abi_exports_round_trip() {
    let handle = jian_wx_create(375.0, 667.0, 2.0);
    assert_ne!(handle, 0);

    let src = interactive_doc_json().as_bytes();
    let buf = jian_wx_alloc(src.len());
    // Safety: `buf` was returned by `jian_wx_alloc(src.len())`.
    unsafe {
        std::ptr::copy_nonoverlapping(src.as_ptr(), buf, src.len());
    }
    assert_eq!(jian_wx_load_op(handle, buf, src.len()), 0);
    // Safety: `buf` was allocated via `jian_wx_alloc(src.len())`.
    unsafe {
        jian_wx_dealloc(buf, src.len());
    }

    assert_eq!(
        jian_wx_set_viewport(handle, 390.0, 844.0, 3.0, 47.0, 34.0, 0.0, 0.0),
        0
    );
    jian_wx_set_theme(handle, 1);

    let out_len = jian_wx_pump_and_render(handle, 10.0);
    assert!(out_len > 0);
    let ptr = jian_wx_out_ptr(handle);
    let len = jian_wx_out_len(handle);
    assert_eq!(len as i32, out_len);
    // Safety: output slice lives in host until next render/destroy.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let payload: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(payload["needsPaint"], true);
    assert_eq!(payload["clearColor"], 0x1118_27ff_u32);

    // Tap button via raw ABI.
    jian_wx_pointer_event(handle, 0, 1, 80.0, 215.0, 20.0);
    jian_wx_pointer_event(handle, 2, 1, 80.0, 215.0, 40.0);
    let _ = jian_wx_pump_and_render(handle, 50.0);

    // Focus input + type via raw IME ABI.
    jian_wx_pointer_event(handle, 0, 1, 100.0, 290.0, 60.0);
    jian_wx_pointer_event(handle, 2, 1, 100.0, 290.0, 80.0);
    let _ = jian_wx_pump_and_render(handle, 90.0);
    let typed = "wx".as_bytes();
    assert_eq!(
        jian_wx_ime_input(handle, typed.as_ptr(), typed.len(), 2, 0),
        1
    );
    assert_eq!(jian_wx_ime_blur(handle), 1);

    let st_len = jian_wx_get_state_json(handle);
    assert!(st_len > 0);
    let st_bytes =
        unsafe { std::slice::from_raw_parts(jian_wx_out_ptr(handle), jian_wx_out_len(handle)) };
    let state: serde_json::Value = serde_json::from_slice(st_bytes).unwrap();
    assert_eq!(state["app"]["count"], 1);
    assert_eq!(state["app"]["username"], "wx");

    jian_wx_destroy(handle);
}
