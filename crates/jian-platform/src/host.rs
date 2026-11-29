//! Unified [`PlatformHost`] trait and headless reference host.
//!
//! Mobile (iOS, Android, HarmonyOS NEXT) and Web shells implement
//! [`PlatformHost`] to drive surface attach/detach cycles, pointer/gesture
//! dispatch, safe-area/keyboard insets, accessibility preferences, and
//! bidirectional [`TextInputClient`] sessions.

use std::sync::atomic::{AtomicU64, Ordering};

use jian_a11y::accesskit::TreeUpdate;
use jian_a11y::{
    AndroidNodeProviderSeam, LiveAnnouncement, MobileA11yBridge, MobileTreeSnapshot,
    OhosA11yAsyncEvent, OhosArkUiAccessibilityProvider,
};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::error::PlatformError;
use crate::event::{
    A11yPreferences, Density, KeyboardInset, PhysicalSize, PlatformEvent, SafeAreaInsets,
    SurfaceMetrics,
};
use crate::text_input::{BufferTextInputClient, TextInputClient};

/// Capability matrix advertised by a concrete platform host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlatformCapabilities {
    /// Host delivers touch pointer events.
    pub supports_touch: bool,
    /// Host delivers active pen/stylus events with pressure and tilt.
    pub supports_pen: bool,
    /// Host supports Vulkan (`wgpu::Backends::VULKAN`).
    pub supports_vulkan: bool,
    /// Host supports OpenGL ES 3 / EGL (`wgpu::Backends::GL`).
    pub supports_gles3: bool,
    /// Host supports WebGPU (`wgpu::Backends::BROWSER_WEBGPU`).
    pub supports_webgpu: bool,
    /// Host supports WebGL2 fallback.
    pub supports_webgl2: bool,
    /// Rendering and surface lifecycle run directly on the UI main thread
    /// (true on iOS and Web; false on Android and OHOS where a dedicated
    /// engine thread owns GPU state).
    pub main_thread_rendering: bool,
}

impl PlatformCapabilities {
    /// Capabilities for HarmonyOS NEXT (`OH_NativeXComponent` + NAPI).
    pub const fn ohos() -> Self {
        Self {
            supports_touch: true,
            supports_pen: true,
            supports_vulkan: true,
            supports_gles3: true,
            supports_webgpu: false,
            supports_webgl2: false,
            main_thread_rendering: false,
        }
    }

    /// Capabilities for Android (`SurfaceView` + JNI).
    pub const fn android() -> Self {
        Self {
            supports_touch: true,
            supports_pen: true,
            supports_vulkan: true,
            supports_gles3: true,
            supports_webgpu: false,
            supports_webgl2: false,
            main_thread_rendering: false,
        }
    }

    /// Capabilities for iOS (`CAMetalLayer` + FFI).
    pub const fn ios() -> Self {
        Self {
            supports_touch: true,
            supports_pen: true,
            supports_vulkan: false,
            supports_gles3: false,
            supports_webgpu: false,
            supports_webgl2: false,
            main_thread_rendering: true,
        }
    }

    /// Capabilities for Web (`wasm32` browser canvas).
    pub const fn web() -> Self {
        Self {
            supports_touch: true,
            supports_pen: true,
            supports_vulkan: false,
            supports_gles3: false,
            supports_webgpu: true,
            supports_webgl2: true,
            main_thread_rendering: true,
        }
    }
}

/// Core contract implemented by mobile and Web hosts (and future `jian-ui`
/// platform adapters).
///
/// Hosts may call [`PlatformHost::attach_surface`] and
/// [`PlatformHost::detach_surface`] repeatedly across foreground/background
/// transitions while keeping the underlying GPU device and application state
/// alive.
pub trait PlatformHost {
    /// Static capability profile of this host.
    fn capabilities(&self) -> PlatformCapabilities;

    /// Attach a native or web rendering surface using raw window/display
    /// handles.
    ///
    /// Returns a monotonic surface generation identifier on success.
    ///
    /// # Safety
    ///
    /// `window` and `display` must refer to a valid live platform surface and
    /// remain valid until [`PlatformHost::detach_surface`] returns.
    unsafe fn attach_surface(
        &mut self,
        window: RawWindowHandle,
        display: RawDisplayHandle,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<u64, PlatformError>;

    /// Synchronously detach and release the currently attached GPU surface.
    ///
    /// Implementations MUST guarantee the native window pointer is no longer
    /// referenced by the GPU swapchain before returning.
    fn detach_surface(&mut self) -> Result<(), PlatformError>;

    /// Whether a rendering surface is currently attached.
    fn is_surface_attached(&self) -> bool;

    /// Active surface physical dimensions and DPR, if attached.
    fn surface_metrics(&self) -> Option<SurfaceMetrics>;

    /// Deliver a platform event into the host runtime.
    fn dispatch_event(&mut self, event: PlatformEvent) -> Result<(), PlatformError>;

    /// Schedule a redraw frame asynchronously.
    fn request_redraw(&self);

    /// Current system accessibility preferences.
    fn a11y_preferences(&self) -> A11yPreferences;

    /// Current safe-area insets.
    fn safe_area_insets(&self) -> SafeAreaInsets;

    /// Current soft-keyboard occlusion inset.
    fn keyboard_inset(&self) -> KeyboardInset;

    /// Active interaction density mode.
    fn density(&self) -> Density;

    /// Mutable access to the active bidirectional UTF-16 text input client, if
    /// an editable field is focused.
    fn text_input_client(&mut self) -> Option<&mut dyn TextInputClient>;

    /// Publish an [`accesskit::TreeUpdate`] to the platform accessibility tree
    /// (UIAccessibility on iOS, AccessibilityNodeProvider on Android,
    /// `ArkUI_AccessibilityProvider` on HarmonyOS NEXT, or `SpatialAriaMirror`
    /// on Web).
    fn update_accessibility(&mut self, update: TreeUpdate) -> Result<(), PlatformError>;

    /// Emit a live-region announcement through the platform accessibility
    /// bridge without blocking the engine thread.
    fn announce_accessibility(
        &mut self,
        announcement: LiveAnnouncement,
    ) -> Result<(), PlatformError>;
}

/// Pure-Rust in-memory [`PlatformHost`] implementation for contract testing,
/// headless simulation, and Spike S4 verification.
pub struct HeadlessPlatformHost {
    capabilities: PlatformCapabilities,
    next_surface_id: u64,
    active_surface_id: Option<u64>,
    surface_metrics: Option<SurfaceMetrics>,
    safe_area: SafeAreaInsets,
    keyboard: KeyboardInset,
    a11y: A11yPreferences,
    density: Density,
    redraw_requests: AtomicU64,
    events: Vec<PlatformEvent>,
    text_client: BufferTextInputClient,
    mobile_a11y: AndroidNodeProviderSeam,
    ohos_a11y: OhosArkUiAccessibilityProvider,
    a11y_updates_applied: u64,
}

impl HeadlessPlatformHost {
    /// Create a new headless host configured with `capabilities`.
    pub fn new(capabilities: PlatformCapabilities) -> Self {
        Self {
            capabilities,
            next_surface_id: 1,
            active_surface_id: None,
            surface_metrics: None,
            safe_area: SafeAreaInsets::default(),
            keyboard: KeyboardInset::default(),
            a11y: A11yPreferences::default(),
            density: Density::Regular,
            redraw_requests: AtomicU64::new(0),
            events: Vec::new(),
            text_client: BufferTextInputClient::new(),
            mobile_a11y: AndroidNodeProviderSeam::new(),
            ohos_a11y: OhosArkUiAccessibilityProvider::new(),
            a11y_updates_applied: 0,
        }
    }

    /// Number of [`PlatformHost::request_redraw`] calls recorded.
    pub fn redraw_count(&self) -> u64 {
        self.redraw_requests.load(Ordering::Relaxed)
    }

    /// Recorded platform events in arrival order.
    pub fn recorded_events(&self) -> &[PlatformEvent] {
        &self.events
    }

    /// Direct access to the built-in [`BufferTextInputClient`].
    pub fn text_buffer_mut(&mut self) -> &mut BufferTextInputClient {
        &mut self.text_client
    }

    /// Number of [`PlatformHost::update_accessibility`] updates applied.
    pub fn a11y_updates_applied(&self) -> u64 {
        self.a11y_updates_applied
    }

    /// Inspect the latest materialized mobile accessibility tree snapshot.
    pub fn mobile_a11y_snapshot(&self) -> Option<&MobileTreeSnapshot> {
        self.mobile_a11y.snapshot()
    }

    /// Inspect the materialized HarmonyOS ArkUI accessibility provider.
    pub fn ohos_a11y_provider(&self) -> &OhosArkUiAccessibilityProvider {
        &self.ohos_a11y
    }

    /// Drain queued non-blocking HarmonyOS accessibility events.
    pub fn drain_ohos_a11y_events(&mut self) -> Vec<OhosA11yAsyncEvent> {
        self.ohos_a11y.drain_async_events()
    }
}

impl PlatformHost for HeadlessPlatformHost {
    fn capabilities(&self) -> PlatformCapabilities {
        self.capabilities
    }

    unsafe fn attach_surface(
        &mut self,
        _window: RawWindowHandle,
        _display: RawDisplayHandle,
        physical_size: PhysicalSize,
        dpr: f32,
    ) -> Result<u64, PlatformError> {
        let metrics = SurfaceMetrics::new(physical_size, dpr)?;
        if let Some(old_id) = self.active_surface_id.take() {
            self.events
                .push(PlatformEvent::SurfaceDetached { surface_id: old_id });
        }
        let surface_id = self.next_surface_id;
        self.next_surface_id += 1;
        self.active_surface_id = Some(surface_id);
        self.surface_metrics = Some(metrics);
        self.events.push(PlatformEvent::SurfaceAttached {
            surface_id,
            metrics,
        });
        Ok(surface_id)
    }

    fn detach_surface(&mut self) -> Result<(), PlatformError> {
        let Some(surface_id) = self.active_surface_id.take() else {
            return Err(PlatformError::SurfaceNotAttached);
        };
        self.surface_metrics = None;
        self.events
            .push(PlatformEvent::SurfaceDetached { surface_id });
        Ok(())
    }

    fn is_surface_attached(&self) -> bool {
        self.active_surface_id.is_some()
    }

    fn surface_metrics(&self) -> Option<SurfaceMetrics> {
        self.surface_metrics
    }

    fn dispatch_event(&mut self, event: PlatformEvent) -> Result<(), PlatformError> {
        match &event {
            PlatformEvent::SafeAreaChanged(insets) => self.safe_area = *insets,
            PlatformEvent::KeyboardInsetChanged(kb) => self.keyboard = *kb,
            PlatformEvent::A11yPreferencesChanged(prefs) => self.a11y = *prefs,
            PlatformEvent::DensityChanged(density) => self.density = *density,
            PlatformEvent::SurfaceResized { metrics, .. } if self.active_surface_id.is_some() => {
                self.surface_metrics = Some(*metrics);
            }
            _ => {}
        }
        self.events.push(event);
        Ok(())
    }

    fn request_redraw(&self) {
        self.redraw_requests.fetch_add(1, Ordering::Relaxed);
    }

    fn a11y_preferences(&self) -> A11yPreferences {
        self.a11y
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.safe_area
    }

    fn keyboard_inset(&self) -> KeyboardInset {
        self.keyboard
    }

    fn density(&self) -> Density {
        self.density
    }

    fn text_input_client(&mut self) -> Option<&mut dyn TextInputClient> {
        if self.text_client.is_focused() {
            Some(&mut self.text_client)
        } else {
            None
        }
    }

    fn update_accessibility(&mut self, update: TreeUpdate) -> Result<(), PlatformError> {
        self.ohos_a11y.apply_tree_update(&update);
        let _ = self.mobile_a11y.apply_tree_update(&update);
        self.a11y_updates_applied = self.a11y_updates_applied.saturating_add(1);
        Ok(())
    }

    fn announce_accessibility(
        &mut self,
        announcement: LiveAnnouncement,
    ) -> Result<(), PlatformError> {
        self.ohos_a11y.announce(&announcement);
        let _ = self.mobile_a11y.announce(&announcement);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use raw_window_handle::{OhosDisplayHandle, OhosNdkWindowHandle};

    use super::*;

    #[test]
    fn headless_host_surface_lifecycle_and_events() {
        let mut host = HeadlessPlatformHost::new(PlatformCapabilities::ohos());
        assert!(!host.is_surface_attached());
        assert_eq!(
            host.detach_surface(),
            Err(PlatformError::SurfaceNotAttached)
        );

        let mut dummy_window = 1usize;
        let window_ptr = NonNull::from(&mut dummy_window).cast();
        let raw_window = RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(window_ptr));
        let raw_display = RawDisplayHandle::Ohos(OhosDisplayHandle::new());

        // SAFETY: `dummy_window` stays alive until after `detach_surface`.
        let id = unsafe {
            host.attach_surface(raw_window, raw_display, PhysicalSize::new(1080, 2340), 3.0)
        }
        .unwrap();
        assert_eq!(id, 1);
        assert!(host.is_surface_attached());

        host.dispatch_event(PlatformEvent::SafeAreaChanged(SafeAreaInsets::new(
            48.0, 0.0, 28.0, 0.0,
        )))
        .unwrap();
        host.dispatch_event(PlatformEvent::KeyboardInsetChanged(KeyboardInset::new(
            320.0, false,
        )))
        .unwrap();
        host.dispatch_event(PlatformEvent::A11yPreferencesChanged(A11yPreferences::new(
            true, true, 1.5,
        )))
        .unwrap();
        host.dispatch_event(PlatformEvent::DensityChanged(Density::Touch))
            .unwrap();

        assert_eq!(host.safe_area_insets().top, 48.0);
        assert_eq!(host.keyboard_inset().height, 320.0);
        assert!(host.a11y_preferences().prefers_high_contrast);
        assert_eq!(host.density(), Density::Touch);

        host.request_redraw();
        assert_eq!(host.redraw_count(), 1);

        let root_id = jian_a11y::accesskit::NodeId(1);
        let mut root = jian_a11y::accesskit::Node::new(jian_a11y::accesskit::Role::Window);
        root.set_label("Jian Mobile Root");
        let update = TreeUpdate {
            nodes: vec![(root_id, root)],
            tree: Some(jian_a11y::accesskit::Tree::new(root_id)),
            tree_id: jian_a11y::accesskit::TreeId::ROOT,
            focus: root_id,
        };
        host.update_accessibility(update).unwrap();
        host.announce_accessibility(LiveAnnouncement {
            id: 1,
            politeness: jian_a11y::LivePoliteness::Polite,
            message: "Ready".to_owned(),
        })
        .unwrap();
        assert_eq!(host.a11y_updates_applied(), 1);
        assert_eq!(host.ohos_a11y_provider().element_count(), 1);
        assert!(host.mobile_a11y_snapshot().is_some());
        let events = host.drain_ohos_a11y_events();
        assert!(events
            .iter()
            .any(|e| e.text_announce.as_deref() == Some("Ready")));

        host.detach_surface().unwrap();
        assert!(!host.is_surface_attached());
    }
}
