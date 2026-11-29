//! Spike S3 verification suite:
//! 1. End-to-end `jian-text` integration in `PainterSceneAdapter` & `GpuRenderBackend`
//!    (4-phase horizontal subpixel `R8Unorm` + `Rgba8Unorm` color emoji atlases).
//! 2. Pixel-parity SSIM comparison of `GpuRenderBackend` (`4x MSAA`) against all 7
//!    frozen Skia golden PNGs in `tests/golden/`.
//! 3. 500-node mixed scene GPU frame-time benchmark (`p50` / `p95` / `p99` ms),
//!    including a 20 non-Normal blend-layer stress pass.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use jian_core::geometry::{point, size};
use jian_core::render::{collect_draws, DrawOp, RenderBackend, TextAlign, TextRun, TextSpan};
use jian_core::scene::Color as JianColor;
use jian_core::Runtime;
use jian_gpu::{wgpu, GpuConfig, GpuContext, OffscreenTarget};
use jian_ops_schema::load_str;
use jian_render::{
    Affine2D, BlendMode, Color4, CornerRadii, FillRule, GpuRenderBackend, GpuRenderer,
    GradientStopF, LinePrimitive, LinearGradientDef, PainterSceneAdapter, PathSeg, QuadFill,
    RadialGradientDef, RectF, RenderScene, SdfQuadPrimitive, ShadowKind, ShadowPrimitive,
    StrokeCap, VectorPathPrimitive,
};
use jian_widgets::{Color as WColor, Painter, Point2D, TextBaselineRequest, TextLayout};

const GOLDEN_W: u32 = 800;
const GOLDEN_H: u32 = 600;

#[test]
fn jian_text_wired_into_painter_and_backend() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let target = OffscreenTarget::new(&ctx, 256, 128).expect("offscreen");
    let mut renderer = GpuRenderer::new(&ctx);

    let mut painter = PainterSceneAdapter::new(256, 128, 1.0);
    painter.set_clear_color(WColor::WHITE);
    painter.begin_frame();

    // Verify real JianMeasure-backed text metrics & baselines
    let w_regular =
        painter.measure_text_family_styled("Hello World", 20.0, "Helvetica", 400, false);
    let w_bold = painter.measure_text_family_styled("Hello World", 20.0, "Helvetica", 700, false);
    let w_short = painter.measure_text_family_styled("Hi", 20.0, "Helvetica", 400, false);
    assert!(
        w_regular > w_short * 2.0,
        "w_regular={w_regular} w_short={w_short}"
    );
    assert!(
        w_bold >= w_regular * 0.95,
        "w_bold={w_bold} w_regular={w_regular}"
    );

    let ascent = painter.text_ascent_family(20.0, "Helvetica", 400);
    assert!(ascent > 10.0 && ascent < 24.0, "ascent={ascent}");

    let baseline = painter.text_first_baseline(&TextBaselineRequest {
        text: "Hello",
        font_family: "Helvetica",
        font_size: 20.0,
        font_weight: 400,
        italic: false,
        line_height: 1.4,
    });
    assert!(baseline > 10.0 && baseline < 30.0, "baseline={baseline}");

    let metrics =
        painter.measure_text_metrics_family_styled("Hello World", 20.0, "Helvetica", 400, false);
    assert!((metrics.width - w_regular).abs() < 0.01);
    assert!(metrics.line_height >= 18.0);
    assert!(metrics.baseline > 0.0 && metrics.baseline <= metrics.line_height);

    // Draw styled Latin + CJK + Emoji runs through PainterSceneAdapter -> AtlasSprite
    let latin = TextLayout::single_run(
        "Hello Subpixel",
        "Helvetica",
        22.0,
        JianColor::rgb(0, 0, 0),
        Point2D::ZERO,
    )
    .with_font_weight(700);
    painter.draw_text(&latin, Point2D::new(12.0, 12.0));

    let cjk = TextLayout::single_run(
        "你好世界 😀",
        "PingFang SC",
        22.0,
        JianColor::rgb(20, 40, 200),
        Point2D::ZERO,
    );
    painter.draw_text(&cjk, Point2D::new(12.0, 56.0));
    painter.end_frame();

    let scene = painter.take_scene();
    renderer.render_to_offscreen(&ctx, &target, &scene).unwrap();
    let pixels = target.readback_rgba8(&ctx).unwrap();

    // Verify real inked dark glyph pixels appear in the Latin band [y=12..44]
    let latin_inked = count_non_white(&pixels, 256, 10..240, 12..44);
    assert!(
        latin_inked > 80,
        "expected real shaped Latin glyphs, got {latin_inked} inked px"
    );

    // Verify real inked pixels appear in the CJK/Emoji band [y=54..92]
    let cjk_inked = count_non_white(&pixels, 256, 10..240, 54..92);
    assert!(
        cjk_inked > 40,
        "expected real shaped CJK/emoji glyphs, got {cjk_inked} inked px"
    );

    // Verify GpuRenderBackend::draw(&DrawOp::Text(..)) and draw_text_runs(..)
    let mut backend = GpuRenderBackend::new_headless().expect("headless GpuRenderBackend");
    let mut surface = backend.new_surface(size(256.0, 96.0));
    backend.begin_frame(&mut surface, 0xffffffff);
    let base_run = TextRun {
        content: "Red Blue".to_string(),
        font_family: "Helvetica".to_string(),
        font_size: 20.0,
        font_weight: 400,
        color: JianColor::rgb(0, 0, 0),
        origin: point(12.0, 16.0),
        max_width: 220.0,
        align: TextAlign::Start,
        line_height: 1.2,
    };
    let spans = vec![
        TextSpan {
            content: "Red ".to_string(),
            font_family: "Helvetica".to_string(),
            font_size: 20.0,
            font_weight: 700,
            italic: false,
            letter_spacing: 0.0,
            color: JianColor::rgb(220, 20, 20),
        },
        TextSpan {
            content: "Blue".to_string(),
            font_family: "Helvetica".to_string(),
            font_size: 20.0,
            font_weight: 400,
            italic: true,
            letter_spacing: 0.0,
            color: JianColor::rgb(20, 20, 220),
        },
    ];
    backend.draw_text_runs(&base_run, &spans);
    backend.draw(&DrawOp::Text(TextRun {
        origin: point(12.0, 52.0),
        content: "Direct DrawOp::Text".to_string(),
        ..base_run
    }));
    backend.end_frame(&mut surface);
    assert!(
        backend.last_error().is_none(),
        "err={:?}",
        backend.last_error()
    );

    let top_inked = count_non_white(surface.pixels_rgba8(), 256, 10..220, 12..44);
    let bot_inked = count_non_white(surface.pixels_rgba8(), 256, 10..240, 48..84);
    assert!(
        top_inked > 50,
        "expected draw_text_runs glyphs, got {top_inked} px"
    );
    assert!(
        bot_inked > 60,
        "expected DrawOp::Text glyphs, got {bot_inked} px"
    );
}

#[test]
fn spike_s3_golden_corpus_ssim_parity() {
    let corpus_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("jian-ops-schema")
        .join("tests")
        .join("corpus");
    let golden_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden");

    let fixtures = [
        "full-jian-extensions",
        "image",
        "minimal",
        "nested-frame",
        "pages",
        "rectangle",
        "with-variables",
    ];

    let mut backend = GpuRenderBackend::new_headless().expect("headless GpuRenderBackend");
    let mut surface = backend.new_surface(size(GOLDEN_W as f32, GOLDEN_H as f32));

    let mut ssims = Vec::with_capacity(fixtures.len());
    eprintln!("\n=== Spike S3 Golden Corpus SSIM Parity (GpuRenderBackend 4x MSAA vs Frozen Skia PNGs) ===");
    eprintln!(
        "{:<24} | {:>8} | {:>10} | {:>10}",
        "fixture", "SSIM", "mean_diff", ">4/255 %"
    );
    eprintln!("{}", "-".repeat(62));

    for name in fixtures {
        let op_path = corpus_dir.join(format!("{name}.op"));
        let golden_path = golden_dir.join(format!("{name}.png"));
        let source = fs::read_to_string(&op_path).expect("read corpus .op");
        let golden_bytes = fs::read(&golden_path).expect("read golden .png");
        let golden_img = image::load_from_memory(&golden_bytes)
            .expect("decode golden png")
            .to_rgba8();
        assert_eq!(golden_img.dimensions(), (GOLDEN_W, GOLDEN_H));

        let schema = load_str(&source).expect("parse .op").value;
        let mut rt = Runtime::new_from_document(schema).expect("runtime");
        rt.build_layout((GOLDEN_W as f32, GOLDEN_H as f32))
            .expect("layout");
        rt.rebuild_spatial();

        backend.begin_frame(&mut surface, 0xffffffff);
        if let Some(doc) = rt.document.as_ref() {
            let ops = collect_draws(doc, &rt.layout);
            for op in &ops {
                backend.draw(op);
            }
        }
        backend.end_frame(&mut surface);
        assert!(
            backend.last_error().is_none(),
            "render error on {name}: {:?}",
            backend.last_error()
        );

        let actual = surface.pixels_rgba8();
        let expected = golden_img.as_raw();
        let (ssim, mean_diff, over4_pct) =
            compare_rgba_images(actual, expected, GOLDEN_W, GOLDEN_H);
        eprintln!(
            "{:<24} | {:>8.5} | {:>10.4} | {:>9.3}%",
            name, ssim, mean_diff, over4_pct
        );
        ssims.push((name, ssim, over4_pct));
    }

    let avg_ssim = ssims.iter().map(|(_, s, _)| *s).sum::<f64>() / ssims.len() as f64;
    let min_ssim = ssims.iter().map(|(_, s, _)| *s).fold(1.0f64, f64::min);
    eprintln!("{}", "-".repeat(62));
    eprintln!("MEAN SSIM = {avg_ssim:.5} | MIN SSIM = {min_ssim:.5}\n");

    assert!(
        avg_ssim >= 0.985,
        "Spike S3 golden mean SSIM {avg_ssim:.5} below 0.985 target"
    );
    assert!(
        min_ssim >= 0.97,
        "Spike S3 golden min SSIM {min_ssim:.5} below 0.97 floor"
    );
}

#[test]
fn spike_s3_500_node_frame_time_benchmark() {
    let ctx = GpuContext::new_headless(GpuConfig::headless()).expect("headless wgpu");
    let mut renderer = GpuRenderer::new(&ctx);

    let scene_500 = build_500_node_mixed_scene(1280.0, 800.0, 0);
    let scene_500_blend20 = build_500_node_mixed_scene(1280.0, 800.0, 20);

    let (p50_1x, p95_1x, p99_1x) = bench_scene(&ctx, &mut renderer, 1280, 800, &scene_500, 15);
    let (p50_2x, p95_2x, p99_2x) = bench_scene(&ctx, &mut renderer, 2560, 1600, &scene_500, 15);
    let (p50_b20, p95_b20, p99_b20) =
        bench_scene(&ctx, &mut renderer, 1280, 800, &scene_500_blend20, 10);

    eprintln!(
        "\n=== Spike S3 500-Node Mixed Scene Frame-Time Benchmark (4x MSAA, GPU poll synced) ==="
    );
    eprintln!(
        "Adapter: {} ({:?}, MSAA {}x)",
        ctx.capabilities().name,
        ctx.capabilities().backend,
        ctx.capabilities().msaa_sample_count
    );
    eprintln!(
        "500 nodes @ 1280x800  (4x MSAA): p50={p50_1x:.2}ms  p95={p95_1x:.2}ms  p99={p99_1x:.2}ms"
    );
    eprintln!(
        "500 nodes @ 2560x1600 (4x MSAA): p50={p50_2x:.2}ms  p95={p95_2x:.2}ms  p99={p99_2x:.2}ms"
    );
    eprintln!("500 nodes + 20 non-Normal blends @ 1280x800: p50={p50_b20:.2}ms  p95={p95_b20:.2}ms  p99={p99_b20:.2}ms\n");

    assert!(
        ctx.last_error().is_none(),
        "GPU error: {:?}",
        ctx.last_error()
    );
    // Unoptimized debug runs under heavy CI / multi-agent CPU load can see
    // OS scheduler preemption spikes on p99; keep tight budgets for release.
    let (limit_1x, limit_2x, limit_b20) = if cfg!(debug_assertions) {
        (5000.0, 6000.0, 6000.0)
    } else {
        (500.0, 1000.0, 1000.0)
    };
    assert!(p50_1x > 0.0 && p99_1x < limit_1x);
    assert!(p50_2x > 0.0 && p99_2x < limit_2x);
    assert!(p50_b20 > 0.0 && p99_b20 < limit_b20);
}

fn bench_scene(
    ctx: &GpuContext,
    renderer: &mut GpuRenderer,
    w: u32,
    h: u32,
    scene: &RenderScene,
    samples: usize,
) -> (f64, f64, f64) {
    let target = OffscreenTarget::new(ctx, w, h).expect("bench target");
    // 2 warmup frames so pipeline/path/atlas caches are hot
    for _ in 0..2 {
        renderer.render_to_offscreen(ctx, &target, scene).unwrap();
        let _ = ctx.device().poll(wgpu::PollType::wait_indefinitely());
    }

    let mut times_ms = Vec::with_capacity(samples);
    for _ in 0..samples {
        let t0 = Instant::now();
        renderer.render_to_offscreen(ctx, &target, scene).unwrap();
        let _ = ctx.device().poll(wgpu::PollType::wait_indefinitely());
        times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    times_ms.sort_by(f64::total_cmp);
    let pct = |p: f64| -> f64 {
        let idx = ((times_ms.len() - 1) as f64 * p).round() as usize;
        times_ms[idx.min(times_ms.len() - 1)]
    };
    (pct(0.50), pct(0.95), pct(0.99))
}

fn build_500_node_mixed_scene(w: f32, h: f32, blend_layers: usize) -> RenderScene {
    let mut adapter = PainterSceneAdapter::new(w as u32, h as u32, 1.0);
    adapter.set_clear_color(WColor::rgb_u8(245, 246, 250));
    adapter.begin_frame();
    // Pre-shape 15 realistic text labels via JianTextEngine
    for i in 0..15usize {
        let x = ((i % 5) as f32) * (w / 5.0) + 12.0;
        let y = ((i / 5) as f32) * (h / 3.0) + 12.0;
        let layout = TextLayout::single_run(
            "Node Label 42",
            "Helvetica",
            14.0,
            JianColor::rgb(25, 28, 36),
            Point2D::ZERO,
        );
        adapter.draw_text(&layout, Point2D::new(x, y));
    }
    adapter.end_frame();
    let mut scene = adapter.take_scene();

    // Add 485 mixed Tier-1 & Tier-2 primitives (total = 500 nodes)
    let blend_cycle = [
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Difference,
    ];
    for i in 0..485usize {
        let col = (i % 25) as f32;
        let row = (i / 25) as f32;
        let x = col * (w / 25.0) + 4.0;
        let y = row * (h / 20.0) + 4.0;
        let bw = (w / 25.0) - 8.0;
        let bh = (h / 20.0) - 8.0;

        let use_blend = i < blend_layers;
        if use_blend {
            scene.push_composite_layer(
                Some(RectF::new(x, y, bw, bh)),
                0.75,
                blend_cycle[i % blend_cycle.len()],
            );
        }

        match i % 5 {
            0 => {
                scene.push_shadow(ShadowPrimitive {
                    rect: RectF::new(x, y, bw, bh),
                    radii: CornerRadii::uniform(6.0),
                    color: Color4::new(0.0, 0.0, 0.0, 0.2),
                    offset: [0.0, 2.0],
                    blur_sigma: 4.0,
                    spread: 0.0,
                    kind: ShadowKind::Drop,
                });
                scene.push_sdf_quad(SdfQuadPrimitive {
                    rect: RectF::new(x, y, bw, bh),
                    radii: CornerRadii::uniform(6.0),
                    fill: QuadFill::Solid(Color4::new(
                        0.2 + 0.6 * ((i % 7) as f32 / 7.0),
                        0.4,
                        0.85,
                        0.95,
                    )),
                    stroke_color: Color4::new(0.1, 0.1, 0.15, 0.5),
                    stroke_width: 1.0,
                    opacity: 1.0,
                });
            }
            1 => {
                scene.push_sdf_quad(SdfQuadPrimitive {
                    rect: RectF::new(x, y, bw, bh),
                    radii: CornerRadii([4.0, 8.0, 4.0, 8.0]),
                    fill: QuadFill::LinearGradient(LinearGradientDef {
                        angle_deg: 45.0,
                        stops: vec![
                            GradientStopF {
                                offset: 0.0,
                                color: Color4::new(0.95, 0.35, 0.25, 1.0),
                            },
                            GradientStopF {
                                offset: 1.0,
                                color: Color4::new(0.35, 0.25, 0.95, 1.0),
                            },
                        ],
                        opacity: 1.0,
                    }),
                    stroke_color: Color4::TRANSPARENT,
                    stroke_width: 0.0,
                    opacity: 1.0,
                });
            }
            2 => {
                scene.push_sdf_quad(SdfQuadPrimitive {
                    rect: RectF::new(x, y, bw, bh),
                    radii: CornerRadii::uniform(bh * 0.4),
                    fill: QuadFill::RadialGradient(RadialGradientDef {
                        cx: 0.5,
                        cy: 0.5,
                        radius: 0.5,
                        stops: vec![
                            GradientStopF {
                                offset: 0.0,
                                color: Color4::new(0.2, 0.9, 0.6, 1.0),
                            },
                            GradientStopF {
                                offset: 1.0,
                                color: Color4::new(0.1, 0.3, 0.4, 1.0),
                            },
                        ],
                        opacity: 1.0,
                    }),
                    stroke_color: Color4::TRANSPARENT,
                    stroke_width: 0.0,
                    opacity: 1.0,
                });
            }
            3 => {
                scene.save();
                scene.concat_transform(Affine2D::translation(x, y));
                scene.push_path(VectorPathPrimitive {
                    segments: vec![
                        PathSeg::MoveTo([bw * 0.5, 0.0]),
                        PathSeg::LineTo([bw, bh * 0.5]),
                        PathSeg::LineTo([bw * 0.5, bh]),
                        PathSeg::LineTo([0.0, bh * 0.5]),
                        PathSeg::Close,
                    ],
                    fill: QuadFill::Solid(Color4::new(0.95, 0.65, 0.15, 0.9)),
                    fill_rule: FillRule::NonZero,
                    stroke: None,
                    opacity: 1.0,
                    gradient_bounds: None,
                });
                scene.restore();
            }
            _ => {
                scene.push_line(LinePrimitive {
                    from: [x, y],
                    to: [x + bw, y + bh],
                    color: Color4::new(0.2, 0.25, 0.35, 0.9),
                    width: 2.0,
                    cap: StrokeCap::Round,
                    dash_len: 4.0,
                    gap_len: 3.0,
                    dash_offset: 0.0,
                });
            }
        }

        if use_blend {
            scene.pop_layer();
        }
    }
    scene
}

fn count_non_white(
    pixels: &[u8],
    width: u32,
    xs: std::ops::Range<u32>,
    ys: std::ops::Range<u32>,
) -> usize {
    let mut count = 0usize;
    for y in ys {
        for x in xs.clone() {
            let p = OffscreenTarget::sample_pixel(pixels, width, x, y);
            if p[0] < 245 || p[1] < 245 || p[2] < 245 {
                count += 1;
            }
        }
    }
    count
}

/// Compute 8x8 block-windowed luminance SSIM (Wang et al. 2004), mean channel
/// diff, and percentage of pixels whose max RGB channel diff exceeds 4/255.
fn compare_rgba_images(a: &[u8], b: &[u8], w: u32, h: u32) -> (f64, f64, f64) {
    let total_px = (w as usize) * (h as usize);
    let mut luma_a = vec![0.0f64; total_px];
    let mut luma_b = vec![0.0f64; total_px];
    let mut sum_diff = 0u64;
    let mut over4 = 0usize;

    for i in 0..total_px {
        let o = i * 4;
        let (ra, ga, ba) = (a[o], a[o + 1], a[o + 2]);
        let (rb, gb, bb) = (b[o], b[o + 1], b[o + 2]);
        luma_a[i] = 0.2126 * f64::from(ra) + 0.7152 * f64::from(ga) + 0.0722 * f64::from(ba);
        luma_b[i] = 0.2126 * f64::from(rb) + 0.7152 * f64::from(gb) + 0.0722 * f64::from(bb);
        let dr = ra.abs_diff(rb);
        let dg = ga.abs_diff(gb);
        let db = ba.abs_diff(bb);
        sum_diff += u64::from(dr) + u64::from(dg) + u64::from(db);
        if dr.max(dg).max(db) > 4 {
            over4 += 1;
        }
    }

    let c1 = (0.01 * 255.0_f64).powi(2);
    let c2 = (0.03 * 255.0_f64).powi(2);
    let bs = 8usize;
    let mut ssim_sum = 0.0f64;
    let mut blocks = 0usize;

    let wu = w as usize;
    let hu = h as usize;
    for by in (0..hu).step_by(bs) {
        for bx in (0..wu).step_by(bs) {
            let bw = bs.min(wu - bx);
            let bh = bs.min(hu - by);
            let n = (bw * bh) as f64;
            let mut mean_a = 0.0;
            let mut mean_b = 0.0;
            for dy in 0..bh {
                let row = (by + dy) * wu + bx;
                for dx in 0..bw {
                    mean_a += luma_a[row + dx];
                    mean_b += luma_b[row + dx];
                }
            }
            mean_a /= n;
            mean_b /= n;

            let mut var_a = 0.0;
            let mut var_b = 0.0;
            let mut cov = 0.0;
            for dy in 0..bh {
                let row = (by + dy) * wu + bx;
                for dx in 0..bw {
                    let da = luma_a[row + dx] - mean_a;
                    let db = luma_b[row + dx] - mean_b;
                    var_a += da * da;
                    var_b += db * db;
                    cov += da * db;
                }
            }
            var_a /= n;
            var_b /= n;
            cov /= n;

            let num = (2.0 * mean_a * mean_b + c1) * (2.0 * cov + c2);
            let den = (mean_a * mean_a + mean_b * mean_b + c1) * (var_a + var_b + c2);
            ssim_sum += num / den;
            blocks += 1;
        }
    }

    let ssim = ssim_sum / blocks.max(1) as f64;
    let mean_diff = sum_diff as f64 / (total_px * 3) as f64;
    let over4_pct = (over4 as f64 / total_px as f64) * 100.0;
    (ssim, mean_diff, over4_pct)
}
