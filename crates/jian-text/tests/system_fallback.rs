//! Text whose authored family lacks a character must fall back to a system font.
//!
//! Linux is left out: which fonts it has is up to the distribution.
#![cfg(any(target_os = "macos", target_os = "windows"))]

use jian_core::layout::measure::{FontStyleKind, StyledRun};
use jian_text::{FontSystem, ParagraphSpec, TextAlign, TextShaper};

/// Characters of `text` that would be painted as an empty box.
fn missing(text: &str, font_family: Option<&str>, font_weight: u16) -> String {
    let mut fonts = FontSystem::new();
    let mut shaper = TextShaper::new();
    let mut is_missing = |c: &char| {
        let text = c.to_string();
        let run = StyledRun {
            text: &text,
            font_family,
            font_size: 14.0,
            font_weight,
            font_style: FontStyleKind::Normal,
            letter_spacing: 0.0,
        };
        let layout = shaper.shape(
            &mut fonts,
            &ParagraphSpec {
                runs: &[run],
                line_height: 0.0,
                max_width: None,
                align: TextAlign::Start,
                quantize: false,
            },
        );
        let mut runs = layout.lines().iter().flat_map(|line| &line.runs);
        runs.any(|run| run.glyphs.iter().any(|glyph| glyph.id == 0))
    };
    text.chars().filter(|c| is_missing(c)).collect()
}

#[test]
fn system_fonts_cover_han_characters_and_symbols() {
    let text = "页库设间审访问题创标编辑軟體設計圖書館今あア한글⌘▶▸▾✓❤";
    for family in [
        None,
        Some("sans-serif"),
        Some("monospace"),
        Some("No Such Font"),
    ] {
        for weight in [400, 700] {
            assert_eq!(missing(text, family, weight), "", "{family:?} {weight}");
        }
    }
}
