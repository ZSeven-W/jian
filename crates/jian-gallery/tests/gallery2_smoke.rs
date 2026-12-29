//! Headless `TestAppContext` + `wgpu` smoke tests for Gallery 2.0
//! (`jian-ui` + all 25 `jian-kit` components + live `OpDslView`).

#![cfg(not(target_arch = "wasm32"))]

use jian_a11y::accesskit::Role;
use jian_gallery::{Gallery2App, GalleryDensity, GalleryTab, GalleryTheme, GalleryThemeMode};
use jian_kit::TOUCH_HANDLE_RADIUS_PX;
use jian_ui::{Color, TestAppContext};

fn center_of(rect: jian_ui::Rect) -> (f32, f32) {
    (
        rect.origin.x + rect.size.x * 0.5,
        rect.origin.y + rect.size.y * 0.5,
    )
}

#[test]
fn gallery2_renders_all_tabs_and_25_kit_components_via_wgpu() {
    let mut cx = TestAppContext::new(1180.0, 820.0);
    let gallery = cx.new_entity(|ctx| Gallery2App::new(ctx).expect("build Gallery2App"));
    cx.mount_root_view(&gallery);

    // High-contrast themes strictly pass WCAG AAA (>= 7:1) + 2px focus ring.
    let hc_dark = GalleryTheme::new(GalleryThemeMode::HighContrastDark, GalleryDensity::Default);
    let hc_light = GalleryTheme::new(GalleryThemeMode::HighContrastLight, GalleryDensity::Touch);
    assert!(hc_dark.meets_wcag_aaa_palette());
    assert!(hc_light.meets_wcag_aaa_palette());
    assert!(hc_dark.focus_ring_width >= 2.0);

    // Tab 1 (Controls): click Primary Button & IconButton + switch to Touch density (>= 44px).
    let snap = cx.render_frame().expect("controls frame");
    assert!(snap.bounds("kit-btn-primary").is_some());
    assert!(snap.bounds("kit-icon-add").is_some());
    assert!(snap.bounds("kit-inner-tabs").is_some());
    assert!(snap.bounds("kit-accordion").is_some());
    assert!(snap.bounds("kit-markdown").is_some());

    let (bx, by) = center_of(snap.bounds("kit-btn-primary").unwrap());
    assert!(cx.click(bx, by));
    let (ix, iy) = center_of(snap.bounds("kit-icon-add").unwrap());
    assert!(cx.click(ix, iy));
    assert_eq!(cx.read_entity(&gallery, |g| g.controls.primary_clicks), 1);
    assert_eq!(cx.read_entity(&gallery, |g| g.controls.icon_clicks), 1);

    // Switch to Touch density and verify button height >= 44px & canvas handle = 22px.
    let (tx, ty) = center_of(snap.bounds("density-touch").expect("touch density btn"));
    assert!(cx.click(tx, ty));
    let snap_touch = cx.render_frame().expect("touch frame");
    let touch_btn = snap_touch.bounds("kit-btn-primary").unwrap();
    assert!(
        touch_btn.size.y >= 44.0,
        "Touch density must enforce >= 44px button height, got {}",
        touch_btn.size.y
    );
    let canvas_handle_r = cx.read_entity(&gallery, |g| {
        g.workspace.canvas_surface.read(&cx.app).handle_hit_radius()
    });
    assert!((canvas_handle_r - TOUCH_HANDLE_RADIUS_PX).abs() < 0.01);

    // Switch to High Contrast Dark and confirm Window a11y preferences update.
    let (hx, hy) = center_of(snap_touch.bounds("theme-hc-dark").expect("hc dark btn"));
    assert!(cx.click(hx, hy));
    let _ = cx.render_frame().expect("hc frame");
    assert!(cx.window.a11y_preferences().prefers_high_contrast);

    // Cycle through every tab, asserting key components layout, emit AccessKit nodes,
    // and paint non-blank RGBA8 pixels through headless wgpu!
    let mut renderer = jian_render::OffscreenRenderer::new_headless().unwrap();
    for tab in GalleryTab::ALL {
        let cur = cx.render_frame().expect("pre-tab frame");
        let (x, y) = center_of(cur.bounds(tab.id()).expect("tab button"));
        assert!(cx.click(x, y));

        let (tab_snap, frame) = cx
            .render_wgpu_rgba8_with(&mut renderer, Color::rgb_u8(0, 0, 0))
            .expect("headless wgpu render");
        assert_eq!(frame.width, 1180);
        assert_eq!(frame.height, 820);
        assert!(
            frame
                .rgba8
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[0] > 20 || px[1] > 20 || px[2] > 20),
            "tab {tab:?} rendered blank frame"
        );
        assert!(
            tab_snap
                .a11y_tree
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::Tab && node.label() == Some(tab.label())),
            "tab {tab:?} missing from AccessKit tree"
        );

        match tab {
            GalleryTab::Controls => {
                assert!(tab_snap.bounds("kit-btn-primary").is_some());
                assert!(tab_snap.bounds("kit-markdown").is_some());
            }
            GalleryTab::Forms => {
                assert!(tab_snap.bounds("kit-input-name").is_some());
                assert!(tab_snap.bounds("kit-textarea-notes").is_some());
                assert!(tab_snap.bounds("kit-scrub-width").is_some());
                assert!(tab_snap.bounds("kit-color-picker").is_some());
                assert!(tab_snap.bounds("kit-select-blend").is_some());
                assert!(tab_snap.bounds("kit-combobox-font").is_some());
            }
            GalleryTab::Overlays => {
                assert!(tab_snap.bounds("kit-trigger-dialog").is_some());
                assert!(tab_snap.bounds("kit-trigger-popover").is_some());
                // Open modal dialog + verify portal + AccessKit Role::Dialog emitted.
                let (dx, dy) = center_of(tab_snap.bounds("kit-trigger-dialog").unwrap());
                assert!(cx.click(dx, dy));
                let dlg_snap = cx.render_frame().expect("dialog open frame");
                assert!(dlg_snap.deferred_portal_count >= 2);
                assert!(dlg_snap
                    .a11y_tree
                    .nodes
                    .iter()
                    .any(|(_, node)| node.role() == Role::Dialog));
                // Dismiss dialog via Confirm button so subsequent tab clicks aren't occluded.
                let (okx, oky) = center_of(dlg_snap.bounds("kit-dialog-confirm").unwrap());
                assert!(cx.click(okx, oky));
            }
            GalleryTab::Workspace => {
                assert!(tab_snap.bounds("kit-split-pane").is_some());
                assert!(tab_snap.bounds("kit-virtual-tree").is_some());
                assert!(tab_snap.bounds("kit-virtual-list").is_some());
                assert!(tab_snap.bounds("kit-scroll-area").is_some());
                assert!(tab_snap.bounds("kit-dock-area").is_some());
                assert!(tab_snap.bounds("kit-canvas-surface").is_some());
                assert!(tab_snap.bounds("kit-timeline-view").is_some());
            }
            GalleryTab::OpDsl => {
                assert!(tab_snap.bounds("gallery-op-dsl-view").is_some());
                assert!(tab_snap.bounds("btn-hot-reload-op").is_some());
            }
            GalleryTab::LiquidGlass => {
                // All 20 glass components lay out on their stages.
                for i in 0..20 {
                    assert!(
                        tab_snap.bounds(format!("lg-stage-{i}")).is_some(),
                        "stage {i}"
                    );
                }
                assert!(tab_snap.bounds("lg-card").is_some());
                // Clicks reach the glass: the Switch flips, a Tabs segment selects.
                let on = cx.read_entity(&gallery, |g| g.glass.switch_on);
                let (sx, sy) = center_of(tab_snap.bounds("lg-switch-knob").unwrap());
                assert!(cx.click(sx, sy));
                let glass_snap = cx.render_frame().expect("switch flipped frame");
                assert_eq!(cx.read_entity(&gallery, |g| g.glass.switch_on), !on);
                let (tx, ty) = center_of(glass_snap.bounds("lg-tab-3").unwrap());
                assert!(cx.click(tx, ty));
                let _ = cx.render_frame().expect("tab selected frame");
                assert_eq!(cx.read_entity(&gallery, |g| g.glass.tab), 3);
            }
        }
    }
}

#[test]
fn gallery2_op_dsl_tab_runs_live_signal_and_preserves_state_across_hot_reload() {
    let mut cx = TestAppContext::new(1120.0, 760.0);
    let gallery = cx.new_entity(|ctx| Gallery2App::new(ctx).expect("build Gallery2App"));
    cx.mount_root_view(&gallery);

    // Navigate to Live .op DSL tab.
    let snap0 = cx.render_frame().expect("initial frame");
    let (tx, ty) = center_of(snap0.bounds(GalleryTab::OpDsl.id()).expect("op tab"));
    assert!(cx.click(tx, ty));
    let snap1 = cx.render_frame().expect("op tab frame");

    // Verify embedded `.op` semantics projected into AccessKit tree.
    assert!(
        snap1.a11y_tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Button && node.label() == Some("Increment Live .op Counter")
        }),
        "expected projected .op button in AccessKit tree"
    );

    // Click inside the embedded `.op` button at local (24..224, 68..122).
    let op_rect = snap1
        .bounds("gallery-op-dsl-view")
        .expect("embedded OpDslView bounds");
    assert!(cx.click(op_rect.origin.x + 100.0, op_rect.origin.y + 95.0));
    assert_eq!(cx.read_entity(&gallery, |g| g.op_taps(&cx.app)), 1.0);
    assert!(cx.read_entity(&gallery, |g| g.op_notify_count) >= 1);

    // Click Rust `jian-kit` host "Hot Reload .op" button -> V2 while preserving `$app.taps == 1.0`.
    let reload_rect = snap1.bounds("btn-hot-reload-op").expect("hot reload btn");
    let (rx, ry) = center_of(reload_rect);
    assert!(cx.click(rx, ry));
    let snap2 = cx.render_frame().expect("post hot-reload frame");
    assert!(cx.read_entity(&gallery, |g| g.op_is_v2));
    assert_eq!(cx.read_entity(&gallery, |g| g.op_taps(&cx.app)), 1.0);
    assert!(
        snap2.a11y_tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Button && node.label() == Some("Increment Live .op Counter V2")
        }),
        "expected hot-reloaded V2 .op semantics label"
    );
}

#[test]
fn web_gallery_host_drives_gallery2_scene_and_a11y_via_wgpu_window_host() {
    use jian_gallery::WebGalleryHost;

    let mut web = WebGalleryHost::new(960, 640, 1.0).expect("init WebGalleryHost");
    let (scene1, report1) = web.render_scene_frame().expect("render initial web scene");
    assert!(!scene1.ops.is_empty());
    assert_eq!(report1.frame_index, 1);
    assert!(report1
        .a11y_tree
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Tab && n.label() == Some("Controls")));

    web.set_tab(GalleryTab::Workspace);
    web.set_theme_mode(GalleryThemeMode::HighContrastDark);
    web.set_density(GalleryDensity::Touch);
    web.resize(1280, 800, 2.0).expect("resize web host");
    let (scene2, report2) = web
        .render_scene_frame()
        .expect("render workspace web scene");
    assert!(!scene2.ops.is_empty());
    assert_eq!(report2.frame_index, 2);
    assert_eq!(report2.scale_factor, 2.0);
}
