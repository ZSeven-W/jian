//! Record the Liquid Glass mobile demo, frame-exact, by stepping its clock.
//!
//!   # stills at chosen times (seconds) for review
//!   JIAN_MOBILE_STILLS=/tmp/stills JIAN_MOBILE_AT=1.5,4.0,9.0 \
//!     cargo test --release -p jian-gallery --test record_mobile_demo -- --ignored
//!   # the whole tour as an H.264 MP4 (needs `ffmpeg` on PATH)
//!   JIAN_MOBILE_VIDEO=/tmp/liquid-glass-mobile.mp4 \
//!     cargo test --release -p jian-gallery --test record_mobile_demo -- --ignored
//!
//! `JIAN_MOBILE_SCALE` (default 3, like an iPhone) and `JIAN_MOBILE_FPS`
//! (default 60) tune the output.

use std::io::Write;
use std::process::{Command, Stdio};

use jian_gallery::mobile_demo::{duration, SCREEN};
use jian_gallery::MobileDemo;
use jian_ui::{Color, WgpuWindowHost};

fn env_f32(key: &str, default: f32) -> f32 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
#[ignore = "renders the demo; run on demand with JIAN_MOBILE_VIDEO or JIAN_MOBILE_STILLS set"]
fn record_mobile_demo() {
    let video = std::env::var("JIAN_MOBILE_VIDEO").ok();
    let stills = std::env::var("JIAN_MOBILE_STILLS").ok();
    if video.is_none() && stills.is_none() {
        return;
    }
    let scale = env_f32("JIAN_MOBILE_SCALE", 3.0);
    let fps = env_f32("JIAN_MOBILE_FPS", 60.0);
    let (pw, ph) = (
        (SCREEN.0 * scale).round() as u32,
        (SCREEN.1 * scale).round() as u32,
    );
    let mut host = WgpuWindowHost::new_offscreen(pw, ph, scale).expect("headless host");
    host.set_clear_color(Color::rgb_u8(248, 248, 249));
    let demo = host.new_entity(|_| MobileDemo::default());
    host.mount_root_view(&demo);
    let frame_at = |host: &mut WgpuWindowHost, t: f32| {
        host.update_entity(&demo, |d, cx| {
            d.t = t;
            cx.notify();
        });
        host.render_offscreen_rgba8().expect("render frame").1
    };

    if let Some(dir) = stills {
        std::fs::create_dir_all(&dir).expect("stills dir");
        let times = std::env::var("JIAN_MOBILE_AT").unwrap_or_else(|_| "1.5,4.0,6.0".to_owned());
        for t in times
            .split(',')
            .filter_map(|s| s.trim().parse::<f32>().ok())
        {
            let rgba = frame_at(&mut host, t);
            let path = format!("{dir}/t{t:06.2}.png");
            image::save_buffer(&path, &rgba, pw, ph, image::ExtendedColorType::Rgba8)
                .expect("write still");
        }
    }

    if let Some(path) = video {
        let mut ffmpeg = Command::new("ffmpeg")
            .args([
                "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s",
            ])
            .arg(format!("{pw}x{ph}"))
            .args(["-r"])
            .arg(format!("{fps}"))
            .args([
                "-i", "-", "-c:v", "libx264", "-preset", "slow", "-crf", "16",
            ])
            .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("start ffmpeg");
        let stdin = ffmpeg.stdin.as_mut().expect("ffmpeg stdin");
        let frames = (duration() * fps).ceil() as u32;
        for i in 0..frames {
            let rgba = frame_at(&mut host, i as f32 / fps);
            stdin.write_all(&rgba).expect("feed ffmpeg");
        }
        drop(ffmpeg.stdin.take());
        assert!(
            ffmpeg.wait().expect("ffmpeg exit").success(),
            "ffmpeg failed"
        );
    }
}
