use serde::{Deserialize, Serialize};

// --- Blend mode ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    Normal,
    Darken,
    Multiply,
    Screen,
    Overlay,
    Lighten,
    Difference,
    Hue,
    Saturation,
    Color,
    Luminosity,
    SoftLight,
    ColorDodge,
    ColorBurn,
    HardLight,
    Exclusion,
}

// --- Fills ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
pub struct GradientStop {
    pub offset: f32,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
pub struct ImageOriginalSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
pub struct ImageTransform {
    pub m00: f32,
    pub m01: f32,
    pub m02: f32,
    pub m10: f32,
    pub m11: f32,
    pub m12: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum ImageFillMode {
    Fill,
    Fit,
    Crop,
    Tile,
    Stretch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PenFill {
    Solid(SolidFillBody),
    LinearGradient(LinearGradientBody),
    RadialGradient(RadialGradientBody),
    MeshGradient(MeshGradientBody),
    Shader(ShaderFillBody),
    Image(ImageFillBody),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct SolidFillBody {
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct LinearGradientBody {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f32>,
    pub stops: Vec<GradientStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct RadialGradientBody {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cx: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cy: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    pub stops: Vec<GradientStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
}

/// A single vertex of a `MeshGradient` grid. `row`/`col` are 0-based
/// indices into a `rows`×`cols` lattice; `color` is the Gouraud-shaded
/// colour anchored at that vertex.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct MeshVertexStop {
    pub row: u32,
    pub col: u32,
    pub color: String,
}

/// Uniform-grid mesh gradient (v1). A `rows`×`cols` lattice of
/// `MeshVertexStop`s is Gouraud-interpolated across the node's
/// round-rect. Mirrors the sibling gradient bodies for the shared
/// `explain`/`opacity`/`blend_mode` tail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct MeshGradientBody {
    pub rows: u32,
    pub cols: u32,
    pub stops: Vec<MeshVertexStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
}

/// One named uniform value bound into an SkSL shader fill via
/// `RuntimeShaderBuilder` at paint time. `untagged` so the wire form is
/// the bare JSON scalar/array the author wrote — a number is a `float`,
/// a number array is a `vec2`/`vec3`/`vec4`, and a hex string is a
/// `color` mapped to a `vec4` (premultiplied RGBA). The named-uniforms
/// map on `ShaderFillBody` is optional; a shader may take none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(untagged)]
pub enum ShaderUniformValue {
    /// `float` uniform.
    Float(f32),
    /// Float vector, matrix or flattened array. The declared SkSL uniform
    /// determines the expected arity; mismatches are left at zero.
    Vec(Vec<f32>),
    /// `color` uniform — a `#rgb` / `#rrggbb` / `#rrggbbaa` hex string
    /// the backend expands into a `vec4` before binding.
    Color(String),
}

/// Closed v1 authoring schema for [`ShaderFillBody::preset`]. The stored
/// field remains an open string so future preset names can round-trip through
/// older readers without panicking or losing data.
#[doc(hidden)]
#[derive(schemars::JsonSchema)]
#[schemars(rename_all = "snake_case")]
pub enum ShaderPresetV1 {
    Turbulence,
    #[schemars(rename = "candlesticks_3d")]
    Candlesticks3d,
    SparkBurst,
    IridescentGlass,
}

/// Resolved authoring source selected from a [`ShaderFillBody`].
///
/// Precedence follows Program I's dual-track rule: a recognized built-in
/// `preset` wins first, followed by native `wgsl`, followed by legacy `sksl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedShaderSource<'a> {
    Preset(&'a str),
    Wgsl(&'a str),
    Sksl(&'a str),
}

/// Custom shader fill (Program I dual-track: WGSL primary, legacy SkSL
/// retained for round-trip compatibility). Authors may provide RAW WGSL in
/// `wgsl`, legacy SkSL in `sksl`, or ask the loader to expand a built-in
/// source through `preset`. A recognized preset wins when combined with raw
/// sources; when both `wgsl` and `sksl` are present without a recognized
/// preset, `wgsl` takes precedence over legacy `sksl`. Unknown preset strings
/// remain on the wire for forward compatibility and fall through to `wgsl` /
/// `sksl`.
///
/// Raw shader source is treated as untrusted: on compile failure the backend
/// degrades to a visible solid fill (the first `color` uniform, else
/// mid-gray) and never panics. Mirrors the sibling gradient bodies for the
/// shared `opacity`/`blend_mode` tail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct ShaderFillBody {
    /// Loader-expanded source selector. Expansion is runtime-only and is
    /// never serialized into `wgsl` or `sksl`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ShaderPresetV1>")]
    #[cfg_attr(
        feature = "export-ts",
        ts(type = "\"turbulence\" | \"candlesticks_3d\" | \"spark_burst\" | \"iridescent_glass\" | null", optional = nullable)
    )]
    pub preset: Option<String>,
    /// Optional RAW WGSL fragment shader source (Program I native shader
    /// track). Preferred over legacy `sksl` when both are present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "export-ts", ts(optional = nullable))]
    pub wgsl: Option<String>,
    /// Optional RAW SkSL source (legacy; deprecated in favor of `wgsl` and
    /// retained so existing documents round-trip without data loss).
    /// Entrypoint: `half4 main(float2 fragCoord)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "export-ts", ts(optional = nullable))]
    pub sksl: Option<String>,
    /// Optional named-uniform map (`float` / `vec*` / `color`). A
    /// shader may declare none; absent or empty both mean "no uniforms".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uniforms: Option<std::collections::BTreeMap<String, ShaderUniformValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
}

impl ShaderFillBody {
    /// Returns true if `preset` names one of the built-in v1 presets.
    pub fn is_known_preset(preset: &str) -> bool {
        matches!(
            preset,
            "turbulence" | "candlesticks_3d" | "spark_burst" | "iridescent_glass"
        )
    }

    /// Selects the active shader source according to dual-track precedence:
    /// recognized `preset` > `wgsl` > legacy `sksl`.
    pub fn preferred_source(&self) -> Option<ResolvedShaderSource<'_>> {
        if let Some(preset) = self.preset.as_deref() {
            if Self::is_known_preset(preset) {
                return Some(ResolvedShaderSource::Preset(preset));
            }
        }
        if let Some(wgsl) = self.wgsl.as_deref().filter(|s| !s.is_empty()) {
            return Some(ResolvedShaderSource::Wgsl(wgsl));
        }
        if let Some(sksl) = self.sksl.as_deref().filter(|s| !s.is_empty()) {
            return Some(ResolvedShaderSource::Sksl(sksl));
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct ImageFillBody {
    // Image-fill source — an `Arc`-shared string (`data:` URL or path),
    // same rationale as `ImageNode.src` (see `crate::node::ImageSrc`): a
    // multi-MB data URL here is otherwise cloned + content-compared on
    // every scene-cache refresh. Wire form stays a plain string.
    #[schemars(with = "String")]
    #[cfg_attr(feature = "export-ts", ts(as = "String"))]
    pub url: crate::node::ImageSrc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ImageFillMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_size: Option<ImageOriginalSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<ImageTransform>,
    /// Figma TILE paint scale. A value of `1.0` draws each source bitmap pixel
    /// as one document pixel; omitted values retain that default. Other image
    /// placement modes ignore this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "export-ts", ts(optional = nullable))]
    pub tile_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
    /// Per-fill compositing mode. Optional for wire compatibility with
    /// documents authored before image fills supported blending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<BlendMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlights: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<f32>,
}

// --- Stroke ---

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct SidedThickness {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(untagged)]
pub enum StrokeThickness {
    Uniform(f32),
    PerSide([f32; 4]),
    Sided(SidedThickness),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum StrokeAlign {
    Inside,
    Center,
    Outside,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum StrokeJoin {
    Miter,
    Bevel,
    Round,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum StrokeCap {
    None,
    Round,
    Square,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct PenStroke {
    pub thickness: StrokeThickness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<StrokeAlign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<StrokeJoin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<StrokeCap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_pattern: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_offset: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Vec<PenFill>>,
}

// --- Effect ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PenEffect {
    Blur(BlurBody),
    BackgroundBlur(BlurBody),
    #[serde(alias = "drop-shadow")]
    Shadow(ShadowBody),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
pub struct BlurBody {
    pub radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// Liquid glass (`background_blur` only): how far, in px, the rim bends
    /// the backdrop. Negative bends it the other way. Renderers without
    /// refraction keep the plain frosted backdrop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refraction: Option<f32>,
    /// Depth in px, measured in from the rim, of the band that bends
    /// (default: a third of the shape's shorter side).
    #[serde(
        default,
        rename = "refractionWidth",
        skip_serializing_if = "Option::is_none"
    )]
    pub refraction_width: Option<f32>,
    /// 0..1 chromatic split of the bent backdrop (red and blue fringes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispersion: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct ShadowBody {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: String,
}

#[cfg(test)]
mod effect_visibility_tests {
    use super::{BlurBody, ShadowBody};

    #[test]
    fn liquid_glass_fields_are_optional_and_round_trip() {
        let plain: BlurBody = serde_json::from_str(r#"{"radius":20}"#).unwrap();
        assert_eq!(plain.refraction, None);
        assert_eq!(serde_json::to_string(&plain).unwrap(), r#"{"radius":20.0}"#);

        let glass: BlurBody = serde_json::from_str(
            r#"{"radius":12,"refraction":10,"refractionWidth":14,"dispersion":0.4}"#,
        )
        .unwrap();
        assert_eq!(glass.refraction, Some(10.0));
        assert_eq!(glass.refraction_width, Some(14.0));
        assert_eq!(glass.dispersion, Some(0.4));
        let json = serde_json::to_string(&glass).unwrap();
        assert!(json.contains(r#""refractionWidth":14.0"#), "{json}");
    }

    #[test]
    fn effect_visibility_is_optional_and_round_trips() {
        let blur: BlurBody = serde_json::from_str(r#"{"radius":10}"#).unwrap();
        assert_eq!(blur.visible, None);
        assert_eq!(serde_json::to_string(&blur).unwrap(), r#"{"radius":10.0}"#);

        let shadow: ShadowBody = serde_json::from_str(
            r##"{"inner":false,"visible":false,"offsetX":0,"offsetY":4,"blur":8,"spread":0,"color":"#00000040"}"##,
        )
        .unwrap();
        assert_eq!(shadow.visible, Some(false));
        assert!(serde_json::to_string(&shadow)
            .unwrap()
            .contains(r#""visible":false"#));
    }
}

// --- Styled text segment ---

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "snake_case")]
pub enum FontStyleKind {
    Normal,
    Italic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[cfg_attr(feature = "export-ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "export-ts", ts(export, export_to = "ops.ts"))]
#[serde(rename_all = "camelCase")]
pub struct StyledTextSegment {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_style: Option<FontStyleKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strikethrough: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
