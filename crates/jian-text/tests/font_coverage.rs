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
