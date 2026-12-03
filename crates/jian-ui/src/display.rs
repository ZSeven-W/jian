//! Display safe-area, curved bezel, and reserved hardware occlusion/division region metrics.

/// Sanitized non-negative safe-area edge insets in logical points.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DisplaySafeArea {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

fn clean_non_neg(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

impl DisplaySafeArea {
    pub fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top: clean_non_neg(top),
            right: clean_non_neg(right),
            bottom: clean_non_neg(bottom),
            left: clean_non_neg(left),
        }
    }

    pub fn max_with(self, other: Self) -> Self {
        Self {
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
            left: self.left.max(other.left),
        }
    }

    pub fn is_zero(self) -> bool {
        self.top == 0.0 && self.right == 0.0 && self.bottom == 0.0 && self.left == 0.0
    }
}

/// Hardware or system-UI reserved region rectangle in logical viewport coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReservedRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ReservedRegion {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: clean_non_neg(width),
            height: clean_non_neg(height),
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn intersects_band(self, band_top: f32, band_bottom: f32) -> bool {
        self.width > 0.0 && self.height > 0.0 && self.bottom() > band_top && self.y < band_bottom
    }
}

/// Which horizontal edge carries a dedicated partial-height side accessory strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideAccessoryEdge {
    Leading,
    Trailing,
}

/// Usable blank side-strip rectangle below a partial-height corner/side hardware pill
/// (for example iPhone Duo's 84pt trailing column under the top-right camera/Wi-Fi pill).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideAccessorySlot {
    pub edge: SideAccessoryEdge,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SideAccessorySlot {
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

/// Two safe layout rectangles separated by a vertical hinge or horizontal fold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DisplaySplit {
    SideBySide {
        leading: ReservedRegion,
        trailing: ReservedRegion,
    },
    Stacked {
        top: ReservedRegion,
        bottom: ReservedRegion,
    },
}

/// Complete per-window display geometry reported by mobile/desktop platform hosts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayMetrics {
    pub safe_area: DisplaySafeArea,
    pub corner_safe_area: DisplaySafeArea,
    pub occlusion_rects: Vec<ReservedRegion>,
    pub division_rects: Vec<ReservedRegion>,
}

impl DisplayMetrics {
    /// Combined edge insets accounting for both standard safe area and large curved bezel corners.
    pub fn effective_safe_area(&self) -> DisplaySafeArea {
        self.safe_area.max_with(self.corner_safe_area)
    }

    /// Additional leading/trailing clearance needed in the vertical band `[band_top, band_bottom]`
    /// to avoid partial-width camera/status pill occlusions (e.g. iPhone Duo top-right vertical pill).
    pub fn band_occlusion_insets(
        &self,
        viewport_w: f32,
        band_top: f32,
        band_bottom: f32,
    ) -> (f32, f32) {
        if viewport_w <= 0.0 {
            return (0.0, 0.0);
        }
        let mut leading = 0.0f32;
        let mut trailing = 0.0f32;
        for &r in &self.occlusion_rects {
            if r.width > 0.0
                && r.height > 0.0
                && r.width < viewport_w * 0.65
                && r.intersects_band(band_top, band_bottom)
            {
                if r.x + r.width * 0.5 >= viewport_w * 0.5 {
                    trailing = trailing.max((viewport_w - r.x).max(0.0) + 8.0);
                } else {
                    leading = leading.max(r.right().max(0.0) + 8.0);
                }
            }
        }
        (leading, trailing)
    }

    /// Leading/trailing occlusion clearance for the top header band starting at `y = 0` down to
    /// `effective_safe_area().top + band_height`.
    pub fn top_occlusion_insets(&self, viewport_w: f32, band_height: f32) -> (f32, f32) {
        let top = self.effective_safe_area().top + band_height.max(0.0);
        self.band_occlusion_insets(viewport_w, 0.0, top)
    }

    /// Bottom coordinate of any upper-right corner occlusion pill (returns `0.0` if none).
    pub fn top_trailing_occlusion_bottom(&self, viewport_w: f32) -> f32 {
        let mut max_bottom = 0.0f32;
        for &r in &self.occlusion_rects {
            if r.width > 0.0
                && r.height > 0.0
                && r.width < viewport_w * 0.65
                && r.x + r.width * 0.5 >= viewport_w * 0.5
                && r.y < 160.0
            {
                max_bottom = max_bottom.max(r.bottom());
            }
        }
        max_bottom
    }

    /// Bottom coordinate of any upper-left corner occlusion pill (returns `0.0` if none).
    pub fn top_leading_occlusion_bottom(&self, viewport_w: f32) -> f32 {
        let mut max_bottom = 0.0f32;
        for &r in &self.occlusion_rects {
            if r.width > 0.0
                && r.height > 0.0
                && r.width < viewport_w * 0.65
                && r.x + r.width * 0.5 < viewport_w * 0.5
                && r.y < 160.0
            {
                max_bottom = max_bottom.max(r.bottom());
            }
        }
        max_bottom
    }

    /// Detects a wide blank vertical strip reserved alongside a partial-height top corner
    /// hardware pill (such as iPhone Duo's 84pt trailing column under `13:10` / Wi-Fi).
    pub fn side_accessory_slot(
        &self,
        viewport_w: f32,
        viewport_h: f32,
    ) -> Option<SideAccessorySlot> {
        const MIN_GUTTER_WIDTH: f32 = 56.0;
        const MIN_SLOT_HEIGHT: f32 = 180.0;
        const PILL_GAP: f32 = 8.0;

        if viewport_w <= 0.0 || viewport_h <= 0.0 {
            return None;
        }
        let sa = self.effective_safe_area();

        if sa.right >= MIN_GUTTER_WIDTH {
            let occ_bottom = self.top_trailing_occlusion_bottom(viewport_w);
            if occ_bottom > 0.0 {
                let y = (occ_bottom + PILL_GAP).max(sa.top);
                let bottom = (viewport_h - sa.bottom).max(y);
                let height = bottom - y;
                if height >= MIN_SLOT_HEIGHT {
                    return Some(SideAccessorySlot {
                        edge: SideAccessoryEdge::Trailing,
                        x: (viewport_w - sa.right).max(0.0),
                        y,
                        width: sa.right,
                        height,
                    });
                }
            }
        }

        if sa.left >= MIN_GUTTER_WIDTH {
            let occ_bottom = self.top_leading_occlusion_bottom(viewport_w);
            if occ_bottom > 0.0 {
                let y = (occ_bottom + PILL_GAP).max(sa.top);
                let bottom = (viewport_h - sa.bottom).max(y);
                let height = bottom - y;
                if height >= MIN_SLOT_HEIGHT {
                    return Some(SideAccessorySlot {
                        edge: SideAccessoryEdge::Leading,
                        x: 0.0,
                        y,
                        width: sa.left,
                        height,
                    });
                }
            }
        }

        None
    }

    /// Partition the inset viewport around a system-reported active fold.
    /// Ignore small reserved regions and folds that leave no usable pane.
    pub fn split_at_division(&self, width: f32, height: f32) -> Option<DisplaySplit> {
        let sa = self.effective_safe_area();
        let content = ReservedRegion::new(
            sa.left,
            sa.top,
            width - sa.left - sa.right,
            height - sa.top - sa.bottom,
        );
        if content.width <= 0.0 || content.height <= 0.0 {
            return None;
        }
        for region in &self.division_rects {
            let left = region.x.max(content.x);
            let right = region.right().min(content.right());
            let top = region.y.max(content.y);
            let bottom = region.bottom().min(content.bottom());
            if bottom - top >= content.height * 0.6
                && right >= left
                && left > content.x
                && right < content.right()
            {
                return Some(DisplaySplit::SideBySide {
                    leading: ReservedRegion::new(
                        content.x,
                        content.y,
                        left - content.x,
                        content.height,
                    ),
                    trailing: ReservedRegion::new(
                        right,
                        content.y,
                        content.right() - right,
                        content.height,
                    ),
                });
            }
            if right - left >= content.width * 0.6
                && bottom >= top
                && top > content.y
                && bottom < content.bottom()
            {
                return Some(DisplaySplit::Stacked {
                    top: ReservedRegion::new(content.x, content.y, content.width, top - content.y),
                    bottom: ReservedRegion::new(
                        content.x,
                        bottom,
                        content.width,
                        content.bottom() - bottom,
                    ),
                });
            }
        }
        None
    }

    /// Whether the viewport currently has a partial-width corner/side occlusion region.
    pub fn has_corner_occlusion(&self, viewport_w: f32) -> bool {
        self.occlusion_rects
            .iter()
            .any(|r| r.width > 0.0 && r.height > 0.0 && r.width < viewport_w * 0.65)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_iphone_has_zero_corner_occlusion() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
            corner_safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
            occlusion_rects: vec![ReservedRegion::new(0.0, 0.0, 393.0, 59.0)],
            division_rects: vec![],
        };
        assert_eq!(
            dm.effective_safe_area(),
            DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0)
        );
        assert_eq!(dm.top_occlusion_insets(393.0, 52.0), (0.0, 0.0));
        assert!(!dm.has_corner_occlusion(393.0));
    }

    #[test]
    fn iphone_duo_folded_reports_top_right_pill_clearance() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(16.0, 0.0, 24.0, 0.0),
            corner_safe_area: DisplaySafeArea::new(16.0, 12.0, 24.0, 12.0),
            occlusion_rects: vec![ReservedRegion::new(380.0, 12.0, 74.0, 120.0)],
            division_rects: vec![],
        };
        assert_eq!(
            dm.effective_safe_area(),
            DisplaySafeArea::new(16.0, 12.0, 24.0, 12.0)
        );
        assert!(dm.has_corner_occlusion(466.0));
        let (lead, trail) = dm.top_occlusion_insets(466.0, 52.0);
        assert_eq!(lead, 0.0);
        assert!((trail - (466.0 - 380.0 + 8.0)).abs() < 0.01);
        assert_eq!(dm.top_trailing_occlusion_bottom(466.0), 132.0);
    }

    #[test]
    fn iphone_duo_unfolded_combines_corner_and_pill_regions() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(12.0, 0.0, 20.0, 0.0),
            corner_safe_area: DisplaySafeArea::new(18.0, 28.0, 24.0, 28.0),
            occlusion_rects: vec![ReservedRegion::new(860.0, 14.0, 76.0, 122.0)],
            division_rects: vec![ReservedRegion::new(470.0, 0.0, 12.0, 670.0)],
        };
        assert_eq!(
            dm.effective_safe_area(),
            DisplaySafeArea::new(18.0, 28.0, 24.0, 28.0)
        );
        let (lead, trail) = dm.band_occlusion_insets(951.0, 18.0, 110.0);
        assert_eq!(lead, 0.0);
        assert!((trail - (951.0 - 860.0 + 8.0)).abs() < 0.01);
    }

    #[test]
    fn iphone_duo_folded_exposes_trailing_side_accessory_slot() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(0.0, 84.0, 34.0, 0.0),
            corner_safe_area: DisplaySafeArea::new(17.3, 84.0, 34.0, 2.3),
            occlusion_rects: vec![
                ReservedRegion::new(399.67, 29.33, 37.0, 37.0),
                ReservedRegion::new(382.0, 0.0, 84.0, 174.0),
            ],
            division_rects: vec![],
        };
        let slot = dm
            .side_accessory_slot(466.0, 678.0)
            .expect("iPhone Duo trailing slot");
        assert_eq!(slot.edge, SideAccessoryEdge::Trailing);
        assert!((slot.x - 382.0).abs() < 0.01);
        assert!((slot.y - 182.0).abs() < 0.01);
        assert!((slot.width - 84.0).abs() < 0.01);
        assert!((slot.height - 462.0).abs() < 0.01);
    }

    #[test]
    fn iphone_duo_flipped_exposes_leading_side_accessory_slot() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(0.0, 0.0, 34.0, 84.0),
            corner_safe_area: DisplaySafeArea::new(17.3, 2.3, 34.0, 84.0),
            occlusion_rects: vec![ReservedRegion::new(0.0, 0.0, 84.0, 174.0)],
            division_rects: vec![],
        };
        let slot = dm
            .side_accessory_slot(466.0, 678.0)
            .expect("flipped iPhone Duo leading slot");
        assert_eq!(slot.edge, SideAccessoryEdge::Leading);
        assert!((slot.x - 0.0).abs() < 0.01);
        assert!((slot.y - 182.0).abs() < 0.01);
        assert!((slot.width - 84.0).abs() < 0.01);
        assert!((slot.height - 462.0).abs() < 0.01);
    }

    #[test]
    fn standard_iphone_has_no_side_accessory_slot() {
        let dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
            corner_safe_area: DisplaySafeArea::new(59.0, 0.0, 34.0, 0.0),
            occlusion_rects: vec![ReservedRegion::new(0.0, 0.0, 393.0, 59.0)],
            division_rects: vec![],
        };
        assert!(dm.side_accessory_slot(393.0, 852.0).is_none());
    }

    #[test]
    fn active_divisions_keep_content_and_touch_targets_on_safe_panes() {
        let mut dm = DisplayMetrics {
            safe_area: DisplaySafeArea::new(10., 20., 15., 5.),
            division_rects: vec![ReservedRegion::new(320., 0., 12., 900.)],
            ..DisplayMetrics::default()
        };
        assert_eq!(
            dm.split_at_division(670., 900.),
            Some(DisplaySplit::SideBySide {
                leading: ReservedRegion::new(5., 10., 315., 875.),
                trailing: ReservedRegion::new(332., 10., 318., 875.),
            })
        );
        dm.division_rects = vec![ReservedRegion::new(0., 450., 670., 12.)];
        assert_eq!(
            dm.split_at_division(670., 900.),
            Some(DisplaySplit::Stacked {
                top: ReservedRegion::new(5., 10., 645., 440.),
                bottom: ReservedRegion::new(5., 462., 645., 423.),
            })
        );
    }
}
