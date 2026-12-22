//! `.op` DSL runtime tree projection into `accesskit::TreeUpdate`.
//!
//! Projects `.op` `semantics` metadata and interactive nodes (`onTap`,
//! `text_input`, `text_area`, `number_input`, `checkbox`, `switch`, `slider`,
//! `select`, `radio_group`, `tabs`, `progress`, `route`, `onScroll`, `text`,
//! `image`) from [`jian_core::Runtime`] into a deterministic AccessKit tree.

use std::collections::HashMap;

use accesskit::{
    Action, Live, Node, NodeId, Rect as AkRect, Role, Toggled, Tree, TreeId, TreeUpdate,
};
use jian_core::document::tree::node_schema_id;
use jian_core::document::NodeKey;
use jian_core::geometry::Rect;
use jian_core::widget_state::WidgetState;
use jian_core::Runtime;
use jian_ops_schema::events::EventHandlers;
use jian_ops_schema::navigation::NavigationRoute;
use jian_ops_schema::node::{PenNode, TextContent};
use jian_ops_schema::semantics::{LiveRegion, SemanticRole, SemanticsMeta};

use crate::live::LiveAnnounceQueue;
use crate::preferences::A11yPreferences;

/// Reserved root window node id.
pub const ROOT_NODE_ID: NodeId = NodeId(1);
/// Reserved polite live-region node id.
pub const LIVE_POLITE_NODE_ID: NodeId = NodeId(2);
/// Reserved assertive live-region node id.
pub const LIVE_ASSERTIVE_NODE_ID: NodeId = NodeId(3);

const RESERVED_ID_FLOOR: u64 = 16;

/// Deterministically hash a `.op` schema node id into an [`accesskit::NodeId`],
/// avoiding reserved IDs `0..16`.
pub fn stable_node_id(schema_id: &str) -> NodeId {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in schema_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if hash < RESERVED_ID_FLOOR {
        hash = hash.wrapping_add(RESERVED_ID_FLOOR);
    }
    NodeId(hash)
}

/// Result of projecting a [`Runtime`] into AccessKit with reverse ID mapping.
#[derive(Clone, Debug)]
pub struct ProjectedTree {
    pub update: TreeUpdate,
    /// Maps AccessKit [`NodeId`] back to the originating `.op` schema node id.
    pub id_map: HashMap<NodeId, String>,
    pub node_count: usize,
}

/// Project a [`jian_core::Runtime`] document tree and viewport into an
/// [`accesskit::TreeUpdate`].
pub fn project_runtime_tree(runtime: &Runtime, viewport: Rect) -> TreeUpdate {
    project_runtime_tree_with_context(runtime, viewport, &A11yPreferences::default(), None).update
}

/// Project a [`jian_core::Runtime`] with explicit [`A11yPreferences`] and
/// optional [`LiveAnnounceQueue`], returning both the [`TreeUpdate`] and the
/// reverse `NodeId -> schema_id` lookup table for action routing.
pub fn project_runtime_tree_with_context(
    runtime: &Runtime,
    viewport: Rect,
    prefs: &A11yPreferences,
    live_queue: Option<&LiveAnnounceQueue>,
) -> ProjectedTree {
    let mut nodes: Vec<(NodeId, Node)> = Vec::new();
    let mut id_map: HashMap<NodeId, String> = HashMap::new();
    let mut root_children: Vec<NodeId> = Vec::new();

    let mut root = Node::new(Role::Window);
    root.set_bounds(to_ak_rect(viewport));

    let focused_schema_id = runtime.focused_widget_id();
    let mut resolved_focus = ROOT_NODE_ID;

    if let Some(doc) = runtime.document.as_ref() {
        if let Some(app) = doc.schema.app.as_ref() {
            if !app.name.trim().is_empty() {
                root.set_label(app.name.as_str());
            }
        } else if let Some(name) = doc.schema.name.as_deref() {
            if !name.trim().is_empty() {
                root.set_label(name);
            }
        }

        let mut ctx = ProjectionCtx {
            runtime,
            prefs,
            focused_schema_id: focused_schema_id.as_deref(),
            resolved_focus: &mut resolved_focus,
            nodes: &mut nodes,
            id_map: &mut id_map,
        };

        for &root_key in &doc.tree.roots {
            if let Some(child_id) = ctx.project_subtree(root_key) {
                root_children.push(child_id);
            }
        }
    }

    if let Some(queue) = live_queue {
        queue.attach_live_region_nodes(&mut root_children, &mut nodes);
    }

    root.set_children(root_children);
    nodes.insert(0, (ROOT_NODE_ID, root));

    let mut tree = Tree::new(ROOT_NODE_ID);
    tree.toolkit_name = Some("Jian".to_string());
    tree.toolkit_version = Some(env!("CARGO_PKG_VERSION").to_string());

    let node_count = nodes.len();
    ProjectedTree {
        update: TreeUpdate {
            nodes,
            tree: Some(tree),
            tree_id: TreeId::ROOT,
            focus: resolved_focus,
        },
        id_map,
        node_count,
    }
}

struct ProjectionCtx<'a> {
    runtime: &'a Runtime,
    prefs: &'a A11yPreferences,
    focused_schema_id: Option<&'a str>,
    resolved_focus: &'a mut NodeId,
    nodes: &'a mut Vec<(NodeId, Node)>,
    id_map: &'a mut HashMap<NodeId, String>,
}

impl ProjectionCtx<'_> {
    fn project_subtree(&mut self, key: NodeKey) -> Option<NodeId> {
        let doc = self.runtime.document.as_ref()?;
        let data = doc.tree.nodes.get(key)?;
        if !is_node_visible(&data.schema) {
            return None;
        }

        let mut projected_children = Vec::new();
        for &child_key in &data.children {
            if let Some(child_id) = self.project_subtree(child_key) {
                projected_children.push(child_id);
            }
        }

        let schema_id = node_schema_id(&data.schema);
        let semantics = node_semantics(&data.schema);
        let events = node_events(&data.schema);
        let route = node_route(&data.schema);
        let interactive = is_intrinsically_interactive(&data.schema, events, route);
        let meaningful = semantics.is_some() || interactive || is_content_leaf(&data.schema);

        // Flatten purely structural containers that carry no semantics,
        // interaction, or multiple projected children.
        if !meaningful {
            if projected_children.is_empty() {
                return None;
            }
            if projected_children.len() == 1 {
                return projected_children.into_iter().next();
            }
        }

        let ak_id = stable_node_id(schema_id);
        let role = resolve_role(&data.schema, semantics, events, route);
        let mut ak_node = Node::new(role);

        if let Some(bounds) = self.runtime.layout.node_rect(key) {
            ak_node.set_bounds(to_ak_rect(bounds));
        }

        apply_node_label_and_value(
            self.runtime,
            &data.schema,
            schema_id,
            semantics,
            &mut ak_node,
        );
        apply_semantics_meta(self.runtime, semantics, &mut ak_node);
        apply_interaction_actions(&data.schema, semantics, events, route, &mut ak_node);

        if self.prefs.prefers_high_contrast && ak_node.role() == Role::Button {
            // Preserve focusability on high-contrast actionable controls.
            ak_node.add_action(Action::Focus);
        }

        if !projected_children.is_empty() {
            ak_node.set_children(projected_children);
        }

        if self.focused_schema_id == Some(schema_id) {
            *self.resolved_focus = ak_id;
        }

        self.id_map.insert(ak_id, schema_id.to_string());
        self.nodes.push((ak_id, ak_node));
        Some(ak_id)
    }
}

fn to_ak_rect(r: Rect) -> AkRect {
    AkRect {
        x0: f64::from(r.min_x()),
        y0: f64::from(r.min_y()),
        x1: f64::from(r.max_x()),
        y1: f64::from(r.max_y()),
    }
}

fn is_node_visible(node: &PenNode) -> bool {
    match node {
        PenNode::Frame(n) => n.base.visible.unwrap_or(true),
        PenNode::Group(n) => n.base.visible.unwrap_or(true),
        PenNode::Rectangle(n) => n.base.visible.unwrap_or(true),
        PenNode::Ellipse(n) => n.base.visible.unwrap_or(true),
        PenNode::Line(n) => n.base.visible.unwrap_or(true),
        PenNode::Polygon(n) => n.base.visible.unwrap_or(true),
        PenNode::Path(n) => n.base.visible.unwrap_or(true),
        PenNode::Text(n) => n.base.visible.unwrap_or(true),
        PenNode::TextInput(n) => n.base.visible.unwrap_or(true),
        PenNode::Image(n) => n.base.visible.unwrap_or(true),
        PenNode::IconFont(n) => n.base.visible.unwrap_or(true),
        PenNode::TextArea(n) => n.base.visible.unwrap_or(true),
        PenNode::Select(n) => n.base.visible.unwrap_or(true),
        PenNode::Switch(n) => n.base.visible.unwrap_or(true),
        PenNode::Checkbox(n) => n.base.visible.unwrap_or(true),
        PenNode::Slider(n) => n.base.visible.unwrap_or(true),
        PenNode::RadioGroup(n) => n.base.visible.unwrap_or(true),
        PenNode::NumberInput(n) => n.base.visible.unwrap_or(true),
        PenNode::Progress(n) => n.base.visible.unwrap_or(true),
        PenNode::Tabs(n) => n.base.visible.unwrap_or(true),
        PenNode::Ref(n) => n.base.visible.unwrap_or(true),
    }
}

fn node_semantics(node: &PenNode) -> Option<&SemanticsMeta> {
    node.gestures_and_semantics().1
}

fn node_events(node: &PenNode) -> Option<&EventHandlers> {
    match node {
        PenNode::Frame(n) => n.events.as_deref(),
        PenNode::Group(n) => n.events.as_deref(),
        PenNode::Rectangle(n) => n.events.as_deref(),
        PenNode::Ellipse(n) => n.events.as_deref(),
        PenNode::Line(n) => n.events.as_deref(),
        PenNode::Polygon(n) => n.events.as_deref(),
        PenNode::Path(n) => n.events.as_deref(),
        PenNode::Text(n) => n.events.as_deref(),
        PenNode::TextInput(n) => n.events.as_deref(),
        PenNode::Image(n) => n.events.as_deref(),
        PenNode::IconFont(n) => n.events.as_deref(),
        PenNode::TextArea(n) => n.events.as_deref(),
        PenNode::Select(n) => n.events.as_deref(),
        PenNode::Switch(n) => n.events.as_deref(),
        PenNode::Checkbox(n) => n.events.as_deref(),
        PenNode::Slider(n) => n.events.as_deref(),
        PenNode::RadioGroup(n) => n.events.as_deref(),
        PenNode::NumberInput(n) => n.events.as_deref(),
        PenNode::Progress(n) => n.events.as_deref(),
        PenNode::Tabs(n) => n.events.as_deref(),
        PenNode::Ref(n) => n.events.as_deref(),
    }
}

fn node_route(node: &PenNode) -> Option<&NavigationRoute> {
    match node {
        PenNode::Frame(n) => n.route.as_ref(),
        PenNode::Group(n) => n.route.as_ref(),
        PenNode::Rectangle(n) => n.route.as_ref(),
        PenNode::Ellipse(n) => n.route.as_ref(),
        PenNode::Line(n) => n.route.as_ref(),
        PenNode::Polygon(n) => n.route.as_ref(),
        PenNode::Path(n) => n.route.as_ref(),
        PenNode::Text(n) => n.route.as_ref(),
        PenNode::Image(n) => n.route.as_ref(),
        PenNode::IconFont(n) => n.route.as_ref(),
        PenNode::Ref(n) => n.route.as_ref(),
        _ => None,
    }
}

fn is_content_leaf(node: &PenNode) -> bool {
    matches!(
        node,
        PenNode::Text(_) | PenNode::Image(_) | PenNode::Progress(_)
    )
}

fn is_intrinsically_interactive(
    node: &PenNode,
    events: Option<&EventHandlers>,
    route: Option<&NavigationRoute>,
) -> bool {
    if route.is_some() {
        return true;
    }
    if let Some(ev) = events {
        if ev.on_tap.is_some()
            || ev.on_double_tap.is_some()
            || ev.on_long_press.is_some()
            || ev.on_scroll.is_some()
            || ev.on_change.is_some()
            || ev.on_submit.is_some()
        {
            return true;
        }
    }
    matches!(
        node,
        PenNode::TextInput(_)
            | PenNode::TextArea(_)
            | PenNode::NumberInput(_)
            | PenNode::Checkbox(_)
            | PenNode::Switch(_)
            | PenNode::Slider(_)
            | PenNode::Select(_)
            | PenNode::RadioGroup(_)
            | PenNode::Tabs(_)
    )
}

fn map_semantic_role(role: SemanticRole) -> Role {
    match role {
        SemanticRole::Button => Role::Button,
        SemanticRole::Link => Role::Link,
        SemanticRole::Image => Role::Image,
        SemanticRole::Text => Role::Label,
        SemanticRole::Heading => Role::Heading,
        SemanticRole::Input => Role::TextInput,
        SemanticRole::List => Role::List,
        SemanticRole::ListItem => Role::ListItem,
        SemanticRole::Header => Role::Header,
        SemanticRole::Nav => Role::Navigation,
        SemanticRole::Main => Role::Main,
        SemanticRole::Dialog => Role::Dialog,
        SemanticRole::Alert => Role::Alert,
    }
}

fn resolve_role(
    node: &PenNode,
    semantics: Option<&SemanticsMeta>,
    events: Option<&EventHandlers>,
    route: Option<&NavigationRoute>,
) -> Role {
    if let Some(role) = semantics.and_then(|s| s.role) {
        return map_semantic_role(role);
    }
    match node {
        PenNode::TextInput(_) => Role::TextInput,
        PenNode::TextArea(_) => Role::MultilineTextInput,
        PenNode::NumberInput(_) => Role::NumberInput,
        PenNode::Checkbox(_) => Role::CheckBox,
        PenNode::Switch(_) => Role::Switch,
        PenNode::Slider(_) => Role::Slider,
        PenNode::Select(_) => Role::ComboBox,
        PenNode::RadioGroup(_) => Role::RadioGroup,
        PenNode::Tabs(_) => Role::TabList,
        PenNode::Progress(_) => Role::ProgressIndicator,
        PenNode::Image(_) => Role::Image,
        PenNode::Text(_) => {
            if route.is_some() {
                Role::Link
            } else if has_tap_handler(events) {
                Role::Button
            } else {
                Role::Label
            }
        }
        _ => {
            if route.is_some() {
                Role::Link
            } else if has_tap_handler(events) {
                Role::Button
            } else if events.and_then(|e| e.on_scroll.as_ref()).is_some() {
                Role::ScrollView
            } else {
                Role::GenericContainer
            }
        }
    }
}

fn has_tap_handler(events: Option<&EventHandlers>) -> bool {
    events.is_some_and(|e| {
        e.on_tap.is_some() || e.on_double_tap.is_some() || e.on_long_press.is_some()
    })
}

fn apply_node_label_and_value(
    runtime: &Runtime,
    node: &PenNode,
    schema_id: &str,
    semantics: Option<&SemanticsMeta>,
    ak_node: &mut Node,
) {
    if let Some(label) = semantics.and_then(|s| s.label.as_deref()) {
        ak_node.set_label(label);
    } else if let PenNode::Text(text) = node {
        let content = flatten_text_content(&text.content);
        if !content.is_empty() {
            ak_node.set_label(content);
        }
    } else if let PenNode::TextInput(inp) = node {
        if let Some(ph) = inp.placeholder.as_deref() {
            ak_node.set_placeholder(ph);
        }
    } else if let PenNode::TextArea(ta) = node {
        if let Some(ph) = ta.placeholder.as_deref() {
            ak_node.set_placeholder(ph);
        }
    } else if let PenNode::Checkbox(cb) = node {
        if let Some(label) = cb.label.as_deref() {
            ak_node.set_label(label);
        }
    } else if let PenNode::Switch(sw) = node {
        if let Some(name) = sw.base.name.as_deref() {
            ak_node.set_label(name);
        }
    }

    if let Some(state) = runtime.widget_states.get(schema_id) {
        match state {
            WidgetState::TextInput(ti) => {
                ak_node.set_value(ti.text());
            }
            WidgetState::Toggle { on } => {
                ak_node.set_toggled(if *on { Toggled::True } else { Toggled::False });
            }
            WidgetState::Slider { value, .. } => {
                ak_node.set_numeric_value(*value);
            }
            WidgetState::Select { value, .. } => {
                if let Some(v) = value.as_deref() {
                    ak_node.set_value(v);
                }
            }
            WidgetState::Radio { value, .. } => {
                if let Some(v) = value.as_deref() {
                    ak_node.set_value(v);
                }
            }
            WidgetState::Tabs { active, .. } => {
                if let Some(v) = active.as_deref() {
                    ak_node.set_value(v);
                }
            }
        }
    }
}

fn flatten_text_content(content: &TextContent) -> String {
    match content {
        TextContent::Plain(s) => s.clone(),
        TextContent::Styled(segs) => segs.iter().map(|s| s.text.as_str()).collect(),
    }
}

fn apply_semantics_meta(runtime: &Runtime, semantics: Option<&SemanticsMeta>, ak_node: &mut Node) {
    let Some(sem) = semantics else {
        return;
    };
    if let Some(hint) = sem.hint.as_deref() {
        ak_node.set_description(hint);
    }
    if let Some(live) = sem.live_region {
        let ak_live = match live {
            LiveRegion::Off => Live::Off,
            LiveRegion::Polite => Live::Polite,
            LiveRegion::Assertive => Live::Assertive,
        };
        ak_node.set_live(ak_live);
    }
    if let Some(disabled_expr) = sem.disabled.as_ref() {
        let is_disabled = eval_disabled_expr(runtime, disabled_expr);
        if is_disabled {
            ak_node.set_disabled();
        }
    }
}

fn eval_disabled_expr(runtime: &Runtime, expr: &jian_ops_schema::expression::Expression) -> bool {
    let trimmed = expr.as_str().trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return false;
    }
    if let Ok(compiled) = jian_core::expression::Expression::compile(trimmed) {
        let (val, _) = compiled.eval(&runtime.state, None, None);
        return val.as_bool().unwrap_or(false);
    }
    false
}

fn apply_interaction_actions(
    node: &PenNode,
    semantics: Option<&SemanticsMeta>,
    events: Option<&EventHandlers>,
    route: Option<&NavigationRoute>,
    ak_node: &mut Node,
) {
    if route.is_some() || has_tap_handler(events) {
        ak_node.add_action(Action::Click);
        ak_node.add_action(Action::Focus);
    }
    if events.and_then(|e| e.on_scroll.as_ref()).is_some() {
        ak_node.add_action(Action::ScrollUp);
        ak_node.add_action(Action::ScrollDown);
        ak_node.add_action(Action::ScrollLeft);
        ak_node.add_action(Action::ScrollRight);
        ak_node.add_action(Action::ScrollIntoView);
    }
    match node {
        PenNode::TextInput(_) | PenNode::TextArea(_) => {
            ak_node.add_action(Action::Focus);
            ak_node.add_action(Action::SetValue);
            ak_node.add_action(Action::SetTextSelection);
        }
        PenNode::NumberInput(_) => {
            ak_node.add_action(Action::Focus);
            ak_node.add_action(Action::SetValue);
            ak_node.add_action(Action::Increment);
            ak_node.add_action(Action::Decrement);
        }
        PenNode::Checkbox(_) | PenNode::Switch(_) => {
            ak_node.add_action(Action::Click);
            ak_node.add_action(Action::Focus);
        }
        PenNode::Slider(_) => {
            ak_node.add_action(Action::Focus);
            ak_node.add_action(Action::Increment);
            ak_node.add_action(Action::Decrement);
            ak_node.add_action(Action::SetValue);
        }
        PenNode::Select(_) => {
            ak_node.add_action(Action::Click);
            ak_node.add_action(Action::Focus);
            ak_node.add_action(Action::Expand);
        }
        PenNode::RadioGroup(_) | PenNode::Tabs(_) => {
            ak_node.add_action(Action::Focus);
        }
        _ => {}
    }
    if semantics
        .and_then(|s| s.actions.as_ref())
        .is_some_and(|acts| !acts.is_empty())
    {
        ak_node.add_action(Action::Click);
    }
}
