//! Spatial ARIA DOM mirror (`SpatialAriaMirror`) incremental diff engine for
//! desktop and mobile Web browsers.
//!
//! Unlike `.sr-only` 1px clipped mirrors (which break mobile VoiceOver /
//! TalkBack Explore-by-Touch), [`SpatialAriaMirror`] positions transparent ARIA
//! nodes (`opacity: 0; pointer-events: none`) at each element's real screen
//! bounds over the `<canvas>` and updates the DOM via minimal per-`NodeId`
//! incremental patches—never `set_inner_html("")`—eliminating focus churn.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::text_input::InputRect;

/// ARIA live-region politeness level.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum AriaLive {
    #[default]
    Off,
    Polite,
    Assertive,
}

impl AriaLive {
    pub const fn as_attr(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }
}

/// Standard ARIA role tokens emitted by [`SpatialAriaMirror`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum AriaRole {
    Application,
    Banner,
    Tree,
    TreeItem,
    Img,
    Toolbar,
    Dialog,
    ListBox,
    Menu,
    MenuItem,
    Button,
    TextBox,
    Slider,
    Group,
    Region,
}

impl AriaRole {
    /// Convert to a valid WAI-ARIA `role="..."` attribute value.
    pub const fn as_aria_token(self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::Banner => "banner",
            Self::Tree => "tree",
            Self::TreeItem => "treeitem",
            Self::Img => "img",
            Self::Toolbar => "toolbar",
            Self::Dialog => "dialog",
            Self::ListBox => "listbox",
            Self::Menu => "menu",
            Self::MenuItem => "menuitem",
            Self::Button => "button",
            Self::TextBox => "textbox",
            Self::Slider => "slider",
            Self::Group => "group",
            Self::Region => "region",
        }
    }
}

/// One spatial accessibility node mirrored above the `<canvas>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialAriaNode {
    pub id: u64,
    pub parent_id: Option<u64>,
    pub role: AriaRole,
    pub label: String,
    pub value: Option<String>,
    pub bounds: InputRect,
    pub focusable: bool,
    pub hidden: bool,
    pub live: AriaLive,
}

impl SpatialAriaNode {
    /// Generate the inline CSS positioning style that overlays this element on
    /// its exact screen bounds while letting normal pointer input pass through
    /// to the `<canvas>`.
    pub fn spatial_overlay_style(&self) -> String {
        format!(
            "position:absolute;left:{:.2}px;top:{:.2}px;width:{:.2}px;height:{:.2}px;\
             opacity:0;pointer-events:none;margin:0;padding:0;border:0;box-sizing:border-box;",
            self.bounds.x,
            self.bounds.y,
            self.bounds.width.max(1.0),
            self.bounds.height.max(1.0),
        )
    }

    fn attributes_equal(&self, other: &Self) -> bool {
        self.role == other.role
            && self.label == other.label
            && self.value == other.value
            && self.focusable == other.focusable
            && self.hidden == other.hidden
            && self.live == other.live
    }

    fn bounds_equal(&self, other: &Self) -> bool {
        (self.bounds.x - other.bounds.x).abs() < 0.01
            && (self.bounds.y - other.bounds.y).abs() < 0.01
            && (self.bounds.width - other.bounds.width).abs() < 0.01
            && (self.bounds.height - other.bounds.height).abs() < 0.01
    }
}

/// Incremental DOM mutation emitted by [`SpatialAriaMirror`].
#[derive(Clone, Debug, PartialEq)]
pub enum SpatialAriaPatch {
    /// Create and mount a new spatial overlay element.
    Insert { node: SpatialAriaNode },
    /// Move or resize an existing overlay element without recreating its DOM
    /// node (preserving screen-reader focus).
    UpdateBounds { id: u64, bounds: InputRect },
    /// Update semantic attributes on an existing overlay element.
    UpdateAttributes {
        id: u64,
        role: AriaRole,
        label: String,
        value: Option<String>,
        focusable: bool,
        hidden: bool,
        live: AriaLive,
    },
    /// Reparent an existing overlay element under `new_parent_id`.
    Reparent { id: u64, new_parent_id: Option<u64> },
    /// Remove a deleted node from the DOM mirror.
    Remove { id: u64 },
    /// Update active accessibility focus only when focus actually changed.
    SetFocus { id: Option<u64> },
    /// Emit a live-region announcement (`aria-live="polite"` or `"assertive"`).
    Announce {
        politeness: AriaLive,
        message: String,
    },
}

/// Incremental spatial ARIA mirror state and diff engine.
///
/// Tracks the live node map by stable `id`, emitting only minimal DOM patches
/// per update so untouched nodes (especially the currently focused element) are
/// never torn down or recreated.
#[derive(Clone, Debug, Default)]
pub struct SpatialAriaMirror {
    nodes: BTreeMap<u64, SpatialAriaNode>,
    focus: Option<u64>,
}

impl SpatialAriaMirror {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of currently mirrored spatial ARIA nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Current focused node id.
    pub fn focus(&self) -> Option<u64> {
        self.focus
    }

    /// Look up a mirrored node by id.
    pub fn get(&self, id: u64) -> Option<&SpatialAriaNode> {
        self.nodes.get(&id)
    }

    /// Compute minimal incremental DOM patches transitioning from the previous
    /// tree state to `next_nodes` and `next_focus`, then commit the new state.
    pub fn diff_and_apply(
        &mut self,
        next_nodes: &[SpatialAriaNode],
        next_focus: Option<u64>,
    ) -> Vec<SpatialAriaPatch> {
        let mut patches = Vec::new();
        let next_ids: HashSet<u64> = next_nodes.iter().map(|n| n.id).collect();

        // 1. Remove nodes absent from `next_nodes` (deterministic ascending id).
        let removed_ids: Vec<u64> = self
            .nodes
            .keys()
            .copied()
            .filter(|id| !next_ids.contains(id))
            .collect();
        for id in removed_ids {
            self.nodes.remove(&id);
            patches.push(SpatialAriaPatch::Remove { id });
        }

        // 2. Insert new nodes or diff existing ones in place.
        for next in next_nodes {
            match self.nodes.get(&next.id) {
                None => {
                    patches.push(SpatialAriaPatch::Insert { node: next.clone() });
                    self.nodes.insert(next.id, next.clone());
                }
                Some(prev) => {
                    if prev.parent_id != next.parent_id {
                        patches.push(SpatialAriaPatch::Reparent {
                            id: next.id,
                            new_parent_id: next.parent_id,
                        });
                    }
                    if !prev.attributes_equal(next) {
                        patches.push(SpatialAriaPatch::UpdateAttributes {
                            id: next.id,
                            role: next.role,
                            label: next.label.clone(),
                            value: next.value.clone(),
                            focusable: next.focusable,
                            hidden: next.hidden,
                            live: next.live,
                        });
                    }
                    if !prev.bounds_equal(next) {
                        patches.push(SpatialAriaPatch::UpdateBounds {
                            id: next.id,
                            bounds: next.bounds,
                        });
                    }
                    self.nodes.insert(next.id, next.clone());
                }
            }
        }

        // 3. Emit focus update only when focus actually changed.
        let effective_focus = next_focus.filter(|id| self.nodes.contains_key(id));
        if effective_focus != self.focus {
            self.focus = effective_focus;
            patches.push(SpatialAriaPatch::SetFocus {
                id: effective_focus,
            });
        }

        patches
    }

    /// Build a live-region announcement patch (`Polite` or `Assertive`).
    pub fn announce(politeness: AriaLive, message: impl Into<String>) -> Option<SpatialAriaPatch> {
        let message = message.into();
        if politeness == AriaLive::Off || message.is_empty() {
            return None;
        }
        Some(SpatialAriaPatch::Announce {
            politeness,
            message,
        })
    }

    /// Hit-test a screen point `(x, y)` against mirrored spatial nodes (used
    /// for Explore-by-Touch verification and automated tests), returning the
    /// deepest (smallest-area) visible node containing the point.
    pub fn hit_test_spatial(&self, x: f32, y: f32) -> Option<u64> {
        self.nodes
            .values()
            .filter(|n| !n.hidden)
            .filter(|n| {
                x >= n.bounds.x
                    && x <= n.bounds.x + n.bounds.width
                    && y >= n.bounds.y
                    && y <= n.bounds.y + n.bounds.height
            })
            .min_by(|a, b| {
                let area_a = a.bounds.width * a.bounds.height;
                let area_b = b.bounds.width * b.bounds.height;
                area_a.total_cmp(&area_b)
            })
            .map(|n| n.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_node(
        id: u64,
        role: AriaRole,
        label: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) -> SpatialAriaNode {
        SpatialAriaNode {
            id,
            parent_id: None,
            role,
            label: label.to_owned(),
            value: None,
            bounds: InputRect {
                x,
                y,
                width: w,
                height: h,
            },
            focusable: true,
            hidden: false,
            live: AriaLive::Off,
        }
    }

    #[test]
    fn incremental_diff_never_recreates_unchanged_focused_node() {
        let mut mirror = SpatialAriaMirror::new();
        let toolbar = mk_node(1, AriaRole::Toolbar, "Toolbar", 0.0, 0.0, 800.0, 48.0);
        let btn = mk_node(2, AriaRole::Button, "Rectangle", 12.0, 6.0, 44.0, 44.0);

        let p1 = mirror.diff_and_apply(&[toolbar.clone(), btn.clone()], Some(2));
        assert_eq!(p1.len(), 3); // 2 inserts + 1 SetFocus
        assert_eq!(mirror.focus(), Some(2));

        // Identical frame produces zero patches (zero DOM churn).
        let p2 = mirror.diff_and_apply(&[toolbar.clone(), btn.clone()], Some(2));
        assert!(p2.is_empty());

        // Moving the button emits only UpdateBounds — no Remove/Insert/SetFocus.
        let mut moved_btn = btn.clone();
        moved_btn.bounds.x = 24.0;
        let p3 = mirror.diff_and_apply(&[toolbar.clone(), moved_btn.clone()], Some(2));
        assert_eq!(
            p3,
            vec![SpatialAriaPatch::UpdateBounds {
                id: 2,
                bounds: moved_btn.bounds,
            }]
        );

        // Changing label emits only UpdateAttributes.
        let mut renamed_btn = moved_btn.clone();
        renamed_btn.label = "Frame".to_owned();
        let p4 = mirror.diff_and_apply(&[toolbar.clone(), renamed_btn.clone()], Some(2));
        assert!(matches!(
            p4.as_slice(),
            [SpatialAriaPatch::UpdateAttributes { id: 2, label, .. }] if label == "Frame"
        ));

        // Removing the focused node clears focus cleanly.
        let p5 = mirror.diff_and_apply(&[toolbar], Some(2));
        assert_eq!(
            p5,
            vec![
                SpatialAriaPatch::Remove { id: 2 },
                SpatialAriaPatch::SetFocus { id: None },
            ]
        );
    }

    #[test]
    fn spatial_overlay_style_and_explore_by_touch_hit_test() {
        let mut mirror = SpatialAriaMirror::new();
        let canvas = mk_node(10, AriaRole::Img, "Canvas", 0.0, 48.0, 1000.0, 700.0);
        let button = mk_node(11, AriaRole::Button, "Export", 900.0, 60.0, 80.0, 44.0);
        let _ = mirror.diff_and_apply(&[canvas, button.clone()], None);

        let style = button.spatial_overlay_style();
        assert!(style.contains("position:absolute;"));
        assert!(style.contains("opacity:0;"));
        assert!(style.contains("pointer-events:none;"));
        assert!(!style.contains("display:none"));

        // Touch inside button hits button (smaller area) rather than canvas.
        assert_eq!(mirror.hit_test_spatial(920.0, 80.0), Some(11));
        assert_eq!(mirror.hit_test_spatial(200.0, 200.0), Some(10));
    }

    #[test]
    fn live_region_announcement_filters_off_and_empty() {
        assert_eq!(SpatialAriaMirror::announce(AriaLive::Off, "hi"), None);
        assert_eq!(SpatialAriaMirror::announce(AriaLive::Polite, ""), None);
        assert_eq!(
            SpatialAriaMirror::announce(AriaLive::Assertive, "Layer locked"),
            Some(SpatialAriaPatch::Announce {
                politeness: AriaLive::Assertive,
                message: "Layer locked".to_owned(),
            })
        );
    }
}
