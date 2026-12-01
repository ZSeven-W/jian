//! Guards for the built-in WGSL modules.
//!
//! Browser WebGPU (Tint) rejects any module that calls an implicit-derivative
//! sampler outside uniform control flow, which fails pipeline creation and
//! leaves every frame's command buffer invalid — a black canvas on Chrome
//! while native looks fine. `naga` (used by native `wgpu`) accepts those same
//! modules, so its validation alone does not catch the bug; the structural
//! check below does, conservatively.

use std::fs;
use std::path::{Path, PathBuf};

use naga::valid::{Capabilities, ValidationFlags, Validator};

/// Builtins that need implicit derivatives and therefore uniform control flow.
const DERIVATIVE_SAMPLERS: &[&str] = &[
    "textureSample(",
    "textureSampleBias(",
    "textureSampleCompare(",
];

fn builtin_shaders() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shaders");
    let mut shaders: Vec<_> = fs::read_dir(&dir)
        .expect("shader dir")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("wgsl"))
        .map(|path| {
            let source = fs::read_to_string(&path).expect("read shader");
            (path, source)
        })
        .collect();
    shaders.sort();
    assert!(
        shaders.len() >= 10,
        "expected the built-in shader set, found {}",
        shaders.len()
    );
    shaders
}

/// Lines (1-based) where a derivative sampler sits deeper than a function
/// body's top level, i.e. inside an `if` / loop / `switch` block.
fn nested_derivative_samples(source: &str) -> Vec<usize> {
    let mut depth = 0usize;
    let mut hits = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let line = raw.split("//").next().unwrap_or("");
        let mut rest = line;
        while !rest.is_empty() {
            let next_brace = rest.find(['{', '}']);
            let next_sample = DERIVATIVE_SAMPLERS
                .iter()
                .filter_map(|needle| rest.find(needle))
                .min();
            if let Some(s) = next_sample.filter(|s| next_brace.is_none_or(|b| *s < b)) {
                if depth > 1 {
                    hits.push(idx + 1);
                }
                rest = &rest[s + 1..];
            } else if let Some(b) = next_brace {
                if rest.as_bytes()[b] == b'{' {
                    depth += 1;
                } else {
                    depth = depth.saturating_sub(1);
                }
                rest = &rest[b + 1..];
            } else {
                break;
            }
        }
    }
    hits
}

#[test]
fn every_builtin_shader_passes_full_naga_validation() {
    for (path, source) in builtin_shaders() {
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}: parse: {}", path.display(), e.emit_to_string(&source)));
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}: validate: {e:?}", path.display()));
    }
}

#[test]
fn derivative_samplers_stay_in_uniform_control_flow() {
    for (path, source) in builtin_shaders() {
        let nested = nested_derivative_samples(&source);
        assert!(
            nested.is_empty(),
            "{}: implicit-derivative sampling inside a branch or loop at line(s) {nested:?}; \
             Chrome WebGPU rejects the module. Sample at function top level (or use \
             textureSampleLevel) and branch on the result.",
            path.display()
        );
    }
}

#[test]
fn the_nesting_check_flags_a_sample_inside_a_branch() {
    let bad = "fn f() -> f32 {\n  if (x) {\n    let a = textureSample(t, s, uv);\n  }\n}";
    assert_eq!(nested_derivative_samples(bad), vec![3]);
    let good = "fn f() -> f32 {\n  let a = textureSample(t, s, uv);\n  if (x) { }\n}";
    assert!(nested_derivative_samples(good).is_empty());
    let level = "fn f() {\n  if (x) {\n    let a = textureSampleLevel(t, s, uv, 0.0);\n  }\n}";
    assert!(nested_derivative_samples(level).is_empty());
}
