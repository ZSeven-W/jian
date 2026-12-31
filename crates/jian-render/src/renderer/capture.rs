//! GPU presentation and offscreen rendering entry points.
use super::{wgpu, GpuContext, GpuRenderer, OffscreenTarget, RectF, RenderError, RenderScene};
impl GpuRenderer {
    /// Compile common UI pipelines while a native host is waiting for its
    /// first drawable. A different format or sample count simply gets its
    /// own entry at draw time. Effects stay lazy.
    pub fn prewarm_ui(&mut self, ctx: &GpuContext, format: jian_gpu::SurfaceFormat) {
        self.sync_epoch(ctx);
        let format = format.to_wgpu();
        let samples = jian_gpu::select_sample_count(
            ctx.adapter(),
            format,
            ctx.capabilities().msaa_sample_count,
        );
        let pipelines = self
            .pipelines
            .entry((format, samples))
            .or_insert_with(|| super::DrawPipelines::deferred(ctx.device(), format, samples));
        let _ = pipelines.sdf_quad.pick(false);
        let _ = pipelines.atlas_sprite.pick(false);
    }

    /// Precompile the pipelines used to render and composite a retained UI
    /// layer. CPU Vulkan additionally primes first-use code generation on
    /// isolated offscreen attachments. No surface is acquired or presented.
    pub fn prewarm_layers(&mut self, ctx: &GpuContext, format: jian_gpu::SurfaceFormat) {
        self.prewarm_ui(ctx, jian_gpu::SurfaceFormat::Rgba8Unorm);
        self.prewarm_ui(ctx, format);
        let format = format.to_wgpu();
        let samples = jian_gpu::select_sample_count(
            ctx.adapter(),
            format,
            ctx.capabilities().msaa_sample_count,
        );
        let _ = self.pipelines[&(format, samples)].image_quad.pick(false);
        if ctx.capabilities().backend == wgpu::Backend::Vulkan
            && ctx.capabilities().device_type == wgpu::DeviceType::Cpu
        {
            if let Err(error) = self.prime_layer_draw(ctx, format, samples) {
                eprintln!("jian-render: skipping optional layer warmup: {error}");
            }
        }
    }

    /// Render `scene` onto a headless [`OffscreenTarget`] and submit to the GPU queue.
    pub fn render_to_offscreen(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: &RenderScene,
    ) -> Result<(), RenderError> {
        let format = jian_gpu::assert_non_srgb_format(target.format().to_wgpu())?;
        self.render_to_views(
            ctx,
            target.color_texture(),
            target.color_view(),
            target.render_view(),
            target.resolve_target(),
            target.depth_stencil_view(),
            (target.width(), target.height()),
            format,
            target.sample_count(),
            scene,
        )
    }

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
        self.render_with_submit(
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
            None,
            |encoder| {
                ctx.queue().submit(Some(encoder.finish()));
                Ok(())
            },
        )
    }

    /// Render and copy to a staging buffer in the same queue submission.
    /// The returned frame owns its pixels and can outlive the next capture.
    pub fn capture_offscreen(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: &RenderScene,
    ) -> Result<jian_gpu::offscreen::CaptureFrame, RenderError> {
        self.render_with_submit(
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
            None,
            |encoder| Ok(target.submit_and_readback(ctx, encoder)?),
        )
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
        Ok(frame.submit_and_readback(ctx, encoder)?)
    }
}
