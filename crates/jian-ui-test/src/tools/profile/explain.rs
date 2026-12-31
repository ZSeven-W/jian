//! Report eligibility using the same rasterizer and upload planner as the X11 host.
//! This pass does not create a surface or count toward profile timings.
use crate::tools::editor::Editor;
use jian_gallery::{Gallery2App, GalleryTab};
use jian_render::{renderer::PixmapFrames, JianTextEngine};
use jian_ui::{Point2D, WgpuWindowHost};
use serde_json::{json, Value};
use std::sync::Arc;

fn record(
    host: &mut WgpuWindowHost,
    frames: &mut PixmapFrames,
    name: &str,
) -> Result<Value, String> {
    let (scene, report) = host.render_scene().map_err(|e| e.to_string())?;
    let size = (report.physical_size.width, report.physical_size.height);
    let mut result = json!({"sample":name,"physical_size":size,"ops":scene.ops.len(),"scale":report.scale_factor});
    match frames.update(size, &scene) {
        Some(update) => {
            result["path"] = json!("raster");
            result["upload_bytes"] = json!(update.bytes.len());
            result["dirty_rect"] = json!([update.x, update.y, update.width, update.height]);
        }
        None => {
            result["path"] = json!("wgpu");
            if let Some((index, reason)) = frames.fallback() {
                result["fallback"] = json!({"op_index":index,"reason":reason});
            }
        }
    }
    Ok(result)
}

fn center(host: &WgpuWindowHost, id: &'static str) -> Result<Point2D, String> {
    let r = host
        .window()
        .element_bounds(&id.into())
        .ok_or_else(|| format!("missing target: {id}"))?;
    Ok(r.origin + r.size * 0.5)
}

/// Probe fresh mounts so a previous tab's promotion to wgpu cannot hide a
/// different tab's eligibility. Upload bytes are CPU-side plans, not timings.
pub fn explain(fonts: &[Vec<u8>]) -> Result<Value, String> {
    let engine = if fonts.is_empty() {
        JianTextEngine::new()
    } else {
        let engine = JianTextEngine::bundled_with_registered_fallback();
        for font in fonts {
            engine.register_font_bytes(font.clone());
        }
        engine
    };
    let engine = Arc::new(engine);
    let make = || {
        let mut host = WgpuWindowHost::new_scene_with_text_engine(1180, 820, 1., engine.clone());
        host.window_mut().use_virtual_time();
        host.window_mut().set_incremental_layout(true);
        host
    };
    let mut samples = vec![];
    for tab in GalleryTab::ALL {
        let mut host = make();
        let root = host.new_entity(|cx| Gallery2App::new(cx).expect("gallery fixture"));
        host.update_entity(&root, |gallery, cx| gallery.set_tab(tab, cx));
        host.mount_root_view(&root);
        let mut frames = PixmapFrames::default();
        samples.push(record(&mut host, &mut frames, tab.id())?);
        match tab {
            GalleryTab::Forms => {
                host.click(center(&host, "kit-input-name")?);
                samples.push(record(&mut host, &mut frames, "input-focus")?);
                host.set_ime_preedit(Some("jian".into()));
                samples.push(record(&mut host, &mut frames, "input-preedit")?);
                if !host.text_input("简") {
                    return Err("unhandled text commit".into());
                }
                samples.push(record(&mut host, &mut frames, "input-commit")?);
            }
            GalleryTab::Workspace => {
                let p = center(&host, "kit-virtual-list")?;
                if !host.scroll_wheel(p, 0., -28., jian_ui::Modifiers::empty()) {
                    return Err("list did not handle wheel".into());
                }
                samples.push(record(&mut host, &mut frames, "workspace-scroll")?);
            }
            _ => {}
        }
    }
    let mut host = make();
    let root = host.new_entity(|cx| Editor::new(cx, Default::default(), "Layer 1"));
    host.mount_root_view(&root);
    samples.push(record(&mut host, &mut PixmapFrames::default(), "editor")?);
    let mut host = make();
    let root = host.new_entity(|_| jian_gallery::island::Island::default());
    host.mount_root_view(&root);
    samples.push(record(&mut host, &mut PixmapFrames::default(), "island")?);
    Ok(json!({"mode":"headless_raster_plan","samples":samples}))
}

#[test]
fn diagnostics_report_real_updates_and_effects() {
    let report = explain(&[]).unwrap();
    let sample = |name: &str| {
        report["samples"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["sample"] == name)
            .unwrap()
    };
    assert_eq!(sample("island")["path"], "wgpu");
    assert_eq!(sample("tab-liquid-glass")["path"], "wgpu");
    assert!(sample("tab-liquid-glass")["fallback"]["reason"].is_string());
    assert_eq!(sample("input-commit")["path"], "raster");
    let bytes = sample("input-commit")["upload_bytes"].as_u64().unwrap();
    assert!(bytes > 0 && bytes < 1180 * 820 * 4);
}
