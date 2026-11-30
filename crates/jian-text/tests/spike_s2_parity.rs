//! Spike S2 parity benchmark & regression test:
//! compares pure-Rust `JianMeasure` (`parley` + `fontique`) against the frozen
//! `SkiaMeasure` (`skia_safe::textlayout::Paragraph`) reference baseline in
//! `tests/fixtures/skia_s2_baseline.json` across all `.op` files in
//! `jian-ops-schema/tests/corpus/` (plus workspace `.op` fixtures and
//! multi-script wrapping benchmarks).

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

use jian_core::layout::measure::{FontStyleKind, MeasureBackend, MeasureRequest, StyledRun};
use jian_ops_schema::node::text::FontStyleKind as SchemaFontStyle;
use jian_ops_schema::node::{FontWeight as SchemaFontWeight, PenNode, TextContent, TextNode};
use jian_ops_schema::sizing::SizingBehavior;
use jian_ops_schema::style::FontStyleKind as SegmentFontStyle;
use jian_text::JianMeasure;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct FrozenSkiaBaselineEntry {
    label: String,
    width: f32,
    height: f32,
    line_count: u16,
}

struct OwnedParityRun {
    text: String,
    font_family: Option<String>,
    font_size: f32,
    font_weight: u16,
    font_style: FontStyleKind,
    letter_spacing: f32,
}

struct ParityCase {
    label: String,
    runs: Vec<OwnedParityRun>,
    line_height: f32,
    max_width: Option<f32>,
}

fn collect_op_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("op"))
        .collect();
    paths.sort();
    out.extend(paths);
}

fn parse_schema_weight(weight: Option<&SchemaFontWeight>) -> u16 {
    match weight {
        Some(SchemaFontWeight::Number(n)) => (*n).clamp(1, 1000) as u16,
        Some(SchemaFontWeight::Keyword(kw)) => match kw.to_ascii_lowercase().as_str() {
            "thin" => 100,
            "extralight" | "ultralight" => 200,
            "light" => 300,
            "normal" | "regular" => 400,
            "medium" => 500,
            "semibold" | "demibold" => 600,
            "bold" => 700,
            "extrabold" | "ultrabold" => 800,
            "black" | "heavy" => 900,
            other => other.parse::<u16>().unwrap_or(400),
        },
        None => 400,
    }
}

fn map_schema_style(style: Option<&SchemaFontStyle>) -> FontStyleKind {
    match style {
        Some(SchemaFontStyle::Italic) => FontStyleKind::Italic,
        _ => FontStyleKind::Normal,
    }
}

fn map_segment_style(style: Option<&SegmentFontStyle>, fallback: FontStyleKind) -> FontStyleKind {
    match style {
        Some(SegmentFontStyle::Italic) => FontStyleKind::Italic,
        Some(SegmentFontStyle::Normal) => FontStyleKind::Normal,
        None => fallback,
    }
}

fn extract_text_nodes<'a>(nodes: &'a [PenNode], out: &mut Vec<&'a TextNode>) {
    for node in nodes {
        if let PenNode::Text(text) = node {
            out.push(text);
        }
        if let Some(children) = node.children_ref() {
            extract_text_nodes(children, out);
        }
    }
}

fn build_cases_from_text_node(file_label: &str, node: &TextNode, out: &mut Vec<ParityCase>) {
    let base_size = node.font_size_px().unwrap_or(14.0) as f32;
    let base_weight = parse_schema_weight(node.font_weight.as_ref());
    let base_style = map_schema_style(node.font_style.as_ref());
    let base_spacing = node.letter_spacing.unwrap_or(0.0) as f32;
    let line_height = node.layout_line_height_multiplier().unwrap_or(0.0) as f32;

    let runs: Vec<OwnedParityRun> = match &node.content {
        TextContent::Plain(text) => vec![OwnedParityRun {
            text: text.clone(),
            font_family: node.font_family.clone(),
            font_size: base_size,
            font_weight: base_weight,
            font_style: base_style,
            letter_spacing: base_spacing,
        }],
        TextContent::Styled(segments) => segments
            .iter()
            .map(|seg| OwnedParityRun {
                text: seg.text.clone(),
                font_family: seg.font_family.clone().or_else(|| node.font_family.clone()),
                font_size: seg.font_size.unwrap_or(base_size),
                font_weight: seg
                    .font_weight
                    .map(|w| w.clamp(1, 1000) as u16)
                    .unwrap_or(base_weight),
                font_style: map_segment_style(seg.font_style.as_ref(), base_style),
                letter_spacing: base_spacing,
            })
            .collect(),
    };

    if runs.iter().all(|r| r.text.is_empty()) {
        return;
    }

    let authored_width = match &node.width {
        Some(SizingBehavior::Number(w)) if *w > 0.0 => Some(*w as f32),
        _ => None,
    };

    // Unwrapped natural extent case
    out.push(ParityCase {
        label: format!("{file_label}#{}[natural]", node.base.id),
        runs: runs
            .iter()
            .map(|r| OwnedParityRun {
                text: r.text.clone(),
                font_family: r.font_family.clone(),
                font_size: r.font_size,
                font_weight: r.font_weight,
                font_style: r.font_style,
                letter_spacing: r.letter_spacing,
            })
            .collect(),
        line_height,
        max_width: None,
    });

    // Wrapped case at authored width or representative column width (160px)
    let wrap_width = authored_width.unwrap_or(160.0);
    out.push(ParityCase {
        label: format!("{file_label}#{}[wrap={wrap_width:.0}]", node.base.id),
        runs,
        line_height,
        max_width: Some(wrap_width),
    });
}

struct SyntheticSpec {
    label: &'static str,
    text: &'static str,
    size: f32,
    weight: u16,
    spacing: f32,
    line_height: f32,
    max_width: Option<f32>,
}

fn synthetic_parity_cases() -> Vec<ParityCase> {
    let family = Some("Helvetica".to_string());
    let specs: &[SyntheticSpec] = &[
        SyntheticSpec {
            label: "synth:latin-short",
            text: "OpenPencil Design Studio",
            size: 16.0,
            weight: 400,
            spacing: 0.0,
            line_height: 0.0,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:latin-bold",
            text: "Design Systems at Scale",
            size: 24.0,
            weight: 700,
            spacing: 0.0,
            line_height: 1.2,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:latin-tracked",
            text: "TYPOGRAPHY METRICS",
            size: 14.0,
            weight: 600,
            spacing: 1.2,
            line_height: 1.4,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:latin-neg-track",
            text: "NOVA.",
            size: 24.0,
            weight: 700,
            spacing: -1.0,
            line_height: 0.0,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:latin-wrap-160",
            text: "Pure Rust typography removes Skia across desktop, web, mobile, and HarmonyOS hosts.",
            size: 14.0,
            weight: 400,
            spacing: 0.0,
            line_height: 1.4,
            max_width: Some(160.0),
        },
        SyntheticSpec {
            label: "synth:latin-wrap-240",
            text: "Consistent text measurement guarantees layout parity between design authoring and runtime playback.",
            size: 15.0,
            weight: 400,
            spacing: 0.0,
            line_height: 1.5,
            max_width: Some(240.0),
        },
        SyntheticSpec {
            label: "synth:multiline-explicit",
            text: "First line\nSecond line\nThird line",
            size: 16.0,
            weight: 400,
            spacing: 0.0,
            line_height: 0.0,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:cjk-short",
            text: "开源矢量设计工具",
            size: 16.0,
            weight: 400,
            spacing: 0.0,
            line_height: 1.4,
            max_width: None,
        },
        SyntheticSpec {
            label: "synth:cjk-wrap-160",
            text: "文本引擎对齐段落断行规则并在跨平台环境下保持一致的排版高度与换行结果。",
            size: 16.0,
            weight: 400,
            spacing: 0.0,
            line_height: 1.5,
            max_width: Some(160.0),
        },
        SyntheticSpec {
            label: "synth:mixed-cjk-latin-wrap",
            text: "Jian 引擎支持 macOS、Windows、Linux、Web、iOS、Android 与 HarmonyOS 七端统一渲染。",
            size: 14.0,
            weight: 400,
            spacing: 0.0,
            line_height: 1.5,
            max_width: Some(200.0),
        },
    ];

    specs
        .iter()
        .map(|s| ParityCase {
            label: s.label.to_string(),
            runs: vec![OwnedParityRun {
                text: s.text.to_string(),
                font_family: family.clone(),
                font_size: s.size,
                font_weight: s.weight,
                font_style: FontStyleKind::Normal,
                letter_spacing: s.spacing,
            }],
            line_height: s.line_height,
            max_width: s.max_width,
        })
        .collect()
}

#[test]
fn spike_s2_corpus_parity_against_skia_measure() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let corpus_dir = manifest_dir.join("../jian-ops-schema/tests/corpus");
    let forward_dir = manifest_dir.join("../jian-ops-schema/tests/forward-compat");
    let templates_dir = manifest_dir.join("../jian-cli/src/templates");

    let mut op_files = Vec::new();
    collect_op_files(&corpus_dir, &mut op_files);
    assert!(
        !op_files.is_empty(),
        "expected corpus .op files in {}",
        corpus_dir.display()
    );
    let corpus_file_count = op_files.len();
    collect_op_files(&forward_dir, &mut op_files);
    collect_op_files(&templates_dir, &mut op_files);

    let mut cases = Vec::new();
    for path in &op_files {
        let content = std::fs::read_to_string(path).expect("read .op file");
        let Ok(loaded) = jian_ops_schema::load_str(&content) else {
            continue;
        };
        let doc = loaded.value;
        let file_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.op");
        let mut text_nodes = Vec::new();
        extract_text_nodes(&doc.children, &mut text_nodes);
        if let Some(pages) = &doc.pages {
            for page in pages {
                extract_text_nodes(&page.children, &mut text_nodes);
            }
        }
        for node in text_nodes {
            build_cases_from_text_node(file_label, node, &mut cases);
        }
    }

    let corpus_case_count = cases.len();
    assert!(
        corpus_case_count > 0,
        "expected text nodes extracted from corpus .op files"
    );
    cases.extend(synthetic_parity_cases());

    let baseline: Vec<FrozenSkiaBaselineEntry> =
        serde_json::from_str(include_str!("fixtures/skia_s2_baseline.json"))
            .expect("parse frozen Skia S2 baseline");
    assert_eq!(
        cases.len(),
        baseline.len(),
        "corpus + synthetic case count drifted from frozen Skia S2 baseline"
    );

    let jian = JianMeasure::new();

    let mut single_line_total = 0usize;
    let mut single_line_within_s2 = 0usize;
    let mut max_abs_drift = 0.0_f32;
    let mut max_rel_drift = 0.0_f32;
    let mut rel_drifts = Vec::new();

    let mut wrapped_total = 0usize;
    let mut wrapped_line_matches = 0usize;
    let mut line_mismatches = Vec::new();

    for (case, s_res) in cases.iter().zip(baseline.iter()) {
        assert_eq!(
            case.label, s_res.label,
            "case ordering drifted from frozen Skia S2 baseline"
        );
        let styled_runs: Vec<StyledRun<'_>> = case
            .runs
            .iter()
            .map(|r| StyledRun {
                text: &r.text,
                font_family: r.font_family.as_deref(),
                font_size: r.font_size,
                font_weight: r.font_weight,
                font_style: r.font_style,
                letter_spacing: r.letter_spacing,
            })
            .collect();
        let req = MeasureRequest {
            runs: &styled_runs,
            line_height: case.line_height,
            max_width: case.max_width,
        };

        let j_res = jian.measure(&req);
        assert!(
            j_res.width.is_finite() && j_res.width > 0.0,
            "{}: expected positive finite width, got {:?}",
            case.label,
            j_res
        );
        assert!(
            j_res.height.is_finite() && j_res.height > 0.0,
            "{}: expected positive finite height, got {:?}",
            case.label,
            j_res
        );
        assert!(
            j_res.line_count >= 1,
            "{}: expected >=1 line, got {:?}",
            case.label,
            j_res
        );
        if let Some(budget) = case.max_width {
            assert!(
                j_res.width <= budget + 0.5,
                "{}: wrapped width {:.2} exceeded budget {:.2}",
                case.label,
                j_res.width,
                budget
            );
        }
        if case.label == "synth:multiline-explicit" {
            assert_eq!(
                j_res.line_count, 3,
                "explicit multiline case must preserve 3 lines on all platforms"
            );
        }

        let abs_w = (j_res.width - s_res.width).abs();
        let denom = s_res.width.max(j_res.width).max(1.0);
        let rel_w = abs_w / denom;

        if case.max_width.is_none() && s_res.line_count == 1 && j_res.line_count == 1 {
            single_line_total += 1;
            rel_drifts.push(rel_w);
            max_abs_drift = max_abs_drift.max(abs_w);
            max_rel_drift = max_rel_drift.max(rel_w);
            let s2_tol = (s_res.width * 0.005).max(0.5);
            if abs_w <= s2_tol {
                single_line_within_s2 += 1;
            }
        }

        if case.max_width.is_some() {
            wrapped_total += 1;
            if j_res.line_count == s_res.line_count {
                wrapped_line_matches += 1;
            } else {
                line_mismatches.push(format!(
                    "{}: jian={} lines (w={:.2}), skia={} lines (w={:.2})",
                    case.label, j_res.line_count, j_res.width, s_res.line_count, s_res.width
                ));
            }
        }

        println!(
            "[S2] {:36} | jian=({:6.2}x{:6.2}, L={}) skia=({:6.2}x{:6.2}, L={}) | dw={:+.2}px ({:.2}%)",
            case.label,
            j_res.width,
            j_res.height,
            j_res.line_count,
            s_res.width,
            s_res.height,
            s_res.line_count,
            j_res.width - s_res.width,
            rel_w * 100.0,
        );
    }

    rel_drifts.sort_by(f32::total_cmp);
    let mean_rel = if rel_drifts.is_empty() {
        0.0
    } else {
        rel_drifts.iter().sum::<f32>() / rel_drifts.len() as f32
    };
    let p95_rel = if rel_drifts.is_empty() {
        0.0
    } else {
        rel_drifts[(rel_drifts.len() * 95 / 100).min(rel_drifts.len() - 1)]
    };
    let line_match_rate = if wrapped_total == 0 {
        1.0
    } else {
        wrapped_line_matches as f32 / wrapped_total as f32
    };

    println!(
        "\n=== Spike S2 Parity Summary ===\n\
         Corpus .op files scanned: {} (plus {} extra fixtures, {} corpus cases, {} total cases)\n\
         Single-line advance: {}/{} within S2 tol max(0.5%, 0.5px) | mean={:.2}% p95={:.2}% max={:.2}% (max_abs={:.2}px)\n\
         Wrapped line-count match: {}/{} ({:.1}%)",
        corpus_file_count,
        op_files.len() - corpus_file_count,
        corpus_case_count,
        cases.len(),
        single_line_within_s2,
        single_line_total,
        mean_rel * 100.0,
        p95_rel * 100.0,
        max_rel_drift * 100.0,
        max_abs_drift,
        wrapped_line_matches,
        wrapped_total,
        line_match_rate * 100.0,
    );
    for m in &line_mismatches {
        println!("  line mismatch: {m}");
    }

    // `tests/fixtures/skia_s2_baseline.json` was frozen against macOS system
    // fonts (`Helvetica` + `PingFang SC`). Minimal Linux CI runners lack those
    // faces (falling back to wider `DejaVu Sans` and `.notdef` tofu boxes for
    // CJK), so enforce the exact Skia baseline thresholds on macOS while still
    // validating finite shaping, explicit newlines, and wrap budgets above on
    // every platform.
    #[cfg(target_os = "macos")]
    {
        assert!(
            line_match_rate >= 0.85,
            "wrapped line match rate too low: {:.1}% ({:?})",
            line_match_rate * 100.0,
            line_mismatches
        );
        assert!(
            mean_rel <= 0.15,
            "mean single-line advance drift too high: {:.2}%",
            mean_rel * 100.0
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (line_match_rate, mean_rel);
    }
}
