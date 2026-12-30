//! Deterministic, in-process performance workloads. No system input or surfaces.
use super::profile::{resident_bytes, summary};
use jian_gallery::{island::Island, GALLERY_OP_DEMO_V1, GALLERY_OP_DEMO_V2};
use jian_kit::{VirtualList, VirtualListState};
use jian_render::{
    Affine2D, ClipShape, Color4, CornerRadii, GlassParams, OffscreenConfig, OffscreenRenderer,
    RectF, RenderScene, SceneOp,
};
use jian_ui::{prelude::*, OpDslView, TestAppContext, WgpuWindowHost};
use serde_json::{json, Value};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

fn timed<T>(samples: &mut Vec<u64>, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = f();
    samples.push(start.elapsed().as_nanos() as u64);
    result
}

struct Million(Entity<VirtualListState>, Rc<Cell<usize>>);
impl Render for Million {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self.1.clone();
        VirtualList::new("stress-list", self.0.clone(), 480., move |index, _, _| {
            count.set(count.get() + 1);
            text(index.to_string()).into_any_element()
        })
    }
}

fn scroll(runs: usize) -> Result<Value, String> {
    let mut cx = TestAppContext::new(640., 480.);
    cx.window.set_incremental_layout(true);
    let rows = cx.new_entity(|_| VirtualListState::new(1_000_000, 24.));
    let built = Rc::new(Cell::new(0));
    let root = cx.new_entity(|_| Million(rows.clone(), built.clone()));
    cx.render_view(&root).map_err(|e| e.to_string())?;
    let mut times = vec![];
    let mut peak = 0;
    for i in 0..runs {
        built.set(0);
        let snap = timed(&mut times, || {
            cx.scroll(20., 60., 0., if i == 0 { -12_000_006. } else { -26. });
            cx.render_frame()
        })
        .map_err(|e| e.to_string())?;
        let range = rows.read(&cx.app).visible_range(480.);
        if range.len() != built.get()
            || built.get() > 25
            || snap.bounds(("vlist-row", range.start + 2)).is_none()
        {
            return Err("virtual list built an unexpected row window".into());
        }
        peak = peak.max(built.get());
    }
    Ok(json!({"total_rows":1_000_000,"max_mounted":peak,"scroll_frame_ns":summary(times)}))
}

fn input(runs: usize) -> Result<Value, String> {
    let mut host = WgpuWindowHost::new_scene_only(640, 480, 1.);
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    host.window_mut().on_key_down(
        None,
        Rc::new(move |ev, _, _| {
            if matches!(ev.raw_key.as_str(), "简" | "界" | "面") {
                seen.set(seen.get() + 1);
            }
            true
        }),
    );
    let mut commits = vec![];
    let mut keys = vec![];
    for _ in 0..runs {
        host.set_ime_preedit(Some("jian".into()));
        host.set_ime_preedit(Some("简jie".into()));
        timed(&mut commits, || host.text_input("简界面"));
        timed(&mut keys, || {
            host.key_down("enter", Modifiers::empty(), false)
        });
    }
    if count.get() != runs * 3 || host.ime_preedit().is_some() {
        return Err("IME commit mismatch".into());
    }
    let start = Instant::now();
    let redraws = (0..1000)
        .filter(|i| host.pointer_moved(Point2D::new((i % 600) as f32, 30.), Modifiers::empty()))
        .count();
    let move_ns = start.elapsed().as_nanos() as u64;
    if redraws != 0 {
        return Err("idle pointer caused a redraw".into());
    }
    Ok(
        json!({"commit_dispatch_ns":summary(commits),"key_dispatch_ns":summary(keys),
        "committed_characters":count.get(),"empty_moves":1000,"move_total_ns":move_ns,"requested_redraws":redraws}),
    )
}

fn windows() -> Result<Value, String> {
    let first = WgpuWindowHost::new_scene_only(640, 480, 1.);
    let shared = Arc::clone(first.window().text_engine());
    let label = "Jian UI 窗口";
    shared.measure_text_metrics(label, 16., "sans-serif", 400, false);
    let before = resident_bytes();
    let hits = shared.measure_cache_hits();
    let mut hosts = vec![first];
    for _ in 1..8 {
        let host = WgpuWindowHost::new_scene_with_text_engine(640, 480, 1., Arc::clone(&shared));
        host.window().text_engine().measure_text_family_styled(
            label,
            16.,
            "sans-serif",
            400,
            false,
        );
        hosts.push(host);
    }
    hosts[0].set_ime_preedit(Some("composition".into()));
    if hosts[1..]
        .iter()
        .any(|w| w.ime_preedit().is_some() || !Arc::ptr_eq(&shared, w.window().text_engine()))
    {
        return Err("shared text domain or per-window input isolation failed".into());
    }
    Ok(
        json!({"scene_windows":hosts.len(),"text_engines":1,"additional_width_hits":shared.measure_cache_hits()-hits,
        "rss_one":before,"rss_eight":resident_bytes()}),
    )
}

fn reload(runs: usize) -> Result<Value, String> {
    let mut cx = TestAppContext::new(640., 480.);
    let start = OpDslView::from_source(GALLERY_OP_DEMO_V1).map_err(|e| e.to_string())?;
    let root = cx.new_entity(|_| start);
    let mut changed = vec![];
    let mut repeated = vec![];
    for i in 0..runs {
        let src = if i % 2 == 0 {
            GALLERY_OP_DEMO_V2
        } else {
            GALLERY_OP_DEMO_V1
        };
        let mut apply = || {
            cx.update_entity(&root, |v, cx| {
                v.hot_reload_str(src, cx).map_err(|e| e.to_string())?;
                Ok::<_, String>(v.notify_generation())
            })
        };
        let generation = timed(&mut changed, &mut apply)?;
        if timed(&mut repeated, apply)? != generation || generation != i as u64 + 1 {
            return Err("document update notification mismatch".into());
        }
    }
    Ok(json!({"changed_ns":summary(changed),"duplicate_ns":summary(repeated),"notifications":runs}))
}

fn graphics(runs: usize) -> Result<Value, String> {
    let mut renderer = OffscreenRenderer::new_headless().map_err(|e| e.to_string())?;
    let cfg = OffscreenConfig::new(640, 480);
    let mut host = WgpuWindowHost::new_scene_with_text_engine(
        640,
        480,
        1.,
        Arc::clone(renderer.text_engine()),
    );
    let island = host.new_entity(|_| Island::default());
    host.mount_root_view(&island);
    let items: Arc<[(Rect, f32)]> = (0..10_000)
        .map(|i| {
            (
                Rect::xywh((i % 100) as f32 * 40., (i / 100) as f32 * 40., 30., 30.),
                3.,
            )
        })
        .collect();
    let mut mixed = vec![];
    let mut canvas = vec![];
    let mut previous = None;
    for i in 0..=runs {
        let scale = 1. + (i % 25) as f32 * 0.025;
        let mut panel = RenderScene::new(Color4::BLACK);
        panel.concat_transform(Affine2D([
            scale,
            0.,
            0.,
            scale,
            -(((i * 7) % 500) as f32),
            -32.,
        ]));
        panel.push(SceneOp::SolidRects {
            items: Arc::clone(&items),
            color: Color4::WHITE,
        });
        let frame = timed(&mut canvas, || renderer.render_scene(&cfg, &panel))
            .map_err(|e| e.to_string())?;
        let hash = blake3::hash(&frame.rgba8);
        if previous == Some(hash) {
            return Err("unchanged canvas after pan and zoom".into());
        }
        previous = Some(hash);
        host.update_entity(&island, |v, cx| {
            v.set_time(i as f32 / 30.);
            cx.notify();
        });
        let (mut scene, _) = host.render_scene().map_err(|e| e.to_string())?;
        if !scene
            .ops
            .iter()
            .any(|op| matches!(op, SceneOp::Viewport3d(..)))
        {
            return Err("3D viewport missing".into());
        }
        let rect = RectF::new(80., 120., 240., 80.);
        let radii = CornerRadii([24.; 4]);
        scene.save();
        scene.push_clip(ClipShape::RoundRect { rect, radii });
        scene.push_glass_layer(
            3.,
            GlassParams {
                rect,
                radii,
                strength: 8.,
                width: 12.,
                dispersion: 0.3,
                merge: None,
            },
        );
        scene.pop_layer();
        scene.restore();
        timed(&mut mixed, || renderer.render_scene(&cfg, &scene)).map_err(|e| e.to_string())?;
    }
    if let Some(err) = renderer.context().last_error() {
        return Err(err.to_string());
    }
    Ok(
        json!({"nodes":10_000,"canvas_render_readback_ns":summary(canvas[1..].to_vec()),
        "glass_3d_render_readback_ns":summary(mixed[1..].to_vec())}),
    )
}

/// Run CPU invariants, optionally including real offscreen GPU readback.
pub fn run(runs: usize, gpu: bool) -> Result<Value, String> {
    if !(2..=500).contains(&runs) {
        return Err("runs must be 2..500".into());
    }
    Ok(
        json!({"ok":true,"headless":true,"runs":runs,"input":input(runs)?,
        "scroll":scroll(runs)?,"windows":windows()?,"reload":reload(runs)?,
        "gpu":gpu.then(||graphics(runs)).transpose()?}),
    )
}

#[test]
fn stress_has_structural_gates_without_timing_thresholds() {
    let result = run(3, false).unwrap();
    assert_eq!(result["input"]["committed_characters"], 9);
    assert_eq!(result["reload"]["notifications"], 3);
    assert!(run(0, false).is_err());
}
