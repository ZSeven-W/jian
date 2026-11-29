//! HarmonyOS (OHOS) NDK `ArkUI_AccessibilityProvider` adapter seam.
//!
//! Mirrors `<arkui/native_interface_accessibility.h>` from `libace_ndk.z.so`
//! without linking native C libraries at core compile time, allowing pure-Rust
//! tree translation and async event queueing on all targets (including desktop
//! tests and `aarch64-unknown-linux-ohos`).

use std::collections::HashMap;

use accesskit::{Action, NodeId, Rect, Role, TreeUpdate};

use crate::live::LiveAnnouncement;

/// ArkUI accessibility element descriptor mirroring
/// `ArkUI_AccessibilityElementInfo`.
#[derive(Clone, Debug, PartialEq)]
pub struct OhosA11yElementInfo {
    pub element_id: i64,
    pub parent_id: i64,
    pub component_type: &'static str,
    pub content: String,
    pub accessibility_text: String,
    pub hint_text: String,
    pub enabled: bool,
    pub focusable: bool,
    pub clickable: bool,
    pub focused: bool,
    pub screen_rect: Rect,
    pub child_ids: Vec<i64>,
}

/// Subset of `ArkUI_AccessibilityEventType` emitted asynchronously via
/// `OH_ArkUI_SendAccessibilityAsyncEvent`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(i32)]
pub enum OhosA11yEventKind {
    Focus = 0x0000_0008,
    TextChanged = 0x0000_0010,
    PageStateUpdate = 0x0000_0020,
    AnnounceForAccessibility = 0x0000_0800,
    RequestFocus = 0x0000_8000,
}

/// Non-blocking async accessibility event queued for delivery on the OHOS UI
/// thread (obeying the acyclic Engine -> UI async rule in §4.6).
#[derive(Clone, Debug, PartialEq)]
pub struct OhosA11yAsyncEvent {
    pub kind: OhosA11yEventKind,
    pub element_id: i64,
    pub text_announce: Option<String>,
}

/// Stateful adapter translating `accesskit::TreeUpdate` into HarmonyOS ArkUI
/// accessibility elements and async event notifications.
#[derive(Debug, Default)]
pub struct OhosArkUiAccessibilityProvider {
    root_id: i64,
    focused_id: i64,
    elements: HashMap<i64, OhosA11yElementInfo>,
    outbound_events: Vec<OhosA11yAsyncEvent>,
}

impl OhosArkUiAccessibilityProvider {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply an [`accesskit::TreeUpdate`] and queue async OHOS focus/page events.
    pub fn apply_tree_update(&mut self, update: &TreeUpdate) {
        let prev_focus = self.focused_id;
        let root = update
            .tree
            .as_ref()
            .map(|t| node_id_to_ohos(t.root))
            .unwrap_or_else(|| node_id_to_ohos(update.focus));
        self.root_id = root;
        self.focused_id = node_id_to_ohos(update.focus);

        let mut parent_by_child: HashMap<i64, i64> = HashMap::new();
        for (id, node) in &update.nodes {
            let pid = node_id_to_ohos(*id);
            for child in node.children() {
                parent_by_child.insert(node_id_to_ohos(*child), pid);
            }
        }

        self.elements.clear();
        for (id, node) in &update.nodes {
            let eid = node_id_to_ohos(*id);
            let parent_id = parent_by_child.get(&eid).copied().unwrap_or(-1);
            let child_ids = node
                .children()
                .iter()
                .map(|c| node_id_to_ohos(*c))
                .collect();
            let info = OhosA11yElementInfo {
                element_id: eid,
                parent_id,
                component_type: map_role_to_arkui_component(node.role()),
                content: node.value().unwrap_or_default().to_string(),
                accessibility_text: node.label().unwrap_or_default().to_string(),
                hint_text: node.description().unwrap_or_default().to_string(),
                enabled: !node.is_disabled(),
                focusable: node.supports_action(Action::Focus),
                clickable: node.supports_action(Action::Click),
                focused: eid == self.focused_id,
                screen_rect: node.bounds().unwrap_or(Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 0.0,
                    y1: 0.0,
                }),
                child_ids,
            };
            self.elements.insert(eid, info);
        }

        self.outbound_events.push(OhosA11yAsyncEvent {
            kind: OhosA11yEventKind::PageStateUpdate,
            element_id: self.root_id,
            text_announce: None,
        });
        if self.focused_id != prev_focus && self.focused_id != self.root_id {
            self.outbound_events.push(OhosA11yAsyncEvent {
                kind: OhosA11yEventKind::Focus,
                element_id: self.focused_id,
                text_announce: None,
            });
        }
    }

    /// Queue an async live-region announcement for OHOS screen readers.
    pub fn announce(&mut self, announcement: &LiveAnnouncement) {
        self.outbound_events.push(OhosA11yAsyncEvent {
            kind: OhosA11yEventKind::AnnounceForAccessibility,
            element_id: self.root_id,
            text_announce: Some(announcement.message.clone()),
        });
    }

    /// Lookup an element by OHOS `element_id` (maps `FindAccessibilityNodeInfosById`).
    pub fn find_by_id(&self, element_id: i64) -> Option<&OhosA11yElementInfo> {
        let key = if element_id == -1 {
            self.root_id
        } else {
            element_id
        };
        self.elements.get(&key)
    }

    /// Lookup an element by substring match on `accessibility_text` or `content`
    /// (maps `FindAccessibilityNodeInfosByText`).
    pub fn find_by_text(&self, query: &str) -> Vec<&OhosA11yElementInfo> {
        let needle = query.to_ascii_lowercase();
        let mut matches: Vec<&OhosA11yElementInfo> = self
            .elements
            .values()
            .filter(|el| {
                el.accessibility_text.to_ascii_lowercase().contains(&needle)
                    || el.content.to_ascii_lowercase().contains(&needle)
            })
            .collect();
        matches.sort_by_key(|el| el.element_id);
        matches
    }

    /// Drain pending non-blocking async events for `napi_threadsafe_function` dispatch.
    pub fn drain_async_events(&mut self) -> Vec<OhosA11yAsyncEvent> {
        std::mem::take(&mut self.outbound_events)
    }

    /// Number of materialized ArkUI elements.
    pub fn element_count(&self) -> usize {
        self.elements.len()
    }
}

fn node_id_to_ohos(id: NodeId) -> i64 {
    // Keep non-negative 63-bit IDs since OHOS reserves `-1` for the root query sentinel.
    (id.0 & 0x7fff_ffff_ffff_ffff) as i64
}

fn map_role_to_arkui_component(role: Role) -> &'static str {
    match role {
        Role::Button | Role::DefaultButton => "Button",
        Role::Link => "Hyperlink",
        Role::TextInput | Role::NumberInput | Role::SearchInput => "TextInput",
        Role::MultilineTextInput => "TextArea",
        Role::CheckBox => "Checkbox",
        Role::Switch => "Toggle",
        Role::Slider => "Slider",
        Role::ComboBox => "Select",
        Role::RadioGroup => "Radio",
        Role::TabList => "Tabs",
        Role::ProgressIndicator => "Progress",
        Role::Image => "Image",
        Role::Label | Role::Heading | Role::Paragraph | Role::TextRun => "Text",
        Role::ScrollView => "Scroll",
        Role::List => "List",
        Role::ListItem => "ListItem",
        Role::Dialog | Role::AlertDialog => "Dialog",
        Role::Window => "root",
        _ => "Column",
    }
}

/// Verified OpenHarmony NDK C-ABI declarations matching
/// `<arkui/native_interface_accessibility.h>` and
/// `<ace/xcomponent/native_interface_xcomponent.h>` from `libace_ndk.z.so`.
///
/// The opaque structs and `#[repr(C)]` callback table compile on every target
/// so layout and pointer-size invariants can be verified in host tests; the
/// `extern "C"` linker symbols are gated to `target_env = "ohos"`.
#[allow(non_camel_case_types, non_snake_case)]
pub mod ndk_abi {
    use std::ffi::{c_char, c_int, c_void};

    /// Opaque `OH_NativeXComponent` handle from `libace_ndk.z.so`.
    #[repr(C)]
    pub struct OH_NativeXComponent {
        _private: [u8; 0],
    }

    /// Opaque `ArkUI_AccessibilityProvider` handle.
    #[repr(C)]
    pub struct ArkUI_AccessibilityProvider {
        _private: [u8; 0],
    }

    /// Opaque `ArkUI_AccessibilityElementInfo` handle.
    #[repr(C)]
    pub struct ArkUI_AccessibilityElementInfo {
        _private: [u8; 0],
    }

    /// Opaque `ArkUI_AccessibilityElementInfoList` handle.
    #[repr(C)]
    pub struct ArkUI_AccessibilityElementInfoList {
        _private: [u8; 0],
    }

    /// Opaque `ArkUI_AccessibilityEventInfo` handle.
    #[repr(C)]
    pub struct ArkUI_AccessibilityEventInfo {
        _private: [u8; 0],
    }

    /// Opaque `ArkUI_AccessibilityActionArguments` handle.
    #[repr(C)]
    pub struct ArkUI_AccessibilityActionArguments {
        _private: [u8; 0],
    }

    /// C callback table passed to `OH_ArkUI_AccessibilityProviderRegisterCallback`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ArkUI_AccessibilityProviderCallbacks {
        pub find_accessibility_node_infos_by_id: Option<
            unsafe extern "C" fn(
                element_id: i64,
                mode: i32,
                request_id: i32,
                element_list: *mut ArkUI_AccessibilityElementInfoList,
            ) -> i32,
        >,
        pub find_accessibility_node_infos_by_text: Option<
            unsafe extern "C" fn(
                element_id: i64,
                text: *const c_char,
                request_id: i32,
                element_list: *mut ArkUI_AccessibilityElementInfoList,
            ) -> i32,
        >,
        pub find_focused_accessibility_node: Option<
            unsafe extern "C" fn(
                element_id: i64,
                focus_type: i32,
                request_id: i32,
                element_info: *mut ArkUI_AccessibilityElementInfo,
            ) -> i32,
        >,
        pub find_next_focus_accessibility_node: Option<
            unsafe extern "C" fn(
                element_id: i64,
                direction: i32,
                request_id: i32,
                element_info: *mut ArkUI_AccessibilityElementInfo,
            ) -> i32,
        >,
        pub execute_accessibility_action: Option<
            unsafe extern "C" fn(
                element_id: i64,
                action: i32,
                action_arguments: *mut ArkUI_AccessibilityActionArguments,
                request_id: i32,
            ) -> i32,
        >,
        pub clear_focused_focus_accessibility_node: Option<unsafe extern "C" fn() -> i32>,
        pub get_accessibility_node_cursor_position:
            Option<unsafe extern "C" fn(element_id: i64, request_id: i32, index: *mut i32) -> i32>,
    }

    /// Completion callback for `OH_ArkUI_SendAccessibilityAsyncEvent`.
    pub type OhosAsyncEventCallback = Option<unsafe extern "C" fn(error_code: i32)>;

    /// Success return code (`ARKUI_ACCESSIBILITY_NATIVE_RESULT_SUCCESSFUL`).
    pub const ARKUI_A11Y_RESULT_OK: c_int = 0;

    #[cfg(target_env = "ohos")]
    #[link(name = "ace_ndk.z")]
    unsafe extern "C" {
        /// Retrieve the `ArkUI_AccessibilityProvider` associated with an `OH_NativeXComponent`.
        pub fn OH_NativeXComponent_GetNativeAccessibilityProvider(
            component: *mut OH_NativeXComponent,
            handle: *mut *mut ArkUI_AccessibilityProvider,
        ) -> c_int;

        /// Register the 7-callback accessibility provider table with ArkUI.
        pub fn OH_ArkUI_AccessibilityProviderRegisterCallback(
            provider: *mut ArkUI_AccessibilityProvider,
            callbacks: *mut ArkUI_AccessibilityProviderCallbacks,
        ) -> c_int;

        /// Asynchronously dispatch an `ArkUI_AccessibilityEventInfo` to HarmonyOS ScreenReader.
        pub fn OH_ArkUI_SendAccessibilityAsyncEvent(
            provider: *mut ArkUI_AccessibilityProvider,
            event_info: *mut ArkUI_AccessibilityEventInfo,
            callback: OhosAsyncEventCallback,
        );
    }

    /// Convenience check validating non-null native pointers before FFI calls.
    pub fn validate_non_null_ptr(ptr: *mut c_void) -> bool {
        !ptr.is_null()
    }
}

#[cfg(test)]
mod tests {
    use super::ndk_abi::*;
    use std::mem::{align_of, size_of};

    #[test]
    fn ohos_ndk_callback_table_has_expected_seven_fn_pointer_layout() {
        assert_eq!(
            size_of::<ArkUI_AccessibilityProviderCallbacks>(),
            7 * size_of::<usize>()
        );
        assert_eq!(
            align_of::<ArkUI_AccessibilityProviderCallbacks>(),
            align_of::<usize>()
        );
        let empty = ArkUI_AccessibilityProviderCallbacks::default();
        assert!(empty.find_accessibility_node_infos_by_id.is_none());
        assert!(empty.execute_accessibility_action.is_none());
        assert!(!validate_non_null_ptr(std::ptr::null_mut()));
    }
}
