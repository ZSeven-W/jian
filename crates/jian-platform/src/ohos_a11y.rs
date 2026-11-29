//! HarmonyOS NEXT (`ArkUI_AccessibilityProvider`) bridge backed by `jian-a11y`.
//!
//! Connects [`OhosSurfaceBridge`] and [`OhosA11yProviderStub`] to
//! [`jian_a11y::OhosArkUiAccessibilityProvider`] and
//! [`jian_a11y::LiveAnnounceQueue`] so OHOS hosts share a single pure-Rust
//! surface + IME + accessibility contract across host tests and
//! `aarch64-unknown-linux-ohos`.

use jian_a11y::accesskit::TreeUpdate;
use jian_a11y::{
    LiveAnnounceQueue, LiveAnnouncement, LivePoliteness, OhosA11yAsyncEvent, OhosA11yElementInfo,
    OhosArkUiAccessibilityProvider,
};

use crate::event::{A11yPreferences, SurfaceMetrics};
use crate::ohos::{ArkUiAccessibilityProviderCallbacks, OhosA11yProviderStub, OhosSurfaceBridge};

#[cfg(all(target_os = "linux", target_env = "ohos"))]
use crate::error::PlatformError;
#[cfg(all(target_os = "linux", target_env = "ohos"))]
use crate::ohos::{ArkUiAccessibilityEventInfo, ArkUiAccessibilityProvider, OhNativeXComponent};

/// Stateful HarmonyOS ArkUI accessibility bridge combining the pure-Rust
/// `jian-a11y` provider with the OHOS NDK callback registration table.
pub struct OhosA11yBridge {
    provider: OhosArkUiAccessibilityProvider,
    announcements: LiveAnnounceQueue,
    stub: OhosA11yProviderStub,
    surface_metrics: Option<SurfaceMetrics>,
    preferences: A11yPreferences,
}

impl Default for OhosA11yBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl OhosA11yBridge {
    /// Create a standalone HarmonyOS ArkUI accessibility bridge.
    pub fn new() -> Self {
        Self {
            provider: OhosArkUiAccessibilityProvider::new(),
            announcements: LiveAnnounceQueue::new(),
            stub: OhosA11yProviderStub::new(),
            surface_metrics: None,
            preferences: A11yPreferences::default(),
        }
    }

    /// Create an [`OhosA11yBridge`] bound to the metrics of an
    /// [`OhosSurfaceBridge`].
    pub fn from_surface_bridge(bridge: &OhosSurfaceBridge) -> Self {
        Self {
            surface_metrics: Some(bridge.metrics()),
            ..Self::new()
        }
    }

    /// Current surface metrics captured when created from an
    /// [`OhosSurfaceBridge`], if any.
    pub const fn surface_metrics(&self) -> Option<SurfaceMetrics> {
        self.surface_metrics
    }

    /// Update the tracked surface metrics after a resize/re-attach.
    pub fn set_surface_metrics(&mut self, metrics: SurfaceMetrics) {
        self.surface_metrics = Some(metrics);
    }

    /// Current system accessibility preferences.
    pub const fn preferences(&self) -> A11yPreferences {
        self.preferences
    }

    /// Update tracked system accessibility preferences.
    pub fn set_preferences(&mut self, preferences: A11yPreferences) {
        self.preferences = preferences;
    }

    /// Apply an [`accesskit::TreeUpdate`] into the materialized ArkUI element
    /// tree and enqueue non-blocking focus / page-state async events.
    pub fn apply_tree_update(&mut self, update: &TreeUpdate) {
        self.provider.apply_tree_update(update);
    }

    /// Enqueue a live-region announcement through [`LiveAnnounceQueue`] and
    /// forward it to the ArkUI async event queue.
    pub fn announce(&mut self, politeness: LivePoliteness, message: impl Into<String>) -> bool {
        let queued = match politeness {
            LivePoliteness::Polite => self.announcements.announce_polite(message),
            LivePoliteness::Assertive => self.announcements.announce_assertive(message),
        };
        if queued.is_none() {
            return false;
        }
        for announcement in self.announcements.drain() {
            self.provider.announce(&announcement);
        }
        true
    }

    /// Forward an already-constructed [`LiveAnnouncement`] to ArkUI.
    pub fn announce_live(&mut self, announcement: &LiveAnnouncement) {
        self.provider.announce(announcement);
    }

    /// Look up an ArkUI element by OHOS `element_id` (`-1` selects the root).
    pub fn find_by_id(&self, element_id: i64) -> Option<&OhosA11yElementInfo> {
        self.provider.find_by_id(element_id)
    }

    /// Case-insensitive substring lookup across `accessibility_text` and
    /// `content`.
    pub fn find_by_text(&self, query: &str) -> Vec<&OhosA11yElementInfo> {
        self.provider.find_by_text(query)
    }

    /// Number of materialized ArkUI accessibility elements.
    pub fn element_count(&self) -> usize {
        self.provider.element_count()
    }

    /// Drain pending non-blocking Engine -> UI async accessibility events
    /// (for `napi_threadsafe_function` / `OH_ArkUI_SendAccessibilityAsyncEvent`).
    pub fn drain_async_events(&mut self) -> Vec<OhosA11yAsyncEvent> {
        self.provider.drain_async_events()
    }

    /// Borrow the underlying `#[repr(C)]` ArkUI NDK callback table.
    pub const fn callbacks(&self) -> &ArkUiAccessibilityProviderCallbacks {
        self.stub.callbacks()
    }

    /// Query `OH_NativeXComponent_GetNativeAccessibilityProvider` and register
    /// the callback table on HarmonyOS NEXT.
    ///
    /// # Safety
    ///
    /// `component` must be a valid live `OH_NativeXComponent*` pointer.
    #[cfg(all(target_os = "linux", target_env = "ohos"))]
    pub unsafe fn register_on_xcomponent(
        &mut self,
        component: *mut OhNativeXComponent,
    ) -> Result<*mut ArkUiAccessibilityProvider, PlatformError> {
        // SAFETY: caller upholds live `OH_NativeXComponent*` contract.
        unsafe { self.stub.register_on_xcomponent(component) }
    }

    /// Emit an async accessibility event via `OH_ArkUI_SendAccessibilityAsyncEvent`.
    ///
    /// # Safety
    ///
    /// `provider` and `event_info` must be valid live ArkUI NDK pointers.
    #[cfg(all(target_os = "linux", target_env = "ohos"))]
    pub unsafe fn send_async_event(
        provider: *mut ArkUiAccessibilityProvider,
        event_info: *mut ArkUiAccessibilityEventInfo,
        callback: Option<extern "C" fn(i32)>,
    ) -> Result<(), PlatformError> {
        // SAFETY: caller upholds live ArkUI NDK pointers.
        unsafe { OhosA11yProviderStub::send_async_event(provider, event_info, callback) }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;

    use jian_a11y::accesskit::{Action, Node, NodeId, Rect, Role, Tree, TreeId, TreeUpdate};
    use jian_a11y::OhosA11yEventKind;

    use super::*;
    use crate::event::PhysicalSize;

    fn sample_tree_update() -> TreeUpdate {
        let root_id = NodeId(1);
        let btn_id = NodeId(2);

        let mut root = Node::new(Role::Window);
        root.set_label("OpenPencil Canvas");
        root.set_children(vec![btn_id]);

        let mut btn = Node::new(Role::Button);
        btn.set_label("Export Design");
        btn.add_action(Action::Click);
        btn.add_action(Action::Focus);
        btn.set_bounds(Rect {
            x0: 16.0,
            y0: 24.0,
            x1: 156.0,
            y1: 72.0,
        });

        TreeUpdate {
            nodes: vec![(root_id, root), (btn_id, btn)],
            tree: Some(Tree::new(root_id)),
            tree_id: TreeId::ROOT,
            focus: btn_id,
        }
    }

    #[test]
    fn ohos_surface_bridge_creates_a11y_bridge_and_projects_tree_updates() {
        let mut sentinel = 0xCAFE_usize;
        let ptr = (&mut sentinel as *mut usize).cast::<c_void>();
        // SAFETY: `sentinel` stays alive for the test and is never dereferenced.
        let surface = unsafe {
            OhosSurfaceBridge::from_native_window(ptr, PhysicalSize::new(1260, 2720), 3.0)
        }
        .expect("valid ohos surface bridge");

        let mut a11y = surface.create_a11y_bridge();
        assert_eq!(a11y.surface_metrics(), Some(surface.metrics()));
        assert!(a11y
            .callbacks()
            .find_accessibility_node_infos_by_id
            .is_some());

        a11y.apply_tree_update(&sample_tree_update());
        assert_eq!(a11y.element_count(), 2);

        let root = a11y.find_by_id(-1).expect("root via -1 sentinel");
        assert_eq!(root.component_type, "root");
        assert_eq!(root.child_ids, vec![2]);

        let matches = a11y.find_by_text("export");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].component_type, "Button");
        assert!(matches[0].clickable);
        assert!(matches[0].focused);

        assert!(a11y.announce(LivePoliteness::Polite, "Saved document"));
        let events = a11y.drain_async_events();
        assert!(events
            .iter()
            .any(|e| e.kind == OhosA11yEventKind::PageStateUpdate));
        assert!(events
            .iter()
            .any(|e| e.kind == OhosA11yEventKind::Focus && e.element_id == 2));
        assert!(events.iter().any(|e| {
            e.kind == OhosA11yEventKind::AnnounceForAccessibility
                && e.text_announce.as_deref() == Some("Saved document")
        }));
    }
}
