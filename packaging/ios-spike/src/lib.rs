//! Minimal iOS `CAMetalLayer *` rendering spike backed by pure-Rust
//! `jian-gpu` (`wgpu` Metal backend) + `jian-render`.

#![cfg(target_os = "ios")]

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

use jian_gpu::{wgpu, GpuConfig, GpuContext, SurfaceFormat};
use jian_render::{
    Color4, CornerRadii, GpuRenderer, QuadFill, RectF, RenderScene, SdfQuadPrimitive,
};

pub struct JianIosSpike {
    ctx: GpuContext,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: SurfaceFormat,
    ds_view: wgpu::TextureView,
    _ds_tex: wgpu::Texture,
    renderer: GpuRenderer,
}

/// Creates a pure-Rust `wgpu` renderer for a shell-owned `CAMetalLayer *`.
///
/// # Safety
///
/// The caller must keep `layer` alive and unchanged until
/// `jian_ios_spike_destroy` returns.
#[no_mangle]
pub unsafe extern "C" fn jian_ios_spike_create(layer: *mut c_void) -> *mut JianIosSpike {
    if layer.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let mut gpu_cfg = GpuConfig::headless();
        gpu_cfg.desired_msaa_samples = 1;
        gpu_cfg.label = "jian-ios-spike".to_owned();
        let ctx = GpuContext::new_headless(gpu_cfg).ok()?;
        let surface = unsafe {
            ctx.instance()
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer))
        }
        .ok()?;
        let caps = surface.get_capabilities(ctx.adapter());
        let (surface_format, view_format, view_formats) =
            jian_gpu::select_surface_format(&caps).ok()?;
        let width = 390;
        let height = 844;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats,
        };
        surface.configure(ctx.device(), &config);
        let ds_tex = ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-ios-spike-ds"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24PlusStencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let ds_view = ds_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let renderer = GpuRenderer::new(&ctx);
        Some(Box::into_raw(Box::new(JianIosSpike {
            ctx,
            surface,
            config,
            view_format,
            ds_view,
            _ds_tex: ds_tex,
            renderer,
        })))
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// Draws and presents one white frame with a centered red rectangle.
///
/// Returns 1 when presented, 0 when the layer had no drawable, and -1 on
/// invalid input or a rendering error.
///
/// # Safety
///
/// `spike` must be a live handle returned by `jian_ios_spike_create`.
#[no_mangle]
pub unsafe extern "C" fn jian_ios_spike_draw_red(spike: *mut JianIosSpike) -> i32 {
    if spike.is_null() {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let spike = unsafe { &mut *spike };
        let output = match spike.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Outdated => return 0,
            _ => return -1,
        };
        let color_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(spike.view_format.to_wgpu()),
            ..Default::default()
        });
        let width = spike.config.width as f32;
        let height = spike.config.height as f32;
        let mut scene = RenderScene::default();
        scene.clear(Color4::WHITE);
        scene.push_sdf_quad(SdfQuadPrimitive {
            rect: RectF::new(width * 0.2, height * 0.2, width * 0.6, height * 0.6),
            radii: CornerRadii::ZERO,
            fill: QuadFill::Solid(Color4::new(1.0, 0.0, 0.0, 1.0)),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.0,
            opacity: 1.0,
        });
        if spike
            .renderer
            .render_to_views(
                &spike.ctx,
                &output.texture,
                &color_view,
                &color_view,
                None,
                &spike.ds_view,
                (spike.config.width, spike.config.height),
                spike.view_format.to_wgpu(),
                1,
                &scene,
            )
            .is_err()
        {
            return -1;
        }
        output.present();
        1
    }))
    .unwrap_or(-1)
}

/// Destroys a renderer. Passing null is a no-op.
///
/// # Safety
///
/// `spike` must be null or a live handle returned by `jian_ios_spike_create`.
#[no_mangle]
pub unsafe extern "C" fn jian_ios_spike_destroy(spike: *mut JianIosSpike) {
    if !spike.is_null() {
        unsafe { drop(Box::from_raw(spike)) };
    }
}
