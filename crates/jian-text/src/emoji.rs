//! Finds the emoji in a text, so that they are not painted with symbol fonts.

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Byte ranges of the graphemes that are shown as emoji by default.
///
/// Characters that are plain text unless a variation selector follows them,
/// such as `\u{2764}` and `\u{25B6}`, only count together with that selector.
pub(crate) fn emoji_ranges(text: &str) -> Vec<Range<usize>> {
    // Nothing below U+231A is an emoji without one of these two.
    let possible = |ch: char| ch >= '\u{231A}' || matches!(ch, '\u{20E3}');
    if !text.contains(possible) {
        return Vec::new();
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (start, grapheme) in text.grapheme_indices(true) {
        if !grapheme.chars().any(shown_as_emoji) {
            continue;
        }
        let end = start + grapheme.len();
        match ranges.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => ranges.push(start..end),
        }
    }
    ranges
}

/// `Emoji_Presentation` of the Basic Multilingual Plane, everything in the
/// emoji blocks above it, and the marks that turn a character into an emoji.
fn shown_as_emoji(ch: char) -> bool {
    matches!(
        ch as u32,
        0x20E3
            | 0xFE0F
            | 0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F000..=0x1FAFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji(text: &str) -> Vec<&str> {
        emoji_ranges(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn finds_whole_emoji_sequences() {
        assert_eq!(
            emoji("a🎨b👩‍💻👍🏽 1\u{fe0f}\u{20e3}"),
            ["🎨", "👩‍💻👍🏽", "1\u{fe0f}\u{20e3}"]
        );
        assert_eq!(emoji("爱❤\u{fe0f}你"), ["❤\u{fe0f}"]);
    }

    #[test]
    fn text_symbols_are_not_emoji() {
        assert!(emoji("页 ⌘ ▶ ✓ ❤ ★ 123 #*").is_empty());
    }
}
