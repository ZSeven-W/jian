//! Replay against the actual Gallery root. Stdout is one JSON report.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jian_gallery::Gallery2App;
use jian_ui::{accesskit::Role, TestAppContext};
use jian_ui_test::Scenario;
use serde_json::{json, Value};

fn main() -> ExitCode {
    let (status, report) = std::panic::catch_unwind(run)
        .unwrap_or_else(|_| Err("headless runner panicked, see stderr".into()))
        .unwrap_or_else(|message| (2, json!({"ok": false, "error": message})));
    println!("{report}");
    ExitCode::from(status)
}

fn run() -> Result<(u8, Value), String> {
    let usage = "usage: gallery PLAN.json [--inspect] [--png FILE.png]";
    let mut args = std::env::args_os().skip(1);
    let path = args.next().ok_or(usage)?;
    let mut inspect = false;
    let mut png = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--inspect") if !inspect => inspect = true,
            Some("--png") if png.is_none() => {
                let dest = PathBuf::from(args.next().ok_or(usage)?);
                if dest.extension().and_then(|e| e.to_str()) != Some("png") {
                    return Err(usage.into());
                }
                png = Some(dest);
            }
            _ => return Err(usage.into()),
        }
    }
    let plan = Scenario::parse(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)?;
    let mut cx = TestAppContext::new(1180., 820.);
    let view = cx.new_entity(|ctx| Gallery2App::new(ctx).expect("embedded Gallery document"));
    cx.mount_root_view(&view);
    let result = plan.run(&mut cx);
    let mut report = serde_json::to_value(&result).map_err(|e| e.to_string())?;
    if inspect {
        let frame = cx.render_frame().map_err(|e| e.to_string())?;
        let mut ids: Vec<_> = frame
            .element_bounds
            .keys()
            .map(|id| id.stable_key())
            .collect();
        ids.sort();
        let controls: Vec<_> = frame
            .a11y_tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() != Role::Label && node.label().is_some())
            .map(|(id, node)| {
                json!({
                    "role": node.role(),
                    "label": node.label(),
                    "disabled": node.is_disabled(),
                    "focused": *id == frame.a11y_tree.focus,
                    "bounds": node.bounds().map(|b| [b.x0, b.y0, b.x1 - b.x0, b.y1 - b.y0]),
                })
            })
            .collect();
        report["inspect"] = json!({"ids":ids,"controls":controls});
    }
    if let Some(path) = png {
        if let Err(error) = capture(&mut cx, &path) {
            report["ok"] = json!(false);
            report["capture_error"] = json!(error);
            return Ok((if result.ok { 2 } else { 1 }, report));
        }
        report["png"] = json!(path.to_string_lossy());
    }
    Ok((u8::from(!result.ok), report))
}

#[cfg(target_arch = "wasm32")]
fn capture(_: &mut TestAppContext, _: &Path) -> Result<(), String> {
    Err("PNG capture requires a native wgpu adapter".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn capture(cx: &mut TestAppContext, path: &Path) -> Result<(), String> {
    let (_, pixels) = cx
        .render_wgpu_rgba8(jian_ui::Color::rgb_u8(15, 20, 30))
        .map_err(|e| e.to_string())?;
    image::save_buffer(
        path,
        &pixels.rgba8,
        pixels.width,
        pixels.height,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|e| e.to_string())
}
