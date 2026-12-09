//! `jian player --ui-shell` — mount a `.op` / `.op.pack` document inside
//! `jian_ui::OpDslView` hosted on `jian_ui::WgpuWindowHost` (pure-Rust `wgpu`,
//! zero Skia). Supports optional scripted pointer taps (`--ui-shell-tap X,Y`)
//! and PNG frame export (`--ui-shell-out PATH`).

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use jian_core::Runtime;
use jian_ui::{OpDslView, Point2D, WgpuHostError, WgpuWindowHost};
use serde_json::json;
use thiserror::Error;

use crate::pack_reader::{looks_like_op_pack, read_op_pack};
use crate::PlayerArgs;

#[derive(Debug, Error)]
pub enum UiShellError {
    #[error("invalid `--size` `{raw}` (expected `WxH`, e.g. `800x600`)")]
    InvalidSize { raw: String },
    #[error("invalid `--ui-shell-tap` `{raw}` (expected `X,Y`, e.g. `84,52`)")]
    InvalidTap { raw: String },
    #[error("wgpu window host error: {0}")]
    Host(#[from] WgpuHostError),
    #[error("failed to encode PNG to `{path}`: {source}")]
    PngEncode {
        path: String,
        #[source]
        source: png::EncodingError,
    },
}

fn parse_size(raw: Option<&str>) -> Result<(u32, u32), UiShellError> {
    let Some(s) = raw else {
        return Ok((800, 600));
    };
    let (w_str, h_str) = s
        .split_once('x')
        .or_else(|| s.split_once('X'))
        .ok_or_else(|| UiShellError::InvalidSize { raw: s.to_owned() })?;
    let w: u32 = w_str
        .trim()
        .parse()
        .map_err(|_| UiShellError::InvalidSize { raw: s.to_owned() })?;
    let h: u32 = h_str
        .trim()
        .parse()
        .map_err(|_| UiShellError::InvalidSize { raw: s.to_owned() })?;
    if w == 0 || h == 0 {
        return Err(UiShellError::InvalidSize { raw: s.to_owned() });
    }
    Ok((w, h))
}

fn parse_tap(raw: &str) -> Result<Point2D, UiShellError> {
    let (x_str, y_str) = raw
        .split_once(',')
        .ok_or_else(|| UiShellError::InvalidTap {
            raw: raw.to_owned(),
        })?;
    let x: f32 = x_str.trim().parse().map_err(|_| UiShellError::InvalidTap {
        raw: raw.to_owned(),
    })?;
    let y: f32 = y_str.trim().parse().map_err(|_| UiShellError::InvalidTap {
        raw: raw.to_owned(),
    })?;
    if !x.is_finite() || !y.is_finite() {
        return Err(UiShellError::InvalidTap {
            raw: raw.to_owned(),
        });
    }
    Ok(Point2D::new(x, y))
}

fn load_op_view(path: &Path) -> Result<OpDslView> {
    if looks_like_op_pack(path) {
        let pack = read_op_pack(path)
            .with_context(|| format!("failed to read .op.pack `{}`", path.display()))?;
        let mut runtime = Runtime::new();
        runtime
            .replace_document(pack.schema)
            .with_context(|| format!("failed to load document from `{}`", path.display()))?;
        Ok(OpDslView::from_runtime(runtime))
    } else {
        let src = fs::read_to_string(path)
            .with_context(|| format!("failed to read .op file `{}`", path.display()))?;
        OpDslView::from_source(&src)
            .with_context(|| format!("failed to mount `{}` in OpDslView", path.display()))
    }
}

fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), UiShellError> {
    let file = File::create(path).map_err(|e| UiShellError::PngEncode {
        path: path.display().to_string(),
        source: png::EncodingError::IoError(e),
    })?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|source| UiShellError::PngEncode {
            path: path.display().to_string(),
            source,
        })?;
    writer
        .write_image_data(rgba)
        .map_err(|source| UiShellError::PngEncode {
            path: path.display().to_string(),
            source,
        })
}

/// Run `jian player --ui-shell` using `jian_ui::OpDslView` + `jian_ui::WgpuWindowHost`.
pub fn run(args: &PlayerArgs) -> Result<ExitCode> {
    let (logical_w, logical_h) = parse_size(args.size.as_deref())?;
    let dpi = args.dpi.unwrap_or(1.0) as f32;
    let phys_w = ((logical_w as f32) * dpi).round().max(1.0) as u32;
    let phys_h = ((logical_h as f32) * dpi).round().max(1.0) as u32;

    let op_view_inner = load_op_view(&args.path)?;
    let mut host = WgpuWindowHost::new_offscreen(phys_w, phys_h, dpi)?;
    let op_view = host.new_entity(|_| op_view_inner);
    host.mount_root_view(&op_view);

    // Initial render so hitboxes & layout are populated before scripted taps.
    let (mut report, mut rgba) = host.render_offscreen_rgba8()?;

    let mut taps_dispatched = 0usize;
    for raw_tap in &args.ui_shell_tap {
        let pt = parse_tap(raw_tap)?;
        let _ = host.click(pt);
        taps_dispatched += 1;
    }
    if taps_dispatched > 0 {
        let (post_report, post_rgba) = host.render_offscreen_rgba8()?;
        report = post_report;
        rgba = post_rgba;
    }

    if let Some(out_path) = &args.ui_shell_out {
        write_rgba_png(out_path, phys_w, phys_h, &rgba)?;
    }

    let non_blank_pixels = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] != 0 || px[1] != 0 || px[2] != 0)
        .count();
    let notify_gen = host.read_entity(&op_view, OpDslView::notify_generation);
    let app_state = host.read_entity(&op_view, |v| v.runtime().state.app_snapshot());

    let summary = json!({
        "ui_shell": "jian-ui",
        "path": args.path.display().to_string(),
        "width": phys_w,
        "height": phys_h,
        "dpi": dpi,
        "device_epoch": report.device_epoch,
        "a11y_nodes": report.a11y_tree.nodes.len(),
        "taps_dispatched": taps_dispatched,
        "op_notify_generation": notify_gen,
        "non_blank_pixels": non_blank_pixels,
        "app_state": app_state,
        "out_png": args.ui_shell_out.as_ref().map(|p| p.display().to_string()),
    });
    println!("{summary}");
    Ok(ExitCode::SUCCESS)
}
