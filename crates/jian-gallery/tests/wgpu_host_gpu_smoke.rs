//! Headless `WgpuWindowHost` GPU + AccessKit + `DeviceLost` recovery smoke suite
//! for Jian Gallery 2.0 (`jian-ui` + all 25 `jian-kit` components + live `OpDslView`).
//!
//! Exercises the real `4x MSAA` offscreen `wgpu` rendering pipeline (Metal / DX12 /
//! Vulkan / lavapipe) end to end:
//! 1. All 5 Gallery 2.0 tabs (`Controls`, `Forms`, `Overlays`, `Workspace`, `OpDsl`)
//!    produce distinct, non-blank RGBA8 frames and valid AccessKit `TreeUpdate`s.
//! 2. All 4 theme modes (`Dark`, `Light`, `HighContrastDark`, `HighContrastLight`)
//!    and 3 density tiers (`Compact`, `Default`, `Touch` >= 44px hit targets) plus
//!    HiDPI `resize()` update pixels, layout metrics, and window a11y preferences.
//! 3. Live `.op` `OpDslView` interaction + hot-reload (V1 -> V2) preserves `$app.taps`
//!    under `WgpuWindowHost`.
//! 4. Simulated `DeviceLost` automatically recovers on the next offscreen render,
//!    bumping `device_epoch` and `device_recovery_count` while preserving crisp
//!    RGBA8 output and AccessKit projection.

#![cfg(not(target_arch = "wasm32"))]

use jian_a11y::accesskit::Role;
use jian_gallery::{Gallery2App, GalleryDensity, GalleryTab, GalleryThemeMode};
use jian_ui::{Color, ElementId, Point2D, Rect, WgpuWindowHost};

fn center_of(rect: Rect) -> Point2D {
    Point2D::new(
        rect.origin.x + rect.size.x * 0.5,
        rect.origin.y + rect.size.y * 0.5,
    )
}

fn element_bounds(host: &WgpuWindowHost, id: &str) -> Rect {
    host.window()
        .element_bounds(&ElementId::from(id.to_owned()))
        .unwrap_or_else(|| panic!("expected layout bounds for element `{id}`"))
}

fn non_black_pixel_count(rgba8: &[u8]) -> usize {
    rgba8
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0 && (px[0] > 18 || px[1] > 18 || px[2] > 18))
        .count()
}

fn mean_luma(rgba8: &[u8]) -> f64 {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for px in rgba8.as_chunks::<4>().0 {
        sum += 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
        count += 1;
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

fn rgba_checksum(rgba8: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in rgba8.iter().step_by(17) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn assert_valid_a11y_tree(update: &jian_a11y::accesskit::TreeUpdate, context: &str) {
    let tree = update
        .tree
        .as_ref()
        .unwrap_or_else(|| panic!("{context}: missing AccessKit Tree root metadata"));
    assert!(
        !update.nodes.is_empty(),
        "{context}: AccessKit TreeUpdate must contain nodes"
    );
    assert!(
        update.nodes.iter().any(|(id, _)| *id == tree.root),
        "{context}: AccessKit root {:?} missing from nodes",
        tree.root
    );
}

#[test]
fn wgpu_host_renders_all_gallery2_tabs_with_a11y_and_op_dsl_hot_reload() {
    let (width, height) = (1180u32, 820u32);
    let mut host = WgpuWindowHost::new_offscreen(width, height, 1.0)
        .expect("initialize headless 4x MSAA WgpuWindowHost");
    host.set_clear_color(Color::rgb_u8(8, 10, 14));
    assert!(host.is_gpu_ready());
    assert_eq!(host.device_epoch(), 1);

    let gallery = host.new_entity(|cx| Gallery2App::new(cx).expect("build Gallery2App"));
    host.mount_root_view(&gallery);

    // Seed initial layout & hitboxes.
    let (initial_report, initial_rgba) = host
        .render_offscreen_rgba8()
        .expect("render initial Gallery 2.0 frame");
    assert_eq!(initial_rgba.len(), (width * height * 4) as usize);
    assert!(
        non_black_pixel_count(&initial_rgba) > 10_000,
        "initial Gallery 2.0 frame must not be blank"
    );
    assert_valid_a11y_tree(&initial_report.a11y_tree, "initial frame");

    let mut tab_checksums = Vec::with_capacity(GalleryTab::ALL.len());

    for tab in GalleryTab::ALL {
        let tab_rect = element_bounds(&host, tab.id());
        assert!(
            host.click(center_of(tab_rect)),
            "click tab button `{}`",
            tab.id()
        );

        let (report, rgba8) = host
            .render_offscreen_rgba8()
            .unwrap_or_else(|err| panic!("render tab {tab:?}: {err}"));
        assert_eq!(rgba8.len(), (width * height * 4) as usize);
        let lit_pixels = non_black_pixel_count(&rgba8);
        assert!(
            lit_pixels > 10_000,
            "tab {tab:?} rendered blank frame ({lit_pixels} lit pixels)"
        );
        assert_valid_a11y_tree(&report.a11y_tree, &format!("tab {tab:?}"));
        assert!(
            report
                .a11y_tree
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::Tab && node.label() == Some(tab.label())),
            "tab {tab:?} missing Role::Tab `{}` in AccessKit tree",
            tab.label()
        );
        tab_checksums.push((tab, rgba_checksum(&rgba8)));

        match tab {
            GalleryTab::Controls => {
                let primary_rect = element_bounds(&host, "kit-btn-primary");
                assert!(host.click(center_of(primary_rect)));
                assert_eq!(host.read_entity(&gallery, |g| g.controls.primary_clicks), 1);
                assert!(
                    report
                        .a11y_tree
                        .nodes
                        .iter()
                        .any(|(_, node)| node.role() == Role::Button),
                    "Controls tab should expose Role::Button in AccessKit"
                );
            }
            GalleryTab::Forms => {
                let _ = element_bounds(&host, "kit-input-name");
                let _ = element_bounds(&host, "kit-scrub-width");
                let _ = element_bounds(&host, "kit-color-picker");
            }
            GalleryTab::Overlays => {
                let trigger_rect = element_bounds(&host, "kit-trigger-dialog");
                assert!(host.click(center_of(trigger_rect)));
                let (dialog_report, dialog_rgba) = host
                    .render_offscreen_rgba8()
                    .expect("render Overlays tab with open Dialog");
                assert!(
                    dialog_report.deferred_portal_count >= 2,
                    "opening Dialog should emit portal layers, got {}",
                    dialog_report.deferred_portal_count
                );
                assert!(
                    dialog_report
                        .a11y_tree
                        .nodes
                        .iter()
                        .any(|(_, node)| node.role() == Role::Dialog),
                    "open Dialog must project Role::Dialog into AccessKit tree"
                );
                assert!(non_black_pixel_count(&dialog_rgba) > 10_000);
                // Dismiss modal dialog so subsequent tab-bar clicks are not occluded.
                let confirm_rect = element_bounds(&host, "kit-dialog-confirm");
                assert!(host.click(center_of(confirm_rect)));
                let _ = host
                    .render_offscreen_rgba8()
                    .expect("render Overlays tab after dismissing Dialog");
            }
            GalleryTab::Workspace => {
                let _ = element_bounds(&host, "kit-canvas-surface");
                let _ = element_bounds(&host, "kit-virtual-tree");
                let _ = element_bounds(&host, "kit-timeline-view");
            }
            GalleryTab::OpDsl => {
                assert!(
                    report.a11y_tree.nodes.iter().any(|(_, node)| {
                        node.role() == Role::Button
                            && node.label() == Some("Increment Live .op Counter")
                    }),
                    "expected projected V1 .op button in AccessKit tree"
                );
                // Click inside the live `.op` CTA button at local (24..224, 68..122).
                let op_rect = element_bounds(&host, "gallery-op-dsl-view");
                assert!(host.click(Point2D::new(
                    op_rect.origin.x + 100.0,
                    op_rect.origin.y + 95.0,
                )));
                let taps_before = host.read_entity(&gallery, |g| g.op_taps(host.app()));
                assert!(
                    (taps_before - 1.0).abs() < 0.01,
                    "clicking embedded .op CTA must increment $app.taps to 1.0, got {taps_before}"
                );

                // Hot-reload V1 -> V2 and verify `$app.taps` is preserved and GPU renders cleanly.
                let reload_rect = element_bounds(&host, "btn-hot-reload-op");
                assert!(host.click(center_of(reload_rect)));
                let (v2_report, v2_rgba) = host
                    .render_offscreen_rgba8()
                    .expect("render hot-reloaded OpDsl V2 frame");
                assert!(host.read_entity(&gallery, |g| g.op_is_v2));
                let taps_after = host.read_entity(&gallery, |g| g.op_taps(host.app()));
                assert!(
                    (taps_after - 1.0).abs() < 0.01,
                    "hot-reload V1 -> V2 must preserve $app.taps == 1.0, got {taps_after}"
                );
                assert_valid_a11y_tree(&v2_report.a11y_tree, "OpDsl V2 frame");
                assert!(
                    v2_report.a11y_tree.nodes.iter().any(|(_, node)| {
                        node.role() == Role::Button
                            && node.label() == Some("Increment Live .op Counter V2")
                    }),
                    "expected projected V2 .op button in AccessKit tree"
                );
                assert!(non_black_pixel_count(&v2_rgba) > 10_000);
            }
            GalleryTab::LiquidGlass => {
                // Frosted, refracting glass on bright stages: a light frame.
                assert!(mean_luma(&rgba8) > 120.0, "liquid glass tab too dark");
                let checked = host.read_entity(&gallery, |g| g.glass.checked);
                assert!(host.click(center_of(element_bounds(&host, "lg-check-box"))));
                let _ = host
                    .render_offscreen_rgba8()
                    .expect("checkbox toggled frame");
                assert_eq!(host.read_entity(&gallery, |g| g.glass.checked), !checked);
            }
        }
    }

    // Every showcase tab must render a visually distinct GPU frame.
    for i in 0..tab_checksums.len() {
        for j in (i + 1)..tab_checksums.len() {
            assert_ne!(
                tab_checksums[i].1, tab_checksums[j].1,
                "tabs {:?} and {:?} produced identical RGBA8 checksums",
                tab_checksums[i].0, tab_checksums[j].0
            );
        }
    }
}

#[test]
fn wgpu_host_theme_density_switching_and_hidpi_resize() {
    let mut host =
        WgpuWindowHost::new_offscreen(1180, 820, 1.0).expect("initialize headless WgpuWindowHost");
    host.set_clear_color(Color::rgb_u8(0, 0, 0));

    let gallery = host.new_entity(|cx| Gallery2App::new(cx).expect("build Gallery2App"));
    host.mount_root_view(&gallery);
    let _ = host.render_offscreen_rgba8().expect("seed layout");

    // Dark theme baseline.
    let (_, dark_rgba) = host.render_offscreen_rgba8().expect("dark theme frame");
    let dark_luma = mean_luma(&dark_rgba);

    // Switch to Light theme via real pointer click.
    let light_btn = element_bounds(&host, "theme-light");
    assert!(host.click(center_of(light_btn)));
    assert_eq!(
        host.read_entity(&gallery, |g| g.theme_mode),
        GalleryThemeMode::Light
    );
    let (_, light_rgba) = host.render_offscreen_rgba8().expect("light theme frame");
    let light_luma = mean_luma(&light_rgba);
    assert!(
        light_luma > dark_luma + 40.0,
        "Light theme ({light_luma:.1}) must render significantly brighter than Dark ({dark_luma:.1})"
    );

    // Switch to HighContrastDark and HighContrastLight and verify Window a11y flag.
    let hc_dark_btn = element_bounds(&host, "theme-hc-dark");
    assert!(host.click(center_of(hc_dark_btn)));
    let (hc_dark_report, hc_dark_rgba) = host
        .render_offscreen_rgba8()
        .expect("high-contrast dark frame");
    assert!(host.window().a11y_preferences().prefers_high_contrast);
    assert_valid_a11y_tree(&hc_dark_report.a11y_tree, "HighContrastDark");
    assert!(non_black_pixel_count(&hc_dark_rgba) > 10_000);

    let hc_light_btn = element_bounds(&host, "theme-hc-light");
    assert!(host.click(center_of(hc_light_btn)));
    let (_, hc_light_rgba) = host
        .render_offscreen_rgba8()
        .expect("high-contrast light frame");
    assert!(host.window().a11y_preferences().prefers_high_contrast);
    assert!(mean_luma(&hc_light_rgba) > mean_luma(&hc_dark_rgba) + 30.0);

    // Cycle density tiers: Compact -> Touch (>= 44px button height).
    let compact_btn = element_bounds(&host, "density-compact");
    assert!(host.click(center_of(compact_btn)));
    let _ = host.render_offscreen_rgba8().expect("compact frame");
    assert_eq!(
        host.read_entity(&gallery, |g| g.density),
        GalleryDensity::Compact
    );
    let compact_primary_h = element_bounds(&host, "kit-btn-primary").size.y;

    let touch_btn = element_bounds(&host, "density-touch");
    assert!(host.click(center_of(touch_btn)));
    let _ = host.render_offscreen_rgba8().expect("touch frame");
    assert_eq!(
        host.read_entity(&gallery, |g| g.density),
        GalleryDensity::Touch
    );
    let touch_primary_h = element_bounds(&host, "kit-btn-primary").size.y;
    assert!(
        touch_primary_h >= 44.0,
        "Touch density button height must be >= 44px, got {touch_primary_h}"
    );
    assert!(
        touch_primary_h > compact_primary_h,
        "Touch density ({touch_primary_h}) must exceed Compact ({compact_primary_h})"
    );

    // HiDPI resize to 1280x800 @2x physical target.
    host.resize(1280, 800, 2.0)
        .expect("resize WgpuWindowHost to 1280x800 @2x");
    let (hidpi_report, hidpi_rgba) = host
        .render_offscreen_rgba8()
        .expect("render HiDPI @2x frame");
    assert_eq!(hidpi_rgba.len(), (1280 * 800 * 4) as usize);
    assert!((hidpi_report.scale_factor - 2.0).abs() < 0.01);
    assert!(non_black_pixel_count(&hidpi_rgba) > 10_000);
    assert_valid_a11y_tree(&hidpi_report.a11y_tree, "HiDPI @2x frame");
}

#[test]
fn wgpu_host_device_lost_auto_recovers_and_preserves_crisp_output() {
    let (width, height) = (960u32, 640u32);
    let mut host = WgpuWindowHost::new_offscreen(width, height, 1.0)
        .expect("initialize headless WgpuWindowHost");
    host.set_clear_color(Color::rgb_u8(12, 14, 18));

    let gallery = host.new_entity(|cx| Gallery2App::new(cx).expect("build Gallery2App"));
    host.mount_root_view(&gallery);

    let (before_report, before_rgba) = host
        .render_offscreen_rgba8()
        .expect("render pre-DeviceLost frame");
    assert_eq!(before_report.device_epoch, 1);
    assert!(!before_report.recovered_device);
    assert_eq!(host.device_recovery_count(), 0);
    let before_lit = non_black_pixel_count(&before_rgba);
    assert!(before_lit > 8_000, "baseline frame must be non-blank");

    // Simulate a GPU driver reset / DeviceLost event.
    host.mark_device_lost("wave9 gallery2 simulated GPU DeviceLost");
    assert!(host.is_device_lost());

    // Next offscreen render must automatically recreate the GPU device, renderer,
    // and 4x MSAA offscreen target and produce an intact frame.
    let (after_report, after_rgba) = host
        .render_offscreen_rgba8()
        .expect("auto-recover and render post-DeviceLost frame");
    assert!(!host.is_device_lost());
    assert!(after_report.recovered_device);
    assert_eq!(after_report.device_epoch, 2);
    assert_eq!(host.device_epoch(), 2);
    assert_eq!(host.device_recovery_count(), 1);
    assert_eq!(after_rgba.len(), (width * height * 4) as usize);
    assert_valid_a11y_tree(&after_report.a11y_tree, "post-DeviceLost frame");

    let after_lit = non_black_pixel_count(&after_rgba);
    assert!(
        after_lit > 8_000,
        "post-DeviceLost frame must render crisp non-blank content ({after_lit} lit pixels)"
    );
    let diff_ratio = (before_lit as f64 - after_lit as f64).abs() / before_lit as f64;
    assert!(
        diff_ratio < 0.05,
        "post-DeviceLost lit pixel coverage drifted too far (before={before_lit}, after={after_lit})"
    );
}
