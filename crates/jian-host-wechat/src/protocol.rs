//! Serializable Canvas 2D + Host-Service wire protocol shared with
//! `@zseven-w/jian-wechat` inside WeChat Mini Programs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Logical viewport and safe-area geometry published to `$viewport` and Mini Program Canvas 2D.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeChatViewport {
    pub width: f32,
    pub height: f32,
    pub dpr: f32,
    pub safe_top: f32,
    pub safe_bottom: f32,
    pub safe_left: f32,
    pub safe_right: f32,
}

impl Default for WeChatViewport {
    fn default() -> Self {
        Self {
            width: 375.0,
            height: 667.0,
            dpr: 2.0,
            safe_top: 0.0,
            safe_bottom: 0.0,
            safe_left: 0.0,
            safe_right: 0.0,
        }
    }
}

/// Packed `#RRGGBBAA` / `u32` (0xRRGGBBAA) representation emitted in draw commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl From<jian_core::scene::Color> for RgbaColor {
    fn from(c: jian_core::scene::Color) -> Self {
        Self {
            r: c.r(),
            g: c.g(),
            b: c.b(),
            a: c.a(),
        }
    }
}

/// Uniform border radius per corner (`[tl, tr, br, bl]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CornerRadii {
    pub tl: f32,
    pub tr: f32,
    pub br: f32,
    pub bl: f32,
}

impl From<jian_core::render::BorderRadii> for CornerRadii {
    fn from(b: jian_core::render::BorderRadii) -> Self {
        Self {
            tl: b.tl,
            tr: b.tr,
            br: b.br,
            bl: b.bl,
        }
    }
}

/// Stroke style for geometric primitives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrokeStyle {
    pub color: RgbaColor,
    pub width: f32,
}

impl From<&jian_core::render::StrokeOp> for StrokeStyle {
    fn from(s: &jian_core::render::StrokeOp) -> Self {
        Self {
            color: s.color.into(),
            width: s.width,
        }
    }
}

/// Gradient stop (`offset` in `[0, 1]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradientStopWire {
    pub offset: f32,
    pub color: RgbaColor,
}

/// Vector path verb matching Canvas 2D path methods.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "camelCase")]
pub enum PathStep {
    M {
        x: f32,
        y: f32,
    },
    L {
        x: f32,
        y: f32,
    },
    Q {
        cx: f32,
        cy: f32,
        x: f32,
        y: f32,
    },
    C {
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    },
    Z,
}

/// Styled span inside a rich text run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeChatTextSpan {
    pub content: String,
    pub font_family: String,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub letter_spacing: f32,
    pub color: RgbaColor,
}

/// Canvas 2D draw command stream covering 100% of `ScenePaintCommand` & `DrawOp`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum WeChatDrawCmd {
    PushClip {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    PushTransform {
        m: [f32; 6],
    },
    Pop,
    PushLayer {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    PushOpacity {
        alpha: f32,
    },
    PopLayer,
    ApplyBlur {
        sigma: f32,
    },
    ApplyShadow {
        color: RgbaColor,
        dx: f32,
        dy: f32,
        blur: f32,
        spread: f32,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: Option<RgbaColor>,
        stroke: Option<StrokeStyle>,
        opacity: f32,
    },
    RoundedRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        fill: Option<RgbaColor>,
        stroke: Option<StrokeStyle>,
        opacity: f32,
    },
    Path {
        steps: Vec<PathStep>,
        fill: Option<RgbaColor>,
        stroke: Option<StrokeStyle>,
        opacity: f32,
    },
    Image {
        cache_key: String,
        kind: String,
        src: String,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        opacity: f32,
    },
    Text {
        content: String,
        font_family: String,
        font_size: f32,
        font_weight: u16,
        color: RgbaColor,
        x: f32,
        y: f32,
        max_width: f32,
        align: String,
        line_height: f32,
    },
    RichText {
        x: f32,
        y: f32,
        max_width: f32,
        align: String,
        line_height: f32,
        spans: Vec<WeChatTextSpan>,
    },
    LinearGradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        angle_deg: f32,
        stops: Vec<GradientStopWire>,
        opacity: f32,
        stroke: Option<StrokeStyle>,
    },
    RadialGradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        cx: f32,
        cy: f32,
        radius: f32,
        stops: Vec<GradientStopWire>,
        opacity: f32,
        stroke: Option<StrokeStyle>,
    },
    MeshGradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        rows: u32,
        cols: u32,
        colors: Vec<RgbaColor>,
        opacity: f32,
        stroke: Option<StrokeStyle>,
    },
    ShaderRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        fallback: RgbaColor,
        opacity: f32,
        stroke: Option<StrokeStyle>,
    },
    ShadowedRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radii: CornerRadii,
        color: RgbaColor,
        dx: f32,
        dy: f32,
        blur: f32,
        spread: f32,
    },
    Icon {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        name: String,
        family: Option<String>,
        color: RgbaColor,
    },
}

/// Active editable input geometry driving WeChat Mini Program's native `<input>` / `<textarea>` proxy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeChatImeOverlay {
    pub visible: bool,
    pub node_id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub value: String,
    pub multiline: bool,
    pub password: bool,
    pub numeric: bool,
    pub font_size: f32,
    pub cursor_utf16: u32,
    pub return_key_hint: String,
}

/// Async or fire-and-forget host request emitted by `jian-core` services for WeChat `wx.*` execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WeChatHostRequest {
    NetworkRequest {
        id: u32,
        url: String,
        method: String,
        headers: BTreeMap<String, String>,
        body: Option<Value>,
        timeout_ms: Option<u64>,
    },
    StorageGet {
        id: u32,
        key: String,
    },
    StorageSet {
        id: u32,
        key: String,
        value: Value,
    },
    StorageDelete {
        id: u32,
        key: String,
    },
    StorageClear {
        id: u32,
    },
    StorageKeys {
        id: u32,
    },
    ClipboardRead {
        id: u32,
    },
    ClipboardWrite {
        id: u32,
        text: String,
    },
    Toast {
        message: String,
        level: String,
        duration_ms: u32,
    },
    Alert {
        title: String,
        message: String,
    },
    Confirm {
        id: u32,
        title: String,
        message: String,
    },
    Navigate {
        action: String,
        path: String,
    },
    OpenUrl {
        url: String,
    },
    ImageFetch {
        id: u32,
        url: String,
    },
    ImeControl {
        op: String,
        request_id: u64,
    },
}

/// Complete per-frame response returned by `jian_wx_pump_and_render`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeChatFramePayload {
    pub needs_paint: bool,
    pub next_wake_ms: Option<u64>,
    pub clear_color: u32,
    pub viewport: WeChatViewport,
    pub commands: Vec<WeChatDrawCmd>,
    pub ime_overlay: Option<WeChatImeOverlay>,
    pub host_requests: Vec<WeChatHostRequest>,
    pub warnings: Vec<String>,
}
