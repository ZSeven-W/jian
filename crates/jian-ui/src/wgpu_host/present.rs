//! Surface acquisition and presentation on the window thread.
use super::{FrameReport, GpuError, WgpuHostError, WgpuHostResult, WgpuWindowHost};

// The timer is entirely dormant outside explicitly instrumented native runs.
fn trace_start() -> Option<std::time::Instant> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    (*ENABLED.get_or_init(|| std::env::var_os("JIAN_TRACE_PRESENT").is_some()))
        .then(std::time::Instant::now)
}

impl WgpuWindowHost {
    /// Opt an event-driven macOS window into Core Animation transaction presentation.
    /// Continuous animation and other hosts can keep wgpu's default behavior.
    ///
    /// # Safety
    /// The caller must meet the requirements of
    /// [jian_gpu::SurfaceSlot::enable_metal_transactions].
    #[cfg(target_os = "macos")]
    pub unsafe fn enable_metal_transactions(&mut self) -> bool {
        // SAFETY: the window owner guarantees main-thread layer access.
        unsafe { self.surface_slot.enable_metal_transactions() }
    }

    /// Render the mounted root view and present it to the attached [`jian_gpu::SurfaceSlot`].
    ///
    /// Automatically reconfigures on `SurfaceOutdated` and recovers on `DeviceLost`
    /// (on native platforms) before re-rendering.
    pub fn present_surface_frame(
        &mut self,
        pre_present_notify: impl FnOnce(),
    ) -> WgpuHostResult<FrameReport> {
        self.present_if_visible(pre_present_notify)?
            .ok_or_else(|| GpuError::SurfaceOther("surface occluded".to_string()).into())
    }

    /// Acquire a drawable before building the UI. If the window system still
    /// considers the window occluded, return `None` and wait for an expose event.
    /// No frame is counted and no pre-present callback runs for a skipped frame.
    pub fn present_if_visible(
        &mut self,
        pre_present_notify: impl FnOnce(),
    ) -> WgpuHostResult<Option<FrameReport>> {
        Ok(self
            .submit_visible(None, pre_present_notify)?
            .map(|(portals, recovered)| self.frame_report(portals, recovered)))
    }

    /// Submit without serializing a discarded frame report. Integrations
    /// consuming accessibility updates should call [Self::present_if_visible].
    pub fn draw_if_visible(&mut self, pre_present_notify: impl FnOnce()) -> WgpuHostResult<bool> {
        Ok(self.submit_visible(None, pre_present_notify)?.is_some())
    }

    /// Record the complete scene without allocating optional cached layers.
    /// A true flag asks the host to redraw with caching once its device is ready.
    pub fn record_uncached_scene(&mut self) -> WgpuHostResult<(jian_render::RenderScene, bool)> {
        self.painter.defer_cached_layers(true);
        let result = self.record_scene();
        let pending = self.painter.defer_cached_layers(false);
        Ok((result?.0, pending))
    }

    /// Submit a scene returned by [Self::render_scene] on this host without
    /// running the view tree a second time. Used to transition from a native
    /// raster surface to a swapchain at the same size and scale.
    pub fn draw_recorded_if_visible(
        &mut self,
        scene: jian_render::RenderScene,
        pre_present_notify: impl FnOnce(),
    ) -> WgpuHostResult<bool> {
        Ok(self
            .submit_visible(Some(scene), pre_present_notify)?
            .is_some())
    }

    /// Request low-latency presentation when next attaching the surface.
    pub fn set_event_driven_surface(&mut self, enabled: bool) {
        self.surface_slot.set_event_driven(enabled);
    }

    fn submit_visible(
        &mut self,
        recorded_scene: Option<jian_render::RenderScene>,
        pre_present_notify: impl FnOnce(),
    ) -> WgpuHostResult<Option<(usize, bool)>> {
        let start = trace_start();
        if !self.surface_slot.is_attached() {
            return Err(WgpuHostError::SurfaceNotAttached);
        }

        #[cfg(not(target_arch = "wasm32"))]
        let recovered = if self.is_device_lost() {
            let _ = self.recover_device()?;
            true
        } else {
            false
        };
        #[cfg(target_arch = "wasm32")]
        let recovered = false;

        let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
        let frame = match self.surface_slot.try_acquire_frame(ctx) {
            Ok(f) => f,
            Err(GpuError::SurfaceOutdated | GpuError::SurfaceLost) => {
                self.surface_slot
                    .resize(ctx, self.physical_size, self.scale_factor)?;
                self.surface_slot.try_acquire_frame(ctx)?
            }
            Err(err) => return Err(WgpuHostError::Gpu(err)),
        };

        let Some(frame) = frame else {
            return Ok(None);
        };
        let acquired = start.map(|t| t.elapsed().as_micros()).unwrap_or_default();
        let (scene, portals) = match recorded_scene {
            Some(scene) => (scene, 0),
            None => self.record_scene()?,
        };
        let recorded = start.map(|t| t.elapsed().as_micros()).unwrap_or_default();

        let ctx = self.gpu.as_ref().ok_or(WgpuHostError::GpuNotInitialized)?;
        let renderer = self
            .renderer
            .as_mut()
            .ok_or(WgpuHostError::GpuNotInitialized)?;

        let render_view = self.surface_slot.msaa_view().unwrap_or(&frame.color_view);
        let resolve_view = if self.surface_slot.msaa_view().is_some() {
            Some(&frame.color_view)
        } else {
            None
        };
        let ds_view = self
            .surface_slot
            .depth_stencil_view()
            .ok_or(WgpuHostError::SurfaceNotAttached)?;

        renderer.present_ui(
            ctx,
            &frame.output.texture,
            &frame.color_view,
            render_view,
            resolve_view,
            ds_view,
            (frame.physical_size.width, frame.physical_size.height),
            frame.view_format.to_wgpu(),
            self.surface_slot.sample_count(),
            scene,
        )?;
        let submitted = start.map(|t| t.elapsed().as_micros()).unwrap_or_default();
        pre_present_notify();
        frame.present();
        if let Some(t) = start {
            let elapsed = t.elapsed().as_micros();
            let path = if renderer.last_present_was_upload() {
                "upload"
            } else {
                "render"
            };
            eprintln!("jian-present frame={} path={path} acquire_us={acquired} record_us={} submit_us={} present_us={} total_us={elapsed}",
                self.frame_count,recorded-acquired,submitted-recorded,elapsed-submitted);
        }
        Ok(Some((portals, recovered)))
    }
}
