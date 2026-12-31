//! No platform window is created in these tests.
use jian_ui::{FocusHandle, Keystroke, Modifiers, TestAppContext, WgpuHostError, WgpuWindowHost};
use std::{cell::RefCell, rc::Rc};

#[test]
fn single_listener_keeps_raw_input_and_normalizes_only_the_keystroke() {
    let mut host = WgpuWindowHost::new_scene_only(640, 480, 1.);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let input = seen.clone();
    host.window_mut().on_key_down(
        None,
        Rc::new(move |event, _, _| {
            input
                .borrow_mut()
                .push((event.raw_key.clone(), event.keystroke.clone(), event.repeat));
            true
        }),
    );
    let shift = Modifiers::SHIFT;
    for raw in ["X", " ", "Return", "图"] {
        assert!(host.key_down(raw, shift, true));
    }
    for ((raw, stroke, repeat), (original, key)) in seen.borrow().iter().zip([
        ("X", "x"),
        (" ", "space"),
        ("Return", "enter"),
        ("图", "图"),
    ]) {
        assert_eq!(raw, original);
        assert_eq!(stroke, &Keystroke::new(key, shift));
        assert!(*repeat);
    }
    assert_eq!(seen.borrow().len(), 4);
}

#[test]
fn focus_change_during_key_dispatch_takes_effect_on_the_next_event() {
    let mut test = TestAppContext::new(640., 480.);
    let a = FocusHandle::new();
    let b = FocusHandle::new();
    test.window.focus(&a);
    let seen = Rc::new(RefCell::new(Vec::new()));
    for (name, focus) in [
        ("global", None),
        ("old", Some(a.id())),
        ("other", Some(b.id())),
    ] {
        let seen = seen.clone();
        test.window.on_key_down(
            focus,
            Rc::new(move |_, _, _| {
                seen.borrow_mut().push(name);
                name == "other"
            }),
        );
    }
    let record = seen.clone();
    test.window.on_key_down(
        Some(a.id()),
        Rc::new(move |_, win, _| {
            record.borrow_mut().push("latest");
            win.focus(&b);
            false
        }),
    );
    assert!(!test.key_down("enter", Modifiers::empty()));
    assert_eq!(*seen.borrow(), ["latest", "old", "global"]);
    assert!(test.key_down("enter", Modifiers::empty()));
    assert_eq!(*seen.borrow(), ["latest", "old", "global", "other"]);
}

#[test]
fn invisible_frame_handling_does_not_swallow_a_missing_surface() {
    let mut host = WgpuWindowHost::new_scene_only(640, 480, 1.);
    let result = host.present_if_visible(|| panic!("missing surface should never present"));
    assert!(matches!(result, Err(WgpuHostError::SurfaceNotAttached)));
    assert_eq!(host.frame_count(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn metal_resources_can_move_to_the_ui_thread_before_mounting() {
    let resources = std::thread::spawn(|| {
        jian_ui::wgpu_host::PreparedWindow::for_surface(
            jian_gpu::GpuConfig::headless(),
            jian_gpu::SurfaceFormat::Bgra8Unorm,
        )
    })
    .join()
    .unwrap()
    .unwrap();
    let host = resources.into_host(1200, 800, 2.);
    assert!(host.is_gpu_ready());
    assert!(!host.is_surface_attached());
    assert_eq!(host.window().viewport_size(), (600., 400.));
    assert!(
        host.window()
            .text_engine()
            .measure_text_family_styled("Jian", 16., "", 400, false)
            > 0.
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn upgrading_a_scene_host_keeps_fonts_input_and_entities() {
    use std::sync::Arc;
    let mut host = WgpuWindowHost::new_scene_only(320, 240, 1.);
    let value = host.new_entity(|_| 42);
    let engine = Arc::clone(host.window().text_engine());
    host.set_ime_preedit(Some("中文".into()));
    assert!(!host.is_gpu_ready());
    host.initialize_gpu(jian_gpu::GpuConfig::headless())
        .unwrap();
    assert!(host.is_gpu_ready());
    assert!(!host.is_surface_attached());
    assert_eq!(host.ime_preedit(), Some("中文"));
    assert_eq!(host.read_entity(&value, |n| *n), 42);
    assert!(Arc::ptr_eq(&engine, host.window().text_engine()));
    let epoch = host.device_epoch();
    host.initialize_gpu(jian_gpu::GpuConfig::headless())
        .unwrap();
    assert_eq!(host.device_epoch(), epoch);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn prepared_layers_keep_the_live_scene_and_focus() {
    use jian_ui::wgpu_host::PreparedWindow;
    use std::sync::Arc;
    let mut host = WgpuWindowHost::new_scene_only(320, 240, 1.);
    let engine = Arc::clone(host.window().text_engine());
    let job = std::thread::spawn(move || {
        PreparedWindow::for_layers(
            jian_gpu::GpuConfig::headless(),
            jian_gpu::SurfaceFormat::Bgra8Unorm,
            engine,
        )
    });
    let focus = FocusHandle::new();
    host.window_mut().focus(&focus);
    host.set_ime_preedit(Some("输入".into()));
    let entity = host.new_entity(|_| 7);
    job.join().unwrap().unwrap().install_gpu(&mut host);
    assert!(host.is_gpu_ready());
    assert!(!host.is_surface_attached());
    assert_eq!(host.ime_preedit(), Some("输入"));
    assert!(host.window().is_focused(&focus));
    assert_eq!(host.read_entity(&entity, |v| *v), 7);
}

#[test]
fn a_deferred_cache_hint_paints_the_content_once_and_allows_a_later_rebuild() {
    use jian_render::{renderer::FlatFrame, SceneOp};
    use jian_ui::prelude::*;
    struct Label;
    impl Render for Label {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(Color::WHITE).child(
                div()
                    .id("box")
                    .w(32.)
                    .h(32.)
                    .bg(Color::BLACK)
                    .cache_paint(7, 1),
            )
        }
    }
    let mut host = WgpuWindowHost::new_scene_only(80, 80, 1.);
    let root = host.new_entity(|_| Label);
    host.mount_root_view(&root);
    let (direct, pending) = host.record_uncached_scene().unwrap();
    assert!(pending);
    let mut raster = FlatFrame::default();
    let pixels = raster.bgra8((80, 80), &direct).unwrap();
    assert_eq!(&pixels[0..4], &[0, 0, 0, 255]);
    assert_eq!(&pixels[pixels.len() - 4..], &[255; 4]);
    let (cached, _) = host.render_scene().unwrap();
    assert!(cached
        .ops
        .iter()
        .any(|op| matches!(op, SceneOp::RenderLayer(_))));
    assert_eq!(host.frame_count(), 2);
    assert!(!host.is_gpu_ready());
}
