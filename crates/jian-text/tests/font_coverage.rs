//! `FontSystem::covers_text` drives the web host's browser text fallback, so
//! a false positive paints `.notdef` boxes and a false negative needlessly
//! leaves the GPU text path.

use jian_text::FontSystem;

const ROBOTO: &[u8] = include_bytes!("../../jian-host-web/assets/fonts/Roboto-Regular.ttf");

#[test]
fn empty_bundled_system_covers_only_neutral_text() {
    let mut fs = FontSystem::bundled_only();
    assert!(!fs.covers_text("a"));
    assert!(fs.covers_text(""));
    assert!(fs.covers_text(" \n\t\u{200D}\u{FE0F}"));
}

#[test]
fn registered_latin_face_covers_latin_but_not_cjk_or_emoji() {
    let mut fs = FontSystem::bundled_only();
    fs.register_font_bytes(ROBOTO.to_vec())
        .expect("register Roboto");

    assert!(fs.covers_text("Hello, world!"));
    assert!(!fs.covers_text("中文"));
    assert!(!fs.covers_text("Hello 中文"));
    assert!(!fs.covers_text("ok 😀"));
}

#[test]
fn a_late_registration_clears_cached_misses() {
    let mut fs = FontSystem::bundled_only();
    assert!(!fs.covers_text("abc"));
    fs.register_font_bytes(ROBOTO.to_vec())
        .expect("register Roboto");
    assert!(fs.covers_text("abc"));
}

fn shaped_glyph_ids(fs: &mut FontSystem, text: &str, family: &str) -> Vec<u16> {
    use jian_core::layout::measure::{FontStyleKind, StyledRun};
    use jian_text::{ParagraphSpec, TextAlign, TextShaper};

    let runs = [StyledRun {
        text,
        font_family: Some(family),
        font_size: 16.0,
        font_weight: 400,
        font_style: FontStyleKind::Normal,
        letter_spacing: 0.0,
    }];
    let spec = ParagraphSpec {
        runs: &runs,
        line_height: 0.0,
        max_width: None,
        align: TextAlign::Start,
        quantize: false,
    };
    TextShaper::new()
        .shape(fs, &spec)
        .lines()
        .iter()
        .flat_map(|line| line.runs.iter())
        .flat_map(|run| run.glyphs.iter().map(|g| g.id))
        .collect()
}

#[test]
fn registered_fallback_shapes_a_missing_family_with_a_registered_face() {
    let mut fs = FontSystem::bundled_with_registered_fallback();
    fs.register_font_bytes(ROBOTO.to_vec())
        .expect("register Roboto");
    let ids = shaped_glyph_ids(&mut fs, "abc", "Family Nobody Registered");
    assert_eq!(ids.len(), 3);
    assert!(
        ids.iter().all(|id| *id != 0),
        "missing family must fall back to Roboto, got {ids:?}"
    );
}

#[test]
fn bundled_only_keeps_its_frozen_fallback_behaviour() {
    // Golden layout tests depend on bundled_only not gaining generic fallbacks.
    let mut plain = FontSystem::bundled_only();
    plain
        .register_font_bytes(ROBOTO.to_vec())
        .expect("register Roboto");
    let mut fallback = FontSystem::bundled_with_registered_fallback();
    fallback
        .register_font_bytes(ROBOTO.to_vec())
        .expect("register Roboto");
    let named_plain = shaped_glyph_ids(&mut plain, "abc", "Roboto");
    let named_fallback = shaped_glyph_ids(&mut fallback, "abc", "Roboto");
    assert_eq!(
        named_plain, named_fallback,
        "an authored, registered family is unaffected"
    );
    // ...and a missing family still shapes to nothing there, as it always has.
    assert!(
        shaped_glyph_ids(&mut plain, "abc", "Family Nobody Registered")
            .iter()
            .all(|id| *id == 0)
    );
}

#[test]
fn font_snapshot_preserves_fallback_but_isolates_local_registration() {
    let mut original = FontSystem::bundled_with_registered_fallback();
    assert!(!original.covers_text("abc"));
    let mut rendering = original.clone();
    rendering
        .register_font_bytes_with_family(ROBOTO.to_vec(), Some("JianSnapshotFace"))
        .expect("register local face");
    assert!(rendering.has_family("JianSnapshotFace"));
    assert!(rendering.covers_text("abc"));
    assert!(!original.has_family("JianSnapshotFace"));
    assert!(!original.covers_text("abc"));
    let mut measuring = rendering.clone();
    assert!(measuring.has_family("JianSnapshotFace"));
    let rendered = shaped_glyph_ids(&mut rendering, "abc", "Unknown family");
    assert!(rendered.iter().all(|id| *id != 0));
    assert_eq!(rendered.len(), 3);
    assert_eq!(
        shaped_glyph_ids(&mut measuring, "abc", "Unknown family"),
        rendered
    );
}
