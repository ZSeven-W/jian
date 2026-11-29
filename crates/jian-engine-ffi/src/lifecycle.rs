//! Engine lifecycle state machine for `jian-engine-ffi` backed by pure-Rust
//! `wgpu` (`jian-gpu` + `jian-render`) and `jian-text`.

use crate::capabilities::CapabilityBridge;
#[cfg(debug_assertions)]
use crate::desc::JianTestCallClass;
use crate::desc::{Callbacks, CreateOptions, JianPointerPhase};
use crate::diagnostics;
use crate::error::{FfiError, FfiResult};
use crate::handle::{layout_error, scale_pair};
use crate::ime::{ImeState, JianImeControlOp};
use crate::storage::DirectoryStorage;
use crate::viewport::JianInsets;
#[cfg(debug_assertions)]
use crate::viewport::JianRect;
use crate::wgpu_engine::WgpuFfiEngine;
use crate::JianStatus;
use jian_core::action::services::Router;
use jian_core::geometry::point;
use jian_core::gesture::{PointerEvent, PointerPhase};
use jian_core::runtime::{FrameDirective, Runtime};
use jian_core::screens::{reconcile_screens_with_layout, ScreenRouter, ScreenTable};
use std::rc::Rc;

pub use crate::handle::JianEngine;
pub(crate) use crate::handle::{call_engine, destroy_engine, validate_viewport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RenderMode {
    Unselected,
    Cpu,
    Gpu,
}

struct Navigation {
    router: Rc<ScreenRouter>,
    table: ScreenTable,
    mounted_path: String,
}

pub(crate) struct Lifecycle {
    pub(crate) runtime: Runtime,
    navigation: Option<Navigation>,
    wgpu_engine: Option<WgpuFfiEngine>,
    // Bumped whenever the GPU surface/context is (re)attached: registered
    // textures from a previous context must re-register (desktop-identical).
    backend_generation: u64,
    mode: RenderMode,
    pub(crate) suspended: bool,
    pending_relayout: bool,
    logical: (f32, f32),
    physical: (u32, u32),
    dpr: f32,
    insets: JianInsets,
    keyboard: f32,
    pub(crate) callbacks: Callbacks,
    pub(crate) ime: ImeState,
    pub(crate) capabilities: Rc<CapabilityBridge>,
    pub(crate) text_geometry: Rc<jian_text::JianTextGeometry>,
    /// Debug fault seams (M4 plan Task 3 Step 1b): armed by the
    /// `jian_test_force_*` entry points, consumed by the next attach/frame.
    #[cfg(all(feature = "debug-hooks", debug_assertions))]
    pub(crate) force_attach_failure: bool,
    #[cfg(all(feature = "debug-hooks", debug_assertions))]
    pub(crate) force_context_loss: bool,
    _storage_dir: Option<String>,
    _asset_base: Option<String>,
}

impl Lifecycle {
    pub(crate) fn new(options: CreateOptions) -> FfiResult<Self> {
        let physical = validate_viewport(options.width, options.height, options.dpr)?;
        let mut runtime = Runtime::new();
        runtime.enable_standalone_motion();
        let capabilities = CapabilityBridge::new(options.callbacks.capability_request.is_some());
        runtime.network = capabilities.clone();
        runtime.async_feedback = capabilities.clone();
        runtime.platform = capabilities.clone();
        runtime.image_resolver = capabilities.clone();
        if let Some(storage_dir) = options.storage_dir.as_ref() {
            runtime.storage = Rc::new(DirectoryStorage::new(storage_dir));
        }
        if let Some(asset_base) = options.asset_base.as_ref() {
            runtime.set_image_document_dir(asset_base);
        }
        let responsive = serde_json::from_str::<serde_json::Value>(&options.document)
            .ok()
            .and_then(|value| value.get("responsive").and_then(serde_json::Value::as_bool))
            .unwrap_or(false);
        if responsive {
            runtime.set_viewport_size_without_relayout((options.width, options.height));
            runtime
                .state
                .set_viewport(options.width, options.height, options.dpr);
        }
        runtime.load_str(&options.document).map_err(|error| {
            FfiError::new(
                JianStatus::BadDocument,
                format!("document could not be loaded: {error}"),
            )
        })?;
        runtime.enable_action_reporting();
        let navigation = runtime.screen_table().map(|table| {
            let path = runtime
                .active_screen_path()
                .unwrap_or_else(|| table.entry_path())
                .to_owned();
            let router = Rc::new(ScreenRouter::new(&path, table.paths()));
            runtime.nav = router.clone();
            Navigation {
                router,
                table,
                mounted_path: path,
            }
        });
        runtime
            .state
            .set_viewport(options.width, options.height, options.dpr);
        runtime
            .state
            .set_viewport_occlusion(0.0, 0.0, 0.0, 0.0, 0.0);
        runtime.scheduler.flush();

        let measure = Rc::new(jian_text::JianMeasure::new());
        runtime
            .build_layout_with(measure, (options.width, options.height))
            .map_err(layout_error)?;

        runtime
            .state
            .set_viewport(options.width, options.height, options.dpr);
        runtime
            .state
            .set_viewport_occlusion(0.0, 0.0, 0.0, 0.0, 0.0);
        runtime.scheduler.flush();
        if options.callbacks.ime_control.is_none() {
            runtime.push_load_warning(
                "ime_control callback is null; platform composition will cancel locally",
            );
        }

        let text_geometry = Rc::new(jian_text::JianTextGeometry::new());
        runtime.install_text_geometry(text_geometry.clone());

        let mut lifecycle = Self {
            runtime,
            navigation,
            wgpu_engine: None,
            backend_generation: 0,
            mode: RenderMode::Unselected,
            suspended: false,
            pending_relayout: false,
            logical: (options.width, options.height),
            physical,
            dpr: options.dpr,
            insets: JianInsets::default(),
            keyboard: 0.0,
            callbacks: options.callbacks,
            ime: ImeState::new(),
            capabilities,
            text_geometry,
            #[cfg(all(feature = "debug-hooks", debug_assertions))]
            force_attach_failure: false,
            #[cfg(all(feature = "debug-hooks", debug_assertions))]
            force_context_loss: false,
            _storage_dir: options.storage_dir,
            _asset_base: options.asset_base,
        };
        lifecycle.refresh_text_geometry();
        lifecycle.emit_runtime_diagnostics();
        Ok(lifecycle)
    }

    /// Spec §6.5: the registering engine relayouts IMMEDIATELY after a
    /// successful `jian_register_font`; while suspended the relayout defers to
    /// resume exactly like a suspended resize.
    pub(crate) fn note_font_registered(&mut self) {
        if self.suspended {
            self.runtime.set_text_geometry_ready(false);
            self.pending_relayout = true;
        } else if let Err(error) = self.runtime.relayout() {
            self.runtime
                .push_layout_error(format!("font registration relayout failed: {error}"));
        }
        self.runtime.mark_dirty();
        self.notify(None);
    }

    pub(crate) fn pixel_size(&self) -> (u32, u32) {
        self.physical
    }

    #[cfg(debug_assertions)]
    pub(crate) fn insets(&self) -> (JianInsets, f32) {
        (self.insets, self.keyboard)
    }

    pub(crate) fn resize(&mut self, width: f32, height: f32, dpr: f32) -> FfiResult<()> {
        let physical = validate_viewport(width, height, dpr)?;
        let previous = (
            self.logical,
            self.physical,
            self.dpr,
            self.insets,
            self.keyboard,
        );
        self.logical = (width, height);
        self.physical = physical;
        self.dpr = dpr;
        self.clamp_occlusion();
        self.runtime
            .set_viewport_size_without_relayout((width, height));
        self.runtime.state.set_viewport(width, height, dpr);
        self.sync_occlusion_signals();

        let was_frozen = self.runtime.input_frozen();
        let mut variant_commit = if let Some(target) = self.runtime.needs_variant_swap(width) {
            match self.runtime.switch_variant(&target) {
                Ok(committed) => committed,
                Err(error) => {
                    self.logical = previous.0;
                    self.physical = previous.1;
                    self.dpr = previous.2;
                    self.insets = previous.3;
                    self.keyboard = previous.4;
                    self.runtime.set_viewport_size_without_relayout(previous.0);
                    self.runtime
                        .state
                        .set_viewport(previous.0 .0, previous.0 .1, previous.2);
                    self.sync_occlusion_signals();
                    return Err(layout_error(error));
                }
            }
        } else {
            false
        };
        if !was_frozen {
            if let Some(request_id) = self.runtime.pending_variant_ime_request() {
                if let Some(callback) = self.callbacks.ime_control {
                    unsafe {
                        callback(
                            self.callbacks.user_data,
                            JianImeControlOp::Commit as i32,
                            request_id,
                        )
                    };
                } else {
                    self.runtime.confirm_ime_cancel(request_id);
                    variant_commit = true;
                }
            }
        }

        if self.suspended {
            self.runtime.set_text_geometry_ready(false);
            self.pending_relayout = true;
        } else if !variant_commit {
            if let Err(error) = self.runtime.relayout() {
                self.logical = previous.0;
                self.physical = previous.1;
                self.dpr = previous.2;
                self.insets = previous.3;
                self.keyboard = previous.4;
                self.runtime.set_viewport_size_without_relayout(previous.0);
                self.runtime
                    .state
                    .set_viewport(previous.0 .0, previous.0 .1, previous.2);
                self.sync_occlusion_signals();
                let _ = self.runtime.relayout();
                return Err(layout_error(error));
            }
        }
        if let Some(wgpu) = self.wgpu_engine.as_mut() {
            wgpu.resize(self.physical, self.dpr);
        }
        self.notify(None);
        Ok(())
    }

    pub(crate) fn set_safe_area(&mut self, insets: JianInsets) -> FfiResult<()> {
        let values = [insets.top, insets.right, insets.bottom, insets.left];
        if values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(FfiError::invalid(
                "safe-area insets must be finite and nonnegative",
            ));
        }
        if insets.top > self.logical.1
            || insets.bottom > self.logical.1
            || insets.left > self.logical.0
            || insets.right > self.logical.0
            || insets.top + insets.bottom > self.logical.1
            || insets.left + insets.right > self.logical.0
        {
            return Err(FfiError::invalid(
                "safe-area insets exceed the logical surface",
            ));
        }
        let previous = self.insets;
        self.insets = insets;
        if let Err(error) = self.occlusion_changed() {
            self.insets = previous;
            self.restore_occlusion_after_failure();
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn set_keyboard(&mut self, height: f32) -> FfiResult<()> {
        if !height.is_finite() || height < 0.0 || height > self.logical.1 {
            return Err(FfiError::invalid(
                "keyboard height must fit the logical surface",
            ));
        }
        let previous = self.keyboard;
        self.keyboard = height;
        if let Err(error) = self.occlusion_changed() {
            self.keyboard = previous;
            self.restore_occlusion_after_failure();
            return Err(error);
        }
        Ok(())
    }

    fn occlusion_changed(&mut self) -> FfiResult<()> {
        self.sync_occlusion_signals();
        if self.suspended {
            self.pending_relayout = true;
            self.runtime.set_text_geometry_ready(false);
        } else {
            self.runtime.relayout().map_err(layout_error)?;
        }
        self.notify(None);
        Ok(())
    }

    fn sync_occlusion_signals(&mut self) {
        self.runtime.state.set_viewport_occlusion(
            self.insets.top,
            self.insets.right,
            self.insets.bottom,
            self.insets.left,
            self.keyboard,
        );
        self.runtime.scheduler.flush();
        self.runtime.mark_dirty();
    }

    fn restore_occlusion_after_failure(&mut self) {
        self.sync_occlusion_signals();
        if !self.suspended {
            let _ = self.runtime.relayout();
        }
    }

    fn clamp_occlusion(&mut self) {
        self.insets.top = self.insets.top.min(self.logical.1);
        self.insets.bottom = self.insets.bottom.min(self.logical.1);
        scale_pair(
            &mut self.insets.top,
            &mut self.insets.bottom,
            self.logical.1,
        );
        self.insets.left = self.insets.left.min(self.logical.0);
        self.insets.right = self.insets.right.min(self.logical.0);
        scale_pair(
            &mut self.insets.left,
            &mut self.insets.right,
            self.logical.0,
        );
        self.keyboard = self.keyboard.min(self.logical.1);
    }

    fn ensure_wgpu_engine(&mut self) -> FfiResult<&mut WgpuFfiEngine> {
        if self.wgpu_engine.is_none() {
            self.wgpu_engine = Some(WgpuFfiEngine::new()?);
        }
        Ok(self.wgpu_engine.as_mut().expect("wgpu engine initialized"))
    }

    pub(crate) unsafe fn attach_surface(&mut self, handle: *mut std::ffi::c_void) -> FfiResult<()> {
        if self.mode != RenderMode::Unselected {
            return Err(FfiError::invalid("render mode is already selected"));
        }
        #[cfg(all(feature = "debug-hooks", debug_assertions))]
        if self.force_attach_failure {
            self.force_attach_failure = false;
            return Err(FfiError::new(
                JianStatus::GpuError,
                "debug-hooks: forced attach failure",
            ));
        }
        let physical = self.physical;
        let dpr = self.dpr;
        let engine = self.ensure_wgpu_engine()?;
        unsafe { engine.attach_surface(handle, physical, dpr) }?;

        self.mode = RenderMode::Gpu;
        self.backend_generation = self.backend_generation.wrapping_add(1);
        self.suspended = false;
        self.runtime.mark_dirty();
        self.notify(None);
        Ok(())
    }

    pub(crate) fn suspend(&mut self) {
        if self.mode == RenderMode::Unselected || self.suspended {
            return;
        }
        if let Some(wgpu) = self.wgpu_engine.as_mut() {
            wgpu.detach_surface();
        }
        self.suspended = true;
        self.pending_relayout = true;
        self.runtime.set_text_geometry_ready(false);
    }

    pub(crate) unsafe fn resume(
        &mut self,
        surface: Option<*mut std::ffi::c_void>,
    ) -> FfiResult<()> {
        match self.mode {
            RenderMode::Unselected => {
                if surface.is_some() {
                    return Err(FfiError::invalid(
                        "resume before mode selection requires a null surface",
                    ));
                }
                return Ok(());
            }
            RenderMode::Cpu => {
                if surface.is_some() {
                    return Err(FfiError::invalid("CPU resume requires a null surface"));
                }
                if !self.suspended {
                    return Ok(());
                }
            }
            RenderMode::Gpu => {
                if !self.suspended {
                    return Err(FfiError::invalid(
                        "GPU surface replacement requires suspend then resume",
                    ));
                }
                let handle = surface
                    .ok_or_else(|| FfiError::invalid("GPU resume requires a surface descriptor"))?;
                let physical = self.physical;
                let dpr = self.dpr;
                let engine = self.ensure_wgpu_engine()?;
                unsafe { engine.attach_surface(handle, physical, dpr) }?;

                #[cfg(all(feature = "debug-hooks", debug_assertions))]
                if self.force_attach_failure {
                    self.force_attach_failure = false;
                    if let Some(wgpu) = self.wgpu_engine.as_mut() {
                        wgpu.detach_surface();
                    }
                    return Err(FfiError::new(
                        JianStatus::GpuError,
                        "debug-hooks: forced resume failure",
                    ));
                }
                self.backend_generation = self.backend_generation.wrapping_add(1);
            }
        }
        if self.pending_relayout {
            if let Err(error) = self.runtime.relayout() {
                if self.mode == RenderMode::Gpu {
                    if let Some(wgpu) = self.wgpu_engine.as_mut() {
                        wgpu.detach_surface();
                    }
                }
                return Err(layout_error(error));
            }
        }
        self.suspended = false;
        self.pending_relayout = false;
        self.runtime.mark_dirty();
        self.notify(None);
        Ok(())
    }

    pub(crate) fn frame_gpu(&mut self, now_ms: u64) -> FfiResult<()> {
        if self.suspended {
            return Err(FfiError::new(JianStatus::Suspended, "engine is suspended"));
        }
        if self.mode != RenderMode::Gpu {
            return Err(FfiError::invalid("GPU mode has not been attached"));
        }
        let mut directive = self.pump_frame(now_ms);
        #[cfg(all(feature = "debug-hooks", debug_assertions))]
        if self.force_context_loss {
            self.force_context_loss = false;
            if let Some(wgpu) = self.wgpu_engine.as_mut() {
                wgpu.detach_surface();
            }
            return Err(FfiError::new(
                JianStatus::GpuError,
                "debug-hooks: forced context loss",
            ));
        }
        let mut engine = self
            .wgpu_engine
            .take()
            .ok_or_else(|| FfiError::new(JianStatus::GpuError, "wgpu engine unavailable"))?;
        let result = engine.render_gpu_frame(&mut self.runtime, self.backend_generation, self.dpr);
        self.wgpu_engine = Some(engine);
        match result {
            Ok(true) => self.runtime.frame_presented(),
            Ok(false) => {
                let retry = now_ms.saturating_add(16);
                directive.next_wake_ms =
                    Some(directive.next_wake_ms.map_or(retry, |wake| wake.min(retry)));
            }
            Err(err) => return Err(err),
        }
        self.notify(Some(directive));
        Ok(())
    }

    pub(crate) unsafe fn frame_cpu(
        &mut self,
        now_ms: u64,
        buffer: *mut u8,
        buffer_len: usize,
        stride: usize,
    ) -> FfiResult<()> {
        if self.suspended {
            return Err(FfiError::new(JianStatus::Suspended, "engine is suspended"));
        }
        if self.mode == RenderMode::Gpu {
            return Err(FfiError::invalid("engine is permanently in GPU mode"));
        }
        let (width, height) = self.physical;
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| FfiError::invalid("CPU row-byte calculation overflowed"))?;
        if buffer.is_null() {
            return Err(FfiError::invalid("CPU frame buffer is null"));
        }
        if stride < row_bytes {
            return Err(FfiError::invalid("CPU frame stride is too small"));
        }
        let required = stride
            .checked_mul(height as usize)
            .ok_or_else(|| FfiError::invalid("CPU frame size calculation overflowed"))?;
        if required > buffer_len || buffer_len > isize::MAX as usize {
            return Err(FfiError::invalid("CPU frame buffer is too small"));
        }
        let contiguous_len = row_bytes
            .checked_mul(height as usize)
            .ok_or_else(|| FfiError::invalid("CPU readback size overflowed"))?;

        let directive = self.pump_frame(now_ms);
        let _ = self.ensure_wgpu_engine()?;
        let mut engine = self
            .wgpu_engine
            .take()
            .ok_or_else(|| FfiError::new(JianStatus::GpuError, "wgpu engine unavailable"))?;
        let result = engine.render_cpu_frame(
            &mut self.runtime,
            self.backend_generation,
            (width, height),
            self.dpr,
        );
        self.wgpu_engine = Some(engine);
        let pixels = result?;
        if pixels.len() != contiguous_len {
            return Err(FfiError::new(
                JianStatus::GpuError,
                "wgpu offscreen readback size mismatch",
            ));
        }

        let output = unsafe { std::slice::from_raw_parts_mut(buffer, required) };
        for (source, destination) in pixels
            .chunks_exact(row_bytes)
            .zip(output.chunks_exact_mut(stride))
        {
            destination[..row_bytes].copy_from_slice(source);
        }
        self.runtime.frame_presented();
        if self.mode == RenderMode::Unselected {
            self.mode = RenderMode::Cpu;
        }
        self.notify(Some(directive));
        Ok(())
    }

    pub(crate) fn pointer(
        &mut self,
        id: u32,
        phase: JianPointerPhase,
        x: f32,
        y: f32,
        now_ms: u64,
    ) -> FfiResult<()> {
        if self.suspended {
            return Err(FfiError::new(JianStatus::Suspended, "engine is suspended"));
        }
        if !x.is_finite() || !y.is_finite() {
            return Err(FfiError::invalid("pointer coordinates must be finite"));
        }
        let phase = match phase {
            JianPointerPhase::Down => PointerPhase::Down,
            JianPointerPhase::Move => PointerPhase::Move,
            JianPointerPhase::Up => PointerPhase::Up,
            JianPointerPhase::Cancel => PointerPhase::Cancel,
        };
        self.runtime.dispatch_pointer(PointerEvent::simple_at(
            id,
            phase,
            point(x.clamp(-1.0e6, 1.0e6), y.clamp(-1.0e6, 1.0e6)),
            now_ms,
        ));
        self.runtime.mark_dirty();
        self.notify(None);
        Ok(())
    }

    #[cfg(debug_assertions)]
    pub(crate) fn app_number(&self, key: &str) -> Option<f64> {
        self.runtime.state.app_get(key)?.as_f64()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn viewport_number(&self, key: &str) -> Option<f64> {
        self.runtime.state.viewport_snapshot().get(key)?.as_f64()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn node_rect(&self, id: &str) -> Option<JianRect> {
        let document = self.runtime.document.as_ref()?;
        let key = document.tree.get(id)?;
        let rect = self.runtime.layout.node_rect(key)?;
        Some(JianRect {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        })
    }

    pub(crate) fn emit_runtime_diagnostics(&mut self) {
        diagnostics::drain_runtime(
            &mut self.runtime,
            self.callbacks.runtime_error,
            self.callbacks.user_data,
        );
    }

    pub(crate) fn emit_call_error(&self, error: &FfiError) {
        diagnostics::emit_call_error(
            self.callbacks.runtime_error,
            self.callbacks.user_data,
            error.status,
            &error.message,
        );
    }

    #[cfg(debug_assertions)]
    pub(crate) fn test_suspended_status(&self, class: JianTestCallClass) -> JianStatus {
        if !self.suspended {
            return JianStatus::Ok;
        }
        match class {
            JianTestCallClass::TextGeometry => JianStatus::NotReady,
            JianTestCallClass::TextContent
            | JianTestCallClass::ImeText
            | JianTestCallClass::CapabilityResult
            | JianTestCallClass::RegisterFont => JianStatus::Ok,
        }
    }

    fn pump_frame(&mut self, now_ms: u64) -> FrameDirective {
        self.runtime.set_standalone_presentation_size(self.logical);
        self.runtime.note_time(now_ms);
        self.reconcile_navigation();
        let directive = self.runtime.pump(now_ms);
        if self
            .navigation
            .as_ref()
            .is_some_and(|nav| nav.router.current().path != nav.mounted_path)
        {
            self.reconcile_navigation();
            self.runtime.pump(now_ms)
        } else {
            directive
        }
    }

    fn reconcile_navigation(&mut self) {
        if let Some(nav) = &mut self.navigation {
            match reconcile_screens_with_layout(
                &mut self.runtime,
                &nav.router,
                &nav.table,
                &mut nav.mounted_path,
            ) {
                Ok(outcome) => {
                    for rejected in outcome.rejections {
                        self.runtime.push_load_warning(format!(
                            "unknown route `{}` ({}) ignored",
                            rejected.path, rejected.verb
                        ));
                    }
                }
                Err(error) => self
                    .runtime
                    .push_layout_error(format!("route reconcile failed: {error}")),
            }
        }
    }

    pub(crate) fn set_reduce_motion(&mut self, reduced: bool) -> FfiResult<()> {
        self.runtime.set_standalone_reduce_motion(reduced);
        self.notify(None);
        Ok(())
    }

    fn notify(&self, directive: Option<FrameDirective>) {
        let Some(callback) = self.callbacks.needs_redraw else {
            return;
        };
        let next = directive.and_then(|value| value.next_wake_ms);
        unsafe { callback(self.callbacks.user_data, next.is_some(), next.unwrap_or(0)) };
    }
}
