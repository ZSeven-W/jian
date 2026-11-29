//! Pure-Rust editable text geometry implementing [`jian_core::render::TextGeometry`].
//!
//! Replaces `jian_skia::SkiaTextGeometry` using `parley::Layout`, `parley::Cursor`,
//! `parley::Selection`, and UAX #29 segmentation via `unicode-segmentation`.

use std::cell::RefCell;
use std::collections::HashMap;

use jian_core::geometry::{rect, Point, Rect};
use jian_core::layout::measure::{FontStyleKind, StyledRun};
use jian_core::render::{
    byte_to_utf16_offset, normalize_utf16_offset, utf16_len, utf16_to_byte_offset, FieldKey,
    Granularity, TextGeometry, TextRect, WritingDirection,
};
use parley::{Affinity, Cursor, Selection};
use unicode_segmentation::UnicodeSegmentation;

use crate::font_system::FontSystem;
use crate::layout::{ParagraphSpec, ShapedLayout, TextAlign, TextShaper};

const CARET_WIDTH: f32 = 1.0;

/// Paragraph inputs for one editable text field.
///
/// Mirrors `jian_skia::SkiaTextField` so host runtimes can swap backends
/// without changing field snapshot plumbing.
#[derive(Clone, Debug)]
pub struct JianTextField {
    pub text: String,
    pub bounds: Rect,
    pub text_origin: Point,
    pub max_width: f32,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyleKind,
    pub letter_spacing: f32,
    pub line_height: f32,
    /// `bounds` is the surface-space AABB when any ancestor is rotated.
    pub rotated_ancestor: bool,
}

impl JianTextField {
    pub fn new(text: impl Into<String>, bounds: Rect) -> Self {
        Self {
            text: text.into(),
            bounds,
            text_origin: bounds.origin,
            max_width: bounds.size.width,
            font_family: String::new(),
            font_size: 14.0,
            font_weight: 400,
            font_style: FontStyleKind::Normal,
            letter_spacing: 0.0,
            line_height: 0.0,
            rotated_ancestor: false,
        }
    }
}

struct FieldEntry {
    field: JianTextField,
    shaped: ShapedLayout,
}

/// Mutable editable-field registry implementing [`TextGeometry`].
pub struct JianTextGeometry {
    font_system: RefCell<FontSystem>,
    shaper: RefCell<TextShaper>,
    built_generation: RefCell<u64>,
    fields: RefCell<HashMap<FieldKey, FieldEntry>>,
}

impl JianTextGeometry {
    /// Create a new `JianTextGeometry` with platform system fonts enabled.
    pub fn new() -> Self {
        Self::with_font_system(FontSystem::new())
    }

    /// Create a deterministic `JianTextGeometry` without system font discovery.
    pub fn bundled_only() -> Self {
        Self::with_font_system(FontSystem::bundled_only())
    }

    /// Create a `JianTextGeometry` backed by a caller-supplied [`FontSystem`].
    pub fn with_font_system(font_system: FontSystem) -> Self {
        let gen = font_system.font_generation();
        Self {
            font_system: RefCell::new(font_system),
            shaper: RefCell::new(TextShaper::new()),
            built_generation: RefCell::new(gen),
            fields: RefCell::new(HashMap::new()),
        }
    }

    /// Access the underlying [`FontSystem`] mutably (for instance-local font
    /// registration).
    pub fn with_font_system_mut<T>(&self, f: impl FnOnce(&mut FontSystem) -> T) -> T {
        let mut fs = self.font_system.borrow_mut();
        f(&mut fs)
    }

    /// Insert or replace an editable field snapshot.
    pub fn set_field(&self, key: FieldKey, field: JianTextField) {
        self.refresh_if_stale();
        let shaped = self.shape_field(&field);
        self.fields
            .borrow_mut()
            .insert(key, FieldEntry { field, shaped });
    }

    /// Remove a tracked field snapshot.
    pub fn remove_field(&self, key: &FieldKey) -> bool {
        self.fields.borrow_mut().remove(key).is_some()
    }

    /// Clear all tracked field snapshots.
    pub fn clear(&self) {
        self.fields.borrow_mut().clear();
    }

    /// Return a cloned [`ShapedLayout`] for `key`, if registered.
    pub fn field_layout(&self, key: &FieldKey) -> Option<ShapedLayout> {
        self.with_entry(key, |entry| entry.shaped.clone())
    }

    /// Visual line range `(start_utf16, end_utf16)` at logical surface point `(x, y)`.
    pub fn line_range_at_point(&self, field: &FieldKey, x: f32, y: f32) -> Option<(u32, u32)> {
        self.with_entry(field, |entry| {
            if entry.field.text.is_empty() {
                return (0, 0);
            }
            let (local_x, local_y) = to_local_coords(entry, x, y);
            let sel = Selection::line_from_point(&entry.shaped.inner, local_x, local_y);
            let range = sel.text_range();
            (
                byte_to_utf16_offset(&entry.field.text, range.start),
                byte_to_utf16_offset(&entry.field.text, range.end),
            )
        })
    }

    /// Visual line range `(start_utf16, end_utf16)` containing `offset_utf16`.
    pub fn line_range_at_offset(&self, field: &FieldKey, offset_utf16: u32) -> Option<(u32, u32)> {
        self.with_entry(field, |entry| {
            let text = &entry.field.text;
            if text.is_empty() {
                return (0, 0);
            }
            let byte = utf16_to_byte_offset(text, offset_utf16);
            for (idx, line) in entry.shaped.lines().iter().enumerate() {
                let is_last = idx + 1 == entry.shaped.line_count();
                if (byte >= line.text_range.start && byte < line.text_range.end)
                    || (is_last && byte <= line.text_range.end)
                {
                    return (
                        byte_to_utf16_offset(text, line.text_range.start),
                        byte_to_utf16_offset(text, line.text_range.end),
                    );
                }
            }
            let total = utf16_len(text);
            (total, total)
        })
    }

    fn shape_field(&self, field: &JianTextField) -> ShapedLayout {
        let font_size = if field.font_size.is_finite() && field.font_size > 0.0 {
            field.font_size
        } else {
            14.0
        };
        let family = if field.font_family.is_empty() {
            None
        } else {
            Some(field.font_family.as_str())
        };
        let run = StyledRun {
            text: &field.text,
            font_family: family,
            font_size,
            font_weight: field.font_weight,
            font_style: field.font_style,
            letter_spacing: if field.letter_spacing.is_finite() {
                field.letter_spacing
            } else {
                0.0
            },
        };
        let max_width =
            (field.max_width.is_finite() && field.max_width > 0.0).then_some(field.max_width);
        let spec = ParagraphSpec {
            runs: std::slice::from_ref(&run),
            line_height: if field.line_height.is_finite() && field.line_height > 0.0 {
                field.line_height
            } else {
                0.0
            },
            max_width,
            align: TextAlign::Start,
            quantize: false,
        };
        let mut fs = self.font_system.borrow_mut();
        let mut shaper = self.shaper.borrow_mut();
        shaper.shape(&mut fs, &spec)
    }

    fn refresh_if_stale(&self) {
        let current = self.font_system.borrow().font_generation();
        if current == *self.built_generation.borrow() {
            return;
        }
        let mut fields = self.fields.borrow_mut();
        for entry in fields.values_mut() {
            entry.shaped = self.shape_field(&entry.field);
        }
        *self.built_generation.borrow_mut() = current;
    }

    fn with_entry<T>(&self, key: &FieldKey, query: impl FnOnce(&FieldEntry) -> T) -> Option<T> {
        self.refresh_if_stale();
        let fields = self.fields.borrow();
        fields.get(key).map(query)
    }
}

impl Default for JianTextGeometry {
    fn default() -> Self {
        Self::new()
    }
}

impl TextGeometry for JianTextGeometry {
    fn caret_rect(&self, field: &FieldKey, offset_utf16: u32) -> Option<Rect> {
        self.with_entry(field, |entry| compute_caret_rect(entry, offset_utf16))
    }

    fn rects_for_range(&self, field: &FieldKey, start: u32, end: u32) -> Vec<TextRect> {
        self.with_entry(field, |entry| compute_range_rects(entry, start, end))
            .unwrap_or_default()
    }

    fn position_at_point(&self, field: &FieldKey, x: f32, y: f32) -> Option<u32> {
        self.with_entry(field, |entry| compute_position_at_point(entry, x, y))
    }

    fn range_at_point(
        &self,
        field: &FieldKey,
        x: f32,
        y: f32,
        granularity: Granularity,
    ) -> Option<(u32, u32)> {
        self.with_entry(field, |entry| {
            let offset = compute_position_at_point(entry, x, y);
            boundary_at_offset(&entry.field.text, offset, granularity)
        })
    }
}

fn to_local_coords(entry: &FieldEntry, x: f32, y: f32) -> (f32, f32) {
    if entry.field.rotated_ancestor {
        let bounds = entry.field.bounds;
        let x_ratio = ((x - bounds.min_x()) / bounds.size.width.max(1.0)).clamp(0.0, 1.0);
        let y_ratio = ((y - bounds.min_y()) / bounds.size.height.max(1.0)).clamp(0.0, 1.0);
        (
            x_ratio * entry.field.max_width.max(1.0),
            y_ratio * entry.shaped.height().max(1.0),
        )
    } else {
        (x - entry.field.text_origin.x, y - entry.field.text_origin.y)
    }
}

fn compute_caret_rect(entry: &FieldEntry, requested_utf16: u32) -> Rect {
    if entry.field.rotated_ancestor {
        return entry.field.bounds;
    }
    let text = &entry.field.text;
    let origin = entry.field.text_origin;
    if text.is_empty() {
        return rect(
            origin.x,
            origin.y,
            CARET_WIDTH,
            entry.field.font_size.max(1.0),
        );
    }

    let offset_utf16 = normalize_utf16_offset(text, requested_utf16);
    let byte_idx = utf16_to_byte_offset(text, offset_utf16);
    let affinity = if byte_idx < text.len() {
        Affinity::Downstream
    } else {
        Affinity::Upstream
    };
    let cursor = Cursor::from_byte_index(&entry.shaped.inner, byte_idx, affinity);
    let bb = cursor.geometry(&entry.shaped.inner, CARET_WIDTH);
    let height = ((bb.y1 - bb.y0) as f32).max(1.0);

    rect(
        origin.x + bb.x0 as f32,
        origin.y + bb.y0 as f32,
        CARET_WIDTH,
        height,
    )
}

fn compute_range_rects(
    entry: &FieldEntry,
    requested_start: u32,
    requested_end: u32,
) -> Vec<TextRect> {
    let text = &entry.field.text;
    let mut start = normalize_utf16_offset(text, requested_start);
    let mut end = normalize_utf16_offset(text, requested_end);
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }
    if start == end || text.is_empty() {
        return Vec::new();
    }

    let start_byte = utf16_to_byte_offset(text, start);
    let end_byte = utf16_to_byte_offset(text, end);

    let anchor = Cursor::from_byte_index(&entry.shaped.inner, start_byte, Affinity::Downstream);
    let focus = Cursor::from_byte_index(&entry.shaped.inner, end_byte, Affinity::Upstream);
    let selection = Selection::new(anchor, focus);
    let raw_rects = selection.geometry(&entry.shaped.inner);

    if entry.field.rotated_ancestor {
        let direction = raw_rects
            .first()
            .map(|&(_, line_idx)| line_writing_direction(entry, line_idx))
            .unwrap_or_else(|| paragraph_direction(&entry.shaped));
        return vec![TextRect {
            rect: entry.field.bounds,
            writing_direction: direction,
        }];
    }

    let origin = entry.field.text_origin;
    raw_rects
        .into_iter()
        .map(|(bb, line_idx)| TextRect {
            rect: rect(
                origin.x + bb.x0 as f32,
                origin.y + bb.y0 as f32,
                ((bb.x1 - bb.x0) as f32).max(0.0),
                ((bb.y1 - bb.y0) as f32).max(1.0),
            ),
            writing_direction: line_writing_direction(entry, line_idx),
        })
        .collect()
}

fn paragraph_direction(layout: &ShapedLayout) -> WritingDirection {
    if layout.is_rtl() {
        WritingDirection::RightToLeft
    } else {
        WritingDirection::LeftToRight
    }
}

fn line_writing_direction(entry: &FieldEntry, line_idx: usize) -> WritingDirection {
    if let Some(line) = entry.shaped.lines().get(line_idx) {
        if let Some(run) = line.runs.first() {
            return if run.is_rtl {
                WritingDirection::RightToLeft
            } else {
                WritingDirection::LeftToRight
            };
        }
    }
    paragraph_direction(&entry.shaped)
}

fn compute_position_at_point(entry: &FieldEntry, x: f32, y: f32) -> u32 {
    if entry.field.text.is_empty() {
        return 0;
    }
    let (local_x, local_y) = to_local_coords(entry, x, y);
    let cursor = Cursor::from_point(&entry.shaped.inner, local_x, local_y);
    let utf16 = byte_to_utf16_offset(&entry.field.text, cursor.index());
    normalize_utf16_offset(&entry.field.text, utf16)
}

fn boundary_at_offset(text: &str, offset: u32, granularity: Granularity) -> (u32, u32) {
    if text.is_empty() {
        return (0, 0);
    }
    let byte = utf16_to_byte_offset(text, offset);
    let segment = match granularity {
        Granularity::Character => text.grapheme_indices(true).find_map(|(start, value)| {
            segment_contains(start, value.len(), byte, text.len()).then_some((start, value.len()))
        }),
        Granularity::Word => text.split_word_bound_indices().find_map(|(start, value)| {
            segment_contains(start, value.len(), byte, text.len()).then_some((start, value.len()))
        }),
    }
    .or_else(|| match granularity {
        Granularity::Character => text
            .grapheme_indices(true)
            .next_back()
            .map(|(start, value)| (start, value.len())),
        Granularity::Word => text
            .split_word_bound_indices()
            .next_back()
            .map(|(start, value)| (start, value.len())),
    })
    .unwrap_or((0, 0));

    (
        byte_to_utf16_offset(text, segment.0),
        byte_to_utf16_offset(text, segment.0 + segment.1),
    )
}

fn segment_contains(start: usize, length: usize, position: usize, text_len: usize) -> bool {
    let end = start + length;
    (start <= position && position < end) || (position == text_len && end == text_len)
}
