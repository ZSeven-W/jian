//! Mobile accessibility bindings seam for iOS (`accesskit_ios` /
//! `UIAccessibilityContainer`) and Android (`accesskit_android` /
//! `AccessibilityNodeProvider`).

use accesskit::{Action, Live, NodeId, Rect, Role, TreeUpdate};

use crate::error::A11yResult;
use crate::live::LiveAnnouncement;

/// Flattened, FFI/JNI-friendly accessibility node snapshot derived from an
/// [`accesskit::TreeUpdate`].
#[derive(Clone, Debug, PartialEq)]
pub struct MobileNodeSnapshot {
    pub id: u64,
    pub role: Role,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub bounds: Option<Rect>,
    pub disabled: bool,
    pub live: Option<Live>,
    pub clickable: bool,
    pub focusable: bool,
    pub children: Vec<u64>,
}

/// Full mobile accessibility snapshot ready for `UIAccessibilityElement` or
/// Android `AccessibilityNodeInfo` projection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MobileTreeSnapshot {
    pub root_id: u64,
    pub focus_id: u64,
    pub nodes: Vec<MobileNodeSnapshot>,
}

impl MobileTreeSnapshot {
    /// Convert an [`accesskit::TreeUpdate`] into a flat [`MobileTreeSnapshot`].
    pub fn from_tree_update(update: &TreeUpdate) -> Self {
        let root_id = update
            .tree
            .as_ref()
            .map(|t| t.root.0)
            .unwrap_or(update.focus.0);
        let nodes = update
            .nodes
            .iter()
            .map(|(id, node)| MobileNodeSnapshot {
                id: id.0,
                role: node.role(),
                label: node.label().map(str::to_string),
                description: node.description().map(str::to_string),
                value: node.value().map(str::to_string),
                bounds: node.bounds(),
                disabled: node.is_disabled(),
                live: node.live(),
                clickable: node.supports_action(Action::Click),
                focusable: node.supports_action(Action::Focus),
                children: node.children().iter().map(|c| c.0).collect(),
            })
            .collect();
        Self {
            root_id,
            focus_id: update.focus.0,
            nodes,
        }
    }

    /// Spatial hit-test for iOS VoiceOver / Android TalkBack Explore-by-Touch.
    ///
    /// Returns the deepest matching non-root node whose bounds contain `(x, y)`.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<NodeId> {
        let mut best: Option<(u64, f64)> = None;
        for node in &self.nodes {
            if node.id == self.root_id {
                continue;
            }
            let Some(b) = node.bounds else {
                continue;
            };
            if x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1 {
                let area = (b.x1 - b.x0).max(0.0) * (b.y1 - b.y0).max(0.0);
                if best.is_none_or(|(_, prev_area)| area <= prev_area) {
                    best = Some((node.id, area));
                }
            }
        }
        best.map(|(id, _)| NodeId(id))
    }
}

/// Platform-agnostic trait implemented by iOS (`op-engine-ffi`) and Android
/// (`op-engine-jni`) accessibility host bridges.
pub trait MobileA11yBridge {
    /// Apply a new AccessKit [`TreeUpdate`] to the host platform bridge.
    fn apply_tree_update(&mut self, update: &TreeUpdate) -> A11yResult<()>;

    /// Post a live-region announcement (`UIAccessibilityAnnouncementNotification`
    /// on iOS, `TYPE_ANNOUNCEMENT` on Android).
    fn announce(&mut self, announcement: &LiveAnnouncement) -> A11yResult<()>;

    /// Latest materialized snapshot for FFI/JNI queries.
    fn snapshot(&self) -> Option<&MobileTreeSnapshot>;
}

/// iOS `UIAccessibilityContainer` / `accesskit_ios` bridge seam.
#[derive(Debug, Default)]
pub struct IosUIAccessibilitySeam {
    snapshot: Option<MobileTreeSnapshot>,
    announcements: Vec<LiveAnnouncement>,
}

impl IosUIAccessibilitySeam {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_announcements(&mut self) -> Vec<LiveAnnouncement> {
        std::mem::take(&mut self.announcements)
    }
}

impl MobileA11yBridge for IosUIAccessibilitySeam {
    fn apply_tree_update(&mut self, update: &TreeUpdate) -> A11yResult<()> {
        self.snapshot = Some(MobileTreeSnapshot::from_tree_update(update));
        Ok(())
    }

    fn announce(&mut self, announcement: &LiveAnnouncement) -> A11yResult<()> {
        self.announcements.push(announcement.clone());
        Ok(())
    }

    fn snapshot(&self) -> Option<&MobileTreeSnapshot> {
        self.snapshot.as_ref()
    }
}

/// Android `accesskit_android` / `AccessibilityNodeProvider` bridge seam.
#[derive(Debug, Default)]
pub struct AndroidNodeProviderSeam {
    snapshot: Option<MobileTreeSnapshot>,
    announcements: Vec<LiveAnnouncement>,
}

impl AndroidNodeProviderSeam {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_announcements(&mut self) -> Vec<LiveAnnouncement> {
        std::mem::take(&mut self.announcements)
    }
}

impl MobileA11yBridge for AndroidNodeProviderSeam {
    fn apply_tree_update(&mut self, update: &TreeUpdate) -> A11yResult<()> {
        self.snapshot = Some(MobileTreeSnapshot::from_tree_update(update));
        Ok(())
    }

    fn announce(&mut self, announcement: &LiveAnnouncement) -> A11yResult<()> {
        self.announcements.push(announcement.clone());
        Ok(())
    }

    fn snapshot(&self) -> Option<&MobileTreeSnapshot> {
        self.snapshot.as_ref()
    }
}
