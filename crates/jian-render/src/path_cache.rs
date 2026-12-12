//! Tier-2 vector path tessellation & caching using `kurbo` + `lyon_tessellation`.
//!
//! Caches tessellated triangle meshes keyed by `(path_hash, style_hash, zoom_bucket)`
//! supporting `NonZero` / `EvenOdd` fill rules, stroke caps/joins/dashes, SVG path
//! parsing, and clip-shape geometry generation for the 8-bit GPU Stencil stack.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use kurbo::{BezPath, PathEl, Point as KPoint, Shape};
use lyon_tessellation::geom::point;
use lyon_tessellation::path::Path as LyonPath;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule as LyonFillRule, FillTessellator, LineCap, LineJoin,
    StrokeOptions, StrokeTessellator, VertexBuffers,
};

use crate::error::RenderError;
use crate::path_aa_fringe::{build_aa_fringe_mesh, plain_path_vertices};
use crate::pipeline_types::PathVertex;
use crate::two_gen_cache::TwoGenCache;
use crate::types::{CornerRadii, FillRule, PathSeg, RectF, StrokeCap, StrokeJoin, StrokeStyle};

/// Resident mesh count at which [`PathMeshCache`] starts evicting. Eviction
/// only drops meshes the current frame has not touched, so a frame whose
/// working set exceeds this still never re-tessellates its own paths.
const MAX_CACHED_MESHES: usize = 8192;

/// Tessellated 2D triangle mesh in path-local coordinates.
#[derive(Debug, Clone)]
pub struct PathMesh {
    /// Raw `lyon` core vertex positions (kept for bounds/inspection).
    pub vertices: Vec<[f32; 2]>,
    /// GPU vertex stream (`pos` + `[normal_x, normal_y, shift_px, coverage]`).
    pub gpu_vertices: Vec<PathVertex>,
    pub indices: Vec<u32>,
    pub bounds: RectF,
    /// Whether this cached mesh includes the `1px` analytical AA Fringe strip.
    pub has_aa_fringe: bool,
    last_used_frame: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct MeshCacheKey {
    path_hash: u64,
    style_hash: u64,
    zoom_bucket: i32,
    aa_fringe: bool,
}

/// LRU cache of `lyon`-tessellated fill and stroke meshes.
pub struct PathMeshCache {
    fill_tess: FillTessellator,
    stroke_tess: StrokeTessellator,
    entries: HashMap<MeshCacheKey, PathMesh>,
    frame_counter: u64,
    hits: u64,
    misses: u64,
}

impl Default for PathMeshCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PathMeshCache {
    pub fn new() -> Self {
        Self {
            fill_tess: FillTessellator::new(),
            stroke_tess: StrokeTessellator::new(),
            entries: HashMap::new(),
            frame_counter: 0,
            hits: 0,
            misses: 0,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn hits(&self) -> u64 {
        self.hits
    }

    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// Quantize zoom scale into half-octave buckets for stable mesh reuse.
    pub fn zoom_bucket(zoom: f32) -> i32 {
        (zoom.max(0.0625).log2() * 2.0).round() as i32
    }

    /// Tessellate (or fetch cached) filled triangle mesh for `segments` without AA fringe.
    pub fn get_or_tessellate_fill(
        &mut self,
        segments: &[PathSeg],
        fill_rule: FillRule,
        zoom: f32,
    ) -> Result<&PathMesh, RenderError> {
        self.get_or_tessellate_fill_with_aa(segments, fill_rule, zoom, false)
    }

    /// Tessellate (or fetch cached) filled triangle mesh for `segments`, optionally
    /// augmenting it with a `1px` screen-space analytical AA Fringe (`aa_fringe = true`)
    /// for `sample_count == 1` WebGL2/GLES3 targets (spec §4.2.2).
    pub fn get_or_tessellate_fill_with_aa(
        &mut self,
        segments: &[PathSeg],
        fill_rule: FillRule,
        zoom: f32,
        aa_fringe: bool,
    ) -> Result<&PathMesh, RenderError> {
        let zoom_bucket = Self::zoom_bucket(zoom);
        let key = MeshCacheKey {
            path_hash: hash_segments(segments),
            style_hash: match fill_rule {
                FillRule::NonZero => 1,
                FillRule::EvenOdd => 2,
            },
            zoom_bucket,
            aa_fringe,
        };

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_frame = self.frame_counter;
            self.hits += 1;
            return Ok(self.entries.get(&key).expect("verified cache key"));
        }

        self.misses += 1;
        let lyon_path = build_lyon_path(segments);
        let tolerance = (0.25 / zoom.max(0.1)).clamp(0.02, 1.0);
        let options = FillOptions::default()
            .with_tolerance(tolerance)
            .with_fill_rule(match fill_rule {
                FillRule::NonZero => LyonFillRule::NonZero,
                FillRule::EvenOdd => LyonFillRule::EvenOdd,
            });

        let mut geometry: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
        self.fill_tess
            .tessellate_path(
                &lyon_path,
                &options,
                &mut BuffersBuilder::new(&mut geometry, |v: lyon_tessellation::FillVertex| {
                    let p = v.position();
                    [p.x, p.y]
                }),
            )
            .map_err(|e| RenderError::Tessellation(format!("{e:?}")))?;

        let bounds = compute_vertex_bounds(&geometry.vertices);
        let (gpu_vertices, indices) = if aa_fringe {
            build_aa_fringe_mesh(&geometry.vertices, &geometry.indices, zoom)
        } else {
            (plain_path_vertices(&geometry.vertices), geometry.indices)
        };
        self.insert_mesh(
            key,
            PathMesh {
                vertices: geometry.vertices,
                gpu_vertices,
                indices,
                bounds,
                has_aa_fringe: aa_fringe,
                last_used_frame: self.frame_counter,
            },
        );
        Ok(self.entries.get(&key).expect("just inserted"))
    }

    /// Tessellate (or fetch cached) stroked triangle mesh for `segments` without AA fringe.
    pub fn get_or_tessellate_stroke(
        &mut self,
        segments: &[PathSeg],
        style: &StrokeStyle,
        zoom: f32,
    ) -> Result<&PathMesh, RenderError> {
        self.get_or_tessellate_stroke_with_aa(segments, style, zoom, false)
    }

    /// Tessellate (or fetch cached) stroked triangle mesh for `segments`,
    /// honoring caps, joins, miter limit, dashed stroke patterns, and optional
    /// `1px` screen-space analytical AA Fringe for `sample_count == 1` targets.
    pub fn get_or_tessellate_stroke_with_aa(
        &mut self,
        segments: &[PathSeg],
        style: &StrokeStyle,
        zoom: f32,
        aa_fringe: bool,
    ) -> Result<&PathMesh, RenderError> {
        let zoom_bucket = Self::zoom_bucket(zoom);
        let key = MeshCacheKey {
            path_hash: hash_segments(segments),
            style_hash: hash_stroke_style(style),
            zoom_bucket,
            aa_fringe,
        };

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_frame = self.frame_counter;
            self.hits += 1;
            return Ok(self.entries.get(&key).expect("verified cache key"));
        }

        self.misses += 1;
        let tolerance = (0.25 / zoom.max(0.1)).clamp(0.02, 1.0);
        let effective_segments;
        let source = if !style.dashes.is_empty() {
            effective_segments =
                dash_segments(segments, &style.dashes, style.dash_offset, tolerance);
            &effective_segments[..]
        } else {
            segments
        };

        let lyon_path = build_lyon_path(source);
        let cap = match style.cap {
            StrokeCap::Butt => LineCap::Butt,
            StrokeCap::Round => LineCap::Round,
            StrokeCap::Square => LineCap::Square,
        };
        let join = match style.join {
            StrokeJoin::Miter => LineJoin::Miter,
            StrokeJoin::Round => LineJoin::Round,
            StrokeJoin::Bevel => LineJoin::Bevel,
        };
        let options = StrokeOptions::default()
            .with_tolerance(tolerance)
            .with_line_width(style.width.max(0.1))
            .with_start_cap(cap)
            .with_end_cap(cap)
            .with_line_join(join)
            .with_miter_limit(style.miter_limit.max(1.0));

        let mut geometry: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
        self.stroke_tess
            .tessellate_path(
                &lyon_path,
                &options,
                &mut BuffersBuilder::new(&mut geometry, |v: lyon_tessellation::StrokeVertex| {
                    let p = v.position();
                    [p.x, p.y]
                }),
            )
            .map_err(|e| RenderError::Tessellation(format!("{e:?}")))?;

        let bounds = compute_vertex_bounds(&geometry.vertices);
        let (gpu_vertices, indices) = if aa_fringe {
            build_aa_fringe_mesh(&geometry.vertices, &geometry.indices, zoom)
        } else {
            (plain_path_vertices(&geometry.vertices), geometry.indices)
        };
        self.insert_mesh(
            key,
            PathMesh {
                vertices: geometry.vertices,
                gpu_vertices,
                indices,
                bounds,
                has_aa_fringe: aa_fringe,
                last_used_frame: self.frame_counter,
            },
        );
        Ok(self.entries.get(&key).expect("just inserted"))
    }

    fn insert_mesh(&mut self, key: MeshCacheKey, mesh: PathMesh) {
        if self.entries.len() >= MAX_CACHED_MESHES {
            // Batch-evict everything older than the current frame in one
            // pass. A per-insert "drop the single oldest" scan was O(n) per
            // miss, and once the working set outgrew the cap it evicted
            // meshes the same frame was about to reuse.
            let frame = self.frame_counter;
            self.entries.retain(|_, m| m.last_used_frame == frame);
        }
        self.entries.insert(key, mesh);
    }
}

/// Parse an SVG `d` string via `kurbo::BezPath::from_svg` into [`PathSeg`]s.
pub fn parse_svg_path(d: &str) -> Result<Vec<PathSeg>, RenderError> {
    let bez = BezPath::from_svg(d).map_err(|e| RenderError::InvalidPath(e.to_string()))?;
    Ok(bez_path_to_segments(&bez))
}

const MAX_CACHED_SVG_PATHS: usize = 8192;

type SvgPathCacheMap = TwoGenCache<(String, u32, u32), Arc<Vec<PathSeg>>>;

fn svg_path_cache() -> &'static Mutex<SvgPathCacheMap> {
    static CACHE: OnceLock<Mutex<SvgPathCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TwoGenCache::new(MAX_CACHED_SVG_PATHS)))
}

/// Parse an SVG `d` path and scale it at origin `[0.0, 0.0]` with `size / viewbox`,
/// caching the resulting segments so repeated icon draws across positions and
/// frames avoid SVG re-parsing and reuse [`PathMeshCache`] entries via transform.
pub fn parse_svg_path_scaled_cached(
    d: &str,
    size: f32,
    viewbox: f32,
) -> Result<Arc<Vec<PathSeg>>, RenderError> {
    let key = (d.to_owned(), size.to_bits(), viewbox.to_bits());
    if let Ok(mut guard) = svg_path_cache().lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit);
        }
    }
    let segs = Arc::new(parse_svg_path_scaled(d, [0.0, 0.0], size, viewbox)?);
    if let Ok(mut guard) = svg_path_cache().lock() {
        guard.insert(key, Arc::clone(&segs));
    }
    Ok(segs)
}

/// Parse an SVG `d` path and scale/translate it into `top_left` with `size / viewbox`.
pub fn parse_svg_path_scaled(
    d: &str,
    top_left: [f32; 2],
    size: f32,
    viewbox: f32,
) -> Result<Vec<PathSeg>, RenderError> {
    let mut bez = BezPath::from_svg(d).map_err(|e| RenderError::InvalidPath(e.to_string()))?;
    let scale = f64::from(size) / f64::from(viewbox.max(1e-4));
    let affine = kurbo::Affine::translate((f64::from(top_left[0]), f64::from(top_left[1])))
        * kurbo::Affine::scale(scale);
    bez.apply_affine(affine);
    Ok(bez_path_to_segments(&bez))
}

/// Parse an SVG `d` path and fit its bounding box into `rect`.
pub fn parse_svg_path_in_rect(d: &str, rect: RectF) -> Result<Vec<PathSeg>, RenderError> {
    let mut bez = BezPath::from_svg(d).map_err(|e| RenderError::InvalidPath(e.to_string()))?;
    let bbox = bez.bounding_box();
    let bw = bbox.width();
    let bh = bbox.height();
    let sx = if bw > 1e-6 {
        f64::from(rect.w) / bw
    } else {
        1.0
    };
    let sy = if bh > 1e-6 {
        f64::from(rect.h) / bh
    } else {
        1.0
    };
    let affine = kurbo::Affine::translate((f64::from(rect.x), f64::from(rect.y)))
        * kurbo::Affine::scale_non_uniform(sx, sy)
        * kurbo::Affine::translate((-bbox.x0, -bbox.y0));
    bez.apply_affine(affine);
    Ok(bez_path_to_segments(&bez))
}

/// Build vector segments for a per-corner rounded rectangle (used by GPU Stencil Clip).
pub fn rounded_rect_segments(rect: RectF, radii: CornerRadii) -> Vec<PathSeg> {
    let k = 0.552_284_8_f32; // cubic Bezier quarter-circle constant
    let max_r = (rect.w.min(rect.h) * 0.5).max(0.0);
    let tl = radii.0[0].clamp(0.0, max_r);
    let tr = radii.0[1].clamp(0.0, max_r);
    let br = radii.0[2].clamp(0.0, max_r);
    let bl = radii.0[3].clamp(0.0, max_r);

    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.w;
    let y1 = rect.y + rect.h;

    let mut segs = Vec::with_capacity(10);
    segs.push(PathSeg::MoveTo([x0 + tl, y0]));
    segs.push(PathSeg::LineTo([x1 - tr, y0]));
    if tr > 0.0 {
        segs.push(PathSeg::CubicTo(
            [x1 - tr * (1.0 - k), y0],
            [x1, y0 + tr * (1.0 - k)],
            [x1, y0 + tr],
        ));
    }
    segs.push(PathSeg::LineTo([x1, y1 - br]));
    if br > 0.0 {
        segs.push(PathSeg::CubicTo(
            [x1, y1 - br * (1.0 - k)],
            [x1 - br * (1.0 - k), y1],
            [x1 - br, y1],
        ));
    }
    segs.push(PathSeg::LineTo([x0 + bl, y1]));
    if bl > 0.0 {
        segs.push(PathSeg::CubicTo(
            [x0 + bl * (1.0 - k), y1],
            [x0, y1 - bl * (1.0 - k)],
            [x0, y1 - bl],
        ));
    }
    segs.push(PathSeg::LineTo([x0, y0 + tl]));
    if tl > 0.0 {
        segs.push(PathSeg::CubicTo(
            [x0, y0 + tl * (1.0 - k)],
            [x0 + tl * (1.0 - k), y0],
            [x0 + tl, y0],
        ));
    }
    segs.push(PathSeg::Close);
    segs
}

/// Build vector segments for an ellipse inscribed in `rect`.
pub fn oval_segments(rect: RectF) -> Vec<PathSeg> {
    let k = 0.552_284_8_f32;
    let rx = rect.w * 0.5;
    let ry = rect.h * 0.5;
    let cx = rect.x + rx;
    let cy = rect.y + ry;
    vec![
        PathSeg::MoveTo([cx + rx, cy]),
        PathSeg::CubicTo(
            [cx + rx, cy + ry * k],
            [cx + rx * k, cy + ry],
            [cx, cy + ry],
        ),
        PathSeg::CubicTo(
            [cx - rx * k, cy + ry],
            [cx - rx, cy + ry * k],
            [cx - rx, cy],
        ),
        PathSeg::CubicTo(
            [cx - rx, cy - ry * k],
            [cx - rx * k, cy - ry],
            [cx, cy - ry],
        ),
        PathSeg::CubicTo(
            [cx + rx * k, cy - ry],
            [cx + rx, cy - ry * k],
            [cx + rx, cy],
        ),
        PathSeg::Close,
    ]
}

/// Build closed polygon segments from points.
pub fn polygon_segments(points: &[[f32; 2]]) -> Vec<PathSeg> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut segs = Vec::with_capacity(points.len() + 1);
    segs.push(PathSeg::MoveTo(points[0]));
    for p in &points[1..] {
        segs.push(PathSeg::LineTo(*p));
    }
    segs.push(PathSeg::Close);
    segs
}

fn bez_path_to_segments(bez: &BezPath) -> Vec<PathSeg> {
    let mut out = Vec::new();
    for el in bez.elements() {
        match *el {
            PathEl::MoveTo(p) => out.push(PathSeg::MoveTo([p.x as f32, p.y as f32])),
            PathEl::LineTo(p) => out.push(PathSeg::LineTo([p.x as f32, p.y as f32])),
            PathEl::QuadTo(c, p) => out.push(PathSeg::QuadTo(
                [c.x as f32, c.y as f32],
                [p.x as f32, p.y as f32],
            )),
            PathEl::CurveTo(c1, c2, p) => out.push(PathSeg::CubicTo(
                [c1.x as f32, c1.y as f32],
                [c2.x as f32, c2.y as f32],
                [p.x as f32, p.y as f32],
            )),
            PathEl::ClosePath => out.push(PathSeg::Close),
        }
    }
    out
}

fn build_lyon_path(segments: &[PathSeg]) -> LyonPath {
    let mut builder = LyonPath::builder();
    let mut subpath_open = false;
    for seg in segments {
        match *seg {
            PathSeg::MoveTo([x, y]) => {
                if subpath_open {
                    builder.end(false);
                }
                builder.begin(point(x, y));
                subpath_open = true;
            }
            PathSeg::LineTo([x, y]) => {
                if !subpath_open {
                    builder.begin(point(x, y));
                    subpath_open = true;
                } else {
                    builder.line_to(point(x, y));
                }
            }
            PathSeg::QuadTo([cx, cy], [x, y]) => {
                if !subpath_open {
                    builder.begin(point(cx, cy));
                    subpath_open = true;
                }
                builder.quadratic_bezier_to(point(cx, cy), point(x, y));
            }
            PathSeg::CubicTo([c1x, c1y], [c2x, c2y], [x, y]) => {
                if !subpath_open {
                    builder.begin(point(c1x, c1y));
                    subpath_open = true;
                }
                builder.cubic_bezier_to(point(c1x, c1y), point(c2x, c2y), point(x, y));
            }
            PathSeg::Close => {
                if subpath_open {
                    builder.end(true);
                    subpath_open = false;
                }
            }
        }
    }
    if subpath_open {
        builder.end(false);
    }
    builder.build()
}

/// Apply `kurbo::dash` to flatten & split a path according to a dash pattern.
fn dash_segments(
    segments: &[PathSeg],
    dashes: &[f32],
    dash_offset: f32,
    tolerance: f32,
) -> Vec<PathSeg> {
    let mut bez = BezPath::new();
    for seg in segments {
        match *seg {
            PathSeg::MoveTo([x, y]) => bez.move_to(KPoint::new(f64::from(x), f64::from(y))),
            PathSeg::LineTo([x, y]) => bez.line_to(KPoint::new(f64::from(x), f64::from(y))),
            PathSeg::QuadTo([cx, cy], [x, y]) => bez.quad_to(
                KPoint::new(f64::from(cx), f64::from(cy)),
                KPoint::new(f64::from(x), f64::from(y)),
            ),
            PathSeg::CubicTo([c1x, c1y], [c2x, c2y], [x, y]) => bez.curve_to(
                KPoint::new(f64::from(c1x), f64::from(c1y)),
                KPoint::new(f64::from(c2x), f64::from(c2y)),
                KPoint::new(f64::from(x), f64::from(y)),
            ),
            PathSeg::Close => bez.close_path(),
        }
    }
    let pattern: Vec<f64> = dashes
        .iter()
        .copied()
        .map(|d| f64::from(d.max(0.1)))
        .collect();
    if pattern.is_empty() {
        return segments.to_vec();
    }
    let _ = tolerance;
    let dashed: BezPath =
        kurbo::dash(bez.iter(), f64::from(dash_offset.max(0.0)), &pattern).collect();
    bez_path_to_segments(&dashed)
}

fn compute_vertex_bounds(verts: &[[f32; 2]]) -> RectF {
    let Some(first) = verts.first() else {
        return RectF::ZERO;
    };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (first[0], first[1], first[0], first[1]);
    for &[x, y] in &verts[1..] {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    RectF::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn hash_segments(segments: &[PathSeg]) -> u64 {
    let mut h = DefaultHasher::new();
    segments.len().hash(&mut h);
    for seg in segments {
        match *seg {
            PathSeg::MoveTo([x, y]) => {
                0u8.hash(&mut h);
                x.to_bits().hash(&mut h);
                y.to_bits().hash(&mut h);
            }
            PathSeg::LineTo([x, y]) => {
                1u8.hash(&mut h);
                x.to_bits().hash(&mut h);
                y.to_bits().hash(&mut h);
            }
            PathSeg::QuadTo([cx, cy], [x, y]) => {
                2u8.hash(&mut h);
                cx.to_bits().hash(&mut h);
                cy.to_bits().hash(&mut h);
                x.to_bits().hash(&mut h);
                y.to_bits().hash(&mut h);
            }
            PathSeg::CubicTo([c1x, c1y], [c2x, c2y], [x, y]) => {
                3u8.hash(&mut h);
                c1x.to_bits().hash(&mut h);
                c1y.to_bits().hash(&mut h);
                c2x.to_bits().hash(&mut h);
                c2y.to_bits().hash(&mut h);
                x.to_bits().hash(&mut h);
                y.to_bits().hash(&mut h);
            }
            PathSeg::Close => 4u8.hash(&mut h),
        }
    }
    h.finish()
}

fn hash_stroke_style(style: &StrokeStyle) -> u64 {
    let mut h = DefaultHasher::new();
    0x5354_524bu32.hash(&mut h);
    style.width.to_bits().hash(&mut h);
    style.cap.hash(&mut h);
    style.join.hash(&mut h);
    style.miter_limit.to_bits().hash(&mut h);
    style.dash_offset.to_bits().hash(&mut h);
    style.dashes.len().hash(&mut h);
    for d in &style.dashes {
        d.to_bits().hash(&mut h);
    }
    h.finish()
}
