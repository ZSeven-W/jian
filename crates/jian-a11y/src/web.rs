//! Web `SpatialAriaMirror` keyed incremental DOM diff engine (§4.7).
//!
//! Translates [`accesskit::TreeUpdate`] snapshots into minimal keyed DOM
//! mutations (`Insert`, `Update`, `Remove`, `SetFocus`, `Announce`) so web
//! hosts never clear the mirror with `set_inner_html("")` (which breaks focus
//! stability and VoiceOver/TalkBack Explore-by-Touch).

use std::collections::{BTreeMap, HashSet};

use accesskit::{Action, Live, Node, NodeId, Rect, Role, TreeUpdate};

use crate::live::{LiveAnnouncement, LivePoliteness};

/// Keyed spatial ARIA mirror node positioned over the `<canvas>` in logical
/// screen coordinates (`opacity: 0; pointer-events: none; position: absolute`).
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialAriaNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub aria_role: &'static str,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub bounds: Rect,
    pub disabled: bool,
    pub focusable: bool,
    pub live: Option<&'static str>,
    pub children: Vec<NodeId>,
}

/// Incremental keyed DOM mutation emitted by [`SpatialAriaMirror`].
#[derive(Clone, Debug, PartialEq)]
pub enum AriaDiffOp {
    Insert(SpatialAriaNode),
    Update(SpatialAriaNode),
    Remove(NodeId),
    SetFocus(NodeId),
    Announce {
        politeness: LivePoliteness,
        message: String,
    },
}

/// Incremental keyed ARIA mirror preserving DOM node identity across frames.
#[derive(Debug, Default)]
pub struct SpatialAriaMirror {
    root: Option<NodeId>,
    focus: Option<NodeId>,
    nodes: BTreeMap<NodeId, SpatialAriaNode>,
}

impl SpatialAriaMirror {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply an [`accesskit::TreeUpdate`] and return ONLY the minimal keyed
    /// DOM diff operations required to synchronize the spatial ARIA layer.
    pub fn apply_tree_update(&mut self, update: &TreeUpdate) -> Vec<AriaDiffOp> {
        let mut ops = Vec::new();
        let next_root = update
            .tree
            .as_ref()
            .map(|t| t.root)
            .or(self.root)
            .unwrap_or(update.focus);
        self.root = Some(next_root);

        let mut parent_by_child: BTreeMap<NodeId, NodeId> = BTreeMap::new();
        for (id, node) in &update.nodes {
            for &child in node.children() {
                parent_by_child.insert(child, *id);
            }
        }

        let incoming_ids: HashSet<NodeId> = update.nodes.iter().map(|(id, _)| *id).collect();

        // Remove stale nodes that disappeared from the tree.
        let removed: Vec<NodeId> = self
            .nodes
            .keys()
            .copied()
            .filter(|id| !incoming_ids.contains(id))
            .collect();
        for id in removed {
            self.nodes.remove(&id);
            ops.push(AriaDiffOp::Remove(id));
        }

        // Insert new nodes or emit targeted updates only when attributes/bounds changed.
        for (id, node) in &update.nodes {
            let parent = parent_by_child.get(id).copied();
            let projected = to_spatial_node(*id, parent, node);
            match self.nodes.get(id) {
                None => {
                    self.nodes.insert(*id, projected.clone());
                    ops.push(AriaDiffOp::Insert(projected));
                }
                Some(existing) if *existing != projected => {
                    self.nodes.insert(*id, projected.clone());
                    ops.push(AriaDiffOp::Update(projected));
                }
                Some(_) => {}
            }
        }

        if self.focus != Some(update.focus) {
            self.focus = Some(update.focus);
            ops.push(AriaDiffOp::SetFocus(update.focus));
        }

        ops
    }

    /// Emit a live-region announcement op for the web `aria-live` container.
    pub fn announce_op(announcement: &LiveAnnouncement) -> AriaDiffOp {
        AriaDiffOp::Announce {
            politeness: announcement.politeness,
            message: announcement.message.clone(),
        }
    }

    /// Spatial Explore-by-Touch hit-test returning the smallest non-root ARIA
    /// node containing logical viewport coordinates `(x, y)`.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<NodeId> {
        let mut best: Option<(NodeId, f64)> = None;
        for (id, node) in &self.nodes {
            if Some(*id) == self.root {
                continue;
            }
            let b = node.bounds;
            if x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1 {
                let area = (b.x1 - b.x0).max(0.0) * (b.y1 - b.y0).max(0.0);
                if best.is_none_or(|(_, prev)| area <= prev) {
                    best = Some((*id, area));
                }
            }
        }
        best.map(|(id, _)| id)
    }

    pub fn node(&self, id: NodeId) -> Option<&SpatialAriaNode> {
        self.nodes.get(&id)
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

fn to_spatial_node(id: NodeId, parent: Option<NodeId>, node: &Node) -> SpatialAriaNode {
    SpatialAriaNode {
        id,
        parent,
        aria_role: map_role_to_aria(node.role()),
        label: node.label().map(str::to_string),
        description: node.description().map(str::to_string),
        value: node.value().map(str::to_string),
        bounds: node.bounds().unwrap_or(Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 0.0,
        }),
        disabled: node.is_disabled(),
        focusable: node.supports_action(Action::Focus),
        live: node.live().map(|l| match l {
            Live::Off => "off",
            Live::Polite => "polite",
            Live::Assertive => "assertive",
        }),
        children: node.children().to_vec(),
    }
}

fn map_role_to_aria(role: Role) -> &'static str {
    match role {
        Role::Window | Role::Application => "application",
        Role::Button | Role::DefaultButton => "button",
        Role::Link => "link",
        Role::Image => "img",
        Role::Label | Role::Paragraph | Role::TextRun => "text",
        Role::Heading => "heading",
        Role::TextInput | Role::MultilineTextInput | Role::SearchInput => "textbox",
        Role::NumberInput => "spinbutton",
        Role::CheckBox => "checkbox",
        Role::Switch => "switch",
        Role::Slider => "slider",
        Role::ComboBox => "combobox",
        Role::RadioGroup => "radiogroup",
        Role::TabList => "tablist",
        Role::ProgressIndicator => "progressbar",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::Header => "banner",
        Role::Navigation => "navigation",
        Role::Main => "main",
        Role::Dialog => "dialog",
        Role::Alert | Role::AlertDialog => "alert",
        Role::Status => "status",
        Role::ScrollView => "region",
        _ => "group",
    }
}
