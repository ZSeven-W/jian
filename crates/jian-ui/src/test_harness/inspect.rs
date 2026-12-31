//! Semantic inspection uses the native hit path, including portalled and embedded controls.
use super::{FrameSnapshot, TargetError, TargetIndex, TestAppContext};
use crate::{
    accesskit::{Action, Role},
    ElementId, HitboxId, Point2D, Rect,
};

#[derive(Debug, Clone)]
pub struct Control {
    pub key: u64,
    pub agent: Option<crate::AgentHint>,
    pub id: String,
    pub ancestors: Vec<String>,
    pub role: Role,
    pub label: Option<String>,
    pub value: Option<String>,
    pub disabled: bool,
    pub focused: bool,
    pub bounds: Rect,
    pub visible: bool,
    pub embedded: bool,
    pub clickable: bool,
    pub hit_path: Vec<String>,
    pub blocker: Option<String>,
    pub(crate) hit: Option<HitboxId>,
    pub(crate) center: Option<Point2D>,
}

#[derive(Debug)]
pub struct Inspection {
    pub frame: FrameSnapshot,
    pub controls: Vec<Control>,
}

impl Inspection {
    pub fn find(
        &self,
        role: Role,
        label: &str,
        within: Option<&str>,
    ) -> Result<&Control, TargetError> {
        let mut found = self.controls.iter().filter(|c| {
            c.role == role
                && c.label.as_deref() == Some(label)
                && within.is_none_or(|parent| c.ancestors.iter().any(|a| a == parent))
        });
        let target = || format!("{role:?} {label:?} within {within:?}");
        let item = found.next().ok_or_else(|| TargetError::Missing(target()))?;
        if found.next().is_some() {
            return Err(TargetError::Ambiguous(target()));
        }
        Ok(item)
    }
}

pub(super) fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let lo = a.origin.max(b.origin);
    let hi = (a.origin + a.size).min(b.origin + b.size);
    (a.origin.is_finite()
        && a.size.is_finite()
        && b.origin.is_finite()
        && b.size.is_finite()
        && lo.x < hi.x
        && lo.y < hi.y)
        .then(|| Rect::xywh(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y))
}

impl TestAppContext {
    /// Build a fresh tree. Values are available to local assertions. Redact them in external reports.
    pub fn inspect(&mut self) -> Result<Inspection, TargetError> {
        let (frame, index) = self.indexed_frame()?;
        Ok(self.inspect_frame(frame, &index))
    }

    pub(super) fn inspect_frame(&self, frame: FrameSnapshot, index: &TargetIndex) -> Inspection {
        self.inspect_matching(frame, index, |_, _| true)
    }

    pub(super) fn inspect_matching(
        &self,
        frame: FrameSnapshot,
        index: &TargetIndex,
        include: impl Fn(&str, Option<crate::AgentHint>) -> bool,
    ) -> Inspection {
        let w = &self.window;
        let mut controls = Vec::new();
        let mut embedded = Vec::new();
        for (i, host) in w.embedded_a11y_subtrees.iter().enumerate() {
            for (id, _) in &host.update.nodes {
                if *id != jian_a11y::ROOT_NODE_ID {
                    embedded.push(i);
                }
            }
        }
        for (i, (key, node)) in frame.a11y_tree.nodes.iter().skip(1).enumerate() {
            let agent = index.agent_hints.get(&i).copied();
            if !include(node.author_id().unwrap_or_default(), agent) {
                continue;
            }
            let Some(rect) = node.bounds() else { continue };
            let bounds = Rect::xywh(
                rect.x0 as f32,
                rect.y0 as f32,
                (rect.x1 - rect.x0) as f32,
                (rect.y1 - rect.y0) as f32,
            );
            let id = node.author_id().unwrap_or_default().to_string();
            let native = i < w.a11y_nodes.len();
            let (mut ancestors, hit) = if native {
                let mut path = w.semantic_paths[i]
                    .iter()
                    .map(ElementId::stable_key)
                    .collect::<Vec<_>>();
                if path.last() == Some(&id) {
                    path.pop();
                }
                (path, index.nodes.iter().find(|e| e.0 == i).map(|e| e.1))
            } else {
                let (path, h) = &w.embedded_hosts[embedded[i - w.a11y_nodes.len()]];
                (path.iter().map(ElementId::stable_key).collect(), *h)
            };
            let hb = hit.and_then(|h| w.hitboxes().iter().find(|x| x.id == h));
            let clipped = intersection(bounds, w.viewport_bounds()).and_then(|r| match hit {
                Some(_) => intersection(r, hb?.bounds),
                None => Some(r),
            });
            let center = clipped.map(|r| r.origin + r.size * 0.5);
            let hits = center.map(|p| w.hit_test(p)).unwrap_or_default();
            let mut hit_path: Vec<_> = hits
                .iter()
                .filter_map(|h| h.element_id.as_ref().map(ElementId::stable_key))
                .collect();
            let winner = w
                .click_listener_at(&hits.iter().map(|h| h.id).collect())
                .map(|l| l.hitbox_id);
            let mut clickable =
                hit.is_some_and(|h| w.click_listeners.iter().any(|l| l.hitbox_id == h));
            let mut blocker = None;
            if let Some(h) = hit {
                if (native && clickable && winner != hit)
                    || (!native && (winner.is_some() || hits.first().map(|hb| hb.id) != hit))
                    || !hits.iter().any(|b| b.id == h)
                {
                    blocker = Some(
                        hits.iter()
                            .find(|item| Some(item.id) == winner)
                            .or_else(|| hits.first())
                            .and_then(|b| b.element_id.as_ref())
                            .map_or_else(|| "unnamed layer".into(), ElementId::stable_key),
                    );
                }
                if !native {
                    if let Some((_, view)) = w.op_hosts.iter().find(|(k, _)| *k == h) {
                        let rt = view.read(&self.app).runtime();
                        if let Some(doc) = &rt.document {
                            if let Some(k) = doc.tree.get(&id) {
                                let mut parents = vec![];
                                let mut parent = doc.tree.nodes[k].parent;
                                while let Some(p) = parent {
                                    if parents.len() >= doc.tree.nodes.len() {
                                        break;
                                    }
                                    parents.push(
                                        jian_core::document::tree::node_schema_id(
                                            &doc.tree.nodes[p].schema,
                                        )
                                        .to_string(),
                                    );
                                    parent = doc.tree.nodes[p].parent;
                                }
                                ancestors.extend(parents.into_iter().rev());
                                if let Some(pt) = center {
                                    let local = pt
                                        - w.embedded_a11y_subtrees
                                            [embedded[i - w.a11y_nodes.len()]]
                                        .origin;
                                    let path = jian_core::gesture::hit_test(
                                        &rt.spatial,
                                        doc,
                                        jian_core::geometry::point(local.x, local.y),
                                    );
                                    let names: Vec<_> = path
                                        .0
                                        .iter()
                                        .map(|key| {
                                            jian_core::document::tree::node_schema_id(
                                                &doc.tree.nodes[*key].schema,
                                            )
                                            .to_owned()
                                        })
                                        .collect();
                                    if !path.contains(k) {
                                        blocker = Some(
                                            names
                                                .first()
                                                .cloned()
                                                .unwrap_or_else(|| "outside document".into()),
                                        );
                                    }
                                    hit_path.splice(0..0, names);
                                    clickable = node.supports_action(Action::Click)
                                        || node.supports_action(Action::Focus);
                                }
                            }
                        }
                    }
                }
            }
            controls.push(Control {
                key: key.0,
                agent,
                id,
                ancestors,
                role: node.role(),
                label: node.label().map(str::to_owned),
                value: node.value().map(str::to_owned),
                disabled: node.is_disabled(),
                focused: frame.a11y_tree.focus == *key,
                bounds,
                visible: clipped.is_some() && blocker.is_none(),
                embedded: !native,
                clickable,
                hit_path,
                blocker,
                hit,
                center,
            });
        }
        Inspection { frame, controls }
    }

    pub fn click_by_role_in(
        &mut self,
        role: Role,
        label: &str,
        within: Option<&str>,
    ) -> Result<FrameSnapshot, TargetError> {
        let tree = self.inspect()?;
        let c = tree.find(role, label, within)?;
        self.activate_control(c)
    }

    pub(super) fn activate_control(&mut self, c: &Control) -> Result<FrameSnapshot, TargetError> {
        let target = format!("{:?} {:?}", c.role, c.label);
        if c.disabled {
            return Err(TargetError::Disabled(target));
        }
        if c.center.is_none() {
            return Err(TargetError::NotVisible(target));
        }
        if let Some(blocker) = &c.blocker {
            return Err(TargetError::Blocked {
                target,
                blocker: format!("id={blocker}"),
            });
        }
        if !c.clickable {
            return Err(TargetError::NotClickable(target));
        }
        if c.embedded {
            let p = c.center.unwrap();
            if !self.click(p.x, p.y) {
                return Err(TargetError::NotClickable(target));
            }
            return Ok(self.render_frame()?);
        }
        self.click_checked(
            c.hit
                .ok_or_else(|| TargetError::NotClickable(target.clone()))?,
            target,
        )
    }

    /// Coordinates in the current logical viewport. Reject hidden or intercepted hitboxes.
    pub fn pointer_target(&mut self, id: impl Into<ElementId>) -> Result<Point2D, TargetError> {
        let id = id.into();
        let bounds = self.unique_bounds(id.clone())?;
        let target = format!("id={id}");
        let mut candidates = self
            .window
            .hitboxes()
            .iter()
            .filter(|h| h.element_id.as_ref() == Some(&id));
        let hb = candidates
            .next()
            .ok_or_else(|| TargetError::NotVisible(target.clone()))?;
        if candidates.next().is_some() {
            return Err(TargetError::Ambiguous(target));
        }
        let r = intersection(bounds, hb.bounds)
            .and_then(|r| intersection(r, self.window.viewport_bounds()))
            .ok_or_else(|| TargetError::NotVisible(target.clone()))?;
        let p = r.origin + r.size * 0.5;
        let hits = self.window.hit_test(p);
        if !hits.iter().any(|h| h.id == hb.id) {
            return Err(TargetError::Blocked {
                target,
                blocker: hits
                    .first()
                    .and_then(|h| h.element_id.as_ref())
                    .map_or_else(|| "overlay".into(), ElementId::stable_key),
            });
        }
        Ok(p)
    }
}
