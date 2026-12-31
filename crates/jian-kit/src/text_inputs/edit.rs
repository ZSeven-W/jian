use super::*;
use jian_core::render::{byte_to_utf16_offset, utf16_len};
use std::collections::VecDeque;
use std::sync::Arc;
use unicode_segmentation::GraphemeCursor;

fn previous(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .prev_boundary(text, 0)
        .expect("complete string")
        .unwrap_or(0)
}

fn next(text: &str, at: usize) -> usize {
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .expect("complete string")
        .unwrap_or(text.len())
}

fn boundary(text: &str, at: usize, forward: bool) -> usize {
    if GraphemeCursor::new(at, text.len(), true)
        .is_boundary(text, 0)
        .expect("complete string")
    {
        at
    } else if forward {
        next(text, at)
    } else {
        previous(text, at)
    }
}

fn snap(text: &str, offset: u32) -> u32 {
    let pos = utf16_to_byte_offset(text, offset);
    byte_to_utf16_offset(text, boundary(text, pos, false))
}

// Store only the changed range. View snapshots share immutable history.
#[derive(Clone, Debug)]
struct Change {
    at: usize,
    before: (u32, u32),
    end: u32,
    removed: Box<str>,
    inserted: Box<str>,
}
#[derive(Clone, Debug, Default)]
struct History {
    edits: Arc<VecDeque<Change>>,
    cursor: usize,
    bytes: usize,
}

impl History {
    fn save(&mut self, removed: &str, inserted: &str, at: usize, before: (u32, u32)) -> bool {
        const LIMIT: usize = 1024 * 1024;
        let size = removed.len() + inserted.len();
        if size > LIMIT {
            *self = Self::default();
            return false;
        }
        let edits = Arc::make_mut(&mut self.edits);
        for old in edits.drain(self.cursor..) {
            self.bytes -= old.removed.len() + old.inserted.len();
        }
        while self.bytes + size > LIMIT || edits.len() >= 128 {
            let old = edits.pop_front().unwrap();
            self.bytes -= old.removed.len() + old.inserted.len();
        }
        edits.push_back(Change {
            at,
            before,
            end: 0,
            removed: removed.into(),
            inserted: inserted.into(),
        });
        self.cursor = edits.len();
        self.bytes += size;
        true
    }
    fn set_end(&mut self, end: u32) {
        Arc::make_mut(&mut self.edits).back_mut().unwrap().end = end;
    }
    fn undo(&mut self) -> Option<&Change> {
        self.cursor = self.cursor.checked_sub(1)?;
        self.edits.get(self.cursor)
    }
    fn redo(&mut self) -> Option<&Change> {
        let edit = self.edits.get(self.cursor)?;
        self.cursor += 1;
        Some(edit)
    }
}

/// Reactive UTF-16 editing state for [`Input`] (Component 3).
#[derive(Debug, Clone)]
pub struct InputState {
    pub(super) value: String,
    pub(super) placeholder: String,
    anchor_utf16: u32,
    pub(super) focus_utf16: u32,
    pub(super) focus_handle: FocusHandle,
    history: History,
}

impl InputState {
    pub fn new(initial: impl Into<String>) -> Self {
        let value = initial.into();
        let end = utf16_len(&value);
        Self {
            value,
            placeholder: String::new(),
            anchor_utf16: end,
            focus_utf16: end,
            focus_handle: FocusHandle::new(),
            history: History::default(),
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn selection_utf16(&self) -> (u32, u32) {
        (self.anchor_utf16, self.focus_utf16)
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.history = History::default();
        let end = utf16_len(&self.value);
        self.anchor_utf16 = end;
        self.focus_utf16 = end;
    }

    pub fn set_selection_utf16(&mut self, anchor: u32, focus: u32) {
        self.anchor_utf16 = snap(&self.value, anchor);
        self.focus_utf16 = snap(&self.value, focus);
    }

    pub fn select_all(&mut self) {
        self.anchor_utf16 = 0;
        self.focus_utf16 = utf16_len(&self.value);
    }

    pub fn selected_text(&self) -> &str {
        let (lo, hi) = self.ordered_byte_selection();
        &self.value[lo..hi]
    }

    fn ordered_byte_selection(&self) -> (usize, usize) {
        let lo_u16 = self.anchor_utf16.min(self.focus_utf16);
        let hi_u16 = self.anchor_utf16.max(self.focus_utf16);
        let lo = utf16_to_byte_offset(&self.value, lo_u16);
        let hi = if hi_u16 == lo_u16 {
            lo
        } else {
            utf16_to_byte_offset(&self.value, hi_u16)
        };
        (lo, hi)
    }

    /// Insert text as one undoable edit, including an entire IME commit.
    pub fn insert_str(&mut self, text: &str) {
        let (lo, hi) = self.ordered_byte_selection();
        self.replace(lo, hi, text);
    }

    pub(super) fn commit(&mut self, text: &str, multiline: bool) -> bool {
        if text.is_empty() {
            return false;
        }
        if !text.contains(['\t', '\r', '\n']) {
            self.insert_str(text);
        } else {
            let mut s = String::with_capacity(text.len());
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                let c = if c == '\r' {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    '\n'
                } else {
                    c
                };
                s.push(if !multiline && matches!(c, '\t' | '\n') {
                    ' '
                } else {
                    c
                });
            }
            self.insert_str(&s);
        }
        true
    }

    fn replace(&mut self, lo: usize, hi: usize, text: &str) {
        if lo == hi && text.is_empty() {
            return;
        }
        let before = self.selection_utf16();
        let change = self.history.save(&self.value[lo..hi], text, lo, before);
        self.value.replace_range(lo..hi, text);
        // An insertion can join the following combining mark or ZWJ sequence.
        let end = boundary(&self.value, lo + text.len(), true);
        self.move_to(end, false);
        if change {
            let after = self.focus_utf16;
            self.history.set_end(after);
        }
    }

    /// Revert one complete edit and restore its original selection.
    pub fn undo(&mut self) -> bool {
        let Some(change) = self.history.undo() else {
            return false;
        };
        let at = change.at;
        self.value
            .replace_range(at..at + change.inserted.len(), &change.removed);
        (self.anchor_utf16, self.focus_utf16) = change.before;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(change) = self.history.redo() else {
            return false;
        };
        let at = change.at;
        self.value
            .replace_range(at..at + change.removed.len(), &change.inserted);
        self.anchor_utf16 = change.end;
        self.focus_utf16 = change.end;
        true
    }

    pub fn backspace(&mut self) {
        let (lo, hi) = self.ordered_byte_selection();
        let start = if lo == hi {
            previous(&self.value, lo)
        } else {
            lo
        };
        self.replace(start, hi, "");
    }

    pub fn delete_forward(&mut self) {
        let (lo, hi) = self.ordered_byte_selection();
        let end = if lo == hi { next(&self.value, hi) } else { hi };
        self.replace(lo, end, "");
    }

    pub(super) fn move_to(&mut self, byte: usize, extend: bool) {
        self.focus_utf16 = byte_to_utf16_offset(&self.value, byte);
        if !extend {
            self.anchor_utf16 = self.focus_utf16;
        }
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        let pos = utf16_to_byte_offset(&self.value, self.focus_utf16);
        let at = if !extend_selection && self.anchor_utf16 != self.focus_utf16 {
            self.ordered_byte_selection().0
        } else {
            previous(&self.value, pos)
        };
        self.move_to(at, extend_selection);
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        let pos = utf16_to_byte_offset(&self.value, self.focus_utf16);
        let at = if !extend_selection && self.anchor_utf16 != self.focus_utf16 {
            self.ordered_byte_selection().1
        } else {
            next(&self.value, pos)
        };
        self.move_to(at, extend_selection);
    }

    pub(super) fn handle_key_event(&mut self, key: &str, raw_key: &str, mods: Modifiers) -> bool {
        let shift = mods.contains(Modifiers::SHIFT);
        let command = mods.intersects(Modifiers::META | Modifiers::CONTROL);
        match key {
            "z" if command && shift => self.redo(),
            "z" if command => self.undo(),
            "y" if command => self.redo(),
            "backspace" => {
                self.backspace();
                true
            }
            "delete" => {
                self.delete_forward();
                true
            }
            "arrowleft" => {
                self.move_left(shift);
                true
            }
            "arrowright" => {
                self.move_right(shift);
                true
            }
            "home" | "arrowup" | "pageup" => {
                self.focus_utf16 = 0;
                if !shift {
                    self.anchor_utf16 = 0;
                }
                true
            }
            "end" | "arrowdown" | "pagedown" => {
                let end = utf16_len(&self.value);
                self.focus_utf16 = end;
                if !shift {
                    self.anchor_utf16 = end;
                }
                true
            }
            "a" if mods.contains(Modifiers::META) || mods.contains(Modifiers::CONTROL) => {
                self.select_all();
                true
            }
            _ if !mods.intersects(Modifiers::CONTROL | Modifiers::META | Modifiers::ALT)
                && (key == "space"
                    || (!raw_key.chars().any(char::is_control)
                        && raw_key.graphemes(true).take(2).count() == 1)) =>
            {
                self.insert_str(if key == "space" { " " } else { raw_key });
                true
            }
            _ => false,
        }
    }
}
