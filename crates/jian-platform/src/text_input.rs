//! Bidirectional UTF-16 [`TextInputClient`] contract and reference
//! [`BufferTextInputClient`] implementation.
//!
//! Modeled after GPUI's `EntityInputHandler` and aligned with `jian-engine-ffi`'s
//! `ime.rs` / `text.rs` UTF-16 indexing model so iOS `UITextInput`, Android
//! `InputConnection`, HarmonyOS `InputMethodController`, and Web IME proxies
//! share one lossless bidirectional protocol.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::error::TextInputError;

/// Maximum nested edit batch depth (matching `jian-engine-ffi`).
pub const MAX_EDIT_BATCH_DEPTH: u8 = 64;

/// Default surrounding-text window cap in UTF-16 code units.
pub const SURROUNDING_WINDOW_UTF16: u32 = 4096;

/// Semantic keyboard kind for focused editable fields.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum InputKind {
    #[default]
    Text,
    Number,
    Secure,
}

/// Platform return-key label hint.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum ReturnKeyHint {
    #[default]
    Default,
    Done,
    Go,
    Next,
    Search,
    Send,
}

/// Engine-initiated IME handshake operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum ImeControlOp {
    Commit,
    Cancel,
    Dismiss,
}

/// UTF-16 selection range preserving selection direction (`reversed == true`
/// means the active caret is at `range.start`, matching GPUI `UTF16Selection`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SelectionRange {
    pub range: Range<u32>,
    pub reversed: bool,
}

impl SelectionRange {
    /// Collapsed caret at `offset_utf16`.
    pub const fn caret(offset_utf16: u32) -> Self {
        Self {
            range: offset_utf16..offset_utf16,
            reversed: false,
        }
    }

    /// Selection defined by anchor and focus UTF-16 offsets.
    pub const fn from_anchor_focus(anchor: u32, focus: u32) -> Self {
        if anchor <= focus {
            Self {
                range: anchor..focus,
                reversed: false,
            }
        } else {
            Self {
                range: focus..anchor,
                reversed: true,
            }
        }
    }

    /// Active caret (focus) UTF-16 offset.
    pub const fn focus(&self) -> u32 {
        if self.reversed {
            self.range.start
        } else {
            self.range.end
        }
    }

    /// Anchor UTF-16 offset.
    pub const fn anchor(&self) -> u32 {
        if self.reversed {
            self.range.end
        } else {
            self.range.start
        }
    }
}

/// Surface-logical bounding rectangle for caret placement, candidate window
/// anchoring, and selection overlays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Borrowed/owned surrounding text slice with absolute UTF-16 offsets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SurroundingTextWindow {
    pub text: String,
    pub window_start_utf16: u32,
    pub selection: SelectionRange,
    pub marked: Option<Range<u32>>,
}

/// Total UTF-16 code-unit length of `text`.
pub fn utf16_len(text: &str) -> u32 {
    text.chars()
        .map(|ch| ch.len_utf16() as u32)
        .fold(0_u32, u32::saturating_add)
}

/// Clamp `offset` to `utf16_len(text)` and snap any surrogate-pair interior
/// offset down to the pair's start.
pub fn normalize_utf16_offset(text: &str, offset: u32) -> u32 {
    let target = offset.min(utf16_len(text));
    let mut current = 0_u32;
    for ch in text.chars() {
        let next = current.saturating_add(ch.len_utf16() as u32);
        if target < next {
            return current;
        }
        if target == next {
            return next;
        }
        current = next;
    }
    current
}

/// Normalize and order a UTF-16 range, snapping surrogate interiors to valid
/// Unicode scalar boundaries.
pub fn normalize_utf16_range(text: &str, range: Range<u32>) -> Range<u32> {
    let a = normalize_utf16_offset(text, range.start);
    let b = normalize_utf16_offset(text, range.end);
    if a <= b {
        a..b
    } else {
        b..a
    }
}

/// Convert a UTF-16 code-unit offset to a UTF-8 byte boundary.
pub fn utf16_to_byte_offset(text: &str, offset: u32) -> usize {
    let target = normalize_utf16_offset(text, offset);
    let mut utf16 = 0_u32;
    for (byte, ch) in text.char_indices() {
        if utf16 == target {
            return byte;
        }
        utf16 = utf16.saturating_add(ch.len_utf16() as u32);
    }
    text.len()
}

/// Convert a UTF-8 byte offset to a UTF-16 code-unit offset, snapping byte
/// interiors down to the character start.
pub fn byte_to_utf16_offset(text: &str, byte: usize) -> u32 {
    let target = byte.min(text.len());
    let mut utf16 = 0_u32;
    for (index, ch) in text.char_indices() {
        if index >= target || index + ch.len_utf8() > target {
            break;
        }
        utf16 = utf16.saturating_add(ch.len_utf16() as u32);
    }
    utf16
}

/// Bidirectional UTF-16 text input protocol modeled after GPUI's
/// `EntityInputHandler` and `jian-engine-ffi`.
pub trait TextInputClient {
    /// Read the text inside `range_utf16`.
    ///
    /// If `range_utf16` had to be clamped or snapped away from a surrogate pair
    /// interior, implementations write the effective UTF-16 range into
    /// `adjusted_range`.
    fn text_for_range(
        &self,
        range_utf16: Range<u32>,
        adjusted_range: &mut Option<Range<u32>>,
    ) -> Result<String, TextInputError>;

    /// Return the current UTF-16 selection range.
    ///
    /// When `ignore_disabled_input` is `false` and the field is unfocused or
    /// disabled, returns `Ok(None)`.
    fn selected_text_range(
        &self,
        ignore_disabled_input: bool,
    ) -> Result<Option<SelectionRange>, TextInputError>;

    /// Return the active IME composition (marked / preedit) UTF-16 range, if
    /// any.
    fn marked_text_range(&self) -> Result<Option<Range<u32>>, TextInputError>;

    /// Commit any marked text in place without changing its characters and
    /// clear the marked range.
    fn unmark_text(&mut self) -> Result<(), TextInputError>;

    /// Replace `range_utf16` (or the marked range if present, otherwise the
    /// current selection when `range_utf16` is `None`) with `text` and clear
    /// any marked range.
    ///
    /// Supports Android `deleteSurroundingText`, autocorrect replacements, and
    /// plain IME commits.
    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<u32>>,
        text: &str,
    ) -> Result<(), TextInputError>;

    /// Replace `range_utf16` (or the marked/selected range when `None`) with
    /// `new_text`, mark the newly inserted span as the active IME composition
    /// (unless `new_text` is empty), and optionally place the selection inside
    /// the marked text using `new_selected_range_utf16` (relative to the start
    /// of `new_text`).
    ///
    /// Supports CJK composition, glide typing, voice dictation, and
    /// `setComposingRegion`.
    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<u32>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<u32>>,
    ) -> Result<(), TextInputError>;

    /// Return the bounding rectangle in surface-logical coordinates covering
    /// `range_utf16`, used to anchor IME candidate windows and selection
    /// handles.
    fn bounds_for_range(
        &self,
        range_utf16: Range<u32>,
    ) -> Result<Option<InputRect>, TextInputError>;

    /// Android `InputConnection.deleteSurroundingText`: delete `before_utf16`
    /// code units immediately before the selection start and `after_utf16` code
    /// units immediately after the selection end without deleting the selection
    /// itself.
    fn delete_surrounding_text(
        &mut self,
        before_utf16: u32,
        after_utf16: u32,
    ) -> Result<(), TextInputError> {
        let Some(sel) = self.selected_text_range(false)? else {
            return Err(TextInputError::NoFocusedField);
        };
        // Delete the trailing span first so leading offsets remain valid.
        if after_utf16 > 0 {
            let after_end = sel.range.end.saturating_add(after_utf16);
            let mut adjusted = None;
            let _ = self.text_for_range(sel.range.end..after_end, &mut adjusted)?;
            let delete_after = adjusted.unwrap_or(sel.range.end..after_end);
            if delete_after.start < delete_after.end {
                self.replace_text_in_range(Some(delete_after), "")?;
            }
        }
        if before_utf16 > 0 {
            let before_start = sel.range.start.saturating_sub(before_utf16);
            let mut adjusted = None;
            let _ = self.text_for_range(before_start..sel.range.start, &mut adjusted)?;
            let delete_before = adjusted.unwrap_or(before_start..sel.range.start);
            if delete_before.start < delete_before.end {
                self.replace_text_in_range(Some(delete_before), "")?;
            }
        }
        Ok(())
    }

    /// Android `InputConnection.setComposingRegion`: mark an existing durable
    /// UTF-16 range as the active composition without altering its text.
    fn set_composing_region(&mut self, range_utf16: Range<u32>) -> Result<(), TextInputError> {
        let mut adjusted = None;
        let existing = self.text_for_range(range_utf16.clone(), &mut adjusted)?;
        let effective = adjusted.unwrap_or(range_utf16);
        let len = utf16_len(&existing);
        self.replace_and_mark_text_in_range(Some(effective), &existing, Some(len..len))
    }

    /// Update the active UTF-16 selection.
    fn set_selected_range(&mut self, selection: SelectionRange) -> Result<(), TextInputError>;

    /// Begin a coalesced edit batch (matching Android `beginBatchEdit` and
    /// `jian_text_batch_begin`).
    fn begin_edit_batch(&mut self) -> Result<(), TextInputError>;

    /// End a coalesced edit batch.
    fn end_edit_batch(&mut self) -> Result<(), TextInputError>;
}

/// Complete, tested in-memory reference implementation of [`TextInputClient`].
#[derive(Clone, Debug)]
pub struct BufferTextInputClient {
    text: String,
    focused: bool,
    input_kind: InputKind,
    return_key_hint: ReturnKeyHint,
    selection: SelectionRange,
    marked: Option<Range<u32>>,
    origin: (f32, f32),
    glyph_advance: f32,
    line_height: f32,
    batch_depth: u8,
    deferred_change: bool,
    change_notifications: u64,
}

impl Default for BufferTextInputClient {
    fn default() -> Self {
        Self::new()
    }
}

impl BufferTextInputClient {
    /// Create an unfocused empty buffer client with deterministic metrics
    /// (`glyph_advance = 8.0`, `line_height = 20.0`).
    pub fn new() -> Self {
        Self {
            text: String::new(),
            focused: false,
            input_kind: InputKind::Text,
            return_key_hint: ReturnKeyHint::Default,
            selection: SelectionRange::caret(0),
            marked: None,
            origin: (0.0, 0.0),
            glyph_advance: 8.0,
            line_height: 20.0,
            batch_depth: 0,
            deferred_change: false,
            change_notifications: 0,
        }
    }

    /// Create a focused client pre-populated with `initial` text and caret at
    /// the end.
    pub fn focused_with_text(initial: impl Into<String>) -> Self {
        let text = initial.into();
        let end = utf16_len(&text);
        let mut client = Self::new();
        client.text = text;
        client.focused = true;
        client.selection = SelectionRange::caret(end);
        client
    }

    /// Configure field layout metrics used by [`Self::bounds_for_range`].
    pub fn set_layout_metrics(&mut self, origin: (f32, f32), glyph_advance: f32, line_height: f32) {
        self.origin = origin;
        self.glyph_advance = glyph_advance.max(1.0);
        self.line_height = line_height.max(1.0);
    }

    /// Set input focus state and field metadata.
    pub fn set_focus(&mut self, focused: bool, kind: InputKind, return_hint: ReturnKeyHint) {
        self.focused = focused;
        self.input_kind = kind;
        self.return_key_hint = return_hint;
        if !focused {
            self.marked = None;
            self.batch_depth = 0;
            self.deferred_change = false;
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn input_kind(&self) -> InputKind {
        self.input_kind
    }

    pub fn return_key_hint(&self) -> ReturnKeyHint {
        self.return_key_hint
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn change_notifications(&self) -> u64 {
        self.change_notifications
    }

    /// Snapshot a bounded surrounding-text window centered around the active
    /// selection focus (mirroring `jian_text_get_state`).
    pub fn surrounding_window(
        &self,
        cap_utf16: u32,
    ) -> Result<SurroundingTextWindow, TextInputError> {
        self.require_focus()?;
        let total = utf16_len(&self.text);
        let cap = cap_utf16.max(1);
        let (window_start, window_end) = if total <= cap {
            (0, total)
        } else {
            let focus = self.selection.focus();
            let start = normalize_utf16_offset(&self.text, focus.saturating_sub(cap / 2));
            let end = normalize_utf16_offset(&self.text, start.saturating_add(cap));
            let start = if end == total {
                normalize_utf16_offset(&self.text, total.saturating_sub(cap))
            } else {
                start
            };
            let end = normalize_utf16_offset(&self.text, start.saturating_add(cap));
            (start, end)
        };
        let start_b = utf16_to_byte_offset(&self.text, window_start);
        let end_b = utf16_to_byte_offset(&self.text, window_end);
        Ok(SurroundingTextWindow {
            text: self.text[start_b..end_b].to_owned(),
            window_start_utf16: window_start,
            selection: self.selection.clone(),
            marked: self.marked.clone(),
        })
    }

    fn require_focus(&self) -> Result<(), TextInputError> {
        if self.focused {
            Ok(())
        } else {
            Err(TextInputError::NoFocusedField)
        }
    }

    fn notify_text_changed(&mut self) {
        if self.batch_depth > 0 {
            self.deferred_change = true;
        } else {
            self.change_notifications += 1;
        }
    }

    fn resolve_target_range(&self, range_utf16: Option<Range<u32>>) -> Range<u32> {
        let raw = range_utf16
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.range.clone());
        normalize_utf16_range(&self.text, raw)
    }

    fn splice_range(&mut self, range_utf16: Range<u32>, replacement: &str) -> (u32, u32) {
        let start_b = utf16_to_byte_offset(&self.text, range_utf16.start);
        let end_b = utf16_to_byte_offset(&self.text, range_utf16.end);
        self.text.replace_range(start_b..end_b, replacement);
        let inserted_utf16 = utf16_len(replacement);
        (
            range_utf16.start,
            range_utf16.start.saturating_add(inserted_utf16),
        )
    }

    fn position_for_utf16_offset(&self, offset_utf16: u32) -> (f32, f32) {
        let byte = utf16_to_byte_offset(&self.text, offset_utf16);
        let prefix = &self.text[..byte];
        let mut line = 0_u32;
        let mut col = 0_u32;
        for ch in prefix.chars() {
            if ch == '\n' {
                line += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        (
            self.origin.0 + col as f32 * self.glyph_advance,
            self.origin.1 + line as f32 * self.line_height,
        )
    }
}

impl TextInputClient for BufferTextInputClient {
    fn text_for_range(
        &self,
        range_utf16: Range<u32>,
        adjusted_range: &mut Option<Range<u32>>,
    ) -> Result<String, TextInputError> {
        self.require_focus()?;
        let normalized = normalize_utf16_range(&self.text, range_utf16.clone());
        if normalized != range_utf16 {
            *adjusted_range = Some(normalized.clone());
        } else {
            *adjusted_range = None;
        }
        let start_b = utf16_to_byte_offset(&self.text, normalized.start);
        let end_b = utf16_to_byte_offset(&self.text, normalized.end);
        Ok(self.text[start_b..end_b].to_owned())
    }

    fn selected_text_range(
        &self,
        ignore_disabled_input: bool,
    ) -> Result<Option<SelectionRange>, TextInputError> {
        if !self.focused && !ignore_disabled_input {
            return Ok(None);
        }
        Ok(Some(self.selection.clone()))
    }

    fn marked_text_range(&self) -> Result<Option<Range<u32>>, TextInputError> {
        self.require_focus()?;
        Ok(self.marked.clone())
    }

    fn unmark_text(&mut self) -> Result<(), TextInputError> {
        self.require_focus()?;
        if self.marked.take().is_some() {
            self.notify_text_changed();
        }
        Ok(())
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<u32>>,
        text: &str,
    ) -> Result<(), TextInputError> {
        self.require_focus()?;
        let explicit_range = range_utf16.is_some();
        let target = self.resolve_target_range(range_utf16);
        let old_len = target.end.saturating_sub(target.start);
        let old_selection = self.selection.clone();
        let (ins_start, ins_end) = self.splice_range(target.clone(), text);
        let new_len = ins_end.saturating_sub(ins_start);
        self.marked = None;

        // If an explicit non-overlapping range was replaced (such as
        // `deleteSurroundingText` or background autocorrect), preserve the
        // existing selection shifted by the length delta. Otherwise place the
        // caret at the end of the inserted text.
        if explicit_range && old_selection.range.start >= target.end {
            let delta = new_len as i64 - old_len as i64;
            let shift = |v: u32| (v as i64 + delta).max(0) as u32;
            self.selection = SelectionRange {
                range: shift(old_selection.range.start)..shift(old_selection.range.end),
                reversed: old_selection.reversed,
            };
        } else if explicit_range && old_selection.range.end <= target.start {
            self.selection = old_selection;
        } else {
            self.selection = SelectionRange::caret(ins_end);
        }
        self.notify_text_changed();
        Ok(())
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<u32>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<u32>>,
    ) -> Result<(), TextInputError> {
        self.require_focus()?;
        let target = self.resolve_target_range(range_utf16);
        let (ins_start, ins_end) = self.splice_range(target, new_text);
        if new_text.is_empty() {
            self.marked = None;
            self.selection = SelectionRange::caret(ins_start);
        } else {
            self.marked = Some(ins_start..ins_end);
            let sel = match new_selected_range_utf16 {
                Some(rel) => {
                    let norm_rel = normalize_utf16_range(new_text, rel);
                    SelectionRange {
                        range: (ins_start + norm_rel.start)..(ins_start + norm_rel.end),
                        reversed: false,
                    }
                }
                None => SelectionRange::caret(ins_end),
            };
            self.selection = sel;
        }
        self.notify_text_changed();
        Ok(())
    }

    fn bounds_for_range(
        &self,
        range_utf16: Range<u32>,
    ) -> Result<Option<InputRect>, TextInputError> {
        self.require_focus()?;
        let norm = normalize_utf16_range(&self.text, range_utf16);
        let (sx, sy) = self.position_for_utf16_offset(norm.start);
        let (ex, ey) = self.position_for_utf16_offset(norm.end);
        let width = if (ey - sy).abs() < f32::EPSILON {
            (ex - sx).max(1.0)
        } else {
            // Multi-line range: cover from start column to the rightmost edge
            // of the range span.
            (ex.max(sx) - sx).max(self.glyph_advance)
        };
        let height = (ey - sy).max(0.0) + self.line_height;
        Ok(Some(InputRect {
            x: sx,
            y: sy,
            width,
            height,
        }))
    }

    fn set_selected_range(&mut self, selection: SelectionRange) -> Result<(), TextInputError> {
        self.require_focus()?;
        let norm = normalize_utf16_range(&self.text, selection.range);
        self.selection = SelectionRange {
            range: norm,
            reversed: selection.reversed,
        };
        self.notify_text_changed();
        Ok(())
    }

    fn begin_edit_batch(&mut self) -> Result<(), TextInputError> {
        self.require_focus()?;
        if self.batch_depth >= MAX_EDIT_BATCH_DEPTH {
            return Err(TextInputError::BatchDepthExceeded(MAX_EDIT_BATCH_DEPTH));
        }
        self.batch_depth += 1;
        Ok(())
    }

    fn end_edit_batch(&mut self) -> Result<(), TextInputError> {
        self.require_focus()?;
        if self.batch_depth == 0 {
            return Err(TextInputError::BatchUnderflow);
        }
        self.batch_depth -= 1;
        if self.batch_depth == 0 && self.deferred_change {
            self.deferred_change = false;
            self.change_notifications += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autocorrect_replaces_preceding_word_and_preserves_trailing_caret() {
        let mut client = BufferTextInputClient::focused_with_text("teh quick ");
        assert_eq!(
            client.selected_text_range(false).unwrap(),
            Some(SelectionRange::caret(10))
        );

        let mut adjusted = None;
        assert_eq!(client.text_for_range(0..3, &mut adjusted).unwrap(), "teh");
        assert_eq!(adjusted, None);

        client.replace_text_in_range(Some(0..3), "the").unwrap();
        assert_eq!(client.text(), "the quick ");
        assert_eq!(
            client.selected_text_range(false).unwrap(),
            Some(SelectionRange::caret(10))
        );
    }

    #[test]
    fn delete_surrounding_text_handles_utf16_surrogate_pairs() {
        // "A😀中B": A(1) + 😀(2) + 中(1) + B(1) = 5 UTF-16 code units.
        let mut client = BufferTextInputClient::focused_with_text("A😀中B");
        assert_eq!(utf16_len(client.text()), 5);

        // Place caret between 😀 (1..3) and 中 (3..4) -> offset 3.
        client.set_selected_range(SelectionRange::caret(3)).unwrap();
        // Delete 2 UTF-16 units before (the whole 😀 surrogate pair) and 1 after (中).
        client.delete_surrounding_text(2, 1).unwrap();
        assert_eq!(client.text(), "AB");
        assert_eq!(
            client.selected_text_range(false).unwrap(),
            Some(SelectionRange::caret(1))
        );
    }

    #[test]
    fn surrogate_interior_offsets_snap_safely_and_report_adjusted_range() {
        let client = BufferTextInputClient::focused_with_text("A😀中");
        // Offset 2 sits inside the surrogate pair for 😀 (1..3); snaps down to 1.
        let mut adjusted = None;
        let slice = client.text_for_range(2..4, &mut adjusted).unwrap();
        assert_eq!(slice, "😀中");
        assert_eq!(adjusted, Some(1..4));
    }

    #[test]
    fn cjk_composition_and_set_composing_region_lifecycle() {
        let mut client = BufferTextInputClient::focused_with_text("Hello ");
        assert_eq!(client.marked_text_range().unwrap(), None);

        // Start CJK preedit: "ni" -> "ni hao" with inner selection at end.
        client
            .replace_and_mark_text_in_range(None, "ni", Some(2..2))
            .unwrap();
        assert_eq!(client.text(), "Hello ni");
        assert_eq!(client.marked_text_range().unwrap(), Some(6..8));

        client
            .replace_and_mark_text_in_range(None, "nihao", Some(2..5))
            .unwrap();
        assert_eq!(client.text(), "Hello nihao");
        assert_eq!(client.marked_text_range().unwrap(), Some(6..11));
        assert_eq!(
            client.selected_text_range(false).unwrap(),
            Some(SelectionRange {
                range: 8..11,
                reversed: false
            })
        );

        // Commit candidate "你好".
        client.replace_text_in_range(None, "你好").unwrap();
        assert_eq!(client.text(), "Hello 你好");
        assert_eq!(client.marked_text_range().unwrap(), None);
        assert_eq!(
            client.selected_text_range(false).unwrap(),
            Some(SelectionRange::caret(8))
        );

        // Re-open durable "你好" via setComposingRegion and replace with "您好".
        client.set_composing_region(6..8).unwrap();
        assert_eq!(client.marked_text_range().unwrap(), Some(6..8));
        client.replace_text_in_range(None, "您好").unwrap();
        assert_eq!(client.text(), "Hello 您好");
        assert_eq!(client.marked_text_range().unwrap(), None);
    }

    #[test]
    fn batch_edits_coalesce_notifications_and_enforce_limits() {
        let mut client = BufferTextInputClient::focused_with_text("");
        assert_eq!(client.change_notifications(), 0);

        client.begin_edit_batch().unwrap();
        client.replace_text_in_range(None, "foo").unwrap();
        client.replace_text_in_range(None, "bar").unwrap();
        assert_eq!(client.change_notifications(), 0);
        client.end_edit_batch().unwrap();
        assert_eq!(client.change_notifications(), 1);
        assert_eq!(client.text(), "foobar");
        assert_eq!(client.end_edit_batch(), Err(TextInputError::BatchUnderflow));
    }

    #[test]
    fn bounds_for_range_tracks_multiline_caret_and_selection() {
        let mut client = BufferTextInputClient::focused_with_text("abc\ndef");
        client.set_layout_metrics((10.0, 20.0), 8.0, 24.0);

        // "def" starts at UTF-16 offset 4 (line 1, col 0).
        let rect = client.bounds_for_range(4..7).unwrap().unwrap();
        assert_eq!(
            rect,
            InputRect {
                x: 10.0,
                y: 44.0,
                width: 24.0,
                height: 24.0,
            }
        );

        // Multiline span from col 1 on line 0 to col 2 on line 1.
        let multi = client.bounds_for_range(1..6).unwrap().unwrap();
        assert_eq!(multi.x, 18.0);
        assert_eq!(multi.y, 20.0);
        assert_eq!(multi.height, 48.0);
    }
}
