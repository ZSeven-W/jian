//! A bounded polyline for visualizing an active pointer stroke.

use crate::Point2D;

/// Retains accepted samples in order, including the first and most recent.
/// Supply coalesced samples in chronological order before the current point.
/// Use the original samples independently for timing, pressure or hit tests.
#[derive(Clone, Debug)]
pub struct PointerTrail {
    points: Vec<Point2D>,
    limit: usize,
    min_spacing: f32,
}

impl PointerTrail {
    /// `limit` must allow two endpoints. Spacing is in logical coordinates.
    pub fn new(limit: usize, min_spacing: f32) -> Self {
        assert!(limit >= 2 && min_spacing.is_finite() && min_spacing >= 0.0);
        Self {
            points: Vec::new(),
            limit,
            min_spacing,
        }
    }

    pub fn as_slice(&self) -> &[Point2D] {
        &self.points
    }
    pub fn clear(&mut self) {
        self.points.clear();
    }

    /// Add a point if it is finite and sufficiently far from the last one.
    /// At capacity, discard the interior vertex nearest its neighbors' chord.
    pub fn push(&mut self, point: Point2D) -> bool {
        if !point.is_finite()
            || self
                .points
                .last()
                .is_some_and(|last| *last == point || last.distance(point) < self.min_spacing)
        {
            return false;
        }
        self.points.push(point);
        if self.points.len() > self.limit {
            let least = self
                .points
                .windows(3)
                .enumerate()
                .min_by(|(_, a), (_, b)| deviation(a).total_cmp(&deviation(b)))
                .expect("at least three samples")
                .0;
            self.points.remove(least + 1);
        }
        true
    }
}

impl Extend<Point2D> for PointerTrail {
    fn extend<I: IntoIterator<Item = Point2D>>(&mut self, samples: I) {
        for p in samples {
            self.push(p);
        }
    }
}

fn deviation(v: &[Point2D]) -> f32 {
    let chord = v[2] - v[0];
    let t = if chord.length_squared() > 0.0 {
        ((v[1] - v[0]).dot(chord) / chord.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    v[1].distance_squared(v[0] + t * chord)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dense_batches_keep_both_ends_and_the_corner() {
        let mut t = PointerTrail::new(5, 0.5);
        t.extend((0..=100).map(|x| Point2D::new(x as f32, 0.0)));
        t.extend((0..=100).map(|y| Point2D::new(100.0, y as f32)));
        let p = t.as_slice();
        assert_eq!(p.len(), 5);
        assert_eq!(p[0], Point2D::ZERO);
        assert!(p.contains(&Point2D::new(100.0, 0.0)));
        assert_eq!(p.last(), Some(&Point2D::splat(100.0)));
    }
    #[test]
    fn reject_jitter_and_invalid_samples_and_restart_cleanly() {
        let mut t = PointerTrail::new(2, 1.0);
        assert!(t.push(Point2D::ZERO));
        assert!(!t.push(Point2D::new(0.25, 0.0)));
        assert!(!t.push(Point2D::NAN));
        assert!(t.push(Point2D::X));
        t.clear();
        assert_eq!(t.as_slice(), &[]);
        assert!(t.push(Point2D::X));
    }
}
