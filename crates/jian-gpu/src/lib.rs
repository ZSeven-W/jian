//! `jian-gpu` — Pure-Rust `wgpu` GPU context, swapchain lifecycle, headless
//! offscreen target, transient render-target pool, and pan tile cache.
//!
//! # Hard Invariant
//! All swapchain surfaces, offscreen targets, and pooled textures strictly use
//! non-linear sRGB byte formats (`Bgra8Unorm` / `Rgba8Unorm`, NEVER `*-Srgb`),
//! with Premultiplied Alpha blending in sRGB Gamma space.

mod adapter_select;
pub mod backend;
pub mod context;
mod device_hooks;
pub mod error;
pub mod format;
pub mod offscreen;
pub mod pool;
pub mod surface;
pub mod tile_cache;

pub use backend::{AdapterCapabilities, GpuConfig, GpuContextOptions, PlatformKind};
pub use context::GpuContext;
pub use device_hooks::DeviceLostNotifier;
pub use error::{GpuError, MAX_OFFSCREEN_DIMENSION, MAX_OFFSCREEN_PIXELS};
pub use format::{
    assert_non_srgb_format, select_sample_count, select_surface_format, supports_rgba16f_filtering,
    SurfaceFormat, PREMULTIPLIED_SRGB_BLEND,
};
pub use offscreen::{validate_dimensions, OffscreenTarget};
pub use pool::{PoolBucketKey, TransientTexture, TransientTexturePool};
pub use surface::{PhysicalSize, SurfaceFrame, SurfaceSlot};
pub use tile_cache::{
    CachedTile, PanTileCache, TileKey, DEFAULT_TILE_CACHE_BUDGET_BYTES, DEFAULT_TILE_SIZE,
};

/// Re-export `wgpu` for sibling `jian-render` crate.
pub use wgpu;

/// Re-export `raw_window_handle` for host crates wiring `SurfaceSlot`.
pub use raw_window_handle;

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;

    #[test]
    fn non_srgb_invariant_rejects_srgb_views() {
        assert!(assert_non_srgb_format(wgpu::TextureFormat::Rgba8Unorm).is_ok());
        assert!(assert_non_srgb_format(wgpu::TextureFormat::Bgra8Unorm).is_ok());
        assert!(assert_non_srgb_format(wgpu::TextureFormat::Rgba8UnormSrgb).is_err());
        assert!(assert_non_srgb_format(wgpu::TextureFormat::Bgra8UnormSrgb).is_err());

        assert_eq!(
            SurfaceFormat::from_wgpu_non_srgb(wgpu::TextureFormat::Bgra8UnormSrgb).unwrap(),
            SurfaceFormat::Bgra8Unorm
        );
        assert_eq!(
            SurfaceFormat::from_wgpu_non_srgb(wgpu::TextureFormat::Rgba8UnormSrgb).unwrap(),
            SurfaceFormat::Rgba8Unorm
        );
    }

    #[test]
    fn select_surface_format_maps_srgb_only_caps_to_non_srgb_view() {
        let caps = wgpu::SurfaceCapabilities {
            formats: vec![wgpu::TextureFormat::Bgra8UnormSrgb],
            present_modes: vec![wgpu::PresentMode::Fifo],
            alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
            usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        let (surface_fmt, view_fmt, view_formats) = select_surface_format(&caps).unwrap();
        assert_eq!(surface_fmt, wgpu::TextureFormat::Bgra8UnormSrgb);
        assert_eq!(view_fmt, SurfaceFormat::Bgra8Unorm);
        assert_eq!(view_formats, vec![wgpu::TextureFormat::Bgra8Unorm]);
        assert!(!view_fmt.to_wgpu().is_srgb());
    }

    #[test]
    fn ohos_handle_construction_rejects_null_and_accepts_valid_pointer() {
        assert!(SurfaceSlot::ohos_handles_from_native_window(std::ptr::null_mut()).is_err());
        let mut dummy: u32 = 0x1234;
        let ptr = (&mut dummy as *mut u32).cast::<c_void>();
        let (win, disp) = SurfaceSlot::ohos_handles_from_native_window(ptr).unwrap();
        assert!(matches!(
            win,
            raw_window_handle::RawWindowHandle::OhosNdk(_)
        ));
        assert!(matches!(disp, raw_window_handle::RawDisplayHandle::Ohos(_)));
    }

    #[test]
    fn offscreen_dimension_guard_enforces_limits() {
        assert!(validate_dimensions(0, 100).is_err());
        assert!(validate_dimensions(100, 0).is_err());
        assert!(validate_dimensions(MAX_OFFSCREEN_DIMENSION + 1, 16).is_err());
        assert!(validate_dimensions(10_000, 10_000).is_err()); // 100 MPx > 64 MPx
        assert!(validate_dimensions(4096, 4096).is_ok());
    }

    #[test]
    fn headless_context_offscreen_clear_readback_pool_and_epoch_recovery() {
        let mut ctx = GpuContext::new_headless(GpuConfig::headless())
            .expect("headless wgpu context should initialize");
        assert_eq!(ctx.device_epoch(), 1);
        assert!(!ctx.is_device_lost());

        let target = OffscreenTarget::new(&ctx, 64, 64).expect("offscreen target");
        assert!(!target.format().to_wgpu().is_srgb());

        // Clear to premultiplied sRGB (r=0x40, g=0x80, b=0xc0, a=0xff).
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test-clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.render_view(),
                    depth_slice: None,
                    resolve_target: target.resolve_target(),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0x40 as f64 / 255.0,
                            g: 0x80 as f64 / 255.0,
                            b: 0xc0 as f64 / 255.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: target.depth_stencil_view(),
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        ctx.queue().submit(Some(encoder.finish()));

        let pixels = target.readback_rgba8(&ctx).expect("readback");
        assert_eq!(pixels.len(), 64 * 64 * 4);
        let px = OffscreenTarget::sample_pixel(&pixels, 64, 32, 32);
        assert!((i16::from(px[0]) - 0x40).abs() <= 1, "r={}", px[0]);
        assert!((i16::from(px[1]) - 0x80).abs() <= 1, "g={}", px[1]);
        assert!((i16::from(px[2]) - 0xc0).abs() <= 1, "b={}", px[2]);
        assert_eq!(px[3], 0xff);

        // Verify TransientTexturePool bucket reuse + epoch flush.
        let mut pool = TransientTexturePool::new(ctx.device_epoch());
        pool.begin_frame(ctx.device_epoch());
        let t1 = pool.acquire(&ctx, 100, 100, 4, true).unwrap();
        assert_eq!(pool.allocations_total(), 1);
        pool.release(t1);
        let t2 = pool.acquire(&ctx, 120, 110, 4, true).unwrap();
        assert_eq!(pool.reuses_total(), 1);
        pool.release(t2);
        pool.end_frame();
        assert_eq!(pool.idle_count(), 1);

        // Verify PanTileCache allocation & LRU eviction.
        let mut tile_cache = PanTileCache::new(64, 64 * 64 * 4 * 2, ctx.device_epoch());
        tile_cache.begin_frame(ctx.device_epoch());
        let k1 = TileKey {
            layer_id: 1,
            zoom_bucket: 0,
            tile_x: 0,
            tile_y: 0,
        };
        let k2 = TileKey {
            layer_id: 1,
            zoom_bucket: 0,
            tile_x: 1,
            tile_y: 0,
        };
        let _ = tile_cache.get_or_allocate(ctx.device(), k1, 42).unwrap();
        let _ = tile_cache.get_or_allocate(ctx.device(), k2, 43).unwrap();
        assert!(tile_cache.get(k1, 42).is_some());
        assert_eq!(tile_cache.len(), 2);

        // Simulate DeviceLost recovery & epoch bump.
        ctx.mark_device_lost("simulated driver reset");
        assert!(ctx.is_device_lost());
        let new_epoch = ctx.recover().expect("device recovery");
        assert_eq!(new_epoch, 2);
        assert!(!ctx.is_device_lost());
        // Stale target from epoch 1 must reject readback cleanly.
        assert!(target.readback_rgba8(&ctx).is_err());

        pool.begin_frame(new_epoch);
        assert_eq!(pool.idle_count(), 0);
        tile_cache.begin_frame(new_epoch);
        assert!(tile_cache.is_empty());
    }
}
