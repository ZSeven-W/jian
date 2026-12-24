//! Capture a 3D-only viewport without an extra composition pass.
use super::{wgpu, GpuContext, GpuRenderer, RectF, RenderError};
impl GpuRenderer {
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
                crate::viewport3d::ViewportOutput::Direct,
                scene,
            )?
            .ok_or(RenderError::GeometryTooLarge)?;
        self.viewports.end_frame(&mut self.image_cache);
        let frame = self.viewports.first_target();
        if (frame.width(), frame.height()) != (w, h) {
            return Err(RenderError::GeometryTooLarge);
        }
        Ok(frame.submit_and_readback(ctx, encoder)?)
    }
}
