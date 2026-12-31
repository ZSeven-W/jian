//! Opt-in, local agent bridge to a real application host. No MCP dependency
//! or transport. The owner authorizes calls and decides when to redraw.
use super::{Point2D, WgpuWindowHost};
use crate::{accesskit::Role, AgentHint, HitboxId};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFrame {
    pub revision: u64,
    pub controls: BTreeMap<&'static str, AgentControl>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentControl {
    pub description: &'static str,
    pub role: Role,
    pub can_click: bool,
    pub can_commit: bool,
    pub focused: bool,
    /// Only populated for explicitly public status controls.
    pub status: Option<String>,
}

pub enum AgentOperation<'a> {
    Click,
    Commit(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    #[error("request a fresh agent frame")]
    Stale,
    #[error("duplicate intent")]
    Ambiguous,
    #[error("intent is unavailable")]
    Unavailable,
}

impl WgpuWindowHost {
    /// Enable before rendering. Unannotated controls are never exported.
    pub fn enable_agent_intents(&mut self, enabled: bool) {
        self.intents_current = false;
        self.window.agent_bindings = enabled.then(Vec::new);
    }

    fn agent_hit(&self, id: Option<HitboxId>) -> Option<(Point2D, bool)> {
        let id = id?;
        let hb = self.window.hitboxes().iter().find(|h| h.id == id)?;
        let lo = hb.bounds.origin.max(Point2D::ZERO);
        let hi = (hb.bounds.origin + hb.bounds.size).min(self.window.viewport_bounds().size);
        if !lo.is_finite() || !hi.is_finite() || lo.x >= hi.x || lo.y >= hi.y {
            return None;
        }
        let point = (lo + hi) * 0.5;
        let hits = self.window.hit_test(point);
        if !hits.iter().any(|h| h.id == id) {
            return None;
        }
        let winner = self
            .window
            .click_listener_at(&hits.iter().map(|h| h.id).collect());
        match winner {
            Some(w) if w.hitbox_id != id => None,
            _ => Some((point, winner.is_some())),
        }
    }

    /// Read the last completed frame without invoking user rendering again.
    pub fn agent_frame(&self) -> Result<AgentFrame, AgentError> {
        if !self.intents_current {
            return Err(AgentError::Stale);
        }
        let mut controls = BTreeMap::new();
        for &(index, hit, hint) in self
            .window
            .agent_bindings
            .as_ref()
            .ok_or(AgentError::Stale)?
        {
            let node = &self.window.a11y_nodes[index];
            let (id, description, editable, status) = match hint {
                AgentHint::Private => continue,
                AgentHint::Action(id, help) => (id, help, false, false),
                AgentHint::Input(id, help) => (id, help, true, false),
                AgentHint::PublicStatus(id) => (id, "", false, true),
            };
            if !hint.valid_for(node.role, false) {
                return Err(AgentError::Unavailable);
            }
            let visible = self.agent_hit(hit);
            let focused = node.focus_id.is_some() && node.focus_id == self.window.focused();
            let available = !node.disabled && visible.is_some();
            let info = AgentControl {
                description,
                role: node.role,
                focused,
                can_click: !status && available && visible.is_some_and(|(_, click)| click),
                can_commit: editable && available && focused && self.window.wants_text_input(),
                status: if status && visible.is_some() {
                    node.value.clone()
                } else {
                    None
                },
            };
            if controls.insert(id, info).is_some() {
                return Err(AgentError::Ambiguous);
            }
        }
        Ok(AgentFrame {
            revision: self.frame_count,
            controls,
        })
    }

    /// Apply a single operation through normal input routing. The old frame
    /// is consumed. The application must redraw to publish another revision.
    pub fn apply_agent_intent(
        &mut self,
        revision: u64,
        name: &str,
        op: AgentOperation<'_>,
    ) -> Result<(), AgentError> {
        if self.frame_count != revision {
            return Err(AgentError::Stale);
        }
        let frame = self.agent_frame()?;
        let control = frame.controls.get(name).ok_or(AgentError::Unavailable)?;
        let ok = match op {
            AgentOperation::Click if control.can_click => {
                let hit = self
                    .window
                    .agent_bindings
                    .as_ref()
                    .and_then(|list| list.iter().find(|(_, _, hint)| hint.name() == Some(name)))
                    .and_then(|(_, id, _)| *id);
                let (point, true) = self.agent_hit(hit).ok_or(AgentError::Unavailable)? else {
                    return Err(AgentError::Unavailable);
                };
                self.click(point)
            }
            AgentOperation::Commit(text)
                if control.can_commit && !text.is_empty() && text.len() <= 16384 =>
            {
                self.text_input(text)
            }
            _ => return Err(AgentError::Unavailable),
        };
        if ok {
            Ok(())
        } else {
            Err(AgentError::Unavailable)
        }
    }
}
