use super::*;

#[test]
fn blend_mode_roundtrip() {
    let json = r#""multiply""#;
    let m: BlendMode = serde_json::from_str(json).unwrap();
    assert_eq!(m, BlendMode::Multiply);
    assert_eq!(serde_json::to_string(&m).unwrap(), json);
}

#[test]
fn solid_fill_roundtrip() {
    let json = r##"{"type":"solid","color":"#ff0000","opacity":0.5}"##;
    let f: PenFill = serde_json::from_str(json).unwrap();
    match &f {
        PenFill::Solid(body) => {
            assert_eq!(body.color, "#ff0000");
            assert_eq!(body.opacity, Some(0.5));
        }
        _ => panic!("wrong variant"),
    }
    let s = serde_json::to_string(&f).unwrap();
    let f2: PenFill = serde_json::from_str(&s).unwrap();
    assert_eq!(f, f2);
}

#[test]
fn pen_effect_accepts_ts_drop_shadow_alias() {
    let effect: PenEffect = serde_json::from_value(serde_json::json!({
        "type": "drop-shadow",
        "offsetX": 0,
        "offsetY": 8,
        "blur": 24,
        "spread": 0,
        "color": "#00000033"
    }))
    .unwrap();

    assert!(matches!(effect, PenEffect::Shadow(_)));
}

#[test]
fn linear_gradient_roundtrip() {
    let json = r##"{"type":"linear_gradient","angle":90.0,"stops":[{"offset":0.0,"color":"#000"},{"offset":1.0,"color":"#fff"}]}"##;
    let f: PenFill = serde_json::from_str(json).unwrap();
    assert!(matches!(f, PenFill::LinearGradient(_)));
    let s = serde_json::to_string(&f).unwrap();
    let f2: PenFill = serde_json::from_str(&s).unwrap();
    assert_eq!(f, f2);
}

#[test]
fn mesh_gradient_roundtrip() {
    let json = r##"{"type":"mesh_gradient","rows":2,"cols":2,"stops":[{"row":0,"col":0,"color":"#f00"},{"row":0,"col":1,"color":"#0f0"},{"row":1,"col":0,"color":"#00f"},{"row":1,"col":1,"color":"#ff0"}]}"##;
    let f: PenFill = serde_json::from_str(json).unwrap();
    match &f {
        PenFill::MeshGradient(body) => {
            assert_eq!(body.rows, 2);
            assert_eq!(body.cols, 2);
            assert_eq!(body.stops.len(), 4);
            assert_eq!(body.stops[0].color, "#f00");
            assert_eq!(body.stops[3].row, 1);
            assert_eq!(body.stops[3].col, 1);
        }
        _ => panic!("wrong variant"),
    }
    let s = serde_json::to_string(&f).unwrap();
    let f2: PenFill = serde_json::from_str(&s).unwrap();
    assert_eq!(f, f2);
}

#[test]
fn shader_fill_roundtrip() {
    let json = r##"{"type":"shader","sksl":"half4 main(float2 p){ return half4(1.0,0.0,0.0,1.0); }","uniforms":{"glow":0.5,"center":[0.5,0.5],"tint":"#ff00aa"}}"##;
    let f: PenFill = serde_json::from_str(json).unwrap();
    match &f {
        PenFill::Shader(body) => {
            assert!(body
                .sksl
                .as_deref()
                .is_some_and(|sksl| sksl.contains("half4 main(float2 p)")));
            let uniforms = body.uniforms.as_ref().expect("uniforms map");
            assert_eq!(uniforms.get("glow"), Some(&ShaderUniformValue::Float(0.5)));
            assert_eq!(
                uniforms.get("center"),
                Some(&ShaderUniformValue::Vec(vec![0.5, 0.5]))
            );
            assert_eq!(
                uniforms.get("tint"),
                Some(&ShaderUniformValue::Color("#ff00aa".into()))
            );
        }
        _ => panic!("wrong variant"),
    }
    let s = serde_json::to_string(&f).unwrap();
    let f2: PenFill = serde_json::from_str(&s).unwrap();
    assert_eq!(f, f2);
}

#[test]
fn shader_fill_without_uniforms_roundtrip() {
    let json =
        r##"{"type":"shader","sksl":"half4 main(float2 p){ return half4(0.0,0.0,0.0,1.0); }"}"##;
    let f: PenFill = serde_json::from_str(json).unwrap();
    match &f {
        PenFill::Shader(body) => assert!(body.uniforms.is_none()),
        _ => panic!("wrong variant"),
    }
}

#[test]
fn shader_fill_preset_only_roundtrips_without_materializing_sksl() {
    let json = r##"{"type":"shader","preset":"turbulence"}"##;
    let fill: PenFill = serde_json::from_str(json).expect("preset-only shader parses");
    let value = serde_json::to_value(&fill).expect("preset-only shader serializes");
    assert_eq!(value["preset"], "turbulence");
    assert!(
        value.get("sksl").is_none(),
        "preset expansion belongs to the loader, not persisted schema: {value}"
    );

    let roundtripped: PenFill = serde_json::from_value(value).expect("round-trip parses");
    assert_eq!(fill, roundtripped);
}

#[test]
fn shader_fill_preset_and_sksl_coexist_on_the_wire() {
    let json = r##"{"type":"shader","preset":"turbulence","sksl":"author source"}"##;
    let fill: PenFill = serde_json::from_str(json).expect("combined shader parses");
    let value = serde_json::to_value(&fill).expect("combined shader serializes");
    assert_eq!(value["preset"], "turbulence");
    assert_eq!(value["sksl"], "author source");
}

#[test]
fn shader_fill_unknown_preset_is_preserved_without_panicking() {
    let json = r##"{"type":"shader","preset":"future_noise","sksl":"author source"}"##;
    let fill: PenFill =
        serde_json::from_str(json).expect("unknown preset stays forward-compatible");
    let value = serde_json::to_value(&fill).expect("unknown preset serializes");
    assert_eq!(value["preset"], "future_noise");
    let roundtripped: PenFill = serde_json::from_value(value).expect("round-trip parses");
    assert_eq!(fill, roundtripped);
}

#[test]
fn shader_fill_wgsl_only_roundtrip() {
    let json = r##"{"type":"shader","wgsl":"@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 0.5, 1.0); }","uniforms":{"speed":1.25,"tint":"#3366ff"}}"##;
    let fill: PenFill = serde_json::from_str(json).expect("wgsl-only shader parses");
    let PenFill::Shader(body) = &fill else {
        panic!("expected shader fill");
    };
    assert!(body
        .wgsl
        .as_deref()
        .is_some_and(|src| src.contains("@fragment fn fs_main()")));
    assert!(body.sksl.is_none());
    assert!(body.preset.is_none());
    assert_eq!(
        body.preferred_source(),
        Some(ResolvedShaderSource::Wgsl(body.wgsl.as_deref().unwrap()))
    );

    let value = serde_json::to_value(&fill).expect("wgsl-only shader serializes");
    assert!(value.get("wgsl").is_some());
    assert!(value.get("sksl").is_none());
    assert!(value.get("preset").is_none());
    let roundtripped: PenFill = serde_json::from_value(value).expect("round-trip parses");
    assert_eq!(fill, roundtripped);
}

#[test]
fn shader_fill_legacy_sksl_only_omits_wgsl_and_selects_sksl() {
    let json =
        r##"{"type":"shader","sksl":"half4 main(float2 p){ return half4(0.2,0.4,0.6,1.0); }"}"##;
    let fill: PenFill = serde_json::from_str(json).expect("legacy sksl shader parses");
    let PenFill::Shader(body) = &fill else {
        panic!("expected shader fill");
    };
    assert!(body.wgsl.is_none());
    assert_eq!(
        body.preferred_source(),
        Some(ResolvedShaderSource::Sksl(body.sksl.as_deref().unwrap()))
    );
    let value = serde_json::to_value(&fill).expect("legacy sksl shader serializes");
    assert!(value.get("wgsl").is_none());
    assert!(value.get("sksl").is_some());
    let roundtripped: PenFill = serde_json::from_value(value).expect("round-trip parses");
    assert_eq!(fill, roundtripped);
}

#[test]
fn shader_fill_preset_turbulence_wins_and_omits_wgsl_and_sksl() {
    let json = r##"{"type":"shader","preset":"turbulence"}"##;
    let fill: PenFill = serde_json::from_str(json).expect("preset turbulence parses");
    let PenFill::Shader(body) = &fill else {
        panic!("expected shader fill");
    };
    assert_eq!(
        body.preferred_source(),
        Some(ResolvedShaderSource::Preset("turbulence"))
    );
    let value = serde_json::to_value(&fill).expect("preset turbulence serializes");
    assert_eq!(value["preset"], "turbulence");
    assert!(value.get("wgsl").is_none());
    assert!(value.get("sksl").is_none());
}

#[test]
fn shader_fill_wgsl_takes_precedence_over_sksl_and_roundtrips_both() {
    let json = r##"{"type":"shader","wgsl":"wgsl source","sksl":"legacy sksl source"}"##;
    let fill: PenFill = serde_json::from_str(json).expect("dual-track shader parses");
    let PenFill::Shader(body) = &fill else {
        panic!("expected shader fill");
    };
    assert_eq!(body.wgsl.as_deref(), Some("wgsl source"));
    assert_eq!(body.sksl.as_deref(), Some("legacy sksl source"));
    assert_eq!(
        body.preferred_source(),
        Some(ResolvedShaderSource::Wgsl("wgsl source"))
    );

    let value = serde_json::to_value(&fill).expect("dual-track shader serializes");
    assert_eq!(value["wgsl"], "wgsl source");
    assert_eq!(value["sksl"], "legacy sksl source");
    let roundtripped: PenFill = serde_json::from_value(value).expect("round-trip parses");
    assert_eq!(fill, roundtripped);

    // A known preset still takes precedence over both raw sources, while an
    // unknown preset falls through to wgsl before legacy sksl.
    let with_known: PenFill = serde_json::from_str(
        r##"{"type":"shader","preset":"turbulence","wgsl":"wgsl source","sksl":"sksl source"}"##,
    )
    .expect("known preset + dual-track parses");
    let PenFill::Shader(known_body) = &with_known else {
        panic!("expected shader fill");
    };
    assert_eq!(
        known_body.preferred_source(),
        Some(ResolvedShaderSource::Preset("turbulence"))
    );

    let with_unknown: PenFill = serde_json::from_str(
        r##"{"type":"shader","preset":"future_preset","wgsl":"wgsl source","sksl":"sksl source"}"##,
    )
    .expect("unknown preset + dual-track parses");
    let PenFill::Shader(unknown_body) = &with_unknown else {
        panic!("expected shader fill");
    };
    assert_eq!(
        unknown_body.preferred_source(),
        Some(ResolvedShaderSource::Wgsl("wgsl source"))
    );
}

#[test]
fn image_fill_roundtrip() {
    let json = r#"{"type":"image","url":"data:image/png;base64,...","mode":"tile","tileScale":0.38618907}"#;
    let f: PenFill = serde_json::from_str(json).unwrap();
    let PenFill::Image(image) = &f else {
        panic!("expected image fill");
    };
    assert_eq!(image.tile_scale, Some(0.38618907));
    let wire_scale = serde_json::to_value(f).unwrap()["tileScale"]
        .as_f64()
        .expect("numeric tile scale");
    assert!((wire_scale - 0.38618907).abs() < 1.0e-7);

    let old: PenFill =
        serde_json::from_str(r#"{"type":"image","url":"data:image/png;base64,...","mode":"tile"}"#)
            .unwrap();
    assert!(matches!(old, PenFill::Image(image) if image.tile_scale.is_none()));
}

#[test]
fn stroke_thickness_uniform() {
    let s: PenStroke = serde_json::from_str(r#"{"thickness":2.0}"#).unwrap();
    assert!(matches!(s.thickness, StrokeThickness::Uniform(2.0)));
}

#[test]
fn stroke_thickness_per_side() {
    let s: PenStroke = serde_json::from_str(r#"{"thickness":[1.0,2.0,3.0,4.0]}"#).unwrap();
    assert!(matches!(
        s.thickness,
        StrokeThickness::PerSide([1.0, 2.0, 3.0, 4.0])
    ));
}

#[test]
fn shadow_effect_roundtrip() {
    let json = r##"{"type":"shadow","offsetX":2.0,"offsetY":4.0,"blur":8.0,"spread":0.0,"color":"#00000080"}"##;
    let e: PenEffect = serde_json::from_str(json).unwrap();
    assert!(matches!(e, PenEffect::Shadow(_)));
}

#[test]
fn blur_effect_roundtrip() {
    let json = r#"{"type":"blur","radius":10.0}"#;
    let e: PenEffect = serde_json::from_str(json).unwrap();
    assert!(matches!(e, PenEffect::Blur(_)));
}
