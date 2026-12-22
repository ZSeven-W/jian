//! How far a page root's hittable geometry reaches.
//!
//! Children may lie outside their container, so a point outside a root's own
//! bounds says nothing about its subtree. The reach covers the whole subtree
//! and lets the hit-test pass over a root without walking it.

use crate::layout_scene::{LayoutScene, NodeKind, SceneNode};
use crate::layout_scene_hit::rotation_pivot;
use crate::path_geometry::flatten_path_points;
use jian_widgets::geometry::{Point2D, Rect};
use std::sync::OnceLock;

/// Rounding slack, relative to the size of the coordinates involved.
const ROUNDING: f32 = 1e-4;

/// A page root's reach, worked out by the first hit-test that wants it.
///
/// Off unless [`LayoutScene::track_hit_reach`] turned it on, and off again in
/// every clone: whoever tracks the reach of a scene must
/// [`forget`](SceneNode::forget_hit_reach) it when moving geometry in place.
#[derive(Debug, Default)]
pub struct HitReach(Option<Box<OnceLock<Option<Span>>>>);

impl Clone for HitReach {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Derived data never makes two scenes differ.
impl PartialEq for HitReach {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy)]
struct Span {
    min: Point2D,
    max: Point2D,
}

impl Span {
    fn of(points: impl IntoIterator<Item = Point2D>) -> Option<Self> {
        points
            .into_iter()
            .map(|point| Self {
                min: point,
                max: point,
            })
            .reduce(Self::union)
    }

    fn union(self, other: Self) -> Self {
        Self {
            min: Point2D::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Point2D::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    fn grown(self, by: f32) -> Self {
        Self {
            min: Point2D::new(self.min.x - by, self.min.y - by),
            max: Point2D::new(self.max.x + by, self.max.y + by),
        }
    }

    /// Everything this span can cover once turned or mirrored about `pivot`.
    fn swept(self, pivot: Point2D) -> Self {
        let dx = (self.min.x - pivot.x)
            .abs()
            .max((self.max.x - pivot.x).abs());
        let dy = (self.min.y - pivot.y)
            .abs()
            .max((self.max.y - pivot.y).abs());
        Self {
            min: pivot,
            max: pivot,
        }
        .grown(dx.hypot(dy))
    }

    fn contains(self, point: Point2D) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    fn is_finite(self) -> bool {
        [self.min.x, self.min.y, self.max.x, self.max.y]
            .iter()
            .all(|value| value.is_finite())
    }

    fn magnitude(self) -> f32 {
        [self.min.x, self.min.y, self.max.x, self.max.y]
            .iter()
            .fold(1.0, |most, value| most.max(value.abs()))
    }
}

fn corners(rect: Rect) -> [Point2D; 2] {
    [
        rect.origin,
        Point2D::new(rect.origin.x + rect.size.x, rect.origin.y + rect.size.y),
    ]
}

/// `Err` when some coordinate is not finite, so nothing can be ruled out.
fn reach_of(node: &SceneNode) -> Result<Option<Span>, ()> {
    let bounds = node.aggregate_bounds();
    let mut own = Span::of(corners(node.bounds).into_iter().chain(corners(bounds)));
    if matches!(node.kind, NodeKind::Path) {
        let outline = Span::of(flatten_path_points(node).as_slice().iter().copied());
        own = own.into_iter().chain(outline).reduce(Span::union);
    }
    let stroke = node
        .stroke
        .map_or(1.0, |stroke| (stroke.width / 2.0).max(0.0));
    let mut reach = own.map(|span| span.grown(stroke));
    for child in &node.children {
        reach = reach
            .into_iter()
            .chain(reach_of(child)?)
            .reduce(Span::union);
    }
    if node.rotation != 0.0 || node.flip_x || node.flip_y {
        if let Some(pivot) = rotation_pivot(node, bounds) {
            reach = reach.map(|span| span.swept(pivot));
        }
    }
    match reach {
        Some(span) if !span.is_finite() => Err(()),
        reach => Ok(reach),
    }
}

impl SceneNode {
    /// Whether nothing in this subtree can be hit at `point`. `slack` is the
    /// extra distance at which thin strokes still answer.
    pub(crate) fn is_out_of_reach(&self, point: Point2D, slack: f32) -> bool {
        let Some(reach) = &self.hit_reach.0 else {
            return false;
        };
        let reach = reach.get_or_init(|| {
            reach_of(self)
                .ok()
                .flatten()
                .map(|span| span.grown(span.magnitude() * ROUNDING))
        });
        reach.is_some_and(|span| !span.grown(slack).contains(point))
    }

    /// Drop the remembered reach after changing this subtree's geometry.
    pub fn forget_hit_reach(&mut self) {
        if let Some(reach) = &mut self.hit_reach.0 {
            reach.take();
        }
    }
}

impl LayoutScene {
    /// Remember the reach of every page root for later hit-tests. Roots that
    /// have it already keep it.
    pub fn track_hit_reach(&mut self) {
        for root in self.pages.iter_mut().flat_map(|page| &mut page.children) {
            root.hit_reach.0.get_or_insert_default();
        }
    }
}

#[cfg(test)]
#[path = "layout_scene_reach_tests.rs"]
mod tests;
