//! `LayoutScene` — a paint-only, layout-resolved render scene.
//!
//! This is the migration target for `CanvasViewport`: a tree of
//! resolved render nodes that a painter can walk and reproduce the
//! current canvas pixel-for-pixel, WITHOUT depending on the editor's
//! `Document` (which mixes in selection / chat / history / UI state).
//!
//! Distinctions from `op_editor_core::EditorState`:
//!
//! - **No editor state.** `LayoutScene` carries no `selected`,
//!   `tool`, `viewport`, `chat`, `history`, `components`, `ui`. The
//!   selection overlay + grid + viewport transform are the host
//!   painter's concern, layered on top of the scene.
//! - **Layout-resolved geometry.** Every [`SceneNode::bounds`] is the
//!   absolute doc-space AABB produced by jian's taffy `LayoutEngine` —
//!   NOT the authored `(x, y, w, h)`. A future painter draws straight
//!   from `bounds` with no second layout pass.
//! - **Fills are concrete.** Variable `$ref` fills / strokes are
//!   resolved against the editor's variables + active theme at build
//!   time, so [`SceneNode::fill`] is always a final paintable colour.
//!
//! The builder lives in `op-pen-loader`
//! (`editor_state_to_layout_scene`); nothing consumes `LayoutScene`
//! yet — `CanvasViewport` is flipped onto it in a later step.
//!
//! wasm32-clean: only `crate::{Color, Point2D, Rect}` + the scene's
//! own paint enums (`NodeKind` / `Effect`). The web host builds
//! scenes too.

pub use crate::layout_scene_fill::SceneFillLayer;
pub use crate::layout_scene_reach::HitReach;
use crate::scene_geometry::rect_has_extent;
pub use crate::scene_geometry::{regular_polygon_points, stable_image_source_id};
pub use jian_ops_schema::node::MaskType;
use jian_widgets::{Color, ImageAdjustments, ImageBlendMode, ImageDrawMode, Point2D, Rect};
#[cfg(any(test, feature = "test-support"))]
use std::cell::Cell;
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static FIND_VISIT_COUNT: Cell<usize> = const { Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn reset_find_visit_count() {
    FIND_VISIT_COUNT.with(|count| count.set(0));
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_visit_count() -> usize {
    FIND_VISIT_COUNT.with(Cell::get)
}

#[cfg(any(test, feature = "test-support"))]
fn record_find_visit() {
    FIND_VISIT_COUNT.with(|count| count.set(count.get() + 1));
}

/// Node kinds the canvas painter draws. `Other` round-trips unknown
/// kinds so an unfamiliar serialized node never errors the painter.
///
/// This is a paint-time scene enum — it lives with [`LayoutScene`]
/// because the resolved render tree is its only consumer. It is
/// deliberately NOT the canonical `jian_ops_schema` node model; the
/// scene builder maps `PenNode` variants onto it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Frame,
    Group,
    Rect,
    Ellipse,
    Polygon,
    Line,
    /// Pen-tool polyline. Geometry in `SceneNode.points`.
    Path,
    Text,
    Other(String),
}

impl NodeKind {
    /// Human-facing label for LayerPanel + PropertyPanel.
    pub fn label(&self) -> &str {
        match self {
            NodeKind::Frame => "Frame",
            NodeKind::Group => "Group",
            NodeKind::Rect => "Rect",
            NodeKind::Ellipse => "Ellipse",
            NodeKind::Polygon => "Polygon",
            NodeKind::Line => "Line",
            NodeKind::Path => "Path",
            NodeKind::Text => "Text",
            NodeKind::Other(s) => s.as_str(),
        }
    }
}

/// Shadow effect — offset + blur + colour, doc-px units. Mirrors the
/// TS `PenEffect` shadow variant (`offsetX` / `offsetY` / `blur` /
/// `color` / `inner`). An outer shadow paints behind the node's fill;
/// an `inner` shadow paints inset, clipped to the node silhouette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub color: Color,
    /// `true` = inset (inner) shadow; `false` = outer drop shadow.
    pub inner: bool,
}

/// One resolved gradient stop — offset 0.0..=1.0 plus the stop's
/// concrete colour (already hex-parsed and `$ref`-resolved by the
/// scene builder).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneGradientStop {
    pub offset: f32,
    pub color: Color,
}

/// A paintable gradient — either linear (canonical `.op` angle in
/// degrees, where 0° = bottom→top, 90° = left→right, 180° = top→bottom
/// — i.e. CSS `to-top` convention; the renderer subtracts 90° before
/// projecting endpoints) or radial (centre + radius as 0.0..=1.0
/// fractions of the node's bounds, with radius scaled against
/// `max(w, h)` for parity with the TS `pen-renderer`). Carries the
/// per-fill `opacity` so the painter can fold it into every stop's
/// alpha without mutating the stops themselves.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneGradient {
    Linear {
        /// Canonical `.op` angle (degrees, 0° = bottom→top).
        angle_deg: f32,
        opacity: f32,
        stops: Vec<SceneGradientStop>,
    },
    Radial {
        /// Centre x as a 0.0..=1.0 fraction of bounds width (0.5 = centre).
        cx: f32,
        /// Centre y as a 0.0..=1.0 fraction of bounds height.
        cy: f32,
        /// Outer radius as a 0.0..=1.0 fraction of `max(w, h)` — matches
        /// `pen-renderer/src/node-renderer.ts::node_renderer` so `.op`
        /// files import / export at the same radial size as the TS app.
        radius: f32,
        opacity: f32,
        stops: Vec<SceneGradientStop>,
    },
    /// Uniform-grid mesh gradient (v1). `colors` is a row-major
    /// `rows`×`cols` lattice (length == `rows * cols`); vertex `(r, c)`
    /// lives at `colors[r * cols + c]` and Gouraud-interpolates across
    /// the node's bounds.
    Mesh {
        rows: u32,
        cols: u32,
        colors: Vec<Color>,
        opacity: f32,
    },
}

/// One resolved SkSL shader uniform — a name plus a concrete float
/// vector (length 1 = float, 2/3/4 = vec2/3/4). A `color`-typed uniform
/// has already been expanded into a 4-float premultiplied-RGBA `vec4` by
/// the loader, so the painter binds it directly.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneShaderUniform {
    pub name: String,
    pub values: Vec<f32>,
}

/// A native SkSL shader fill (v1), parallel to [`SceneGradient`].
/// `sksl` is the RAW (untrusted) source; only the native Skia host
/// compiles + runs it (cached `RuntimeEffect`). Every other painter
/// degrades to `fallback` solid (documented parity gap, same as mesh).
/// `opacity` folds into the paint alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneShader {
    /// Timeline-owned time. Absent uses the live host or export clock.
    pub sample_time: Option<f32>,
    pub sksl: String,
    pub uniforms: Vec<SceneShaderUniform>,
    pub opacity: f32,
    /// Visible solid colour painted when the backend can't run the
    /// program (first `color` uniform, else mid-gray).
    pub fallback: Color,
}

/// Gaussian layer blur — blurs the node's own rendered content
/// (`LayerBlur`, Figma's "Layer blur"). `radius` is the CSS-style
/// blur radius in doc px; the painter converts it to a Skia sigma
/// (`radius / 2`) and applies it as a save-layer image filter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurEffect {
    pub radius: f32,
}

/// A visual effect painted with a [`SceneNode`]. Ships drop shadow
/// plus a Gaussian layer blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    DropShadow(DropShadow),
    /// Blur the node's own content (Figma "Layer blur").
    Blur(BlurEffect),
    /// Blur the already-painted backdrop within the node silhouette.
    BackgroundBlur {
        radius: f32,
        /// Liquid glass: also refract the backdrop through the silhouette.
        glass: Option<GlassRefractionEffect>,
    },
}

/// Liquid-glass refraction of a [`Effect::BackgroundBlur`], in doc px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassRefractionEffect {
    /// Rim displacement; negative bends the other way.
    pub refraction: f32,
    /// Depth of the bending band measured in from the rim; `None` = a third
    /// of the shape's shorter side.
    pub width: Option<f32>,
    /// 0..1 chromatic split.
    pub dispersion: f32,
}

/// A paint-only, layout-resolved render scene.
///
/// Built from an `op_editor_core::EditorState` by running jian's flex
/// layout pass and resolving variable `$ref` colours. Carries the
/// multi-page structure the canvas lays out plus, per page, the
/// resolved render-node tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutScene {
    /// Pages, in document order. The canvas paints one page at a time
    /// (`active_page_index`), but every page is resolved so page
    /// switches don't need a rebuild.
    pub pages: Vec<ScenePage>,
    /// Index into `pages` of the page the editor currently shows.
    /// Clamped into range by the builder.
    pub active_page_index: usize,
}

impl LayoutScene {
    /// The page the editor currently shows, or `None` when the scene
    /// has no pages.
    pub fn active_page(&self) -> Option<&ScenePage> {
        self.pages.get(self.active_page_index)
    }

    /// Union AABB of every top-level node's paint-visible bounds on the active
    /// page. Open containers include descendant overflow; clipping containers
    /// stop at their authored bounds. This is the extent a "zoom to fit"
    /// frames. `None` when the page is empty (nothing to fit).
    pub fn content_bounds(&self) -> Option<Rect> {
        let page = self.active_page()?;
        let mut acc: Option<Rect> = None;
        for child in &page.children {
            let b = child.visual_bounds();
            if b.size.x <= 0.0 && b.size.y <= 0.0 {
                continue;
            }
            acc = Some(match acc {
                None => b,
                Some(a) => {
                    let min_x = a.origin.x.min(b.origin.x);
                    let min_y = a.origin.y.min(b.origin.y);
                    let max_x = (a.origin.x + a.size.x).max(b.origin.x + b.size.x);
                    let max_y = (a.origin.y + a.size.y).max(b.origin.y + b.size.y);
                    Rect {
                        origin: Point2D::new(min_x, min_y),
                        size: Point2D::new(max_x - min_x, max_y - min_y),
                    }
                }
            });
        }
        acc
    }

    /// Translate selected render subtrees in-place without rebuilding the
    /// full layout scene. Used by live node drags: the canonical
    /// `EditorState` is still updated first, but simple absolute moves can
    /// keep paint in sync by patching the current scene until release-time
    /// layout reconciliation.
    pub fn translate_nodes(&mut self, ids: &[String], dx: f32, dy: f32) -> bool {
        if ids.is_empty() || (dx == 0.0 && dy == 0.0) {
            return false;
        }
        let Some(page) = self.pages.get_mut(self.active_page_index) else {
            return false;
        };
        page.translate_nodes(ids, dx, dy)
    }

    /// Repaint matched render nodes' resolved fill in-place without a
    /// layout rebuild. Live colour-picker drags update the canonical
    /// `EditorState` fill first, but a solid-colour change touches no
    /// layout, so the scene stays in sync by patching the resolved fill
    /// until release-time reconciliation. `color`'s alpha is scaled by
    /// each node's direct paint opacity to match scene-build; any isolated
    /// group alpha remains on `composite_opacity`. Returns whether any node
    /// matched.
    pub fn set_node_fill(&mut self, ids: &[String], color: Color) -> bool {
        if ids.is_empty() {
            return false;
        }
        let Some(page) = self.pages.get_mut(self.active_page_index) else {
            return false;
        };
        set_matching_node_fill(&mut page.children, ids, color)
    }

    /// Repaint matched render nodes' stroke colour in-place (see
    /// [`Self::set_node_fill`]). Only patches nodes that already carry a
    /// resolved stroke — adding a brand-new stroke needs the full rebuild
    /// (its width is not known here), so those nodes do not count as
    /// patched and the caller falls back to a layout pass.
    pub fn set_node_stroke_color(&mut self, ids: &[String], color: Color) -> bool {
        if ids.is_empty() {
            return false;
        }
        let Some(page) = self.pages.get_mut(self.active_page_index) else {
            return false;
        };
        set_matching_node_stroke(&mut page.children, ids, color)
    }
}

impl ScenePage {
    /// Depth-first search for the node with `id` anywhere in this
    /// page's render tree. Mirrors `ScenePage::find` so the
    /// selection-overlay + pen-rubber-band painters can map an editor
    /// selection id onto the resolved scene node.
    pub fn find(&self, id: &str) -> Option<&SceneNode> {
        for child in &self.children {
            if let Some(found) = child.find(id) {
                return Some(found);
            }
        }
        None
    }

    fn translate_nodes(&mut self, ids: &[String], dx: f32, dy: f32) -> bool {
        translate_matching_nodes(&mut self.children, ids, dx, dy)
    }
}

fn translate_matching_nodes(nodes: &mut [SceneNode], ids: &[String], dx: f32, dy: f32) -> bool {
    let mut changed = false;
    for node in nodes {
        if ids.iter().any(|id| id == &node.id) {
            node.translate_subtree(dx, dy);
            node.forget_hit_reach();
            changed = true;
        } else if translate_matching_nodes(&mut node.children, ids, dx, dy) {
            node.forget_hit_reach();
            changed = true;
        }
    }
    changed
}

fn set_matching_node_fill(nodes: &mut [SceneNode], ids: &[String], color: Color) -> bool {
    let mut changed = false;
    for node in nodes {
        if ids.iter().any(|id| id == &node.id) {
            let baked_color = bake_node_alpha(color, node.opacity);
            // Legacy scenes only have `fill`. A layered scene can take the
            // cheap paint patch when its primary layer is solid; richer
            // primary paints must fall back to a canonical scene rebuild.
            // Layer colours stay authored: the layered painter applies node
            // opacity once to the assembled background stack.
            let layer_patched = node.fill_layers.is_empty()
                || node
                    .fill_layers
                    .first_mut()
                    .is_some_and(|layer| layer.set_solid_color(color));
            if layer_patched {
                node.fill = Some(baked_color);
                changed = true;
            }
        } else if set_matching_node_fill(&mut node.children, ids, color) {
            changed = true;
        }
    }
    changed
}

fn set_matching_node_stroke(nodes: &mut [SceneNode], ids: &[String], color: Color) -> bool {
    let mut changed = false;
    for node in nodes {
        if ids.iter().any(|id| id == &node.id) {
            // Only an existing resolved stroke can be repainted in place;
            // a fresh stroke would need a width the scene patch lacks, so
            // that case is left for the caller's rebuild fallback.
            if let Some(stroke) = node.stroke.as_mut() {
                stroke.color = bake_node_alpha(color, node.opacity);
                changed = true;
            }
        } else if set_matching_node_stroke(&mut node.children, ids, color) {
            changed = true;
        }
    }
    changed
}

/// Scale `color`'s alpha by a node's direct paint opacity so an in-place
/// paint patch matches what scene-build would have produced. Isolated group
/// alpha lives on `SceneNode::composite_opacity` and must not be folded in a
/// second time. Opaque fast-path when the direct paint is fully opaque.
fn bake_node_alpha(color: Color, opacity: f32) -> Color {
    if opacity >= 1.0 {
        return color;
    }
    Color {
        a: color.a * opacity.clamp(0.0, 1.0),
        ..color
    }
}

/// One resolved page — an artboard / page id + name + the top-level
/// resolved render nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenePage {
    /// Page id (the `.op` page id, or `"page-1"` for the single-page
    /// fallback). Identity only — the painter does not key off it.
    pub id: String,
    /// Page name — surfaced by the layer panel, not painted on canvas.
    pub name: String,
    /// Top-level resolved render nodes for this page.
    pub children: Vec<SceneNode>,
}

/// A resolved render node — everything the canvas painter reads to
/// draw one node, with geometry already baked by the layout pass and
/// fills already resolved to concrete colours.
///
/// Mirrors the fields `CanvasViewport`'s painter reads off
/// `SceneNode` today (`kind`, `bounds`, `fill`, `stroke`,
/// `rotation`, `corner_radius`, `text`, `font_size`, `font_weight`,
/// `text_wrap`, `points`, `effects`, `children`, `hidden`) so a
/// painter over `LayoutScene` can reproduce the current canvas
/// pixel-for-pixel.
/// How a path anchor's two control handles relate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScenePointType {
    /// Handles independent; no smoothing across the anchor.
    Corner,
    /// Handles collinear + equal length.
    Mirrored,
    /// Handles move freely + independently.
    Independent,
}

/// A path bezier anchor resolved into absolute doc coords — the
/// anchor point plus its (optional) incoming / outgoing control
/// handles. Handle positions are absolute, not anchor-relative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneAnchor {
    pub pos: Point2D,
    pub handle_in: Option<Point2D>,
    pub handle_out: Option<Point2D>,
    pub point_type: ScenePointType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneTextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneTextVerticalAlign {
    Top,
    Middle,
    Bottom,
}

/// One styled run of a Text node's flattened content — a byte range
/// into [`SceneNode::text`] plus the per-segment style overrides the
/// canonical schema's `TextContent::Styled` segments carry. Inherited
/// (unset) attributes use the sentinel conventions of the node-level
/// fields (`0.0` font size / `0` weight / `None` fill = inherit).
///
/// Runs exist ALONGSIDE the flat string: line wrapping, the text
/// editor, and hit-testing all stay on the flat text; the painter maps
/// each wrapped line back onto run byte ranges so painted slices carry
/// their segment's style. A wrapped line that splits mid-segment keeps
/// per-slice styling exact; only the WRAP POSITION itself is computed
/// with node-level metrics (documented v1 approximation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneTextRun {
    /// Inclusive start byte offset into the node's flat `text`.
    pub start: usize,
    /// Exclusive end byte offset into the node's flat `text`.
    pub end: usize,
    /// Per-run font size in doc-px. `0.0` = inherit the node's.
    pub font_size: f32,
    /// Per-run CSS-style weight (100-900). `0` = inherit the node's.
    pub font_weight: u16,
    /// Per-run fill colour. `None` = inherit the node's resolved fill.
    pub fill: Option<Color>,
    /// Render this run with an italic (slanted) face.
    pub italic: bool,
    /// Stroke an underline beneath this run's painted slices.
    pub underline: bool,
    /// Stroke a strikethrough across this run's painted slices.
    pub strikethrough: bool,
}

/// Video playback metadata carried by an image poster in the render scene.
/// The scene paints the poster until a host that decodes the recording fills
/// in `frame`; HTML export consumes the playback fields.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneVideo {
    pub src: Arc<str>,
    pub autoplay: bool,
    pub r#loop: bool,
    pub muted: bool,
    pub hold_last_frame: bool,
    pub click_to_replay: bool,
    /// The parts that play; see `VideoMeta::segments`.
    pub segments: Arc<[jian_ops_schema::node::VideoSegment]>,
    pub trigger: jian_ops_schema::motion::MotionTrigger,
    pub clip_id: Option<Arc<str>>,
    /// Picture at the current position, drawn instead of the poster.
    pub frame: Option<jian_widgets::VideoFrame>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneNode {
    /// Stable node id (the `.op` schema id). Identity for hit-test /
    /// selection mapping done by the host on top of the scene.
    pub id: String,
    /// Node kind — drives per-kind paint (Frame fill, Ellipse oval,
    /// Polygon triangle, Line diagonal, Path polyline, Text run, …).
    /// `Other("icon_font")` carries a lucide glyph name in `text`.
    pub kind: NodeKind,
    /// Layout-resolved absolute doc-space rect. Already offset by the
    /// page-root's authored `(x, y)` — paint applies only the
    /// viewport transform.
    pub bounds: Rect,
    /// Precomputed aggregate subtree bounds for unbounded containers.
    /// `Rect::ZERO` means "not precomputed" so hand-built tests and
    /// helpers that mutate `children` after [`SceneNode::leaf`] keep
    /// the existing recursive behaviour. The loader fills this once,
    /// bottom up, so hot paint / hit-test paths do not repeatedly
    /// union large subtrees every frame.
    pub aggregate_bounds_cache: Rect,
    /// Set on page roots only: where a hit-test can find this subtree.
    pub hit_reach: HitReach,
    /// Opacity (0.0..=1.0) applied directly to this node's paints. The leaf
    /// fast path includes local opacity here; when this node's complete output
    /// is isolated, its local opacity moves to `composite_opacity` and this
    /// field carries only inherited direct-paint alpha. Fill / stroke /
    /// gradient / shadow colours have it baked into their alpha at scene-build;
    /// the painter applies it directly only for raster images and canonical
    /// fill stacks. 1.0 = fully opaque.
    pub opacity: f32,
    /// Local opacity applied once when this node's complete rendered output is
    /// restored from an isolation layer. `1.0` means node opacity stayed on
    /// the direct-paint fast path. Containers with translucent subtrees and
    /// nodes with a non-Normal blend mode use this field so overlapping child
    /// paints are not alpha-multiplied independently.
    pub composite_opacity: f32,
    /// Blend operation for the node's complete rendered output, including its
    /// own effects and descendants. `Normal` needs no isolation layer.
    pub blend_mode: ImageBlendMode,
    /// Rotation in radians, clockwise about the node's bounds centre.
    pub rotation: f32,
    /// Mirror horizontally around the node's aggregate-bounds centre.
    pub flip_x: bool,
    /// Mirror vertically around the node's aggregate-bounds centre.
    pub flip_y: bool,
    /// Corner radius in doc-px — honoured by Rect / Frame paint.
    pub corner_radius: f32,
    /// Per-corner radii in top-left, top-right, bottom-right,
    /// bottom-left order. `None` uses `corner_radius` uniformly.
    pub corner_radii: Option<[f32; 4]>,
    /// Whether this container clips its children to its bounds
    /// (rounded by `corner_radius`, clamped to half the height — TS
    /// flattener rule). The scene builder also sets this for root
    /// frames, which clip like artboards even without an authored
    /// `clipContent: true` (TS `document-flattener.ts` parity).
    pub clip_content: bool,
    /// Resolved fill colour. `$ref` variable fills are already
    /// resolved against the editor's variables + active theme; a
    /// gradient keeps its first stop here (parity with the current
    /// canvas, which paints the first solid colour). `None` = no fill.
    pub fill: Option<Color>,
    /// Complete canonical fill stack, ordered front-to-back. Empty means this
    /// scene came from a legacy payload and the single-fill fields apply.
    pub fill_layers: Vec<SceneFillLayer>,
    /// Fill paint mode — `Solid` / `LinearGradient` / `RadialGradient`
    /// / `Image`. The current canvas paints all of them as the solid
    /// `fill` colour; carried so a richer painter can branch later.
    pub fill_type: SceneFillType,
    /// Resolved gradient body — populated when `fill_type` is
    /// `LinearGradient` or `RadialGradient`. `fill` still holds the
    /// first stop's colour so non-gradient code paths (Polygon /
    /// Path / Ellipse / Line painters that have no gradient overload
    /// yet) keep a sensible fallback.
    pub gradient: Option<SceneGradient>,
    /// Resolved SkSL shader body — populated when `fill_type` is
    /// `Shader`. Parallel to `gradient`; `fill` still holds the
    /// fallback solid colour for painters that can't run the program.
    pub shader: Option<Box<SceneShader>>,
    /// Resolved stroke (colour + width). `$ref` stroke colours are
    /// resolved at build time. `None` = no stroke.
    pub stroke: Option<SceneStroke>,
    /// Text content — `Some` for Text nodes (and the lucide glyph
    /// name for `icon_font`). `None` for non-text kinds. Styled text
    /// is flattened into this string; per-segment styling rides in
    /// `text_runs`.
    pub text: Option<String>,
    /// Per-segment style runs over `text` (byte ranges). Empty for
    /// plain (single-style) text — the painter then uses the
    /// node-level style for the whole content.
    pub text_runs: Vec<SceneTextRun>,
    /// CSS font-family stack for text nodes. Empty = renderer default.
    pub font_family: String,
    /// Text size in doc-px. `0.0` = the painter's default (13 px).
    pub font_size: f32,
    /// CSS-style font weight (100-900). `0` = default (400).
    pub font_weight: u16,
    /// Node-level italic (`fontStyle: italic`). Per-run overrides ride
    /// in `text_runs`.
    pub italic: bool,
    /// Node-level underline decoration.
    pub underline: bool,
    /// Node-level strikethrough decoration.
    pub strikethrough: bool,
    /// Line-height multiplier (`1.2` = 120%). `0.0` = renderer default.
    pub line_height: f32,
    /// Extra tracking in doc-px between glyphs.
    pub letter_spacing: f32,
    /// Horizontal text alignment inside `bounds`.
    pub text_align: SceneTextAlign,
    /// Vertical text alignment inside `bounds`.
    pub text_vertical_align: SceneTextVerticalAlign,
    /// Whether the painter wraps the text to `bounds.size.x`.
    pub text_wrap: bool,
    /// Polyline / path geometry in absolute doc-space coords —
    /// populated for `Path` (and any kind the painter walks as
    /// points). Empty otherwise.
    pub points: Vec<Point2D>,
    /// Bezier anchors for `Path` nodes — parallel to `points` but
    /// carrying the editable control handles + point type. Empty for
    /// non-Path kinds.
    pub path_anchors: Vec<SceneAnchor>,
    /// Whether a `Path` node is closed (last anchor links to first).
    pub path_closed: bool,
    /// Legacy mask marker retained while older payloads/documents migrate to
    /// `mask_type`.
    pub is_mask: bool,
    /// Pixel operation this node applies to front-layer siblings. Valid for
    /// every node kind; an ALPHA/LUMINANCE container renders its whole subtree
    /// into the deferred mask-source layer.
    pub mask_type: Option<MaskType>,
    /// Whether SVG path fills use the even-odd winding rule.
    pub even_odd_fill: bool,
    /// Preserved SVG path data for imported Path nodes. Coordinates
    /// are local doc-px relative to `bounds.origin`.
    pub svg_path: Option<String>,
    /// Ellipse arc start angle in degrees. `None` = full ellipse.
    pub arc_start_angle: Option<f32>,
    /// Ellipse arc sweep angle in degrees. `None` = full ellipse.
    pub arc_sweep_angle: Option<f32>,
    /// Ellipse donut-hole radius (0.0..=1.0 fraction). `None` / 0 =
    /// solid.
    pub arc_inner_radius: Option<f32>,
    /// Polygon side count. `3` is the canonical triangle default.
    pub polygon_sides: u32,
    /// Image source for nodes that paint a bitmap (`PenNode::Image`).
    /// Carries the canonical schema's `src` field verbatim — usually
    /// a `data:image/...;base64,...` URL produced by the host's file
    /// picker, or a plain file path / remote URL on documents that
    /// reference external media. `None` for non-image nodes. Shared
    /// (`Arc`) — an image-heavy document holds multi-MB payloads
    /// referenced by many nodes, and the scene is rebuilt on every
    /// document change; owning a `String` here made each rebuild
    /// memcpy the entire image set.
    pub image_src: Option<std::sync::Arc<str>>,
    /// Optional video source and playback policy for an image poster.
    pub video: Option<SceneVideo>,
    /// Stable content hash for `image_src`. The canvas painter uses it
    /// as a per-frame cache key without hashing large data URLs again.
    pub image_src_id: u64,
    /// How `image_src` is placed into `bounds`.
    pub image_fit: SceneImageFit,
    /// How an image node composites with the already-painted backdrop.
    /// `Normal` retains the historical source-over behaviour.
    pub image_blend_mode: ImageBlendMode,
    /// Figma image-fill affine transform in normalized UV coordinates.
    /// `[m00, m01, m02, m10, m11, m12]` maps a node-local unit point
    /// `(x, y)` to image UV as `(m00*x + m01*y + m02,
    /// m10*x + m11*y + m12)`. `None` keeps the placement-mode default.
    pub image_transform: Option<[f32; 6]>,
    /// Authored source dimensions used to keep TILE frequency stable when the
    /// backend holds a downsampled raster. Invalid/absent values use the raster.
    pub image_original_size: Option<[f32; 2]>,
    /// Positive scale applied to source bitmap dimensions in TILE mode.
    /// Legacy scenes and non-tile images retain the neutral 1.0 value.
    pub image_tile_scale: f32,
    /// Per-image colour adjustments from the image-fill editor.
    pub image_adjustments: ImageAdjustments,
    /// Drop-shadow / effects painted behind the node's fill.
    pub effects: Vec<Effect>,
    /// Whether the node (and its subtree) is hidden — the painter
    /// skips hidden nodes entirely.
    pub hidden: bool,
    /// Whether the node is locked. Paint ignores this; the host's
    /// canvas hit-test reads it so a locked node's body opts out of
    /// selection while its children stay hittable (parity with the
    /// `Document`-bound `hit_test_walk`).
    pub locked: bool,
    /// Composite-widget descriptor for the interactive node family
    /// (switch / checkbox / slider / progress / select / radio_group /
    /// text_input / text_area / number_input / tabs). When set, the
    /// design-surface painter draws a recognizable static visual
    /// (track + knob, box + check, chevron, bar, …) instead of the
    /// bare degraded rect / text. `None` for ordinary shapes.
    pub widget: Option<Box<SceneWidget>>,
    /// Child render nodes, in paint order.
    pub children: Vec<SceneNode>,
}

/// Static composite-widget props carried on a [`SceneNode`]. Mirrors
/// `op_pen_loader::WidgetPayload`; the canvas painter reads it to draw
/// the non-interactive design-time visual that matches the widget's
/// preview-mode rendering (jian-core's `emit_widget_visual`). Numeric
/// sentinels fall back to the runtime defaults (`min=0`, `max=100`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneWidget {
    /// Widget family tag (`switch` / `checkbox` / `slider` / `progress`
    /// / `select` / `radio_group` / `text_input` / `text_area` /
    /// `number_input` / `tabs`).
    pub kind: String,
    /// On/off state for switch / checkbox.
    pub checked: Option<bool>,
    /// Preview-runtime switch tween: `0` = off look, `1` = on look.
    /// `None` paints from [`Self::checked`]. Not an authored field.
    pub toggle_progress: Option<f32>,
    /// Numeric value for slider / progress / number_input.
    pub value_num: Option<f32>,
    /// Progress has no determinate value and paints its unknown-progress frame.
    pub indeterminate: bool,
    /// String value for select / radio_group / tabs / text inputs.
    pub value_str: Option<String>,
    /// Placeholder text for inputs / select.
    pub placeholder: Option<String>,
    /// Leading / trailing lucide glyph for input widgets (Phase 1). The
    /// painter draws the icon and insets the text/caret past it.
    pub leading_icon: Option<String>,
    pub trailing_icon: Option<String>,
    /// Adjacent label (checkbox).
    pub label: Option<String>,
    /// Page-text colour for labels painted beside the control (checkbox /
    /// radio): the document's `--foreground` resolved for the active theme
    /// at scene-build time. `None` lets the shared widget colour policy
    /// derive a readable neutral instead.
    pub label_foreground: Option<Color>,
    /// Range minimum (slider / number_input). `None` = 0.
    pub min: Option<f32>,
    /// Range maximum (slider / progress / number_input). `None` = 100.
    pub max: Option<f32>,
    /// Range step. `None` = 1.
    pub step: Option<f32>,
    /// The source explicitly authored `cornerRadius`, including square `0`.
    /// False lets legacy controls retain their intrinsic rounded geometry.
    pub corner_radius_authored: bool,
    /// `(value, label)` rows for select / radio_group / tabs.
    pub options: Vec<SceneWidgetOption>,
}

/// One `value` + `label` option for select / radio_group / tabs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SceneWidgetOption {
    pub value: String,
    pub label: String,
}

impl SceneWidget {
    /// Resolve the active tab option by authored/live value. Missing or
    /// stale values deterministically fall back to the first tab/panel,
    /// mirroring jian-core's `render::scene::active_tab_index`.
    pub fn active_tab_index(&self) -> usize {
        self.value_str
            .as_deref()
            .and_then(|value| self.options.iter().position(|tab| tab.value == value))
            .unwrap_or(0)
    }
}

impl SceneNode {
    /// Children that participate in paint **and** hit-test.
    ///
    /// `tabs` is the only first-class widget whose children are alternative
    /// panels rather than ordinary descendants (`tabs[i]` maps to
    /// `children[i]`), and a tabs frame compiles to a single-cell grid where
    /// every panel overlaps the others. Painter and hit-test must therefore
    /// share this one rule: without it, clicking visible content on the second
    /// tab selects the first tab's panel, which was never drawn.
    pub fn visible_children(&self) -> &[SceneNode] {
        let Some(widget) = self.widget.as_ref().filter(|widget| widget.kind == "tabs") else {
            return &self.children;
        };
        self.children
            .get(widget.active_tab_index())
            .map(std::slice::from_ref)
            .unwrap_or_default()
    }

    /// Depth-first search for the node with `id` in this subtree
    /// (self included). Mirrors `SceneNode::find`.
    pub fn find(&self, id: &str) -> Option<&SceneNode> {
        #[cfg(any(test, feature = "test-support"))]
        record_find_visit();

        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find(id) {
                return Some(found);
            }
        }
        None
    }

    fn translate_subtree(&mut self, dx: f32, dy: f32) {
        self.bounds.origin.x += dx;
        self.bounds.origin.y += dy;
        if rect_has_extent(self.aggregate_bounds_cache) {
            self.aggregate_bounds_cache.origin.x += dx;
            self.aggregate_bounds_cache.origin.y += dy;
        }
        for point in &mut self.points {
            point.x += dx;
            point.y += dy;
        }
        for anchor in &mut self.path_anchors {
            anchor.pos.x += dx;
            anchor.pos.y += dy;
            if let Some(handle) = anchor.handle_in.as_mut() {
                handle.x += dx;
                handle.y += dy;
            }
            if let Some(handle) = anchor.handle_out.as_mut() {
                handle.x += dx;
                handle.y += dy;
            }
        }
        for child in &mut self.children {
            child.translate_subtree(dx, dy);
        }
    }

    /// Resolved bounds for selection / rotation-pivot math: the node's
    /// own `bounds` when it is bounded, otherwise a loader-precomputed
    /// subtree rect when available, otherwise the union of children's
    /// aggregate bounds for hand-built scenes.
    pub fn aggregate_bounds(&self) -> Rect {
        if rect_has_extent(self.bounds) {
            return self.bounds;
        }
        if rect_has_extent(self.aggregate_bounds_cache) {
            return self.aggregate_bounds_cache;
        }
        Self::compute_aggregate_bounds(self.bounds, &self.children)
    }

    /// Compute the aggregate subtree rect from resolved own bounds and
    /// children. Used by the loader during scene construction and by
    /// [`aggregate_bounds`](Self::aggregate_bounds) as the uncached
    /// fallback for hand-built test scenes.
    pub fn compute_aggregate_bounds(bounds: Rect, children: &[SceneNode]) -> Rect {
        if rect_has_extent(bounds) {
            return bounds;
        }
        let mut iter = children
            .iter()
            .map(SceneNode::aggregate_bounds)
            .filter(|r| rect_has_extent(*r));
        let Some(first) = iter.next() else {
            return Rect::ZERO;
        };
        let (mut min_x, mut min_y) = (first.origin.x, first.origin.y);
        let (mut max_x, mut max_y) = (first.origin.x + first.size.x, first.origin.y + first.size.y);
        for r in iter {
            min_x = min_x.min(r.origin.x);
            min_y = min_y.min(r.origin.y);
            max_x = max_x.max(r.origin.x + r.size.x);
            max_y = max_y.max(r.origin.y + r.size.y);
        }
        Rect::xywh(min_x, min_y, max_x - min_x, max_y - min_y)
    }

    /// Construct a leaf render node with all paint fields cleared.
    /// Builders set `bounds` / `fill` / `text` / … after.
    pub fn leaf(id: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            id: id.into(),
            kind,
            bounds: Rect::ZERO,
            aggregate_bounds_cache: Rect::ZERO,
            hit_reach: HitReach::default(),
            opacity: 1.0,
            composite_opacity: 1.0,
            blend_mode: ImageBlendMode::Normal,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            corner_radius: 0.0,
            corner_radii: None,
            clip_content: false,
            fill: None,
            fill_layers: Vec::new(),
            fill_type: SceneFillType::Solid,
            gradient: None,
            shader: None,
            stroke: None,
            text: None,
            text_runs: Vec::new(),
            font_family: String::new(),
            font_size: 0.0,
            font_weight: 0,
            italic: false,
            underline: false,
            strikethrough: false,
            line_height: 0.0,
            letter_spacing: 0.0,
            text_align: SceneTextAlign::Left,
            text_vertical_align: SceneTextVerticalAlign::Top,
            text_wrap: false,
            points: Vec::new(),
            path_anchors: Vec::new(),
            path_closed: false,
            is_mask: false,
            mask_type: None,
            even_odd_fill: false,
            svg_path: None,
            arc_start_angle: None,
            arc_sweep_angle: None,
            arc_inner_radius: None,
            polygon_sides: 3,
            image_src: None,
            video: None,
            image_src_id: 0,
            image_fit: SceneImageFit::Fill,
            image_blend_mode: ImageBlendMode::Normal,
            image_transform: None,
            image_original_size: None,
            image_tile_scale: 1.0,
            image_adjustments: ImageAdjustments::default(),
            effects: Vec::new(),
            hidden: false,
            locked: false,
            widget: None,
            children: Vec::new(),
        }
    }
}

/// Resolved stroke descriptor — colour already `$ref`-resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneStroke {
    pub color: Color,
    pub width: f32,
    /// Optional per-side stroke widths in `[top, right, bottom, left]`
    /// order. `None` means the uniform `width` applies to every side.
    pub sides: Option<[f32; 4]>,
    /// Where the stroke band sits relative to the node edge. Figma's
    /// default is INSIDE; painters that only stroke centered adjust
    /// the rect by half a width per [`SceneStrokeAlign`].
    pub align: SceneStrokeAlign,
}

/// Stroke band placement relative to the node edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneStrokeAlign {
    Inside,
    #[default]
    Center,
    Outside,
}

/// Fill paint mode for a [`SceneNode`]. Mirrors
/// `op_editor_core::FillType`; kept as its own enum so the scene
/// type does not re-export an editor-model enum that may diverge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneFillType {
    #[default]
    Solid,
    LinearGradient,
    RadialGradient,
    MeshGradient,
    Shader,
    Image,
}

/// Image placement mode carried by a [`SceneNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneImageFit {
    #[default]
    Fill,
    Fit,
    Crop,
    Tile,
    Stretch,
}

impl SceneImageFit {
    pub fn to_draw_mode(self) -> ImageDrawMode {
        match self {
            Self::Fill => ImageDrawMode::Fill,
            Self::Fit => ImageDrawMode::Fit,
            Self::Crop => ImageDrawMode::Crop,
            Self::Tile => ImageDrawMode::Tile,
            Self::Stretch => ImageDrawMode::Stretch,
        }
    }
}

#[cfg(test)]
#[path = "layout_scene_unit_tests.rs"]
mod tests;
