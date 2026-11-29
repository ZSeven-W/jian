//! Multi-script shaping, `FontSystem`, and `JianMeasure` (`MeasureBackend`) tests.

use jian_core::layout::measure::{FontStyleKind, MeasureBackend, MeasureRequest, StyledRun};
use jian_text::{
    font_generation, list_imported_families, parse_font_meta, register_imported_font,
    remove_imported_font, FontSystem, JianMeasure, ParagraphSpec, TextAlign, TextError,
};

fn run<'a>(text: &'a str, weight: u16, size: f32) -> StyledRun<'a> {
    StyledRun {
        text,
        font_family: None,
        font_size: size,
        font_weight: weight,
        font_style: FontStyleKind::Normal,
        letter_spacing: 0.0,
    }
}

#[test]
fn empty_runs_return_zero_metrics() {
    let measure = JianMeasure::new();
    let res = measure.measure(&MeasureRequest {
        runs: &[],
        line_height: 0.0,
        max_width: None,
    });
    assert_eq!(res.width, 0.0);
    assert_eq!(res.height, 0.0);
    assert_eq!(res.line_count, 0);
    assert_eq!(res.baseline, 0.0);
}

#[test]
fn shapes_all_major_world_scripts_and_emoji() {
    let measure = JianMeasure::new();
    let cases = [
        ("Latin", "Hello, OpenPencil! AVATAR fi fl", false),
        ("CJK Simplified", "你好世界，纯 Rust 排版引擎测试。", false),
        ("CJK Traditional", "繁體中文排版與自動換行測試", false),
        ("Korean Hangul", "안녕하세요 오픈펜슬 타이포그래피", false),
        ("Thai", "สวัสดีครับ ทดสอบการตัดคำภาษาไทย", false),
        ("Hindi Devanagari", "नमस्ते दुनिया, हिंदी लिपि परीक्षण", false),
        ("Arabic RTL", "مرحبا بالعالم في محرك النصوص", true),
        ("Hebrew RTL", "שלום עולם מנוע טיפוגרפיה", true),
        ("BiDi Mixed", "Hello مرحبا 123 عالم World", false),
        ("Emoji & ZWJ", "Design 🎨🚀✨ Family 👨‍👩‍👧‍👦 Dev 👩‍💻", false),
    ];

    for (label, text, expect_rtl) in cases {
        let runs = [run(text, 400, 16.0)];
        let layout = measure.shape_paragraph(&ParagraphSpec {
            runs: &runs,
            line_height: 0.0,
            max_width: None,
            align: TextAlign::Start,
            quantize: false,
        });

        assert!(
            layout.line_count() >= 1,
            "{label}: expected at least 1 shaped line"
        );
        assert!(
            layout.width() > 0.0 && layout.height() > 0.0,
            "{label}: expected positive layout box, got {}x{}",
            layout.width(),
            layout.height()
        );
        let glyph_count: usize = layout
            .lines()
            .iter()
            .flat_map(|l| &l.runs)
            .map(|r| r.glyphs.len())
            .sum();
        assert!(
            glyph_count > 0,
            "{label}: expected shaped glyphs for {text:?}"
        );
        if expect_rtl {
            assert!(layout.is_rtl(), "{label}: expected RTL paragraph direction");
            assert!(
                layout
                    .lines()
                    .iter()
                    .flat_map(|l| &l.runs)
                    .any(|r| r.is_rtl),
                "{label}: expected at least one RTL glyph run"
            );
        }

        let measured = measure.measure(&MeasureRequest {
            runs: &runs,
            line_height: 0.0,
            max_width: None,
        });
        assert!(
            measured.width > 0.0 && measured.height > 0.0 && measured.line_count == 1,
            "{label}: unexpected MeasureResult {measured:?}"
        );
    }
}

#[test]
fn mixed_bidi_contains_both_ltr_and_rtl_runs() {
    let measure = JianMeasure::new();
    let runs = [run("Hello مرحبا World", 400, 16.0)];
    let layout = measure.shape_paragraph(&ParagraphSpec {
        runs: &runs,
        line_height: 0.0,
        max_width: None,
        align: TextAlign::Start,
        quantize: false,
    });
    let has_ltr = layout
        .lines()
        .iter()
        .flat_map(|l| &l.runs)
        .any(|r| !r.is_rtl);
    let has_rtl = layout
        .lines()
        .iter()
        .flat_map(|l| &l.runs)
        .any(|r| r.is_rtl);
    assert!(has_ltr && has_rtl, "expected both LTR and RTL runs");
}

#[test]
fn weight_italic_and_mixed_runs_behave_consistently() {
    let measure = JianMeasure::new();
    let uniform = measure.measure(&MeasureRequest {
        runs: &[run("Hello there friend", 400, 16.0)],
        line_height: 0.0,
        max_width: None,
    });
    let mixed = [
        run("Hello ", 400, 16.0),
        run("there ", 700, 16.0),
        run("friend", 400, 16.0),
    ];
    let mixed_res = measure.measure(&MeasureRequest {
        runs: &mixed,
        line_height: 0.0,
        max_width: None,
    });
    assert!(
        mixed_res.width >= uniform.width * 0.98,
        "mixed-weight paragraph unexpectedly narrower: uniform={}, mixed={}",
        uniform.width,
        mixed_res.width
    );

    let italic_run = StyledRun {
        text: "Italic emphasis",
        font_family: None,
        font_size: 16.0,
        font_weight: 400,
        font_style: FontStyleKind::Italic,
        letter_spacing: 0.0,
    };
    let italic_res = measure.measure(&MeasureRequest {
        runs: &[italic_run],
        line_height: 0.0,
        max_width: None,
    });
    assert!(italic_res.width > 0.0 && italic_res.height > 0.0);
}

#[test]
fn wraps_long_latin_and_cjk_paragraphs_within_budget() {
    let measure = JianMeasure::new();
    let latin = [run(
        "This sentence is intentionally long enough to wrap across several lines when the width budget is tight.",
        400,
        16.0,
    )];
    let res = measure.measure(&MeasureRequest {
        runs: &latin,
        line_height: 0.0,
        max_width: Some(90.0),
    });
    assert!(
        res.width <= 90.5,
        "Latin wrap budget exceeded: {}",
        res.width
    );
    assert!(
        res.line_count >= 3,
        "expected >=3 lines, got {}",
        res.line_count
    );

    let cjk = [run(
        "这是一段足够长的中文文本，用于验证在限定宽度内能够正确自动折行并计算段落高度。",
        400,
        16.0,
    )];
    let cjk_res = measure.measure(&MeasureRequest {
        runs: &cjk,
        line_height: 0.0,
        max_width: Some(120.0),
    });
    assert!(
        cjk_res.width <= 120.5,
        "CJK wrap budget exceeded: {}",
        cjk_res.width
    );
    assert!(
        cjk_res.line_count >= 3,
        "expected >=3 CJK lines, got {}",
        cjk_res.line_count
    );
}

#[test]
fn authored_line_height_and_multiline_height_match_skia_contract() {
    let measure = JianMeasure::new();
    for (font_size, line_height, expected) in
        [(15.0, 1.5, 22.5), (13.0, 1.5, 19.5), (72.0, 1.04, 74.88)]
    {
        let runs = [run("Label", 400, font_size)];
        let res = measure.measure(&MeasureRequest {
            runs: &runs,
            line_height,
            max_width: None,
        });
        assert_eq!(res.line_count, 1);
        assert!(
            (res.height - expected).abs() < 0.001,
            "font_size={font_size}, line_height={line_height}: expected {expected}, got {}",
            res.height
        );
    }

    let multiline = [run("first\nsecond\nthird", 400, 18.0)];
    let res = measure.measure(&MeasureRequest {
        runs: &multiline,
        line_height: 0.0,
        max_width: None,
    });
    assert_eq!(res.line_count, 3);
    assert!((res.height - 3.0 * 18.0 * 1.2).abs() < 0.01);
}

#[test]
fn natural_width_applies_positive_and_negative_letter_spacing() {
    let measure = JianMeasure::new();
    let mut tracked = run("NOVA.", 700, 24.0);
    let base = measure.measure(&MeasureRequest {
        runs: std::slice::from_ref(&tracked),
        line_height: 0.0,
        max_width: None,
    });

    tracked.letter_spacing = -1.5;
    let tightened = measure.measure(&MeasureRequest {
        runs: std::slice::from_ref(&tracked),
        line_height: 0.0,
        max_width: None,
    });
    assert!(
        (base.width - tightened.width - 7.5).abs() < 0.2,
        "expected ~7.5px reduction, base={}, tightened={}",
        base.width,
        tightened.width
    );

    tracked.letter_spacing = 2.0;
    let expanded = measure.measure(&MeasureRequest {
        runs: std::slice::from_ref(&tracked),
        line_height: 0.0,
        max_width: None,
    });
    assert!(
        (expanded.width - base.width - 10.0).abs() < 0.2,
        "expected ~10.0px expansion, base={}, expanded={}",
        base.width,
        expanded.width
    );
}

#[test]
fn font_system_rejects_corrupt_bytes_and_supports_bundled_only() {
    let mut fs = FontSystem::bundled_only();
    assert!(!fs.system_fonts_enabled());
    let err = fs
        .register_font_bytes(b"definitely-not-a-font".to_vec())
        .unwrap_err();
    assert!(matches!(err, TextError::InvalidFontData(_)));
    assert!(matches!(
        parse_font_meta(b"bad"),
        Err(TextError::InvalidFontData(_))
    ));
}

#[test]
fn runtime_font_registration_from_real_font_bytes_and_ohos_dir() {
    let measure = JianMeasure::new();
    let runs = [run("Hello", 400, 16.0)];
    let shaped = measure.shape_paragraph(&ParagraphSpec {
        runs: &runs,
        line_height: 0.0,
        max_width: None,
        align: TextAlign::Start,
        quantize: false,
    });
    let font_bytes = shaped.lines()[0].runs[0].font.bytes().to_vec();

    // 1. Metadata parsing via ttf-parser + skrifa.
    let meta = parse_font_meta(&font_bytes).expect("real system font should parse");
    assert!(!meta.family.is_empty());

    // 2. Instance-local registration into bundled_only FontSystem.
    let mut bundled = FontSystem::bundled_only();
    let gen_before = bundled.font_generation();
    let faces = bundled
        .register_font_bytes_with_family(font_bytes.clone(), Some("JianTestAlias"))
        .expect("registration should succeed");
    assert!(!faces.is_empty());
    assert!(bundled.has_family("JianTestAlias"));
    assert!(bundled.font_generation() > gen_before);

    // 3. Synthetic OHOS font directory scanner + FontSystem loader.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("HarmonyOS_Sans_SC.ttf"), &font_bytes).unwrap();
        let mut ohos_fs =
            FontSystem::from_ohos_font_dir(dir.path()).expect("OHOS dir load should succeed");
        assert!(!ohos_fs.family_names().is_empty());
    }

    // 4. Process-global import / list / remove lifecycle.
    let global_before = font_generation();
    let blob = register_imported_font(font_bytes).expect("global import should succeed");
    assert!(font_generation() > global_before);
    let families = list_imported_families().expect("list should succeed");
    assert!(families.iter().any(|f| f.family == blob.family));
    let removed = remove_imported_font(&blob.family).expect("remove should succeed");
    assert!(removed);
}

#[test]
fn overflow_wrap_breaks_unbreakable_tokens_within_budget() {
    let measure = JianMeasure::new();
    let url = [run(
        "https://openpencil.design/components/typography/overflow-wrap-check",
        400,
        16.0,
    )];
    let wrapped = measure.measure(&MeasureRequest {
        runs: &url,
        line_height: 1.4,
        max_width: Some(120.0),
    });
    assert!(
        wrapped.line_count >= 3,
        "unbreakable URL should wrap across >=3 lines within 120px budget, got {wrapped:?}"
    );
    assert!(
        wrapped.width <= 120.5,
        "overflow-wrapped line width should stay within 120px budget, got {:.2}",
        wrapped.width
    );
}
