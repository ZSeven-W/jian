//! Capture a 3D-only viewport without an extra composition pass.
use super::{wgpu, GpuContext, GpuRenderer, OffscreenTarget, RectF, RenderError, RenderScene};
impl GpuRenderer {
    /// Render `scene` onto an arbitrary swapchain or offscreen target.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_views(
        &mut self,
        ctx: &GpuContext,
        root_color_texture: &wgpu::Texture,
        root_color_view: &wgpu::TextureView,
        root_render_view: &wgpu::TextureView,
        root_resolve_view: Option<&wgpu::TextureView>,
        root_depth_stencil_view: &wgpu::TextureView,
        viewport_size: (u32, u32),
        format: wgpu::TextureFormat,
        sample_count: u32,
        scene: &RenderScene,
    ) -> Result<(), RenderError> {
        let submission = self.render_with_submit(
            ctx,
            root_color_texture,
            root_color_view,
            root_render_view,
            root_resolve_view,
            root_depth_stencil_view,
            viewport_size,
            format,
            sample_count,
            scene,
            |encoder| Ok(ctx.queue().submit(Some(encoder.finish()))),
        )?;
        // Bound CPU-ahead-of-GPU queue depth when callers render back-to-back
        // without swapchain back-pressure, preventing staging/ring stalls while
        // keeping the GPU saturated (3 frames in flight).
        #[cfg(not(target_arch = "wasm32"))]
        {
            const MAX_IN_FLIGHT_FRAMES: usize = 3;
            self.in_flight.push_back(submission);
            if self.in_flight.len() > MAX_IN_FLIGHT_FRAMES {
                if let Some(oldest) = self.in_flight.pop_front() {
                    let _ = ctx.device().poll(wgpu::PollType::Wait {
                        submission_index: Some(oldest),
                        timeout: None,
                    });
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = submission;
        Ok(())
    }

    /// Render and copy to a staging buffer in the same queue submission.
    /// The returned frame owns its pixels and can outlive the next capture.
    pub fn capture_offscreen(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: &RenderScene,
    ) -> Result<jian_gpu::offscreen::CaptureFrame, RenderError> {
        let frame = self.render_with_submit(
            ctx,
            target.color_texture(),
            target.color_view(),
            target.render_view(),
            target.resolve_target(),
            target.depth_stencil_view(),
            (target.width(), target.height()),
            target.format().to_wgpu(),
            target.sample_count(),
            scene,
            |encoder| Ok(target.submit_and_readback(ctx, encoder)?),
        )?;
        #[cfg(not(target_arch = "wasm32"))]
        self.in_flight.clear();
        Ok(frame)
    }
    /// One full-frame 3D view without 2D composition. Reuse its resolved color target.
    pub fn render_viewport_rgba8(
        &mut self,
        ctx: &GpuContext,
        scene: &jian_widgets::scene3d::Scene3d,
        w: u32,
        h: u32,
    ) -> Result<jian_gpu::offscreen::CaptureFrame, RenderError> {
        self.sync_epoch(ctx);
        self.image_cache
            .begin_frame(ctx.device(), ctx.device_epoch());
        self.viewports.begin_frame();
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("jian-direct-viewport"),
            });
        self.viewports
            .draw(
                ctx,
                &mut encoder,
                &mut self.image_cache,
                RectF::new(0., 0., w as f32, h as f32),
                None,
                scene,
            )?
            .ok_or(RenderError::GeometryTooLarge)?;
        self.viewports.end_frame(&mut self.image_cache);
        let frame = self.viewports.first_target();
        if (frame.width(), frame.height()) != (w, h) {
            return Err(RenderError::GeometryTooLarge);
        }
        let captured = frame.submit_and_readback(ctx, encoder)?;
        #[cfg(not(target_arch = "wasm32"))]
        self.in_flight.clear();
        Ok(captured)
    }
}
