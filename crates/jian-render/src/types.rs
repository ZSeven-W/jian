//! Public, backend-neutral scene primitive types for `jian-render`.
//!
//! Anti-corruption layer (spec §1.4 / §7 #4): none of these types expose
//! `wgpu`, `lyon`, `kurbo`, or `naga` internals, so both `PainterSceneAdapter`
//! and future `jian-ui::Element::paint` depend solely on Jian-owned types.

use std::sync::Arc;

/// Straight sRGB RGBA color with components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color4 {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color4 {
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn from_rgba_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    /// Decode `0xAARRGGBB` (matching `jian_core::render::RenderBackend::begin_frame`).
    pub const fn from_argb_u32(argb: u32) -> Self {
        let a = ((argb >> 24) & 0xff) as u8;
        let r = ((argb >> 16) & 0xff) as u8;
        let g = ((argb >> 8) & 0xff) as u8;
        let b = (argb & 0xff) as u8;
        Self::from_rgba_u8(r, g, b, a)
    }

    pub fn from_jian_color(c: jian_core::scene::Color) -> Self {
        Self::from_rgba_u8(c.r(), c.g(), c.b(), c.a())
    }

    pub fn from_widget_color(c: jian_widgets::Color) -> Self {
        Self::new(c.r, c.g, c.b, c.a)
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self {
            a: (self.a * opacity).clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub fn to_premul_array(self) -> [f32; 4] {
        let a = self.a.clamp(0.0, 1.0);
        [self.r * a, self.g * a, self.b * a, a]
    }
}

/// 2D affine matrix `[m11, m12, m21, m22, m31, m32]` mapping
/// `(x, y) -> (m11*x + m21*y + m31, m12*x + m22*y + m32)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2D(pub [f32; 6]);

impl Affine2D {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub const fn translation(tx: f32, ty: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, tx, ty])
    }

    pub const fn scale(sx: f32, sy: f32) -> Self {
        Self([sx, 0.0, 0.0, sy, 0.0, 0.0])
    }

    pub fn rotation(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self([c, s, -s, c, 0.0, 0.0])
    }

    pub fn from_jian(a: &jian_core::geometry::Affine2) -> Self {
        Self([a.m11, a.m12, a.m21, a.m22, a.m31, a.m32])
    }

    /// Post-multiply: apply `other` in local space, then `self`.
    pub fn concat(self, other: Self) -> Self {
        let [a11, a12, a21, a22, a31, a32] = self.0;
        let [b11, b12, b21, b22, b31, b32] = other.0;
        Self([
            a11 * b11 + a21 * b12,
            a12 * b11 + a22 * b12,
            a11 * b21 + a21 * b22,
            a12 * b21 + a22 * b22,
            a11 * b31 + a21 * b32 + a31,
            a12 * b31 + a22 * b32 + a32,
        ])
    }

    pub fn transform_point(self, x: f32, y: f32) -> [f32; 2] {
        let [m11, m12, m21, m22, m31, m32] = self.0;
        [m11 * x + m21 * y + m31, m12 * x + m22 * y + m32]
    }

    pub fn inverse(self) -> Option<Self> {
        let [a, b, c, d, tx, ty] = self.0;
        let det = a * d - b * c;
        if det.abs() < 1e-8 {
            return None;
        }
        let inv = 1.0 / det;
        Some(Self([
            d * inv,
            -b * inv,
            -c * inv,
            a * inv,
            (c * ty - d * tx) * inv,
            (b * tx - a * ty) * inv,
        ]))
    }

    /// True if there is no rotation or skew (`m12 == 0 && m21 == 0`).
    pub fn is_axis_aligned(self) -> bool {
        self.0[1].abs() < 1e-5 && self.0[2].abs() < 1e-5
    }

    /// True when two transforms share the same linear rotation/skew basis (up to
    /// uniform scale and translation), so two rounded-rect clips can be combined
    /// without requiring GPU stencil promotion.
    pub fn has_same_orientation(self, other: Self) -> bool {
        if self.is_axis_aligned() && other.is_axis_aligned() {
            return true;
        }
        let [a11, a12, a21, a22, _, _] = self.0;
        let [b11, b12, b21, b22, _, _] = other.0;
        let na = (a11 * a11 + a12 * a12).sqrt().max(1e-6);
        let nb = (b11 * b11 + b12 * b12).sqrt().max(1e-6);
        let ma = (a21 * a21 + a22 * a22).sqrt().max(1e-6);
        let mb = (b21 * b21 + b22 * b22).sqrt().max(1e-6);
        (a11 / na - b11 / nb).abs() < 1e-3
            && (a12 / na - b12 / nb).abs() < 1e-3
            && (a21 / ma - b21 / mb).abs() < 1e-3
            && (a22 / ma - b22 / mb).abs() < 1e-3
    }

    /// Approximate maximum linear scale factor (used for zoom-bucket path caching).
    pub fn max_scale(self) -> f32 {
        let [m11, m12, m21, m22, _, _] = self.0;
        let sx = (m11 * m11 + m12 * m12).sqrt();
        let sy = (m21 * m21 + m22 * m22).sqrt();
        sx.max(sy).max(1e-3)
    }
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Logical rectangle `(x, y, w, h)`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn from_jian(r: jian_core::geometry::Rect) -> Self {
        Self::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
    }

    pub fn from_widget(r: jian_widgets::Rect) -> Self {
        Self::new(r.origin.x, r.origin.y, r.size.x, r.size.y)
    }

    pub fn intersect(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        Self::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.w, self.h]
    }
}

/// Per-corner border radii `[tl, tr, br, bl]`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CornerRadii(pub [f32; 4]);

impl CornerRadii {
    pub const ZERO: Self = Self([0.0; 4]);

    pub const fn uniform(r: f32) -> Self {
        Self([r, r, r, r])
    }

    pub fn from_jian(r: jian_core::render::BorderRadii) -> Self {
        Self([r.tl, r.tr, r.br, r.bl])
    }

    pub fn is_zero(self) -> bool {
        self.0.iter().all(|v| *v <= 0.0)
    }
}

/// Vector path winding fill rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

/// Line / path stroke cap style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StrokeCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// Path stroke join style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StrokeJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Stroke configuration for paths.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    pub color: Color4,
    pub width: f32,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
    pub miter_limit: f32,
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
}

impl StrokeStyle {
    pub fn simple(color: Color4, width: f32) -> Self {
        Self {
            color,
            width,
            cap: StrokeCap::Butt,
            join: StrokeJoin::Miter,
            miter_limit: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
        }
    }
}

/// Gradient stop (`offset` in `0.0..=1.0`, straight sRGB `color`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientStopF {
    pub offset: f32,
    pub color: Color4,
}

/// Linear gradient specification (`angle_deg`: 0 = left->right, 90 = top->bottom).
#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradientDef {
    pub angle_deg: f32,
    pub stops: Vec<GradientStopF>,
    pub opacity: f32,
}

impl LinearGradientDef {
    /// Convert `angle_deg` into normalized `[start_x, start_y, end_x, end_y]`
    /// inside `[0, 1]^2`.
    pub fn normalized_endpoints(&self) -> [f32; 4] {
        let rad = self.angle_deg.to_radians();
        let dx = rad.cos() * 0.5;
        let dy = rad.sin() * 0.5;
        [0.5 - dx, 0.5 - dy, 0.5 + dx, 0.5 + dy]
    }
}

/// Radial gradient specification (normalized `cx, cy, radius`).
#[derive(Debug, Clone, PartialEq)]
pub struct RadialGradientDef {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub stops: Vec<GradientStopF>,
    pub opacity: f32,
}

/// Fill style for `SdfQuad` and `VectorPath`.
#[derive(Debug, Clone, PartialEq)]
pub enum QuadFill {
    None,
    Solid(Color4),
    LinearGradient(LinearGradientDef),
    RadialGradient(RadialGradientDef),
}

/// Tier-1 `SdfQuad` primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct SdfQuadPrimitive {
    pub rect: RectF,
    pub radii: CornerRadii,
    pub fill: QuadFill,
    pub stroke_color: Color4,
    pub stroke_width: f32,
    pub opacity: f32,
}

/// Drop or inner analytic shadow kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShadowKind {
    Drop,
    Inner,
}

/// Tier-1 `AnalyticShadow` primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowPrimitive {
    pub rect: RectF,
    pub radii: CornerRadii,
    pub color: Color4,
    pub offset: [f32; 2],
    pub blur_sigma: f32,
    pub spread: f32,
    pub kind: ShadowKind,
}

/// Backing pixel format of an `AtlasSprite`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteFormat {
    AlphaR8,
    ColorRgba8,
}

/// Tier-1 `AtlasSprite` primitive referencing a glyph/icon key in the atlas.
#[derive(Debug, Clone, PartialEq)]
pub struct AtlasSpritePrimitive {
    pub key: u64,
    pub rect: RectF,
    pub color: Color4,
    pub format: SpriteFormat,
    /// Optional inline pixel upload if the key is not yet resident in the atlas.
    pub upload: Option<AtlasUpload>,
}

/// Inline bitmap payload for uploading a glyph/icon into `GlyphAndIconAtlas`.
#[derive(Debug, Clone, PartialEq)]
pub struct AtlasUpload {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

/// Image placement mode (mirrors `jian_widgets::ImageDrawMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ImageFitMode {
    #[default]
    Fill,
    Fit,
    Crop,
    Tile,
    Stretch,
}

impl From<jian_widgets::ImageDrawMode> for ImageFitMode {
    fn from(m: jian_widgets::ImageDrawMode) -> Self {
        match m {
            jian_widgets::ImageDrawMode::Fill => Self::Fill,
            jian_widgets::ImageDrawMode::Fit => Self::Fit,
            jian_widgets::ImageDrawMode::Crop => Self::Crop,
            jian_widgets::ImageDrawMode::Tile => Self::Tile,
            jian_widgets::ImageDrawMode::Stretch => Self::Stretch,
        }
    }
}

/// 7-parameter inline color adjustments in `[-100, 100]` UI slider range.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImageColorAdjustments {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub tint: f32,
    pub highlights: f32,
    pub shadows: f32,
}

impl From<jian_widgets::ImageAdjustments> for ImageColorAdjustments {
    fn from(a: jian_widgets::ImageAdjustments) -> Self {
        Self {
            exposure: a.exposure,
            contrast: a.contrast,
            saturation: a.saturation,
            temperature: a.temperature,
            tint: a.tint,
            highlights: a.highlights,
            shadows: a.shadows,
        }
    }
}

/// Tier-1 `ImageQuad` primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageQuadPrimitive {
    pub cache_key: String,
    pub encoded_bytes: Option<Arc<Vec<u8>>>,
    /// Already decoded pixels, drawn instead of `encoded_bytes`. A new
    /// picture under the same `cache_key` replaces the previous one.
    pub frame: Option<jian_widgets::VideoFrame>,
    pub rect: RectF,
    pub radii: CornerRadii,
    pub mode: ImageFitMode,
    pub uv_transform: Option<Affine2D>,
    pub tile_scale: f32,
    pub adjustments: ImageColorAdjustments,
    pub opacity: f32,
}

/// Tier-1 `CrispLine` primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct LinePrimitive {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub color: Color4,
    pub width: f32,
    pub cap: StrokeCap,
    pub dash_len: f32,
    pub gap_len: f32,
    pub dash_offset: f32,
}

/// Vector path command (backend-neutral, mirrors `jian_core::render::PathCommand`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathSeg {
    MoveTo([f32; 2]),
    LineTo([f32; 2]),
    QuadTo([f32; 2], [f32; 2]),
    CubicTo([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

impl From<jian_core::render::PathCommand> for PathSeg {
    fn from(c: jian_core::render::PathCommand) -> Self {
        match c {
            jian_core::render::PathCommand::MoveTo(p) => Self::MoveTo([p.x, p.y]),
            jian_core::render::PathCommand::LineTo(p) => Self::LineTo([p.x, p.y]),
            jian_core::render::PathCommand::QuadTo(c1, p) => Self::QuadTo([c1.x, c1.y], [p.x, p.y]),
            jian_core::render::PathCommand::CubicTo(c1, c2, p) => {
                Self::CubicTo([c1.x, c1.y], [c2.x, c2.y], [p.x, p.y])
            }
            jian_core::render::PathCommand::Close => Self::Close,
        }
    }
}

/// Tier-2 `VectorPath` primitive (filled and/or stroked via `kurbo` + `lyon` + 4x MSAA).
#[derive(Debug, Clone, PartialEq)]
pub struct VectorPathPrimitive {
    pub segments: Vec<PathSeg>,
    pub fill: QuadFill,
    pub fill_rule: FillRule,
    pub stroke: Option<StrokeStyle>,
    pub opacity: f32,
    pub gradient_bounds: Option<RectF>,
}

/// Tier-2 `MeshGradient` primitive (`rows x cols` Gouraud lattice).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshGradientPrimitive {
    pub rect: RectF,
    pub radii: CornerRadii,
    pub rows: u32,
    pub cols: u32,
    pub colors: Vec<Color4>,
    pub opacity: f32,
}

/// Custom shader source kind.
#[derive(Debug, Clone, PartialEq)]
pub enum CustomShaderSource {
    /// Built-in procedural WGSL fractal turbulence shader.
    PresetTurbulence,
    /// Native WGSL fragment shader source.
    Wgsl(String),
    /// Legacy SkSL source translated via lightweight GLSL 450 preprocessor -> `naga`.
    LegacySksl(String),
}

/// Uniform binding for a custom shader fill.
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderUniformBinding {
    pub name: String,
    pub values: Vec<f32>,
}

/// Tier-2 `CustomShader` primitive.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomShaderPrimitive {
    pub rect: RectF,
    pub radii: CornerRadii,
    pub source: CustomShaderSource,
    pub uniforms: Vec<ShaderUniformBinding>,
    pub opacity: f32,
    pub fallback: Color4,
}

/// All 16 compositing blend modes (mirrors `jian_widgets::ImageBlendMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum BlendMode {
    #[default]
    Normal = 0,
    Darken = 1,
    Multiply = 2,
    Screen = 3,
    Overlay = 4,
    Lighten = 5,
    Difference = 6,
    Hue = 7,
    Saturation = 8,
    Color = 9,
    Luminosity = 10,
    SoftLight = 11,
    ColorDodge = 12,
    ColorBurn = 13,
    HardLight = 14,
    Exclusion = 15,
}

impl From<jian_widgets::ImageBlendMode> for BlendMode {
    fn from(m: jian_widgets::ImageBlendMode) -> Self {
        match m {
            jian_widgets::ImageBlendMode::Normal => Self::Normal,
            jian_widgets::ImageBlendMode::Darken => Self::Darken,
            jian_widgets::ImageBlendMode::Multiply => Self::Multiply,
            jian_widgets::ImageBlendMode::Screen => Self::Screen,
            jian_widgets::ImageBlendMode::Overlay => Self::Overlay,
            jian_widgets::ImageBlendMode::Lighten => Self::Lighten,
            jian_widgets::ImageBlendMode::Difference => Self::Difference,
            jian_widgets::ImageBlendMode::Hue => Self::Hue,
            jian_widgets::ImageBlendMode::Saturation => Self::Saturation,
            jian_widgets::ImageBlendMode::Color => Self::Color,
            jian_widgets::ImageBlendMode::Luminosity => Self::Luminosity,
            jian_widgets::ImageBlendMode::SoftLight => Self::SoftLight,
            jian_widgets::ImageBlendMode::ColorDodge => Self::ColorDodge,
            jian_widgets::ImageBlendMode::ColorBurn => Self::ColorBurn,
            jian_widgets::ImageBlendMode::HardLight => Self::HardLight,
            jian_widgets::ImageBlendMode::Exclusion => Self::Exclusion,
        }
    }
}

/// Pixel mask mode applied with Porter-Duff `DstIn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaskMode {
    Alpha,
    Luminance,
}

/// Clipping shape pushed onto the clip stack.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipShape {
    Rect(RectF),
    RoundRect {
        rect: RectF,
        radii: CornerRadii,
    },
    Oval(RectF),
    Polygon(Vec<[f32; 2]>),
    Path {
        segments: Vec<PathSeg>,
        fill_rule: FillRule,
    },
}

/// Refraction applied to a backdrop-blur layer, in the coordinate space of
/// the scene op that pushes it (mapped through the current transform).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassParams {
    /// The glass shape whose rim bends the backdrop.
    pub rect: RectF,
    pub radii: CornerRadii,
    /// Displacement at the rim; negative samples from outside the shape.
    pub strength: f32,
    /// Depth of the band, measured in from the rim, that bends.
    pub width: f32,
    /// 0..1: red and blue sample this fraction further / nearer than green.
    pub dispersion: f32,
    /// A second lobe the lens melts into (smooth union), for liquid blobs.
    pub merge: Option<GlassLobe>,
}

impl GlassParams {
    /// The widget-level description, with lengths clamped to be non-negative.
    pub fn from_widget(g: jian_widgets::GlassRefraction) -> Self {
        Self {
            rect: RectF::from_widget(g.rect),
            radii: CornerRadii(g.radii),
            strength: g.strength,
            width: g.width.max(0.0),
            dispersion: g.dispersion.clamp(0.0, 1.0),
            merge: g.merge.map(|m| GlassLobe {
                rect: RectF::from_widget(m.rect),
                radii: CornerRadii(m.radii),
                smooth: m.smooth.max(0.0),
            }),
        }
    }
}

/// A rounded rect that a glass lens smoothly unions with its main shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassLobe {
    pub rect: RectF,
    pub radii: CornerRadii,
    /// Smooth-union radius: how far apart the two rims start to bridge.
    pub smooth: f32,
}
