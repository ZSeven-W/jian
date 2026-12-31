//! Resolve targets against a fresh frame. Never retain a hitbox across frames.

use std::collections::HashSet;

use crate::accesskit::{Node, NodeId, Role};
use crate::{ElementId, Hitbox, HitboxId, Point2D, UiError};
use thiserror::Error;

use super::{FrameSnapshot, TestAppContext};

#[derive(Default)]
pub(crate) struct TargetIndex {
    pub(crate) agent_hints: std::collections::HashMap<usize, crate::AgentHint>,
    pub(crate) duplicates: HashSet<ElementId>,
    pub(crate) nodes: Vec<(usize, HitboxId)>,
}

/// A failed lookup or input precondition. No input is dispatched on a lookup failure.
#[derive(Debug, Error)]
pub enum TargetError {
    #[error(transparent)]
    Render(#[from] UiError),
    #[error("no match for {0}")]
    Missing(String),
    #[error("multiple matches for {0}")]
    Ambiguous(String),
    #[error("{0} is disabled")]
    Disabled(String),
    #[error("{0} has no visible hitbox in the viewport")]
    NotVisible(String),
    #[error("{0} has no native click listener")]
    NotClickable(String),
    #[error("{target} is blocked at its visible center by {blocker}")]
    Blocked { target: String, blocker: String },
}

impl FrameSnapshot {
    /// Require one exact AccessKit role and label, including embedded subtrees.
    /// A semantic match alone does not imply visibility or clickability.
    pub fn by_role(&self, role: Role, label: &str) -> Result<(NodeId, &Node), TargetError> {
        let mut matches = self
            .a11y_tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == role && node.label() == Some(label));
        let Some((id, node)) = matches.next() else {
            return Err(TargetError::Missing(format!("{role:?} {label:?}")));
        };
        if matches.next().is_some() {
            return Err(TargetError::Ambiguous(format!("{role:?} {label:?}")));
        }
        Ok((*id, node))
    }
}

impl TestAppContext {
    pub(super) fn indexed_frame(
        &mut self,
    ) -> Result<(FrameSnapshot, Box<TargetIndex>), TargetError> {
        self.window.test_targets = Some(Box::default());
        let frame = self.render_frame();
        let index = self.window.test_targets.take().unwrap_or_default();
        Ok((frame?, index))
    }

    /// Read the layout rectangle of exactly one ID in a fresh frame.
    /// This measures the layout, including the part outside a clip.
    pub fn unique_bounds(&mut self, id: impl Into<ElementId>) -> Result<crate::Rect, TargetError> {
        let id = id.into();
        let (frame, index) = self.indexed_frame()?;
        if index.duplicates.contains(&id) {
            return Err(TargetError::Ambiguous(format!("id={id}")));
        }
        frame
            .element_bounds
            .get(&id)
            .copied()
            .ok_or_else(|| TargetError::Missing(format!("id={id}")))
    }

    /// Click the visible center of one native element by ID. Recompute layout
    /// before input and return the frame after the click. Reject duplicate IDs,
    /// disabled controls and occlusion instead of silently clicking another view.
    pub fn click_on(&mut self, id: impl Into<ElementId>) -> Result<FrameSnapshot, TargetError> {
        let id = id.into();
        let (frame, index) = self.indexed_frame()?;
        let target = format!("id={id}");
        if index.duplicates.contains(&id) {
            return Err(TargetError::Ambiguous(target));
        }
        if !frame.element_bounds.contains_key(&id) {
            let tree = self.inspect_frame(frame, &index);
            let mut found = tree
                .controls
                .iter()
                .filter(|c| c.embedded && c.id == id.stable_key());
            let c = found
                .next()
                .ok_or_else(|| TargetError::Missing(target.clone()))?;
            if found.next().is_some() {
                return Err(TargetError::Ambiguous(target));
            }
            return self.activate_control(c);
        }
        let mut hits = self
            .window
            .hitboxes()
            .iter()
            .filter(|hb| hb.element_id.as_ref() == Some(&id));
        let Some(hit) = hits.next() else {
            return Err(TargetError::NotVisible(target));
        };
        if hits.next().is_some() {
            return Err(TargetError::Ambiguous(target));
        }
        if index
            .nodes
            .iter()
            .any(|&(i, h)| h == hit.id && self.window.a11y_nodes[i].disabled)
        {
            return Err(TargetError::Disabled(target));
        }
        self.click_checked(hit.id, target)
    }

    /// Click a unique native control by exact role and accessible label.
    /// A custom element can associate its node via [`crate::Window::register_a11y_hitbox`].
    /// Embedded controls dispatch through their owning OpDslView.
    pub fn click_by_role(&mut self, role: Role, label: &str) -> Result<FrameSnapshot, TargetError> {
        self.click_by_role_in(role, label, None)
    }

    pub fn touch_on(&mut self, id: impl Into<ElementId>) -> Result<(), TargetError> {
        let id = id.into();
        let p = self.pointer_target(id.clone())?;
        let tree = self.inspect()?;
        let control = tree
            .controls
            .iter()
            .find(|c| !c.embedded && c.id == id.stable_key());
        if let Some(c) = control {
            if c.disabled {
                return Err(TargetError::Disabled(id.to_string()));
            }
            if let Some(blocker) = &c.blocker {
                return Err(TargetError::Blocked {
                    target: id.to_string(),
                    blocker: blocker.clone(),
                });
            }
        }
        let hits = self.window.hit_test(p);
        let winner = self
            .window
            .click_listener_at(&hits.iter().map(|h| h.id).collect());
        if !winner.is_some_and(|l| {
            hits.iter()
                .any(|h| h.id == l.hitbox_id && h.element_id.as_ref() == Some(&id))
        }) {
            return Err(TargetError::NotClickable(id.to_string()));
        }
        self.window
            .dispatch_touch(crate::TouchPhase::Began, p, &mut self.app);
        self.window
            .dispatch_touch(crate::TouchPhase::Ended, p, &mut self.app);
        Ok(())
    }

    pub(super) fn click_checked(
        &mut self,
        id: HitboxId,
        target: String,
    ) -> Result<FrameSnapshot, TargetError> {
        let hit = self
            .window
            .hitboxes()
            .iter()
            .find(|hb| hb.id == id)
            .ok_or_else(|| TargetError::NotVisible(target.clone()))?;
        // The hitbox already accounts for overflow clipping. The viewport is
        // a separate boundary, including when the entire view was resized.
        let bounds = hit.bounds;
        let lo = bounds.origin.max(Point2D::ZERO);
        let hi = (bounds.origin + bounds.size).min(self.window.viewport_bounds().size);
        if !bounds.origin.is_finite() || !bounds.size.is_finite() || lo.x >= hi.x || lo.y >= hi.y {
            return Err(TargetError::NotVisible(target));
        }
        if !self
            .window
            .click_listeners
            .iter()
            .any(|l| l.hitbox_id == id)
        {
            return Err(TargetError::NotClickable(target));
        }
        let point = (lo + hi) * 0.5;
        let hits = self.window.hit_test(point);
        let winner = self
            .window
            .click_listener_at(&hits.iter().map(|h| h.id).collect())
            .map(|listener| listener.hitbox_id);
        if winner != Some(id) {
            let blocker = hits
                .iter()
                .find(|h| Some(h.id) == winner)
                .or_else(|| hits.last())
                .and_then(|h: &Hitbox| h.element_id.as_ref())
                .map(|id| format!("id={id}"))
                .unwrap_or_else(|| "an unnamed hitbox".to_string());
            return Err(TargetError::Blocked { target, blocker });
        }
        self.click(point.x, point.y);
        Ok(self.render_frame()?)
    }
}
