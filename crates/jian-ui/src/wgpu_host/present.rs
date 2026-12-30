//! Surface acquisition and presentation on the window thread.
use super::{FrameReport, GpuError, WgpuHostError, WgpuHostResult, WgpuWindowHost};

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
            .submit_visible(pre_present_notify)?
            .map(|(portals, recovered)| self.frame_report(portals, recovered)))
    }

    /// Submit without serializing a discarded frame report. Integrations
    /// consuming accessibility updates should call [Self::present_if_visible].
    pub fn draw_if_visible(&mut self, pre_present_notify: impl FnOnce()) -> WgpuHostResult<bool> {
        Ok(self.submit_visible(pre_present_notify)?.is_some())
    }

    /// Request low-latency presentation when next attaching the surface.
    pub fn set_event_driven_surface(&mut self, enabled: bool) {
        self.surface_slot.set_event_driven(enabled);
    }

    fn submit_visible(
        &mut self,
        pre_present_notify: impl FnOnce(),
    ) -> WgpuHostResult<Option<(usize, bool)>> {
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
        let (scene, portals) = self.record_scene()?;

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
        pre_present_notify();
        frame.present();
        Ok(Some((portals, recovered)))
    }
}
