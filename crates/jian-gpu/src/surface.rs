//! `SurfaceSlot` — attachable / detachable swapchain lifecycle for all 7 platforms.
//!
//! Supports:
//! - Safe `attach_surface_from_target` for `HasWindowHandle + HasDisplayHandle`
//! - Raw FFI `attach_surface(RawWindowHandle, RawDisplayHandle, physical_size, dpr)`
//! - Explicit OpenHarmony `attach_ohos_surface(native_window_ptr, physical_size, dpr)`
//!   constructing `OhosNdkWindowHandle` + `OhosDisplayHandle`
//! - Synchronous `detach_surface()` leaving `GpuContext` alive across mobile
//!   background/foreground cycles
//! - Non-linear sRGB swapchain view enforcement (`Bgra8Unorm` / `Rgba8Unorm`, NEVER `-Srgb`).

use std::ffi::c_void;
use std::ptr::NonNull;

use raw_window_handle::{
    OhosDisplayHandle, OhosNdkWindowHandle, RawDisplayHandle, RawWindowHandle,
};

use crate::context::GpuContext;
use crate::error::GpuError;
use crate::format::{select_sample_count, select_surface_format, SurfaceFormat};

/// Physical pixel dimensions of a window surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

/// Active attached swapchain state inside a [`SurfaceSlot`].
struct ActiveSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: SurfaceFormat,
    physical_size: PhysicalSize,
    dpr: f32,
    attached_epoch: u64,
    msaa_texture: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    depth_stencil_texture: wgpu::Texture,
    depth_stencil_view: wgpu::TextureView,
    sample_count: u32,
}

/// Acquired frame ready for rendering onto a [`SurfaceSlot`].
pub struct SurfaceFrame {
    pub output: wgpu::SurfaceTexture,
    /// Non-linear `*Unorm` view (NEVER `-Srgb`) of the swapchain texture.
    pub color_view: wgpu::TextureView,
    pub view_format: SurfaceFormat,
    pub physical_size: PhysicalSize,
    pub dpr: f32,
}

impl SurfaceFrame {
    /// Present the rendered frame to the compositor.
    pub fn present(self) {
        self.output.present();
    }
}

/// Lifecycle slot managing an optional window surface bound to a [`GpuContext`].
pub struct SurfaceSlot {
    active: Option<ActiveSurface>,
    event_driven: bool,
    attach_count: u64,
    detach_count: u64,
}

impl SurfaceSlot {
    /// Create a new detached surface slot.
    pub fn new() -> Self {
        Self {
            active: None,
            event_driven: false,
            attach_count: 0,
            detach_count: 0,
        }
    }

    /// Choose the event-driven presentation policy at the next attachment.
    /// Continuous rendering keeps the default two frames in flight.
    pub fn set_event_driven(&mut self, enabled: bool) {
        self.event_driven = enabled;
    }

    pub fn is_attached(&self) -> bool {
        self.active.is_some()
    }

    pub fn attach_count(&self) -> u64 {
        self.attach_count
    }

    pub fn detach_count(&self) -> u64 {
        self.detach_count
    }

    pub fn physical_size(&self) -> Option<PhysicalSize> {
        self.active.as_ref().map(|a| a.physical_size)
    }

    pub fn dpr(&self) -> f32 {
        self.active.as_ref().map_or(1.0, |a| a.dpr)
    }

    pub fn view_format(&self) -> Option<SurfaceFormat> {
        self.active.as_ref().map(|a| a.view_format)
    }

    /// Have Metal submit the next drawable with the caller's Core Animation
    /// transaction. Returns false if detached or using a different backend.
    /// This does not change the swapchain's presentation mode or queue depth.
    ///
    /// # Safety
    /// Call on the AppKit main thread immediately after attaching the window,
    /// before acquiring its first drawable. The caller must own presentation
    /// of this layer and commit transactions on that same thread.
    #[cfg(target_os = "macos")]
    pub unsafe fn enable_metal_transactions(&mut self) -> bool {
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        // SAFETY: the HAL guard and layer lock stay local. No raw object
        // escapes and we neither destroy nor replace any wgpu resources.
        let Some(metal) = (unsafe { active.surface.as_hal::<wgpu::hal::api::Metal>() }) else {
            return false;
        };
        metal.render_layer().lock().setPresentsWithTransaction(true);
        true
    }

    pub fn sample_count(&self) -> u32 {
        self.active.as_ref().map_or(1, |a| a.sample_count)
    }

    pub fn msaa_view(&self) -> Option<&wgpu::TextureView> {
        self.active.as_ref().and_then(|a| a.msaa_view.as_ref())
    }

    pub fn depth_stencil_view(&self) -> Option<&wgpu::TextureView> {
        self.active.as_ref().map(|a| &a.depth_stencil_view)
    }

    /// Wrap an already-created `wgpu::Surface` into a configured [`SurfaceSlot`].
    pub fn from_surface(
        ctx: &GpuContext,
        surface: wgpu::Surface<'static>,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<Self, GpuError> {
        let mut slot = Self::new();
        slot.configure_and_store(ctx, surface, physical_size, dpr)?;
        Ok(slot)
    }

    /// Attach a swapchain surface from raw window + display handles.
    ///
    /// # Safety
    /// The caller must ensure `raw_window_handle` and `raw_display_handle`
    /// remain valid until [`Self::detach_surface`] or [`Drop`] is called.
    pub unsafe fn attach_surface(
        &mut self,
        ctx: &GpuContext,
        raw_window_handle: RawWindowHandle,
        raw_display_handle: RawDisplayHandle,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(), GpuError> {
        self.detach_surface();

        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(raw_display_handle),
            raw_window_handle,
        };
        let surface = ctx
            .instance()
            .create_surface_unsafe(target)
            .map_err(|e| GpuError::CreateSurface(e.to_string()))?;

        self.configure_and_store(ctx, surface, physical_size, dpr)
    }

    /// Construct OpenHarmony (`OH_NativeXComponent`) raw window/display handles
    /// from an `OHNativeWindow*` pointer.
    pub fn ohos_handles_from_native_window(
        native_window: *mut c_void,
    ) -> Result<(RawWindowHandle, RawDisplayHandle), GpuError> {
        let ptr = NonNull::new(native_window).ok_or_else(|| {
            GpuError::InvalidWindowHandle("OHNativeWindow pointer must be non-null".to_string())
        })?;
        let window_handle = RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(ptr));
        let display_handle = RawDisplayHandle::Ohos(OhosDisplayHandle::new());
        Ok((window_handle, display_handle))
    }

    /// Attach an OpenHarmony `OHNativeWindow*` surface using `OhosNdkWindowHandle`.
    ///
    /// # Safety
    /// `native_window` must point to a valid `OHNativeWindow` that remains alive
    /// until [`Self::detach_surface`] completes.
    pub unsafe fn attach_ohos_surface(
        &mut self,
        ctx: &GpuContext,
        native_window: *mut c_void,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(), GpuError> {
        let (window_handle, display_handle) = Self::ohos_handles_from_native_window(native_window)?;
        self.attach_surface(ctx, window_handle, display_handle, physical_size, dpr)
    }

    /// Synchronously drop the underlying `wgpu::Surface` and auxiliary MSAA /
    /// stencil attachments while preserving the shared [`GpuContext`].
    pub fn detach_surface(&mut self) {
        if self.active.take().is_some() {
            self.detach_count += 1;
        }
    }

    /// Resize and reconfigure the attached swapchain and auxiliary attachments.
    pub fn resize(
        &mut self,
        ctx: &GpuContext,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(), GpuError> {
        let active = self.active.as_mut().ok_or(GpuError::SurfaceDetached)?;
        let width = physical_size.width.max(1);
        let height = physical_size.height.max(1);
        let size = PhysicalSize::new(width, height);

        active.config.width = width;
        active.config.height = height;
        active.physical_size = size;
        active.dpr = dpr.max(0.25);
        active.attached_epoch = ctx.device_epoch();
        active.surface.configure(ctx.device(), &active.config);

        let (msaa_tex, msaa_view, ds_tex, ds_view) = create_auxiliary_attachments(
            ctx.device(),
            width,
            height,
            active.view_format.to_wgpu(),
            active.sample_count,
        );
        active.msaa_texture = msaa_tex;
        active.msaa_view = msaa_view;
        active.depth_stencil_texture = ds_tex;
        active.depth_stencil_view = ds_view;
        Ok(())
    }

    /// Acquire the next swapchain texture and construct a guaranteed non-sRGB
    /// [`wgpu::TextureView`] (`Bgra8Unorm` or `Rgba8Unorm`).
    pub fn acquire_frame(&mut self, ctx: &GpuContext) -> Result<SurfaceFrame, GpuError> {
        self.try_acquire_frame(ctx)?
            .ok_or_else(|| GpuError::SurfaceOther("surface occluded".to_string()))
    }

    /// Like [Self::acquire_frame], but let a window host suspend rendering
    /// on occlusion until the next expose event, without parsing error text.
    pub fn try_acquire_frame(
        &mut self,
        ctx: &GpuContext,
    ) -> Result<Option<SurfaceFrame>, GpuError> {
        let active = self.active.as_mut().ok_or(GpuError::SurfaceDetached)?;
        if active.attached_epoch != ctx.device_epoch() {
            active.surface.configure(ctx.device(), &active.config);
            active.attached_epoch = ctx.device_epoch();
        }

        let output = match active.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Lost => return Err(GpuError::SurfaceLost),
            wgpu::CurrentSurfaceTexture::Outdated => return Err(GpuError::SurfaceOutdated),
            wgpu::CurrentSurfaceTexture::Timeout => return Err(GpuError::SurfaceTimeout),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(None),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(GpuError::SurfaceOther(
                    "surface validation error".to_string(),
                ))
            }
        };

        // Always create the render view with the non-sRGB `*Unorm` format!
        let color_view = output.texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("jian-gpu-surface-non-srgb-view"),
            format: Some(active.view_format.to_wgpu()),
            ..Default::default()
        });

        Ok(Some(SurfaceFrame {
            output,
            color_view,
            view_format: active.view_format,
            physical_size: active.physical_size,
            dpr: active.dpr,
        }))
    }

    fn configure_and_store(
        &mut self,
        ctx: &GpuContext,
        surface: wgpu::Surface<'static>,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<(), GpuError> {
        let width = physical_size.width.max(1);
        let height = physical_size.height.max(1);
        let size = PhysicalSize::new(width, height);

        let caps = surface.get_capabilities(ctx.adapter());
        let (surface_format, view_format, view_formats) = select_surface_format(&caps)?;

        let (present_mode, latency) = presentation(
            ctx.adapter().get_info().backend,
            self.event_driven,
            &caps.present_modes,
        );

        let alpha_mode = if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
        {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else {
            caps.alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto)
        };

        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }

        // Software Vulkan can upload a fully composited UI frame without
        // compiling the general MSAA pipelines on the first interaction.
        if self.event_driven
            && ctx.capabilities().backend == wgpu::Backend::Vulkan
            && ctx.capabilities().device_type == wgpu::DeviceType::Cpu
            && caps.usages.contains(wgpu::TextureUsages::COPY_DST)
        {
            usage |= wgpu::TextureUsages::COPY_DST;
        }

        let config = wgpu::SurfaceConfiguration {
            usage,
            format: surface_format,
            width,
            height,
            present_mode,
            desired_maximum_frame_latency: latency,
            alpha_mode,
            view_formats,
        };
        surface.configure(ctx.device(), &config);

        let sample_count = select_sample_count(
            ctx.adapter(),
            view_format.to_wgpu(),
            ctx.capabilities().msaa_sample_count,
        );
        let (msaa_texture, msaa_view, depth_stencil_texture, depth_stencil_view) =
            create_auxiliary_attachments(
                ctx.device(),
                width,
                height,
                view_format.to_wgpu(),
                sample_count,
            );

        self.active = Some(ActiveSurface {
            surface,
            config,
            view_format,
            physical_size: size,
            dpr: dpr.max(0.25),
            attached_epoch: ctx.device_epoch(),
            msaa_texture,
            msaa_view,
            depth_stencil_texture,
            depth_stencil_view,
            sample_count,
        });
        self.attach_count += 1;
        Ok(())
    }
}

impl Default for SurfaceSlot {
    fn default() -> Self {
        Self::new()
    }
}

fn create_auxiliary_attachments(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> (
    Option<wgpu::Texture>,
    Option<wgpu::TextureView>,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let (msaa_tex, msaa_view) = if sample_count > 1 {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("jian-gpu-surface-msaa"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(color_format),
            ..Default::default()
        });
        (Some(tex), Some(view))
    } else {
        (None, None)
    };

    let ds_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jian-gpu-surface-depth-stencil"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24PlusStencil8,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let ds_view = ds_tex.create_view(&wgpu::TextureViewDescriptor::default());

    (msaa_tex, msaa_view, ds_tex, ds_view)
}

// Prefer the newest completed frame without tearing on Vulkan. On DX12
// limit queued frames for sporadic input. Metal uses transaction presentation.
fn presentation(
    backend: wgpu::Backend,
    interactive: bool,
    modes: &[wgpu::PresentMode],
) -> (wgpu::PresentMode, u32) {
    use wgpu::{
        Backend,
        PresentMode::{Fifo, Mailbox},
    };
    let fifo = if modes.contains(&Fifo) {
        Fifo
    } else {
        modes.first().copied().unwrap_or(Fifo)
    };
    match (interactive, backend) {
        (true, Backend::Vulkan) if modes.contains(&Mailbox) => (Mailbox, 2),
        (true, Backend::Dx12) => (fifo, 1),
        _ => (fifo, 2),
    }
}

#[test]
fn interactive_settings_respect_backend_and_capabilities() {
    use wgpu::{
        Backend::*,
        PresentMode::{Fifo, Mailbox},
    };
    assert_eq!(presentation(Vulkan, true, &[Fifo, Mailbox]), (Mailbox, 2));
    assert_eq!(presentation(Vulkan, true, &[Fifo]), (Fifo, 2));
    assert_eq!(presentation(Dx12, true, &[Fifo]), (Fifo, 1));
    for backend in [Dx12, Vulkan, Metal] {
        assert_eq!(presentation(backend, false, &[Mailbox, Fifo]), (Fifo, 2));
    }
    assert_eq!(presentation(Metal, true, &[Mailbox, Fifo]), (Fifo, 2));
}
