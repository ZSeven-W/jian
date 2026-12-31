//! Compare identical input across cold layout and incremental passes.
mod explain;
use super::{graphics, session::Session};
pub use explain::explain;
use jian_ui::Point2D;
use serde_json::{json, Value};
use std::time::Instant;

pub(super) fn summary(mut x: Vec<u64>) -> Value {
    x.sort_unstable();
    if x.is_empty() {
        return Value::Null;
    }
    json!({"p50":x[(x.len()-1)/2],"p95":x[(x.len()*95).div_ceil(100)-1],"max":x[x.len()-1]})
}
pub(super) fn resident_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = text.lines().find(|l| l.starts_with("VmRSS:"))?;
        return line
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024);
    }
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("/bin/ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            .ok()?;
        return std::str::from_utf8(&output.stdout)
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?
            .checked_mul(1024);
    }
    #[cfg(windows)]
    {
        // Tasklist reports the working set in KiB. Ignore locale-specific separators.
        let pid = std::process::id();
        let output = std::process::Command::new("tasklist.exe")
            .args(["/fi", &format!("pid eq {pid}"), "/fo", "csv", "/nh"])
            .output()
            .ok()?;
        let line = String::from_utf8_lossy(&output.stdout);
        let memory = line.trim().rsplit("\",\"").next()?;
        return memory
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u64>()
            .ok()?
            .checked_mul(1024);
    }
    #[allow(unreachable_code)]
    None
}

pub fn profile(app: &str, runs: usize, gpu: bool, fonts: &[Vec<u8>]) -> Result<Value, String> {
    if !(2..=500).contains(&runs) {
        return Err("runs must be 2..500".into());
    }
    let mut reports = vec![];
    let mut reference = None;
    for incremental in [false, true] {
        let mut session = Session::new(
            app,
            None,
            &Default::default(),
            Default::default(),
            fonts,
            "",
        )?;
        let cx = &mut session.cx;
        cx.window.set_incremental_layout(incremental);
        cx.window.set_profiling(true);
        if app == "forms" {
            cx.click_on("kit-input-name").map_err(|e| e.to_string())?;
        }
        let mut renderer = gpu.then(|| graphics::renderer(cx)).transpose()?;
        let mut samples = vec![];
        let mut hit = vec![];
        let mut elapsed = vec![];
        let mut signature = blake3::Hasher::new();
        let before = resident_bytes();
        let mut pixel_bytes = 0;
        for i in 0..=runs {
            if app == "workspace" && i > 0 {
                let bounds = cx
                    .window
                    .element_bounds(&"kit-virtual-list".into())
                    .ok_or("workspace missing list")?;
                let p = bounds.origin + bounds.size * 0.5;
                if !cx.scroll(p.x, p.y, 0., -28.) {
                    return Err("workspace list did not scroll".into());
                }
            } else if app == "forms" && i > 0 {
                if i % 2 == 1 {
                    cx.text_input("简");
                } else {
                    cx.key_down("backspace", jian_ui::Modifiers::empty());
                }
            }
            cx.window
                .advance_time(16, &mut cx.app)
                .map_err(|e| e.to_string())?;
            let start = Instant::now();
            let (frame, pixels) = if let Some(r) = renderer.as_mut() {
                let (frame, pixels) = cx
                    .render_wgpu_rgba8_with(r, jian_ui::Color::BLACK)
                    .map_err(|e| e.to_string())?;
                (frame, Some(pixels.rgba8))
            } else {
                (cx.render_frame().map_err(|e| e.to_string())?, None)
            };
            let total = start.elapsed().as_micros() as u64;
            if i == 0 {
                continue;
            }
            elapsed.push(total);
            let p = Point2D::new(40. + (i * 29 % 1080) as f32, 90. + (i * 37 % 680) as f32);
            let t = Instant::now();
            let hits = cx.window.hit_test(p);
            hit.push(t.elapsed().as_nanos() as u64);
            let mut bounds = frame
                .element_bounds
                .iter()
                .map(|(id, r)| format!("{id:?}:{r:?}"))
                .collect::<Vec<_>>();
            bounds.sort();
            signature.update(bounds.join("|").as_bytes());
            for h in hits {
                signature.update(format!("{:?}", h.element_id).as_bytes());
            }
            if let Some(data) = pixels {
                pixel_bytes = data.len();
                signature.update(&data);
            }
            samples.push(cx.window.frame_metrics().unwrap());
        }
        let hash = signature.finalize().to_hex().to_string();
        if let Some(ref expected) = reference {
            if expected != &hash {
                return Err(format!(
                    "{app}: incremental output differs from full layout"
                ));
            }
        } else {
            reference = Some(hash.clone())
        }
        let metrics =
            |f: fn(&jian_ui::window::FrameMetrics) -> u64| summary(samples.iter().map(f).collect());
        reports.push(json!({"incremental":incremental,"frame_us":summary(elapsed),
            "layout_us":metrics(|m|m.layout_us),"prepaint_us":metrics(|m|m.prepaint_us),
            "paint_us":metrics(|m|m.paint_us),"hit_ns":summary(hit),"text_measure_ns":metrics(|m|m.measure_ns),
            "gpu_submit_readback_us":gpu.then(||metrics(|m|m.gpu_submit_readback_us)),
            "layout_nodes":metrics(|m|m.layout_nodes as u64),"reused_nodes":metrics(|m|m.reused_nodes as u64),
            "cached_paints":metrics(|m|m.cached_paints as u64),"rss_before":before,"rss_after":resident_bytes(),
            "rgba_bytes":pixel_bytes,"output":hash}));
    }
    Ok(json!({"app":app,"runs":runs,"gpu":gpu,"equal":true,"passes":reports}))
}
