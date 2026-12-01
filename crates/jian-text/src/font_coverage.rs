//! Codepoint coverage queries over registered font bytes.
//!
//! Hosts without system font discovery (the web build) use these to decide
//! whether a run can be shaped by `jian-text` at all, or must be handed to a
//! platform text fallback (the browser's own font stack) instead of painting
//! `.notdef` boxes.

use skrifa::raw::{FileRef, FontRef};
use skrifa::MetadataProvider;

/// Characters that never need a glyph of their own: whitespace, controls,
/// and invisible format characters (joiners, bidi marks, variation
/// selectors, tag characters). A run made only of these is trivially
/// covered, and they must not force a fallback for otherwise covered text.
pub(crate) fn is_layout_neutral(ch: char) -> bool {
    if ch.is_whitespace() || ch.is_control() {
        return true;
    }
    matches!(
        ch as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xE0000..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

/// Whether any face inside `bytes` (a standalone font or a collection) maps
/// `ch` to a glyph through its `cmap`.
pub(crate) fn blob_maps_char(bytes: &[u8], ch: char) -> bool {
    match FileRef::new(bytes) {
        Ok(FileRef::Font(font)) => font_maps_char(&font, ch),
        Ok(FileRef::Collection(collection)) => collection
            .iter()
            .filter_map(Result::ok)
            .any(|font| font_maps_char(&font, ch)),
        Err(_) => false,
    }
}

fn font_maps_char(font: &FontRef<'_>, ch: char) -> bool {
    font.charmap().map(ch).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_characters_do_not_need_glyphs() {
        for ch in [
            ' ', '\n', '\t', '\u{200D}', '\u{FE0F}', '\u{200F}', '\u{FEFF}',
        ] {
            assert!(is_layout_neutral(ch), "{ch:?} should be neutral");
        }
        for ch in ['a', '中', 'ب', '😀'] {
            assert!(!is_layout_neutral(ch), "{ch:?} should need a glyph");
        }
    }

    #[test]
    fn garbage_bytes_cover_nothing() {
        assert!(!blob_maps_char(b"not a font", 'a'));
    }
}
