//! `jian-a11y` — cross-platform pure-Rust accessibility engine for Jian.
//!
//! Built on `accesskit 0.24` (wasm32-clean core, zero Skia):
//! - [`A11yPreferences`]: user accessibility preferences (`prefers_reduced_motion`,
//!   `prefers_high_contrast`, `text_scale_factor`).
//! - [`LiveAnnounceQueue`]: bounded polite/assertive live-region announcement queue.
//! - [`project_runtime_tree`] / [`project_runtime_tree_with_context`]: projects
//!   `.op` DSL `semantics` and interactive nodes (`onTap`, `text_input`, `route`,
//!   `onScroll`, widgets) from [`jian_core::Runtime`] into [`accesskit::TreeUpdate`].
//! - Platform bridges: [`desktop`] (`accesskit_{macos,windows,unix}`), [`mobile`]
//!   (`accesskit_ios` / `accesskit_android` seam), [`ohos`] (`ArkUI_AccessibilityProvider`
//!   seam), and [`web`] (`SpatialAriaMirror` keyed incremental DOM diff engine).

pub mod android_accesskit;
pub mod android_adapter;
pub mod canvas_projection;
pub mod collector;
pub mod contrast;
pub mod desktop;
pub mod error;
pub mod live;
pub mod mobile;
pub mod ohos;
pub mod preferences;
pub mod projection;
pub mod semantics;
pub mod web;

pub use accesskit;
pub use android_accesskit::{
    is_accesskit_android_compiled, ACCESSKIT_ANDROID_ACCESSKIT_REQ,
    ACCESSKIT_ANDROID_CRATE_VERSION, ACCESSKIT_ANDROID_JNI_REQ,
};
pub use android_adapter::{
    AndroidA11yDiffKind, AndroidA11yDiffSummary, AndroidA11yEvent, AndroidA11yEventType,
    AndroidAccessibilityAdapter, AndroidVirtualViewNode, ANDROID_ACTION_ACCESSIBILITY_FOCUS,
    ANDROID_ACTION_CLEAR_ACCESSIBILITY_FOCUS, ANDROID_ACTION_CLEAR_FOCUS, ANDROID_ACTION_CLICK,
    ANDROID_ACTION_COLLAPSE, ANDROID_ACTION_EXPAND, ANDROID_ACTION_FOCUS,
    ANDROID_ACTION_SCROLL_BACKWARD, ANDROID_ACTION_SCROLL_FORWARD, ANDROID_ACTION_SET_TEXT,
    ANDROID_CONTENT_CHANGE_TYPE_CONTENT_DESCRIPTION, ANDROID_CONTENT_CHANGE_TYPE_SUBTREE,
    ANDROID_CONTENT_CHANGE_TYPE_TEXT, ANDROID_HOST_VIEW_ID,
};
pub use canvas_projection::{
    hit_test_canvas_semantic_node, project_canvas_scene_nodes, CanvasNodeKind,
    CanvasProjectionConfig, CanvasSemanticNode, ProjectedCanvasTree, CANVAS_ROOT_NODE_ID,
};
pub use collector::{A11yCollector, A11yDiffSummary};
pub use contrast::{
    best_high_contrast_foreground, contrast_ratio, meets_preferences_contrast, meets_wcag_aa,
    meets_wcag_aaa, FocusRingTokens, RgbColor, DEFAULT_FOCUS_RING_PX, HIGH_CONTRAST_FOCUS_RING_PX,
    WCAG_AAA_NORMAL_RATIO, WCAG_AA_LARGE_RATIO, WCAG_AA_NORMAL_RATIO,
};
pub use desktop::{translate_action_request, A11yActionIntent, DesktopBridge};
pub use error::{A11yError, A11yResult};
pub use live::{LiveAnnounceQueue, LiveAnnouncement, LivePoliteness};
pub use mobile::{
    AndroidNodeProviderSeam, IosUIAccessibilitySeam, MobileA11yBridge, MobileNodeSnapshot,
    MobileTreeSnapshot,
};
pub use ohos::{
    OhosA11yAsyncEvent, OhosA11yElementInfo, OhosA11yEventKind, OhosArkUiAccessibilityProvider,
};
pub use preferences::A11yPreferences;
pub use projection::{
    project_runtime_tree, project_runtime_tree_with_context, stable_node_id, ProjectedTree,
    LIVE_ASSERTIVE_NODE_ID, LIVE_POLITE_NODE_ID, ROOT_NODE_ID,
};
pub use semantics::{ElementBounds, ElementRole, ElementSemantics};
pub use web::{AriaDiffOp, SpatialAriaMirror, SpatialAriaNode};
