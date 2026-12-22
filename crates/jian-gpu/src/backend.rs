//! Cross-platform `wgpu` backend selection policy covering all 7 target platforms:
//! - macOS / iOS: Metal
//! - Windows: DX12 -> Vulkan -> WARP software fallback
//! - Linux: Vulkan (hardware or Mesa lavapipe) -> GLES3
//! - Android: Vulkan -> GLES3
//! - OpenHarmony (OHOS, `target_env = "ohos"`): Vulkan (`VK_OHOS_surface`) -> EGL/GLES3
//! - Web (`wasm32`): WebGPU -> WebGL2

/// Logical platform family for backend selection and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformKind {
    MacOs,
    Ios,
    Windows,
    Linux,
    Android,
    Ohos,
    Web,
    Other,
}

impl PlatformKind {
    /// Detect the compile-time target platform.
    pub const fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "ios")]
        {
            Self::Ios
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(target_env = "ohos")]
        {
            Self::Ohos
        }
        #[cfg(all(
            target_os = "linux",
            not(target_env = "ohos"),
            not(target_os = "android")
        ))]
        {
            Self::Linux
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::Web
        }
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "windows",
            target_os = "android",
            target_env = "ohos",
            target_os = "linux",
            target_arch = "wasm32",
        )))]
        {
            Self::Other
        }
    }

    /// Preferred `wgpu::Backends` bitmask for this platform.
    pub const fn preferred_backends(self) -> wgpu::Backends {
        match self {
            Self::MacOs | Self::Ios => wgpu::Backends::METAL,
            Self::Windows => wgpu::Backends::DX12.union(wgpu::Backends::VULKAN),
            Self::Linux => wgpu::Backends::VULKAN.union(wgpu::Backends::GL),
            Self::Android => wgpu::Backends::VULKAN.union(wgpu::Backends::GL),
            Self::Ohos => wgpu::Backends::VULKAN.union(wgpu::Backends::GL),
            Self::Web => wgpu::Backends::BROWSER_WEBGPU.union(wgpu::Backends::GL),
            Self::Other => wgpu::Backends::PRIMARY,
        }
    }

    /// Secondary fallback `wgpu::Backends` bitmask when the primary backend fails
    /// to initialize on a device (e.g., OHOS/Android Vulkan -> EGL/GLES3,
    /// WebGPU -> WebGL2, Windows DX12/Vulkan -> WARP/GL).
    pub const fn fallback_backends(self) -> wgpu::Backends {
        match self {
            Self::MacOs | Self::Ios => wgpu::Backends::METAL,
            Self::Windows => wgpu::Backends::DX12.union(wgpu::Backends::GL),
            Self::Linux | Self::Android | Self::Ohos => wgpu::Backends::GL,
            Self::Web => wgpu::Backends::GL,
            Self::Other => wgpu::Backends::all(),
        }
    }
}

/// Configuration for creating a [`crate::GpuContext`].
#[derive(Debug, Clone)]
pub struct GpuConfig {
    /// Override `wgpu::Backends`. `None` uses the `WGPU_BACKEND` environment
    /// variable when set, else [`PlatformKind::current`].
    pub backends: Option<wgpu::Backends>,
    /// Power preference when multiple hardware adapters exist
    /// (`WGPU_POWER_PREF` overrides it at selection time).
    pub power_preference: wgpu::PowerPreference,
    /// Require a software fallback adapter (e.g. Windows WARP, Linux lavapipe).
    pub force_fallback_adapter: bool,
    /// Allow falling back to software adapter / secondary backends if hardware
    /// adapter selection fails.
    pub allow_software_fallback: bool,
    /// Desired MSAA sample count for canvas & offscreen targets (default: 4).
    pub desired_msaa_samples: u32,
    /// Optional label for diagnostics.
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct GpuContextOptions {
    pub config: GpuConfig,
    pub dx12_compiler: wgpu::Dx12Compiler,
}

impl From<GpuConfig> for GpuContextOptions {
    fn from(config: GpuConfig) -> Self {
        Self {
            config,
            dx12_compiler: wgpu::Dx12Compiler::Auto,
        }
    }
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            backends: None,
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            allow_software_fallback: true,
            desired_msaa_samples: 4,
            label: "jian-gpu".to_string(),
        }
    }
}

impl GpuConfig {
    /// Configuration optimized for headless CI / server export (allows software
    /// adapters such as lavapipe / WARP and uses 4x MSAA when supported).
    pub fn headless() -> Self {
        Self {
            allow_software_fallback: true,
            desired_msaa_samples: 4,
            label: "jian-gpu-headless".to_string(),
            ..Self::default()
        }
    }

    /// Resolve the ordered list of `(Backends, force_fallback)` attempts for
    /// adapter acquisition.
    pub fn adapter_attempts(&self) -> Vec<(wgpu::Backends, bool)> {
        let platform = PlatformKind::current();
        let primary = self.backends.or_else(wgpu::Backends::from_env);
        self.plan_for(platform, primary, false).attempts
    }

    pub(crate) fn device_plan(&self, on_screen: bool) -> AdapterPlan {
        let platform = PlatformKind::current();
        let primary = self.backends.or_else(wgpu::Backends::from_env);
        let window_default = on_screen
            && platform == PlatformKind::Windows
            && std::env::var("WGPU_ADAPTER_NAME")
                .unwrap_or_default()
                .is_empty()
            && wgpu::PowerPreference::from_env().is_none();
        self.plan_for(platform, primary, window_default)
    }

    fn plan_for(
        &self,
        platform: PlatformKind,
        primary: Option<wgpu::Backends>,
        window_default: bool,
    ) -> AdapterPlan {
        if window_default
            && platform == PlatformKind::Windows
            && primary.is_none()
            && !self.force_fallback_adapter
        {
            let mut attempts = vec![
                (wgpu::Backends::DX12, false),
                (wgpu::Backends::VULKAN, false),
            ];
            if self.allow_software_fallback {
                attempts.push((wgpu::Backends::DX12, true));
                attempts.push((wgpu::Backends::GL, false));
                attempts.push((wgpu::Backends::VULKAN | wgpu::Backends::GL, true));
            }
            return AdapterPlan {
                attempts,
                ordered: true,
            };
        }
        let primary = primary.unwrap_or_else(|| platform.preferred_backends());
        let mut attempts = Vec::new();
        if self.force_fallback_adapter {
            attempts.push((primary, true));
            let fb = platform.fallback_backends();
            if fb != primary {
                attempts.push((fb, true));
            }
            return AdapterPlan {
                attempts,
                ordered: false,
            };
        }
        attempts.push((primary, false));
        if self.allow_software_fallback {
            let fb = platform.fallback_backends();
            if fb != primary {
                attempts.push((fb, false));
            }
            attempts.push((primary, true));
            if fb != primary {
                attempts.push((fb, true));
            }
        }
        AdapterPlan {
            attempts,
            ordered: false,
        }
    }
}

pub(crate) struct AdapterPlan {
    pub attempts: Vec<(wgpu::Backends, bool)>,
    pub ordered: bool,
}

impl AdapterPlan {
    pub fn accepts(&self, force: bool, device: wgpu::DeviceType) -> bool {
        !self.ordered || force || device != wgpu::DeviceType::Cpu
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::Backends;

    #[test]
    fn windows_window_prefers_dx12_then_vulkan_before_software() {
        let config = GpuConfig::default();
        let plan = config.plan_for(PlatformKind::Windows, None, true);
        assert!(!plan.accepts(false, wgpu::DeviceType::Cpu));
        assert!(plan.accepts(true, wgpu::DeviceType::Cpu));
        assert!(plan.accepts(false, wgpu::DeviceType::IntegratedGpu));
        let attempts = plan.attempts;
        assert_eq!(attempts[0], (Backends::DX12, false));
        assert_eq!(attempts[1], (Backends::VULKAN, false));
        assert_eq!(attempts[2], (Backends::DX12, true));
        let hardware = GpuConfig {
            allow_software_fallback: false,
            ..config
        };
        assert_eq!(
            hardware
                .plan_for(PlatformKind::Windows, None, true)
                .attempts,
            &attempts[..2]
        );
    }

    #[test]
    fn preserves_explicit_backends_headless_and_other_platforms() {
        let config = GpuConfig::default();
        let windows = PlatformKind::Windows;
        let combined = Backends::DX12 | Backends::VULKAN;
        assert_eq!(
            config.plan_for(windows, None, false).attempts[0],
            (combined, false)
        );
        for requested in [Backends::VULKAN, Backends::DX12, combined] {
            let plan = config.plan_for(windows, Some(requested), true);
            assert!(!plan.ordered);
            assert_eq!(plan.attempts[0], (requested, false));
        }
        let linux = PlatformKind::Linux;
        assert_eq!(
            config.plan_for(linux, None, true).attempts,
            config.plan_for(linux, None, false).attempts
        );
        let software = GpuConfig {
            force_fallback_adapter: true,
            ..config
        };
        assert!(software
            .plan_for(windows, None, true)
            .attempts
            .iter()
            .all(|(_, force)| *force));
    }
}

/// Summary of the selected GPU adapter capabilities relevant to `jian-render`.
#[derive(Debug, Clone)]
pub struct AdapterCapabilities {
    pub name: String,
    pub backend: wgpu::Backend,
    pub device_type: wgpu::DeviceType,
    pub platform: PlatformKind,
    pub msaa_sample_count: u32,
    pub supports_rgba16f_filtering: bool,
    pub supports_storage_buffers_in_fragment: bool,
    pub max_texture_dimension_2d: u32,
}
