//! Pure-Rust `wgpu` visual-stage bootstrap (`--no-default-features --features wgpu-backend`).
//!
//! Mirrors `startup_visual.rs` using [`jian_render::GpuRenderBackend`] and
//! [`jian_render::GpuSurface`] with zero `jian-skia` / `skia-safe` dependencies.

use std::cell::RefCell;
use std::rc::Rc;

use crate::scene::collect_draws_with_state;
use crate::startup::splash::{self, SplashTimer};
use jian_core::geometry::{point, rect, size};
use jian_core::render::{DrawOp, Paint, RenderBackend, TextAlign, TextRun};
use jian_core::scene::Color;
use jian_core::startup::{
    StartupConfig, StartupDriver, StartupError, StartupPhase, StartupReport, StartupStage,
};
use jian_core::Runtime;
use jian_ops_schema::app::SplashConfig;
use jian_render::{GpuRenderBackend, GpuSurface};

/// Inputs consumed by [`run_visual_stage`] under `wgpu-backend`.
pub struct VisualInputs {
    pub runtime: Runtime,
    pub backend: GpuRenderBackend,
    pub surface: GpuSurface,
    pub physical_size: (u32, u32),
    pub scale: f32,
    pub debug_overlay: bool,
    pub splash: Option<SplashConfig>,
}

/// Outputs returned from [`run_visual_stage`] under `wgpu-backend`.
pub struct VisualHandles {
    pub runtime: Runtime,
    pub backend: GpuRenderBackend,
    pub surface: GpuSurface,
    pub framebuffer: Vec<u8>,
    pub report: StartupReport,
    pub splash_timer: Option<SplashTimer>,
}

/// Error returned when the visual stage fails, reclaiming [`VisualInputs`].
pub struct VisualStageError {
    pub inputs: Box<VisualInputs>,
    pub cause: StartupError,
}

impl std::fmt::Debug for VisualStageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VisualStageError")
            .field("cause", &self.cause)
            .field("inputs", &"<restored: Runtime + GpuSurface>")
            .finish()
    }
}

impl std::fmt::Display for VisualStageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.cause, f)
    }
}

impl std::error::Error for VisualStageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

struct VisualShared {
    runtime: RefCell<Option<Runtime>>,
    surface: RefCell<Option<GpuSurface>>,
    framebuffer: RefCell<Option<Vec<u8>>>,
    physical_size: (u32, u32),
    scale: f32,
    debug_overlay: bool,
    splash: Option<SplashConfig>,
    backend: RefCell<GpuRenderBackend>,
    splash_timer: RefCell<Option<SplashTimer>>,
}

/// Drive the four visual startup phases on pure-Rust `wgpu`.
pub fn run_visual_stage(
    inputs: VisualInputs,
    prior: &StartupReport,
) -> Result<VisualHandles, VisualStageError> {
    let (w, h) = inputs.physical_size;
    let shared = Rc::new(VisualShared {
        runtime: RefCell::new(Some(inputs.runtime)),
        surface: RefCell::new(Some(inputs.surface)),
        framebuffer: RefCell::new(Some(vec![0u8; (w as usize) * (h as usize) * 4])),
        physical_size: inputs.physical_size,
        scale: inputs.scale,
        debug_overlay: inputs.debug_overlay,
        splash: inputs.splash,
        backend: RefCell::new(inputs.backend),
        splash_timer: RefCell::new(None),
    });

    let mut driver = StartupDriver::new();
    register_render_splash(&mut driver, &shared);
    register_render_first_frame(&mut driver, &shared);
    register_present_to_surface(&mut driver, &shared);
    driver.register(StartupPhase::EventPumpReady, || async move { Ok(()) });

    let outcome = driver.run_stage_sync(StartupStage::Visual, prior, StartupConfig::default());
    let shared = Rc::try_unwrap(shared)
        .unwrap_or_else(|_| unreachable!("VisualShared has a single Rc owner"));
    match outcome {
        Ok(report) => Ok(VisualHandles {
            runtime: shared.runtime.into_inner().expect("runtime present"),
            backend: shared.backend.into_inner(),
            surface: shared.surface.into_inner().expect("gpu surface present"),
            framebuffer: shared
                .framebuffer
                .into_inner()
                .expect("framebuffer present"),
            splash_timer: shared.splash_timer.into_inner(),
            report,
        }),
        Err(cause) => Err(VisualStageError {
            inputs: Box::new(VisualInputs {
                runtime: shared.runtime.into_inner().expect("runtime present"),
                backend: shared.backend.into_inner(),
                surface: shared.surface.into_inner().expect("gpu surface present"),
                physical_size: shared.physical_size,
                scale: shared.scale,
                debug_overlay: shared.debug_overlay,
                splash: shared.splash,
            }),
            cause,
        }),
    }
}

fn register_render_splash(driver: &mut StartupDriver, shared: &Rc<VisualShared>) {
    let shared = Rc::clone(shared);
    driver.register(StartupPhase::RenderSplash, move || async move {
        let Some(config) = shared.splash.clone() else {
            return Ok(());
        };
        let mut surf_cell = shared.surface.borrow_mut();
        let surface = surf_cell
            .as_mut()
            .ok_or_else(|| "RenderSplash: wgpu surface absent".to_owned())?;
        let mut backend = shared.backend.borrow_mut();
        let (w, h) = shared.physical_size;
        let (_renderer, timer) =
            splash::paint_with_timer(config, &mut *backend, surface, size(w as f32, h as f32));
        drop(backend);
        *shared.splash_timer.borrow_mut() = Some(timer);
        Ok(())
    });
}

fn register_render_first_frame(driver: &mut StartupDriver, shared: &Rc<VisualShared>) {
    let shared = Rc::clone(shared);
    driver.register(StartupPhase::RenderFirstFrame, move || async move {
        let mut runtime_cell = shared.runtime.borrow_mut();
        let runtime = runtime_cell
            .as_mut()
            .ok_or_else(|| "RenderFirstFrame: runtime absent".to_owned())?;
        runtime.pump(runtime.last_now_ms());
        let Some(doc) = runtime.document.as_ref() else {
            return Err("RenderFirstFrame: no document loaded".to_owned());
        };
        let ops = collect_draws_with_state(doc, &runtime.layout, &runtime.state);

        let mut surf_cell = shared.surface.borrow_mut();
        let surface = surf_cell
            .as_mut()
            .ok_or_else(|| "RenderFirstFrame: wgpu surface absent".to_owned())?;
        let mut backend = shared.backend.borrow_mut();
        backend.begin_frame(surface, 0xffffffff);
        let scale = shared.scale;
        let dpr_scaled = (scale - 1.0).abs() > f32::EPSILON;
        if dpr_scaled {
            backend.push_transform(&jian_core::geometry::Affine2::scale(scale, scale));
        }
        if runtime.standalone_has_motion_paint() {
            jian_core::render::paint_scene_commands(
                &mut *backend,
                runtime.standalone_paint_commands(),
            );
        } else {
            for op in &ops {
                backend.draw(op);
            }
        }
        if dpr_scaled {
            backend.pop();
        }
        if shared.debug_overlay {
            let (w, h) = shared.physical_size;
            for hud in build_visual_debug_overlay(w, h, scale, ops.len()) {
                backend.draw(&hud);
            }
        }
        backend.end_frame(surface);
        if let Some(err) = backend.last_error() {
            return Err(format!("RenderFirstFrame wgpu error: {err}"));
        }
        Ok(())
    });
}

fn register_present_to_surface(driver: &mut StartupDriver, shared: &Rc<VisualShared>) {
    let shared = Rc::clone(shared);
    driver.register(StartupPhase::PresentToSurface, move || async move {
        let surf_cell = shared.surface.borrow();
        let surface = surf_cell
            .as_ref()
            .ok_or_else(|| "PresentToSurface: wgpu surface absent".to_owned())?;
        let mut fb_cell = shared.framebuffer.borrow_mut();
        let fb = fb_cell
            .as_mut()
            .ok_or_else(|| "PresentToSurface: framebuffer cell empty".to_owned())?;
        let pixels = surface.pixels_rgba8();
        if pixels.len() != fb.len() {
            return Err(format!(
                "PresentToSurface: framebuffer size mismatch ({} vs {})",
                pixels.len(),
                fb.len()
            ));
        }
        fb.copy_from_slice(pixels);
        Ok(())
    });
}

fn build_visual_debug_overlay(width: u32, height: u32, scale: f32, op_count: usize) -> Vec<DrawOp> {
    let strip_w = 260.0_f32;
    let strip_h = 24.0_f32;
    vec![
        DrawOp::Rect {
            rect: rect(0.0, 0.0, strip_w, strip_h),
            paint: Paint {
                fill: Some(Color::rgba(0, 0, 0, 0xc0)),
                stroke: None,
                opacity: 1.0,
            },
        },
        DrawOp::Text(TextRun {
            content: format!("{width}x{height} · scale {scale:.2} · {op_count} ops · wgpu"),
            font_family: "system-ui".into(),
            font_size: 12.0,
            font_weight: 500,
            color: Color::rgb(0xff, 0xff, 0xff),
            origin: point(8.0, 6.0),
            max_width: strip_w - 16.0,
            align: TextAlign::Start,
            line_height: 0.0,
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_core::startup::{PhaseTiming, StartupReport};

    fn synthetic_data_path_report() -> StartupReport {
        let phases = StartupPhase::ALL
            .iter()
            .copied()
            .filter(|p| p.stage() == StartupStage::DataPath)
            .map(|phase| PhaseTiming {
                phase,
                started_at_ms: 0.0,
                duration_ms: 0.0,
                on_critical: phase.is_critical(),
                notes: None,
            })
            .collect();
        StartupReport {
            phases,
            first_interactive_ms: 0.0,
        }
    }

    #[test]
    fn wgpu_visual_stage_renders_first_frame_and_populates_framebuffer() {
        let src = r##"{
          "formatVersion": "1.0", "version": "1.0.0", "id": "v",
          "app": { "name": "v", "version": "1", "id": "v" },
          "children": [
            { "type": "frame", "id": "root", "width": 160, "height": 120, "x": 0, "y": 0,
              "children": [
                { "type": "rectangle", "id": "btn", "x": 20, "y": 20, "width": 80, "height": 40,
                  "fill": [{ "type": "solid", "color": "#118844" }] }
              ]
            }
          ]
        }"##;
        let schema = jian_ops_schema::load_str(src).unwrap().value;
        let mut rt = Runtime::new_from_document(schema).unwrap();
        rt.build_layout((160.0, 120.0)).unwrap();
        rt.rebuild_spatial();

        let mut backend = GpuRenderBackend::new_headless().expect("headless wgpu");
        let surface = backend.new_surface(size(160.0, 120.0));
        let inputs = VisualInputs {
            runtime: rt,
            backend,
            surface,
            physical_size: (160, 120),
            scale: 1.0,
            debug_overlay: false,
            splash: None,
        };
        let handles =
            run_visual_stage(inputs, &synthetic_data_path_report()).expect("wgpu visual stage ok");
        assert_eq!(handles.report.phases.len(), 4);
        assert_eq!(handles.framebuffer.len(), 160 * 120 * 4);
        assert!(handles.framebuffer.iter().any(|&b| b != 0));
    }
}
