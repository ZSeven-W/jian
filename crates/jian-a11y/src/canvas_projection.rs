//! Layer-3 Canvas `SceneNode` Semantic Tree projection (spec §4.7).
//!
//! Projects visible design-canvas objects (artboards, frames, groups, shapes,
//! text, images, component instances, vector paths) into an
//! [`accesskit::TreeUpdate`] so desktop screen readers (VoiceOver / NVDA / Orca),
//! mobile Explore-by-Touch (VoiceOver / TalkBack / HarmonyOS ScreenReader), and
//! Web `SpatialAriaMirror` can navigate live vector canvas nodes cleanly.

use std::collections::{HashMap, HashSet};

use accesskit::{Action, Node, NodeId, Role, Tree, TreeUpdate};

use crate::projection::stable_node_id;
use crate::semantics::ElementBounds;

/// Reserved root [`NodeId`] for the Layer-3 projected canvas document surface.
pub const CANVAS_ROOT_NODE_ID: NodeId = NodeId(0x0000_0000_0000_0010);

/// Semantic classification of a design-canvas scene object.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CanvasNodeKind {
    Artboard,
    Frame,
    Group,
    Shape,
    Text,
    Image,
    ComponentInstance,
    Path,
}

impl CanvasNodeKind {
    /// Map canvas object kind to its semantic [`accesskit::Role`].
    pub const fn to_accesskit_role(self) -> Role {
        match self {
            Self::Artboard => Role::GraphicsDocument,
            Self::Frame => Role::Region,
            Self::Group | Self::ComponentInstance => Role::Group,
            Self::Shape | Self::Path => Role::GraphicsObject,
            Self::Text => Role::Label,
            Self::Image => Role::Image,
        }
    }

    /// Human-readable role fallback when a canvas node has an empty name.
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Artboard => "Artboard",
            Self::Frame => "Frame",
            Self::Group => "Group",
            Self::Shape => "Shape",
            Self::Text => "Text",
            Self::Image => "Image",
            Self::ComponentInstance => "Component",
            Self::Path => "Vector Path",
        }
    }
}

/// Host-agnostic descriptor for one canvas `SceneNode` fed into Layer-3
/// semantic projection.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasSemanticNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub kind: CanvasNodeKind,
    pub name: String,
    pub text_content: Option<String>,
    pub bounds: ElementBounds,
    pub visible: bool,
    pub locked: bool,
    pub selected: bool,
    pub interactive: bool,
    pub children_ids: Vec<String>,
}

impl CanvasSemanticNode {
    /// Construct a visible, unlocked canvas semantic node.
    pub fn new(
        id: impl Into<String>,
        kind: CanvasNodeKind,
        name: impl Into<String>,
        bounds: ElementBounds,
    ) -> Self {
        Self {
            id: id.into(),
            parent_id: None,
            kind,
            name: name.into(),
            text_content: None,
            bounds,
            visible: true,
            locked: false,
            selected: false,
            interactive: true,
            children_ids: Vec::new(),
        }
    }

    pub fn with_parent(mut self, parent_id: impl Into<String>) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    pub fn with_text_content(mut self, text: impl Into<String>) -> Self {
        self.text_content = Some(text.into());
        self
    }

    pub fn with_locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn with_children(mut self, children_ids: Vec<String>) -> Self {
        self.children_ids = children_ids;
        self
    }
}

/// Configuration for [`project_canvas_scene_nodes`].
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasProjectionConfig {
    pub canvas_label: String,
    pub canvas_bounds: ElementBounds,
    /// Whether locked canvas nodes remain inspectable in the semantic tree.
    pub include_locked: bool,
    /// Explicit focused canvas node id (overrides selected fallback when present).
    pub focused_node_id: Option<String>,
    /// Optional viewport bounds for culling completely off-screen nodes.
    pub viewport_bounds: Option<ElementBounds>,
}

impl Default for CanvasProjectionConfig {
    fn default() -> Self {
        Self {
            canvas_label: "Design Canvas".to_owned(),
            canvas_bounds: ElementBounds::new(0.0, 0.0, 1280.0, 800.0),
            include_locked: true,
            focused_node_id: None,
            viewport_bounds: None,
        }
    }
}

/// Projected Layer-3 canvas semantic tree and reverse lookup tables.
#[derive(Clone, Debug)]
pub struct ProjectedCanvasTree {
    pub update: TreeUpdate,
    pub root_id: NodeId,
    pub node_id_map: HashMap<NodeId, String>,
    pub schema_to_node_id: HashMap<String, NodeId>,
    pub visible_count: usize,
    pub culled_count: usize,
    pub locked_count: usize,
}

fn bounds_intersect(a: ElementBounds, b: ElementBounds) -> bool {
    let ax1 = a.x + a.width.max(0.0);
    let ay1 = a.y + a.height.max(0.0);
    let bx1 = b.x + b.width.max(0.0);
    let by1 = b.y + b.height.max(0.0);
    a.x <= bx1 && ax1 >= b.x && a.y <= by1 && ay1 >= b.y
}

fn canvas_node_id(scene_id: &str) -> NodeId {
    stable_node_id(&format!("canvas:{scene_id}"))
}

/// Project visible canvas `SceneNode`s into an [`accesskit::TreeUpdate`].
pub fn project_canvas_scene_nodes(
    nodes: &[CanvasSemanticNode],
    config: &CanvasProjectionConfig,
) -> ProjectedCanvasTree {
    let mut visible_nodes: Vec<&CanvasSemanticNode> = Vec::with_capacity(nodes.len());
    let mut culled_count = 0usize;
    let mut locked_count = 0usize;

    for node in nodes {
        if !node.visible {
            culled_count += 1;
            continue;
        }
        if node.locked && !config.include_locked {
            culled_count += 1;
            continue;
        }
        if let Some(vp) = config.viewport_bounds {
            if !bounds_intersect(node.bounds, vp) {
                culled_count += 1;
                continue;
            }
        }
        if node.locked {
            locked_count += 1;
        }
        visible_nodes.push(node);
    }

    let mut schema_to_node_id: HashMap<String, NodeId> =
        HashMap::with_capacity(visible_nodes.len());
    let mut node_id_map: HashMap<NodeId, String> = HashMap::with_capacity(visible_nodes.len());
    let mut visible_ids: HashSet<&str> = HashSet::with_capacity(visible_nodes.len());

    for node in &visible_nodes {
        let nid = canvas_node_id(&node.id);
        schema_to_node_id.insert(node.id.clone(), nid);
        node_id_map.insert(nid, node.id.clone());
        visible_ids.insert(node.id.as_str());
    }

    let mut children_by_parent: HashMap<&str, Vec<NodeId>> = HashMap::new();
    let mut root_children: Vec<NodeId> = Vec::new();
    let mut attached: HashSet<NodeId> = HashSet::new();

    // First honor explicit `children_ids` order on parent nodes.
    for node in &visible_nodes {
        if !node.children_ids.is_empty() {
            let entry = children_by_parent.entry(node.id.as_str()).or_default();
            for cid in &node.children_ids {
                if let Some(&child_nid) = schema_to_node_id.get(cid) {
                    if attached.insert(child_nid) {
                        entry.push(child_nid);
                    }
                }
            }
        }
    }

    // Then attach nodes declaring `parent_id` or promote top-level nodes under canvas root.
    for node in &visible_nodes {
        let nid = schema_to_node_id[&node.id];
        if attached.contains(&nid) {
            continue;
        }
        if let Some(pid) = node.parent_id.as_deref() {
            if visible_ids.contains(pid) {
                children_by_parent.entry(pid).or_default().push(nid);
                attached.insert(nid);
                continue;
            }
        }
        root_children.push(nid);
        attached.insert(nid);
    }

    let mut ak_nodes: Vec<(NodeId, Node)> = Vec::with_capacity(visible_nodes.len() + 1);
    let mut root_node = Node::new(Role::GraphicsDocument);
    root_node.set_label(config.canvas_label.clone());
    root_node.set_bounds(config.canvas_bounds.to_accesskit_rect());
    if !root_children.is_empty() {
        root_node.set_children(root_children);
    }
    ak_nodes.push((CANVAS_ROOT_NODE_ID, root_node));

    let mut first_selected: Option<NodeId> = None;
    for node in &visible_nodes {
        let nid = schema_to_node_id[&node.id];
        let mut ak = Node::new(node.kind.to_accesskit_role());
        let label = if node.name.trim().is_empty() {
            node.kind.default_name().to_owned()
        } else {
            node.name.clone()
        };
        ak.set_label(label);
        ak.set_bounds(node.bounds.to_accesskit_rect());

        if let Some(text) = node.text_content.as_deref() {
            ak.set_value(text.to_owned());
        }
        if node.selected {
            ak.set_selected(true);
            if first_selected.is_none() {
                first_selected = Some(nid);
            }
        }
        if node.locked {
            ak.set_description("Locked");
            ak.set_disabled();
        } else if node.interactive {
            ak.add_action(Action::Focus);
            ak.add_action(Action::Click);
        }
        if let Some(kids) = children_by_parent.get(node.id.as_str()) {
            if !kids.is_empty() {
                ak.set_children(kids.clone());
            }
        }
        ak_nodes.push((nid, ak));
    }

    let focus = config
        .focused_node_id
        .as_deref()
        .and_then(|id| schema_to_node_id.get(id).copied())
        .or(first_selected)
        .unwrap_or(CANVAS_ROOT_NODE_ID);

    let update = TreeUpdate {
        nodes: ak_nodes,
        tree: Some(Tree::new(CANVAS_ROOT_NODE_ID)),
        tree_id: accesskit::TreeId::ROOT,
        focus,
    };

    ProjectedCanvasTree {
        update,
        root_id: CANVAS_ROOT_NODE_ID,
        node_id_map,
        schema_to_node_id,
        visible_count: visible_nodes.len(),
        culled_count,
        locked_count,
    }
}

/// Spatial hit-test returning the topmost visible canvas semantic node
/// containing `(x, y)` (reverse paint order for Explore-by-Touch).
pub fn hit_test_canvas_semantic_node(
    nodes: &[CanvasSemanticNode],
    x: f64,
    y: f64,
) -> Option<&CanvasSemanticNode> {
    nodes.iter().rev().find(|n| {
        n.visible
            && x >= n.bounds.x
            && x <= n.bounds.x + n.bounds.width.max(0.0)
            && y >= n.bounds.y
            && y <= n.bounds.y + n.bounds.height.max(0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_visible_selected_and_locked_canvas_nodes_with_viewport_culling() {
        let frame = CanvasSemanticNode::new(
            "frame-hero",
            CanvasNodeKind::Frame,
            "Hero Frame",
            ElementBounds::new(20.0, 20.0, 400.0, 300.0),
        );
        let title = CanvasSemanticNode::new(
            "text-title",
            CanvasNodeKind::Text,
            "Title",
            ElementBounds::new(40.0, 40.0, 200.0, 32.0),
        )
        .with_parent("frame-hero")
        .with_text_content("OpenPencil Pure Rust")
        .with_selected(true);
        let locked_bg = CanvasSemanticNode::new(
            "img-bg",
            CanvasNodeKind::Image,
            "Background Photo",
            ElementBounds::new(20.0, 20.0, 400.0, 300.0),
        )
        .with_parent("frame-hero")
        .with_locked(true);
        let hidden = CanvasSemanticNode::new(
            "shape-hidden",
            CanvasNodeKind::Shape,
            "Hidden Mask",
            ElementBounds::new(50.0, 50.0, 80.0, 80.0),
        )
        .with_visible(false);
        let offscreen = CanvasSemanticNode::new(
            "shape-far",
            CanvasNodeKind::Shape,
            "Offscreen Card",
            ElementBounds::new(3000.0, 3000.0, 120.0, 120.0),
        );

        let all = [frame, title, locked_bg, hidden, offscreen];
        let cfg = CanvasProjectionConfig {
            viewport_bounds: Some(ElementBounds::new(0.0, 0.0, 1280.0, 800.0)),
            ..CanvasProjectionConfig::default()
        };

        let projected = project_canvas_scene_nodes(&all, &cfg);
        assert_eq!(projected.visible_count, 3);
        assert_eq!(projected.culled_count, 2);
        assert_eq!(projected.locked_count, 1);

        let title_id = projected.schema_to_node_id["text-title"];
        assert_eq!(projected.update.focus, title_id);

        let title_ak = projected
            .update
            .nodes
            .iter()
            .find(|(id, _)| *id == title_id)
            .map(|(_, n)| n)
            .expect("title node");
        assert_eq!(title_ak.role(), Role::Label);
        assert_eq!(title_ak.value(), Some("OpenPencil Pure Rust"));
        assert_eq!(title_ak.is_selected(), Some(true));
        assert!(title_ak.supports_action(Action::Click));

        let locked_id = projected.schema_to_node_id["img-bg"];
        let locked_ak = projected
            .update
            .nodes
            .iter()
            .find(|(id, _)| *id == locked_id)
            .map(|(_, n)| n)
            .expect("locked image");
        assert!(locked_ak.is_disabled());
        assert_eq!(locked_ak.description(), Some("Locked"));
        assert!(!locked_ak.supports_action(Action::Click));

        // Reverse z-order hit test skips hidden node and resolves visible layer.
        let hit = hit_test_canvas_semantic_node(&all, 60.0, 60.0).expect("hit");
        assert_eq!(hit.id, "img-bg");
    }
}
