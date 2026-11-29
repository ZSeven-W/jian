//! Unit & integration tests for `JianTextGeometry` (`TextGeometry` trait).

use jian_core::geometry::{point, rect};
use jian_core::render::{FieldKey, Granularity, TextGeometry, WritingDirection};
use jian_text::{JianTextField, JianTextGeometry};

fn make_field(text: &str, max_width: f32) -> JianTextField {
    let mut field = JianTextField::new(text, rect(20.0, 40.0, max_width, 120.0));
    field.text_origin = point(20.0, 40.0);
    field.max_width = max_width;
    field.font_size = 16.0;
    field
}

#[test]
fn missing_field_returns_none_and_empty_rects() {
    let geom = JianTextGeometry::new();
    let key = FieldKey::new("missing");
    assert!(geom.caret_rect(&key, 0).is_none());
    assert!(geom.rects_for_range(&key, 0, 5).is_empty());
    assert!(geom.position_at_point(&key, 10.0, 10.0).is_none());
    assert!(geom
        .range_at_point(&key, 10.0, 10.0, Granularity::Word)
        .is_none());
}

#[test]
fn caret_rect_handles_empty_ltr_and_surrogate_pairs() {
    let geom = JianTextGeometry::new();

    let empty_key = FieldKey::new("empty");
    geom.set_field(empty_key.clone(), make_field("", 200.0));
    let empty_caret = geom.caret_rect(&empty_key, 0).expect("empty caret");
    assert_eq!(empty_caret.origin, point(20.0, 40.0));
    assert!(empty_caret.size.height >= 16.0);

    let key = FieldKey::new("surrogates");
    geom.set_field(key.clone(), make_field("A😀中", 200.0));
    let c0 = geom.caret_rect(&key, 0).expect("caret 0");
    let c1 = geom.caret_rect(&key, 1).expect("caret 1");
    let c2_interior = geom.caret_rect(&key, 2).expect("caret interior");
    let c3 = geom.caret_rect(&key, 3).expect("caret 3");
    let c4 = geom.caret_rect(&key, 4).expect("caret end");

    // UTF-16 offset 2 is inside the surrogate pair for 😀 (1..3), so it snaps to 1.
    assert_eq!(c2_interior, c1);
    assert!(c1.origin.x > c0.origin.x);
    assert!(c3.origin.x > c1.origin.x);
    assert!(c4.origin.x > c3.origin.x);
}

#[test]
fn range_rects_cover_single_line_multiline_swapped_and_rtl() {
    let geom = JianTextGeometry::new();
    let key = FieldKey::new("multiline");
    geom.set_field(
        key.clone(),
        make_field(
            "Hello world this text should wrap onto multiple visual lines cleanly.",
            110.0,
        ),
    );

    assert!(geom.rects_for_range(&key, 3, 3).is_empty());

    let forward = geom.rects_for_range(&key, 0, 5);
    let reversed = geom.rects_for_range(&key, 5, 0);
    assert_eq!(forward.len(), 1);
    assert_eq!(forward, reversed);
    assert!(forward[0].rect.size.width > 0.0);
    assert_eq!(forward[0].writing_direction, WritingDirection::LeftToRight);

    let full = geom.rects_for_range(&key, 0, 68);
    assert!(
        full.len() >= 2,
        "expected multi-line selection to yield >=2 rects, got {}",
        full.len()
    );

    let rtl_key = FieldKey::new("rtl");
    geom.set_field(rtl_key.clone(), make_field("مرحبا بالعالم", 240.0));
    let rtl_rects = geom.rects_for_range(&rtl_key, 0, 5);
    assert!(!rtl_rects.is_empty());
    assert_eq!(
        rtl_rects[0].writing_direction,
        WritingDirection::RightToLeft
    );
}

#[test]
fn hit_testing_and_character_word_line_granularity() {
    let geom = JianTextGeometry::new();
    let key = FieldKey::new("editable");
    geom.set_field(key.clone(), make_field("设计 OpenAI\nsecond line", 240.0));

    // Leading edge hits offset 0.
    let start_pos = geom.position_at_point(&key, 20.5, 48.0).expect("hit start");
    assert_eq!(start_pos, 0);

    // Character & Word granularity on mixed CJK + Latin.
    let word_cjk = geom
        .range_at_point(&key, 20.5, 48.0, Granularity::Word)
        .expect("cjk word");
    assert_eq!(word_cjk, (0, 1));

    // Locate caret for 'O' in "OpenAI" (UTF-16 offset 3) and hit-test inside it.
    let caret_o = geom.caret_rect(&key, 4).expect("caret inside OpenAI");
    let word_latin = geom
        .range_at_point(
            &key,
            caret_o.origin.x + 1.0,
            caret_o.origin.y + caret_o.size.height * 0.5,
            Granularity::Word,
        )
        .expect("latin word");
    assert_eq!(word_latin, (3, 9));

    // Line granularity distinguishes line 0 ("设计 OpenAI\n") and line 1 ("second line").
    let line0 = geom.line_range_at_offset(&key, 4).expect("line 0 range");
    let line1 = geom.line_range_at_offset(&key, 12).expect("line 1 range");
    assert_eq!(line0.0, 0);
    assert!(line0.1 <= 10);
    assert!(line1.0 >= 10 && line1.1 > line1.0);

    let line0_pt = geom
        .line_range_at_point(&key, caret_o.origin.x + 1.0, caret_o.origin.y + 4.0)
        .expect("line 0 at point");
    assert_eq!(line0_pt.0, 0);
    assert!(line0_pt.1 >= 9);
}

#[test]
fn character_granularity_preserves_zwj_emoji_cluster() {
    let geom = JianTextGeometry::new();
    let key = FieldKey::new("zwj");
    geom.set_field(key.clone(), make_field("A👩‍💻B", 200.0));
    let caret_emoji = geom.caret_rect(&key, 1).expect("caret at emoji");
    let range = geom
        .range_at_point(
            &key,
            caret_emoji.origin.x + 4.0,
            caret_emoji.origin.y + caret_emoji.size.height * 0.5,
            Granularity::Character,
        )
        .expect("zwj cluster");
    assert_eq!(range, (1, 6));
}

#[test]
fn rotated_ancestor_falls_back_to_field_bounds() {
    let geom = JianTextGeometry::new();
    let key = FieldKey::new("rotated");
    let mut field = make_field("Hello rotated", 200.0);
    field.rotated_ancestor = true;
    let bounds = field.bounds;
    geom.set_field(key.clone(), field);

    assert_eq!(geom.caret_rect(&key, 3), Some(bounds));
    let rects = geom.rects_for_range(&key, 0, 5);
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].rect, bounds);
    assert!(geom.position_at_point(&key, 100.0, 60.0).is_some());
}
