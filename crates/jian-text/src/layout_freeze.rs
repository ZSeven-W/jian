//! Optional per-node Layout Freeze compatibility snapshots (spec §4.5.2).
//!
//! Legacy `.op` documents authored under Skia Paragraph may rarely exhibit a
//! 1-line wrap boundary shift on edge-case paragraphs. `LayoutFreezeSnapshot`
//! provides an opt-in, **off-by-default** document-level compatibility table
//! storing pre-migration line start/end UTF-8 byte offsets per text node.
//!
//! When enabled, initial layout forces line breaks at the recorded offsets
//! until the user edits that text node, at which point
//! [`LayoutFreezeSnapshot::clear_node_on_edit`] drops the frozen entry so
//! live editing flows naturally under `parley`.

use std::collections::BTreeMap;
use std::ops::Range;

use jian_core::layout::measure::{MeasureBackend, MeasureRequest, MeasureResult, StyledRun};

use crate::error::{TextError, TextResult};
use crate::font_system::FontSystem;
use crate::layout::{ParagraphSpec, ShapedLayout, TextShaper};
use crate::measure::JianMeasure;

/// One frozen visual line slice expressed as UTF-8 byte offsets into the
/// original paragraph text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrozenLineRange {
    pub start: usize,
    pub end: usize,
}

impl FrozenLineRange {
    /// Construct a validated range (`start <= end`).
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Convert to a standard Rust `Range<usize>`.
    pub const fn as_range(self) -> Range<usize> {
        self.start..self.end
    }
}

/// Frozen line-break offsets captured for a single text node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrozenNodeLayout {
    pub node_id: String,
    pub source_len: usize,
    pub source_hash: u64,
    pub lines: Vec<FrozenLineRange>,
}

impl FrozenNodeLayout {
    /// Capture line start/end byte offsets directly from a [`ShapedLayout`].
    pub fn capture(node_id: impl Into<String>, layout: &ShapedLayout) -> Self {
        let text = layout.text();
        let lines = layout
            .lines()
            .iter()
            .map(|line| FrozenLineRange::new(line.text_range.start, line.text_range.end))
            .collect();
        Self {
            node_id: node_id.into(),
            source_len: text.len(),
            source_hash: fnv1a_64(text.as_bytes()),
            lines,
        }
    }

    /// Construct a frozen layout from explicit UTF-8 byte ranges, validating
    /// bounds, ordering, and UTF-8 character boundaries.
    pub fn from_ranges(
        node_id: impl Into<String>,
        text: &str,
        ranges: Vec<Range<usize>>,
    ) -> TextResult<Self> {
        let mut prev_end = 0usize;
        let mut lines = Vec::with_capacity(ranges.len());
        for range in ranges {
            if range.start > range.end || range.end > text.len() {
                return Err(TextError::InvalidParameter(format!(
                    "frozen line range {}..{} out of bounds for text length {}",
                    range.start,
                    range.end,
                    text.len()
                )));
            }
            if !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
                return Err(TextError::InvalidParameter(format!(
                    "frozen line range {}..{} does not lie on UTF-8 char boundaries",
                    range.start, range.end
                )));
            }
            if range.start < prev_end {
                return Err(TextError::InvalidParameter(format!(
                    "frozen line ranges overlap or are out of order ({} < {})",
                    range.start, prev_end
                )));
            }
            prev_end = range.end;
            lines.push(FrozenLineRange::new(range.start, range.end));
        }

        Ok(Self {
            node_id: node_id.into(),
            source_len: text.len(),
            source_hash: fnv1a_64(text.as_bytes()),
            lines,
        })
    }

    /// Returns `true` when `text` matches the exact string captured when this
    /// freeze entry was created.
    pub fn matches_text(&self, text: &str) -> bool {
        text.len() == self.source_len && fnv1a_64(text.as_bytes()) == self.source_hash
    }

    /// Recorded line ranges.
    pub fn line_ranges(&self) -> &[FrozenLineRange] {
        &self.lines
    }

    /// Slice `text` according to the frozen line offsets if `text` still matches.
    pub fn slice_lines<'a>(&self, text: &'a str) -> Option<Vec<&'a str>> {
        if !self.matches_text(text) || self.lines.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let slice = text.get(line.start..line.end)?;
            out.push(slice.trim_end_matches(['\r', '\n']));
        }
        Some(out)
    }

    /// Join frozen line slices with explicit `\n` breaks so shapers reproduce
    /// the exact frozen line segmentation.
    pub fn apply_forced_breaks(&self, text: &str) -> Option<String> {
        let slices = self.slice_lines(text)?;
        Some(slices.join("\n"))
    }
}

/// Document-level optional Layout Freeze snapshot table.
///
/// **Off by default** (`Default::default()` sets `enabled = false`). Only
/// activated when an author explicitly opts in for legacy `.op` migration
/// edge cases; any edit to a node clears its frozen entry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LayoutFreezeSnapshot {
    enabled: bool,
    nodes: BTreeMap<String, FrozenNodeLayout>,
}

impl LayoutFreezeSnapshot {
    /// Create a disabled (default) snapshot table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create an explicitly enabled snapshot table.
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            nodes: BTreeMap::new(),
        }
    }

    /// Whether layout freeze overrides are currently active.
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable layout freeze globally for this document.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Number of stored node entries (regardless of `enabled`).
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` when no node freeze entries are stored.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Insert or replace a frozen layout entry for its `node_id`.
    pub fn freeze_node(&mut self, entry: FrozenNodeLayout) {
        self.nodes.insert(entry.node_id.clone(), entry);
    }

    /// Capture and store a node's current shaped line breaks.
    pub fn capture_node(&mut self, node_id: impl Into<String>, layout: &ShapedLayout) {
        self.freeze_node(FrozenNodeLayout::capture(node_id, layout));
    }

    /// Look up an active freeze entry for `node_id`. Always returns `None` when
    /// layout freeze is disabled.
    pub fn get(&self, node_id: &str) -> Option<&FrozenNodeLayout> {
        if !self.enabled {
            return None;
        }
        self.nodes.get(node_id)
    }

    /// Clear a node's frozen snapshot when the user edits its text. Returns
    /// `true` if a frozen entry was present and removed.
    pub fn clear_node_on_edit(&mut self, node_id: &str) -> bool {
        self.nodes.remove(node_id).is_some()
    }

    /// Remove all frozen entries.
    pub fn clear_all(&mut self) {
        self.nodes.clear();
    }

    /// Shape a paragraph, applying frozen line breaks if enabled and the node's
    /// text still matches its frozen snapshot.
    pub fn shape_with_freeze(
        &self,
        shaper: &mut TextShaper,
        font_system: &mut FontSystem,
        node_id: &str,
        spec: &ParagraphSpec<'_>,
    ) -> ShapedLayout {
        if let Some(entry) = self.get(node_id) {
            if let Some(owned_runs) = split_runs_for_frozen_lines(spec.runs, entry) {
                let borrowed: Vec<StyledRun<'_>> =
                    owned_runs.iter().map(OwnedStyledRun::as_styled).collect();
                let frozen_spec = ParagraphSpec {
                    runs: &borrowed,
                    line_height: spec.line_height,
                    // Explicit `\n` breaks enforce exact frozen lines without
                    // allowing re-wrapping into a different line count.
                    max_width: None,
                    align: spec.align,
                    quantize: spec.quantize,
                };
                return shaper.shape(font_system, &frozen_spec);
            }
        }
        shaper.shape(font_system, spec)
    }

    /// Measure a paragraph via [`JianMeasure`], honoring any active matching
    /// frozen line-break snapshot for `node_id`.
    pub fn measure_with_freeze(
        &self,
        measure: &JianMeasure,
        node_id: &str,
        req: &MeasureRequest<'_>,
    ) -> MeasureResult {
        if let Some(entry) = self.get(node_id) {
            if let Some(owned_runs) = split_runs_for_frozen_lines(req.runs, entry) {
                let borrowed: Vec<StyledRun<'_>> =
                    owned_runs.iter().map(OwnedStyledRun::as_styled).collect();
                let frozen_req = MeasureRequest {
                    runs: &borrowed,
                    line_height: req.line_height,
                    max_width: None,
                };
                return measure.measure(&frozen_req);
            }
        }
        measure.measure(req)
    }
}

struct OwnedStyledRun<'a> {
    text: String,
    font_family: Option<&'a str>,
    font_size: f32,
    font_weight: u16,
    font_style: jian_core::layout::measure::FontStyleKind,
    letter_spacing: f32,
}

impl<'a> OwnedStyledRun<'a> {
    fn as_styled(&self) -> StyledRun<'_> {
        StyledRun {
            text: &self.text,
            font_family: self.font_family,
            font_size: self.font_size,
            font_weight: self.font_weight,
            font_style: self.font_style,
            letter_spacing: self.letter_spacing,
        }
    }
}

/// Project `runs` onto `entry`'s frozen line slices, preserving per-run styling
/// and injecting explicit `\n` breaks between frozen lines.
fn split_runs_for_frozen_lines<'a>(
    runs: &'a [StyledRun<'a>],
    entry: &FrozenNodeLayout,
) -> Option<Vec<OwnedStyledRun<'a>>> {
    if runs.is_empty() || entry.lines.is_empty() {
        return None;
    }
    let full_text: String = runs.iter().map(|r| r.text).collect();
    if !entry.matches_text(&full_text) {
        return None;
    }

    // Build byte-offset spans for each input run.
    let mut run_spans: Vec<(Range<usize>, &StyledRun<'a>)> = Vec::with_capacity(runs.len());
    let mut cursor = 0usize;
    for run in runs {
        let end = cursor + run.text.len();
        run_spans.push((cursor..end, run));
        cursor = end;
    }

    let mut out: Vec<OwnedStyledRun<'a>> = Vec::new();
    for (line_idx, frozen_line) in entry.lines.iter().enumerate() {
        if line_idx > 0 {
            if let Some(last) = out.last_mut() {
                last.text.push('\n');
            } else if let Some(first_run) = runs.first() {
                out.push(OwnedStyledRun {
                    text: "\n".to_owned(),
                    font_family: first_run.font_family,
                    font_size: first_run.font_size,
                    font_weight: first_run.font_weight,
                    font_style: first_run.font_style,
                    letter_spacing: first_run.letter_spacing,
                });
            }
        }

        let mut line_end = frozen_line.end;
        while line_end > frozen_line.start {
            let b = full_text.as_bytes()[line_end - 1];
            if b == b'\n' || b == b'\r' {
                line_end -= 1;
            } else {
                break;
            }
        }

        for (span, run) in &run_spans {
            let overlap_start = span.start.max(frozen_line.start);
            let overlap_end = span.end.min(line_end);
            if overlap_start < overlap_end {
                let slice = full_text.get(overlap_start..overlap_end)?;
                out.push(OwnedStyledRun {
                    text: slice.to_owned(),
                    font_family: run.font_family,
                    font_size: run.font_size,
                    font_weight: run.font_weight,
                    font_style: run.font_style,
                    letter_spacing: run.letter_spacing,
                });
            }
        }
    }

    Some(out)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::TextAlign;
    use jian_core::layout::measure::FontStyleKind;

    #[test]
    fn layout_freeze_is_off_by_default_forces_breaks_when_enabled_and_clears_on_edit() {
        let mut snapshot = LayoutFreezeSnapshot::new();
        assert!(!snapshot.is_enabled());

        let text = "Alpha Beta Gamma Delta";
        // Force an artificial 3-line break at custom byte boundaries.
        let frozen = FrozenNodeLayout::from_ranges("n1", text, vec![0..5, 6..10, 11..22])
            .expect("valid ranges");
        snapshot.freeze_node(frozen);

        // Disabled by default -> returns None.
        assert!(snapshot.get("n1").is_none());

        let runs = [StyledRun {
            text,
            font_family: None,
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyleKind::Normal,
            letter_spacing: 0.0,
        }];
        let req = MeasureRequest {
            runs: &runs,
            line_height: 1.4,
            max_width: Some(400.0),
        };
        let measure = JianMeasure::new();

        // While disabled, 400px easily fits on 1 line.
        let disabled_res = snapshot.measure_with_freeze(&measure, "n1", &req);
        assert_eq!(disabled_res.line_count, 1);

        // Enable freeze -> forced into exactly 3 lines.
        snapshot.set_enabled(true);
        assert!(snapshot.get("n1").is_some());
        let frozen_res = snapshot.measure_with_freeze(&measure, "n1", &req);
        assert_eq!(frozen_res.line_count, 3);

        let mut fs = FontSystem::new();
        let mut shaper = TextShaper::new();
        let spec = ParagraphSpec {
            runs: &runs,
            line_height: 1.4,
            max_width: Some(400.0),
            align: TextAlign::Start,
            quantize: false,
        };
        let shaped = snapshot.shape_with_freeze(&mut shaper, &mut fs, "n1", &spec);
        assert_eq!(shaped.line_count(), 3);

        // Editing the node clears the freeze so normal 1-line flow resumes.
        assert!(snapshot.clear_node_on_edit("n1"));
        assert!(!snapshot.clear_node_on_edit("n1"));
        let after_edit = snapshot.measure_with_freeze(&measure, "n1", &req);
        assert_eq!(after_edit.line_count, 1);
    }

    #[test]
    fn layout_freeze_rejects_invalid_boundaries_and_ignores_stale_text() {
        assert!(
            FrozenNodeLayout::from_ranges("bad", "你好", std::iter::once(0..1).collect()).is_err()
        );
        assert!(
            FrozenNodeLayout::from_ranges("bad", "abc", std::iter::once(0..10).collect()).is_err()
        );
        assert!(FrozenNodeLayout::from_ranges("bad", "abcd", vec![0..3, 2..4]).is_err());

        let mut snapshot = LayoutFreezeSnapshot::enabled();
        let frozen =
            FrozenNodeLayout::from_ranges("n2", "Old text", vec![0..3, 4..8]).expect("valid");
        snapshot.freeze_node(frozen);

        // If the text changed without calling clear_node_on_edit, hash mismatch
        // prevents applying stale offsets.
        let runs = [StyledRun {
            text: "New text edited",
            font_family: None,
            font_size: 16.0,
            font_weight: 400,
            font_style: FontStyleKind::Normal,
            letter_spacing: 0.0,
        }];
        let req = MeasureRequest {
            runs: &runs,
            line_height: 1.2,
            max_width: Some(400.0),
        };
        let res = snapshot.measure_with_freeze(&JianMeasure::new(), "n2", &req);
        assert_eq!(res.line_count, 1);
    }
}
