//! A model-independent interface to developer-declared UI intents.
//! All snapshots and checks stay in the local session. No pixels, coordinates,
//! raw keys or arbitrary selectors are accepted as actions.
use super::session::Session;
use jian_ui::{test_harness::Inspection, AgentHint};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
struct Node {
    key: u64,
    public: Value,
    // Use this only to detect changes. Never send the value or its digest.
    value: Option<blake3::Hash>,
    bounds: [u32; 4],
    click: bool,
    commit: bool,
}
type Nodes = BTreeMap<&'static str, Node>;

#[derive(Default)]
pub(super) struct Surface {
    revision: u64,
    nodes: Option<Nodes>,
    previous: Option<(u64, Nodes)>,
    bindings: BTreeMap<String, AgentHint>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub revision: u64,
    pub intent: String,
    pub op: Operation,
    pub text: Option<String>,
    #[serde(default)]
    pub preview: bool,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    Click,
    Commit,
}

impl Surface {
    pub(super) fn invalidate(&mut self) {
        self.nodes = None;
        self.previous = None;
    }

    fn include(&self, id: &str, hint: Option<AgentHint>) -> bool {
        matches!(hint.or_else(||self.bindings.get(id).copied()),Some(h) if h!=AgentHint::Private)
    }

    fn collect(&self, tree: &Inspection) -> Result<Nodes, String> {
        let mut nodes = Nodes::new();
        for control in &tree.controls {
            let hint = control
                .agent
                .or_else(|| self.bindings.get(&control.id).copied());
            let (intent, description, input, status) = match hint {
                None | Some(AgentHint::Private) => continue,
                Some(AgentHint::Action(id, help)) => (id, Some(help), false, false),
                Some(AgentHint::Input(id, help)) => (id, Some(help), true, false),
                Some(AgentHint::PublicStatus(id)) => (id, None, false, true),
            };
            if !hint.is_some_and(|hint| hint.valid_for(control.role, control.embedded)) {
                return Err("invalid intent name or role".into());
            }
            if nodes.contains_key(intent) {
                return Err("duplicate agent intent".into());
            }
            let available = control.visible && !control.disabled && control.blocker.is_none();
            let click = !status && available && control.clickable;
            let commit = available && input && control.focused;
            let mut item = json!({"role":control.role});
            if let Some(desc) = description {
                item["description"] = json!(desc);
            }
            let mut actions = vec![];
            if click {
                actions.push("click");
            }
            if commit {
                actions.push("commit");
            }
            if !actions.is_empty() {
                item["actions"] = json!(actions);
            }
            if control.focused {
                item["focused"] = json!(true);
            }
            if !available {
                item["unavailable"] = json!(if control.disabled {
                    "disabled"
                } else if control.blocker.is_some() {
                    "blocked"
                } else {
                    "offscreen"
                });
            }
            if status && control.visible {
                item["value"] = json!(control.value);
            }
            let b = control.bounds;
            nodes.insert(
                intent,
                Node {
                    key: control.key,
                    public: item,
                    value: control.value.as_ref().map(|s| blake3::hash(s.as_bytes())),
                    bounds: [b.origin.x, b.origin.y, b.size.x, b.size.y].map(f32::to_bits),
                    click,
                    commit,
                },
            );
        }
        Ok(nodes)
    }

    fn observe(&mut self, nodes: Nodes, force: bool) {
        if !force && self.nodes.as_ref() == Some(&nodes) {
            return;
        }
        self.previous = self.nodes.replace(nodes).map(|n| (self.revision, n));
        self.revision += 1;
    }

    fn response(&self, since: Option<u64>) -> Value {
        let now = self.nodes.as_ref().expect("observed frame");
        let prior = if since == Some(self.revision) {
            Some(now)
        } else {
            self.previous
                .as_ref()
                .filter(|(rev, _)| Some(*rev) == since)
                .map(|(_, n)| n)
        };
        if let Some(before) = prior {
            let mut changed = BTreeMap::new();
            for (name, node) in now {
                // Geometry participates in the revision guard, but is not
                // exported. Send only externally observable changes.
                if before
                    .get(name)
                    .is_none_or(|old| old.public != node.public || old.value != node.value)
                {
                    let mut public = node.public.clone();
                    if before
                        .get(name)
                        .is_some_and(|prior| prior.value != node.value)
                    {
                        public["value_changed"] = json!(true);
                    }
                    changed.insert(*name, public);
                }
            }
            let removed = before
                .keys()
                .filter(|k| !now.contains_key(**k))
                .collect::<Vec<_>>();
            json!({"revision":self.revision,"since":since,"changed":changed,"removed":removed})
        } else {
            let full = now
                .iter()
                .map(|(k, n)| (*k, &n.public))
                .collect::<BTreeMap<_, _>>();
            json!({"revision":self.revision,"intents":full})
        }
    }
}

impl Session {
    /// Bind an existing semantic author ID, including an embedded .op control.
    /// A declaration on the component takes precedence over an external binding.
    pub fn bind_agent(&mut self, id: impl Into<String>, hint: AgentHint) {
        self.agent.bindings.insert(id.into(), hint);
        self.agent.invalidate();
    }

    /// Return the focused, scoped action surface. An expired delta cursor
    /// gets a complete snapshot, so a reconnect cannot lose changes.
    pub fn agent_context(&mut self, since: Option<u64>) -> Result<Value, String> {
        let live = self
            .cx
            .inspect_live_matching(|id, hint| self.agent.include(id, hint))
            .map_err(|_| "cannot inspect agent frame")?;
        let nodes = self.agent.collect(live.tree())?;
        self.agent.observe(nodes, false);
        Ok(self.agent.response(since))
    }

    /// Validate against a fresh frame, dispatch at most one checked action and
    /// return the semantic delta. Even a no-op consumes the revision.
    pub fn agent_act(&mut self, action: Action) -> Result<Value, String> {
        let Action {
            revision,
            intent,
            op,
            text,
            preview,
        } = action;
        if self.agent.nodes.is_none() || self.agent.revision != revision {
            return Err("stale revision: call ui_context".into());
        }
        let live = self
            .cx
            .inspect_live_matching(|id, hint| self.agent.include(id, hint))
            .map_err(|_| "cannot inspect agent frame")?;
        let nodes = self.agent.collect(live.tree())?;
        if self.agent.nodes.as_ref() != Some(&nodes) {
            self.agent.observe(nodes, false);
            return Err("stale revision: call ui_context".into());
        }
        let node = nodes.get(intent.as_str()).ok_or("intent unavailable")?;
        let key = node.key;
        if live
            .tree()
            .frame
            .a11y_tree
            .nodes
            .iter()
            .filter(|(id, _)| id.0 == key)
            .count()
            != 1
        {
            return Err("ambiguous target".into());
        }
        let allowed = match op {
            Operation::Click => node.click && text.is_none(),
            Operation::Commit => {
                node.commit
                    && text
                        .as_ref()
                        .is_some_and(|s| !s.is_empty() && s.len() <= 16384)
            }
        };
        if !allowed {
            return Err("operation unavailable or invalid for this intent".into());
        }
        if preview {
            return Ok(
                json!({"revision":revision,"intent":intent,"preview":true,"available":true}),
            );
        }
        let handled = match op {
            Operation::Click => live.click(key).is_ok(),
            Operation::Commit => live.commit(key, text.as_deref().unwrap_or_default()),
        };
        // If a callback ran and inspection now fails, never reuse its token.
        let prior = self.agent.nodes.take();
        if !handled {
            return Err("action not completed: refresh context".into());
        }
        let after = self
            .cx
            .inspect_live_matching(|id, hint| self.agent.include(id, hint))
            .map_err(|_| "action dispatched; refresh context")?;
        let next = self.agent.collect(after.tree())?;
        self.agent.nodes = prior;
        self.agent.observe(next, true);
        let mut receipt = self.agent.response(Some(revision));
        receipt["applied"] = json!(intent);
        Ok(receipt)
    }
}
