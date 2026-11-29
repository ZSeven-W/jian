//! Color-space and blending invariants for `jian-gpu`.
//!
//! Hard invariant (spec §4.1):
//! All swapchain surfaces, offscreen render targets, transient pool textures,
//! and cached image textures MUST use non-linear sRGB byte formats
//! (`Bgra8Unorm` or `Rgba8Unorm`) — NEVER `*-Srgb` hardware linearizing views.
//! All blending executes as **Premultiplied Alpha in sRGB Gamma space** to
//! match Skia `N32_Premul`, CanvasKit, CSS, and Figma.

use crate::error::GpuError;

/// Non-linear 8-bit surface format allowed by `jian-gpu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceFormat {
    Bgra8Unorm,
    Rgba8Unorm,
}

impl SurfaceFormat {
    /// Convert into the underlying `wgpu::TextureFormat`.
    pub const fn to_wgpu(self) -> wgpu::TextureFormat {
        match self {
            Self::Bgra8Unorm => wgpu::TextureFormat::Bgra8Unorm,
            Self::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// Convert from a `wgpu::TextureFormat`, mapping `*-Srgb` variants back to
    /// their non-linear `*Unorm` counterparts so linearizing views are never used.
    pub fn from_wgpu_non_srgb(fmt: wgpu::TextureFormat) -> Result<Self, GpuError> {
        match fmt {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => {
                Ok(Self::Bgra8Unorm)
            }
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => {
                Ok(Self::Rgba8Unorm)
            }
            other => Err(GpuError::UnsupportedFormat(format!(
                "expected 8-bit RGBA/BGRA surface format, got {other:?}"
            ))),
        }
    }
}

/// Premultiplied Alpha blend state in sRGB Gamma space (`src + dst * (1 - src.a)`).
pub const PREMULTIPLIED_SRGB_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
};

/// Verify that a `wgpu::TextureFormat` is NOT a hardware linearizing `-Srgb` format.
pub fn assert_non_srgb_format(fmt: wgpu::TextureFormat) -> Result<wgpu::TextureFormat, GpuError> {
    if fmt.is_srgb() {
        return Err(GpuError::UnsupportedFormat(format!(
            "sRGB linearizing format {fmt:?} is forbidden by the Premultiplied sRGB Gamma-space invariant"
        )));
    }
    Ok(fmt)
}

/// Select the best non-linear swapchain format and optional view formats from
/// surface capabilities.
///
/// Guarantees that the returned render target view format is ALWAYS
/// `Bgra8Unorm` or `Rgba8Unorm` (never `*-Srgb`). When a driver only advertises
/// `Bgra8UnormSrgb` / `Rgba8UnormSrgb`, the surface is configured with the
/// matching non-sRGB view format in `view_formats`.
pub fn select_surface_format(
    caps: &wgpu::SurfaceCapabilities,
) -> Result<(wgpu::TextureFormat, SurfaceFormat, Vec<wgpu::TextureFormat>), GpuError> {
    if caps.formats.contains(&wgpu::TextureFormat::Bgra8Unorm) {
        return Ok((
            wgpu::TextureFormat::Bgra8Unorm,
            SurfaceFormat::Bgra8Unorm,
            Vec::new(),
        ));
    }
    if caps.formats.contains(&wgpu::TextureFormat::Rgba8Unorm) {
        return Ok((
            wgpu::TextureFormat::Rgba8Unorm,
            SurfaceFormat::Rgba8Unorm,
            Vec::new(),
        ));
    }
    if caps.formats.contains(&wgpu::TextureFormat::Bgra8UnormSrgb) {
        return Ok((
            wgpu::TextureFormat::Bgra8UnormSrgb,
            SurfaceFormat::Bgra8Unorm,
            vec![wgpu::TextureFormat::Bgra8Unorm],
        ));
    }
    if caps.formats.contains(&wgpu::TextureFormat::Rgba8UnormSrgb) {
        return Ok((
            wgpu::TextureFormat::Rgba8UnormSrgb,
            SurfaceFormat::Rgba8Unorm,
            vec![wgpu::TextureFormat::Rgba8Unorm],
        ));
    }
    Err(GpuError::UnsupportedFormat(format!(
        "surface capabilities expose no compatible 8-bit format: {:?}",
        caps.formats
    )))
}

/// Select a supported MSAA sample count for `format` (and its paired
/// `Depth24PlusStencil8` attachment) on `adapter`, preferring `desired`
/// (typically 4) and gracefully stepping down to 1 on WebGL2/GLES3 devices
/// without multisample renderbuffer support.
pub fn select_sample_count(
    adapter: &wgpu::Adapter,
    format: wgpu::TextureFormat,
    desired: u32,
) -> u32 {
    if desired <= 1 {
        return 1;
    }
    let color_flags = adapter.get_texture_format_features(format).flags;
    let ds_flags = adapter
        .get_texture_format_features(wgpu::TextureFormat::Depth24PlusStencil8)
        .flags;
    let flags = color_flags & ds_flags;
    if desired >= 4 && flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4) {
        4
    } else if desired >= 2 && flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2) {
        2
    } else {
        1
    }
}

/// Check whether `Rgba16Float` supports linear filtering on `adapter` (used for
/// `GradientRampAtlas`; falls back to `Rgba8Unorm` on constrained WebGL2 devices).
pub fn supports_rgba16f_filtering(adapter: &wgpu::Adapter) -> bool {
    let flags = adapter
        .get_texture_format_features(wgpu::TextureFormat::Rgba16Float)
        .flags;
    flags.contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
}
