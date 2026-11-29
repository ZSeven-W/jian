//! Framework-ready [`ElementSemantics`], [`ElementRole`], and [`ElementBounds`]
//! descriptors mapping `jian-ui` / `jian-kit` elements onto `accesskit::Node`
//! (spec §4.7 & §5).

use accesskit::{Action, Live, Node, NodeId, Rect, Role, Toggled};

use crate::live::LivePoliteness;
use crate::projection::stable_node_id;

/// Logical bounding rectangle in window coordinates for an accessible element.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ElementBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ElementBounds {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn to_accesskit_rect(self) -> Rect {
        Rect {
            x0: self.x,
            y0: self.y,
            x1: self.x + self.width.max(0.0),
            y1: self.y + self.height.max(0.0),
        }
    }
}

/// High-level semantic role for `jian-ui` / `jian-kit` elements.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ElementRole {
    GenericContainer,
    Group,
    Button,
    TextInput,
    MultilineTextInput,
    CheckBox,
    Switch,
    Slider,
    ComboBox,
    Menu,
    MenuItem,
    Tab,
    TabList,
    TabPanel,
    Dialog,
    AlertDialog,
    ScrollView,
    List,
    ListItem,
    Tree,
    TreeItem,
    Label,
    Heading,
    Link,
    Image,
    Toolbar,
    Status,
    Region,
}

impl ElementRole {
    pub const fn to_accesskit_role(self) -> Role {
        match self {
            Self::GenericContainer => Role::GenericContainer,
            Self::Group => Role::Group,
            Self::Button => Role::Button,
            Self::TextInput => Role::TextInput,
            Self::MultilineTextInput => Role::MultilineTextInput,
            Self::CheckBox => Role::CheckBox,
            Self::Switch => Role::Switch,
            Self::Slider => Role::Slider,
            Self::ComboBox => Role::ComboBox,
            Self::Menu => Role::Menu,
            Self::MenuItem => Role::MenuItem,
            Self::Tab => Role::Tab,
            Self::TabList => Role::TabList,
            Self::TabPanel => Role::TabPanel,
            Self::Dialog => Role::Dialog,
            Self::AlertDialog => Role::AlertDialog,
            Self::ScrollView => Role::ScrollView,
            Self::List => Role::List,
            Self::ListItem => Role::ListItem,
            Self::Tree => Role::Tree,
            Self::TreeItem => Role::TreeItem,
            Self::Label => Role::Label,
            Self::Heading => Role::Heading,
            Self::Link => Role::Link,
            Self::Image => Role::Image,
            Self::Toolbar => Role::Toolbar,
            Self::Status => Role::Status,
            Self::Region => Role::Region,
        }
    }
}

/// Semantic metadata emitted by a `jian-ui` / `jian-kit` element during `prepaint`.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementSemantics {
    pub id: NodeId,
    pub role: ElementRole,
    pub bounds: ElementBounds,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub numeric_value: Option<f64>,
    pub min_numeric_value: Option<f64>,
    pub max_numeric_value: Option<f64>,
    pub numeric_step: Option<f64>,
    pub toggled: Option<bool>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub disabled: bool,
    pub focusable: bool,
    pub modal: bool,
    pub live: Option<LivePoliteness>,
    pub actions: Vec<Action>,
}

impl ElementSemantics {
    /// Create a semantic descriptor with a deterministic [`NodeId`] hashed from `key`.
    pub fn new(key: &str, role: ElementRole) -> Self {
        Self::with_id(stable_node_id(key), role)
    }

    /// Create a semantic descriptor with an explicit [`NodeId`].
    pub fn with_id(id: NodeId, role: ElementRole) -> Self {
        Self {
            id,
            role,
            bounds: ElementBounds::default(),
            label: None,
            description: None,
            value: None,
            numeric_value: None,
            min_numeric_value: None,
            max_numeric_value: None,
            numeric_step: None,
            toggled: None,
            selected: None,
            expanded: None,
            disabled: false,
            focusable: false,
            modal: false,
            live: None,
            actions: Vec::new(),
        }
    }

    pub fn with_bounds(mut self, bounds: ElementBounds) -> Self {
        self.bounds = bounds;
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn with_numeric_range(mut self, value: f64, min: f64, max: f64, step: f64) -> Self {
        self.numeric_value = Some(value);
        self.min_numeric_value = Some(min);
        self.max_numeric_value = Some(max);
        self.numeric_step = Some(step);
        self
    }

    pub fn with_toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    /// Mark this element as a modal focus-trap container (e.g. `Dialog`, `Sheet`).
    pub fn with_modal(mut self, modal: bool) -> Self {
        self.modal = modal;
        self
    }

    pub fn with_live(mut self, politeness: LivePoliteness) -> Self {
        self.live = Some(politeness);
        self
    }

    pub fn with_action(mut self, action: Action) -> Self {
        if !self.actions.contains(&action) {
            self.actions.push(action);
        }
        self
    }

    /// Materialize an [`accesskit::Node`] with the given child ids.
    pub fn to_accesskit_node(&self, children: Vec<NodeId>) -> Node {
        let mut node = Node::new(self.role.to_accesskit_role());
        node.set_bounds(self.bounds.to_accesskit_rect());
        if let Some(label) = &self.label {
            node.set_label(label.clone());
        }
        if let Some(desc) = &self.description {
            node.set_description(desc.clone());
        }
        if let Some(value) = &self.value {
            node.set_value(value.clone());
        }
        if let Some(v) = self.numeric_value {
            node.set_numeric_value(v);
        }
        if let Some(v) = self.min_numeric_value {
            node.set_min_numeric_value(v);
        }
        if let Some(v) = self.max_numeric_value {
            node.set_max_numeric_value(v);
        }
        if let Some(v) = self.numeric_step {
            node.set_numeric_value_step(v);
        }
        if let Some(toggled) = self.toggled {
            node.set_toggled(if toggled {
                Toggled::True
            } else {
                Toggled::False
            });
        }
        if let Some(selected) = self.selected {
            node.set_selected(selected);
        }
        if let Some(expanded) = self.expanded {
            node.set_expanded(expanded);
        }
        if self.disabled {
            node.set_disabled();
        }
        if self.modal {
            node.set_modal();
        }
        if let Some(live) = self.live {
            node.set_live(match live {
                LivePoliteness::Polite => Live::Polite,
                LivePoliteness::Assertive => Live::Assertive,
            });
        }
        if self.focusable && !self.disabled {
            node.add_action(Action::Focus);
        }
        for &action in &self.actions {
            if !self.disabled {
                node.add_action(action);
            }
        }
        if !children.is_empty() {
            node.set_children(children);
        }
        node
    }

    pub(crate) fn content_hash(&self, children: &[NodeId]) -> u64 {
        let mut h = FnvHasher::new();
        h.write_u64(self.id.0);
        h.write_u8(self.role as u8);
        h.write_u64(self.bounds.x.to_bits());
        h.write_u64(self.bounds.y.to_bits());
        h.write_u64(self.bounds.width.to_bits());
        h.write_u64(self.bounds.height.to_bits());
        h.write_opt_str(self.label.as_deref());
        h.write_opt_str(self.description.as_deref());
        h.write_opt_str(self.value.as_deref());
        h.write_opt_f64(self.numeric_value);
        h.write_opt_f64(self.min_numeric_value);
        h.write_opt_f64(self.max_numeric_value);
        h.write_opt_f64(self.numeric_step);
        h.write_opt_bool(self.toggled);
        h.write_opt_bool(self.selected);
        h.write_opt_bool(self.expanded);
        h.write_u8(u8::from(self.disabled));
        h.write_u8(u8::from(self.focusable));
        h.write_u8(u8::from(self.modal));
        h.write_u8(match self.live {
            None => 0,
            Some(LivePoliteness::Polite) => 1,
            Some(LivePoliteness::Assertive) => 2,
        });
        h.write_u64(self.actions.len() as u64);
        for &action in &self.actions {
            h.write_u8(action as u8);
        }
        h.write_u64(children.len() as u64);
        for &child in children {
            h.write_u64(child.0);
        }
        h.finish()
    }
}

pub(crate) struct FnvHasher(u64);

impl FnvHasher {
    pub(crate) const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn write_u8(&mut self, v: u8) {
        self.0 ^= u64::from(v);
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }

    pub(crate) fn write_u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.write_u8(b);
        }
    }

    pub(crate) fn write_opt_str(&mut self, s: Option<&str>) {
        match s {
            None => self.write_u8(0),
            Some(text) => {
                self.write_u8(1);
                self.write_u64(text.len() as u64);
                for &b in text.as_bytes() {
                    self.write_u8(b);
                }
            }
        }
    }

    pub(crate) fn write_opt_f64(&mut self, v: Option<f64>) {
        match v {
            None => self.write_u8(0),
            Some(num) => {
                self.write_u8(1);
                self.write_u64(num.to_bits());
            }
        }
    }

    pub(crate) fn write_opt_bool(&mut self, v: Option<bool>) {
        match v {
            None => self.write_u8(0),
            Some(false) => self.write_u8(1),
            Some(true) => self.write_u8(2),
        }
    }

    pub(crate) const fn finish(self) -> u64 {
        self.0
    }
}
