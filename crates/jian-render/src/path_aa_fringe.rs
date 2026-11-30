//! Analytical `1px` screen-space AA Fringe fallback for `VectorPathBatch` (spec §4.2.2).
//!
//! When rendering on WebGL2 / GLES3 contexts or `sample_count == 1` offscreen targets
//! where hardware `4x MSAA` is unavailable, this module augments `lyon`-tessellated fill
//! and stroke triangle meshes with a zero-overlap `1px` centered screen-space coverage
//! ramp (`[-0.5px, +0.5px]` around the exact silhouette boundary, `coverage: 1.0 -> 0.0`).
//!
//! # Key Properties
//! - **Zero overlap** between core and fringe triangles -> translucent fills (`opacity < 1.0`)
//!   never suffer double-blended boundary seams.
//! - **Safe inward inset clamping** -> sub-pixel slivers and acute star tips never invert
//!   core triangles.
//! - **Zero compute shaders** -> vertex extrusion runs in `vector_path.wgsl::vs_main` using
//!   the affine cofactor matrix so rotation and non-uniform scale preserve exact `1px` screen
//!   width.

use std::collections::HashMap;

use crate::pipeline_types::PathVertex;

/// Controls when `VectorPathBatch` engages the `1px` analytical AA Fringe fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AaFringePolicy {
    /// Automatically enable `1px` AA Fringe when `sample_count <= 1` (WebGL2/GLES3
    /// fallback) while leaving `4x MSAA` hardware resolve completely untouched.
    #[default]
    AutoWhenNoMsaa,
    /// Force `1px` AA Fringe regardless of target sample count.
    Always,
    /// Disable `1px` AA Fringe even on `sample_count == 1` targets (useful for
    /// A/B rasterization comparisons in tests).
    Disabled,
}

impl AaFringePolicy {
    /// Whether `1px` analytical AA Fringe should be used for a pass with `sample_count`.
    pub const fn should_use_fringe(self, sample_count: u32) -> bool {
        match self {
            Self::AutoWhenNoMsaa => sample_count <= 1,
            Self::Always => true,
            Self::Disabled => false,
        }
    }
}

/// Half-width in screen pixels on each side of the silhouette edge (`0.5 + 0.5 = 1.0px`).
const FRINGE_HALF_PX: f32 = 0.5;
/// Maximum miter extension factor at convex/concave corners before beveling.
const MAX_MITER_SCALE: f32 = 2.0;
/// Cosine threshold below which a corner is treated as an acute spike (`~120°` turn).
const SHARP_CORNER_DOT_MIN: f32 = -0.5;
/// Maximum fraction of minimum incident triangle altitude allowed for inward inset
/// so two opposing boundary vertices can never invert a thin triangle (`2 * 0.30 < 1.0`).
const SAFE_ALTITUDE_FRACTION: f32 = 0.30;

/// Wrap plain path vertices with zero extrusion and full coverage (`4x MSAA` / stencil).
pub fn plain_path_vertices(vertices: &[[f32; 2]]) -> Vec<PathVertex> {
    vertices
        .iter()
        .map(|&pos| PathVertex {
            pos,
            aa_data: [0.0, 0.0, 0.0, 1.0],
        })
        .collect()
}

/// Directed boundary half-edge extracted from a tessellated triangle mesh.
#[derive(Debug, Clone, Copy)]
struct BoundaryEdge {
    from: usize,
    to: usize,
    outward_normal: [f32; 2],
}

/// Per-vertex boundary extrusion metadata computed from incident boundary edges.
#[derive(Debug, Clone, Copy)]
enum CornerRule {
    Interior,
    /// Smooth corner with a single shared miter normal, miter scale, and safe inward shift.
    Miter {
        normal: [f32; 2],
        inward_px: f32,
        outward_px: f32,
    },
    /// Acute or pinch vertex kept unshifted in the core; edges extrude independently.
    Pinched,
}

/// Augment a `lyon`-tessellated triangle mesh (`vertices`, `indices`) with a centered
/// `1px` screen-space analytical AA fringe (`[-0.5px, +0.5px]`, coverage `1.0 -> 0.0`).
///
/// Works uniformly for `FillRule::NonZero`, `FillRule::EvenOdd`, holes, curved Beziers,
/// and stroked paths (including caps, joins, and dashes).
pub fn build_aa_fringe_mesh(
    vertices: &[[f32; 2]],
    indices: &[u32],
    zoom: f32,
) -> (Vec<PathVertex>, Vec<u32>) {
    if vertices.is_empty() || indices.len() < 3 {
        return (plain_path_vertices(vertices), indices.to_vec());
    }

    let safe_zoom = zoom.max(0.0625);

    // 1. Weld coincident vertex positions into canonical indices so self-intersection
    //    seams and closed subpath endpoints share exact topology.
    let (canon_positions, orig_to_canon) = weld_vertices(vertices);
    let canon_count = canon_positions.len();

    // 2. Collect non-degenerate triangles, compute per-vertex safe inward altitude limits,
    //    and count directed canonical half-edges to identify exact silhouette boundaries.
    let mut core_tris: Vec<[usize; 3]> = Vec::with_capacity(indices.len() / 3);
    let mut max_inward_px = vec![FRINGE_HALF_PX * MAX_MITER_SCALE; canon_count];
    let mut edge_counts: HashMap<(usize, usize), u32> = HashMap::with_capacity(indices.len());
    let mut edge_normals: HashMap<(usize, usize), [f32; 2]> = HashMap::with_capacity(indices.len());

    for tri in indices.as_chunks::<3>().0 {
        let a = orig_to_canon[tri[0] as usize];
        let b = orig_to_canon[tri[1] as usize];
        let c = orig_to_canon[tri[2] as usize];
        if a == b || b == c || c == a {
            continue;
        }
        let pa = canon_positions[a];
        let pb = canon_positions[b];
        let pc = canon_positions[c];
        let area2 = cross2(sub2(pb, pa), sub2(pc, pa)).abs();
        if area2 <= 1e-8 {
            continue;
        }
        core_tris.push([a, b, c]);

        let lab = len2(sub2(pb, pa));
        let lbc = len2(sub2(pc, pb));
        let lca = len2(sub2(pa, pc));
        let max_edge = lab.max(lbc).max(lca).max(1e-6);
        let min_alt_px = (area2 / max_edge) * safe_zoom;
        let safe_in =
            (min_alt_px * SAFE_ALTITUDE_FRACTION).clamp(0.0, FRINGE_HALF_PX * MAX_MITER_SCALE);
        max_inward_px[a] = max_inward_px[a].min(safe_in);
        max_inward_px[b] = max_inward_px[b].min(safe_in);
        max_inward_px[c] = max_inward_px[c].min(safe_in);

        for (u, v, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
            *edge_counts.entry((u, v)).or_insert(0) += 1;
            edge_normals.entry((u, v)).or_insert_with(|| {
                outward_edge_normal(canon_positions[u], canon_positions[v], canon_positions[opp])
            });
        }
    }

    if core_tris.is_empty() {
        return (plain_path_vertices(vertices), Vec::new());
    }

    // 3. Extract unmatched directed boundary half-edges.
    let mut boundary_edges: Vec<BoundaryEdge> = Vec::new();
    let mut incoming: Vec<Vec<usize>> = vec![Vec::new(); canon_count];
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); canon_count];

    for (&(u, v), &cnt) in &edge_counts {
        let rev_cnt = edge_counts.get(&(v, u)).copied().unwrap_or(0);
        if cnt > rev_cnt {
            let n = edge_normals.get(&(u, v)).copied().unwrap_or([0.0, 0.0]);
            if dot2(n, n) > 1e-8 {
                let edge_idx = boundary_edges.len();
                boundary_edges.push(BoundaryEdge {
                    from: u,
                    to: v,
                    outward_normal: n,
                });
                outgoing[u].push(edge_idx);
                incoming[v].push(edge_idx);
            }
        }
    }

    if boundary_edges.is_empty() {
        let out_verts: Vec<PathVertex> = canon_positions
            .iter()
            .map(|&pos| PathVertex {
                pos,
                aa_data: [0.0, 0.0, 0.0, 1.0],
            })
            .collect();
        let mut out_indices = Vec::with_capacity(core_tris.len() * 3);
        for [a, b, c] in core_tris {
            out_indices.extend_from_slice(&[a as u32, b as u32, c as u32]);
        }
        return (out_verts, out_indices);
    }

    // 4. Determine per-vertex corner rule (smooth miter vs pinched/acute bevel).
    let mut corner_rules = vec![CornerRule::Interior; canon_count];
    for v in 0..canon_count {
        let inc = &incoming[v];
        let out = &outgoing[v];
        if inc.is_empty() && out.is_empty() {
            continue;
        }
        if inc.len() == 1 && out.len() == 1 {
            let n_in = boundary_edges[inc[0]].outward_normal;
            let n_out = boundary_edges[out[0]].outward_normal;
            let cos_angle = dot2(n_in, n_out).clamp(-1.0, 1.0);
            if cos_angle > SHARP_CORNER_DOT_MIN {
                let bisector = [n_in[0] + n_out[0], n_in[1] + n_out[1]];
                let blen = len2(bisector);
                if blen > 1e-5 {
                    let normal = [bisector[0] / blen, bisector[1] / blen];
                    let half_cos = ((1.0 + cos_angle) * 0.5).max(1e-4).sqrt();
                    let miter = (1.0 / half_cos).clamp(1.0, MAX_MITER_SCALE);
                    let desired_in = FRINGE_HALF_PX * miter;
                    let inward_px = desired_in.min(max_inward_px[v]);
                    let outward_px = FRINGE_HALF_PX * miter;
                    corner_rules[v] = CornerRule::Miter {
                        normal,
                        inward_px,
                        outward_px,
                    };
                    continue;
                }
            }
        }
        corner_rules[v] = CornerRule::Pinched;
    }

    // 5. Build core vertices (indices 0..canon_count) + shared outer miter vertices.
    let mut out_verts: Vec<PathVertex> = Vec::with_capacity(canon_count + boundary_edges.len() * 2);
    let mut miter_outer_idx: Vec<Option<u32>> = vec![None; canon_count];

    for v in 0..canon_count {
        let pos = canon_positions[v];
        let aa_data = match corner_rules[v] {
            CornerRule::Miter {
                normal, inward_px, ..
            } if inward_px > 1e-4 => [normal[0], normal[1], -inward_px, 1.0],
            _ => [0.0, 0.0, 0.0, 1.0],
        };
        out_verts.push(PathVertex { pos, aa_data });
    }

    for v in 0..canon_count {
        if let CornerRule::Miter {
            normal, outward_px, ..
        } = corner_rules[v]
        {
            let idx = out_verts.len() as u32;
            out_verts.push(PathVertex {
                pos: canon_positions[v],
                aa_data: [normal[0], normal[1], outward_px, 0.0],
            });
            miter_outer_idx[v] = Some(idx);
        }
    }

    // 6. Emit core triangles first, then zero-overlap outer AA fringe strips + corner bevels.
    let mut out_indices: Vec<u32> =
        Vec::with_capacity(core_tris.len() * 3 + boundary_edges.len() * 9);
    for [a, b, c] in core_tris {
        out_indices.extend_from_slice(&[a as u32, b as u32, c as u32]);
    }

    let mut edge_outer_pair: Vec<(u32, u32)> = Vec::with_capacity(boundary_edges.len());
    for edge in &boundary_edges {
        let u_in = edge.from as u32;
        let v_in = edge.to as u32;
        let u_out = match miter_outer_idx[edge.from] {
            Some(idx) => idx,
            None => {
                let idx = out_verts.len() as u32;
                out_verts.push(PathVertex {
                    pos: canon_positions[edge.from],
                    aa_data: [
                        edge.outward_normal[0],
                        edge.outward_normal[1],
                        FRINGE_HALF_PX,
                        0.0,
                    ],
                });
                idx
            }
        };
        let v_out = match miter_outer_idx[edge.to] {
            Some(idx) => idx,
            None => {
                let idx = out_verts.len() as u32;
                out_verts.push(PathVertex {
                    pos: canon_positions[edge.to],
                    aa_data: [
                        edge.outward_normal[0],
                        edge.outward_normal[1],
                        FRINGE_HALF_PX,
                        0.0,
                    ],
                });
                idx
            }
        };
        edge_outer_pair.push((u_out, v_out));

        // Fringe quad (u_in -> v_in -> v_out -> u_out) split into 2 triangles.
        out_indices.extend_from_slice(&[u_in, v_in, v_out, u_in, v_out, u_out]);
    }

    // Close sharp convex corner wedges with a single bevel fan triangle so acute
    // vertices (e.g. star tips) have continuous coverage with zero miter spike.
    for v in 0..canon_count {
        if !matches!(corner_rules[v], CornerRule::Pinched) {
            continue;
        }
        if incoming[v].len() == 1 && outgoing[v].len() == 1 {
            let e_in = incoming[v][0];
            let e_out = outgoing[v][0];
            let prev_outer = edge_outer_pair[e_in].1;
            let next_outer = edge_outer_pair[e_out].0;
            if prev_outer != next_outer {
                out_indices.extend_from_slice(&[v as u32, prev_outer, next_outer]);
            }
        }
    }

    (out_verts, out_indices)
}

fn weld_vertices(vertices: &[[f32; 2]]) -> (Vec<[f32; 2]>, Vec<usize>) {
    let mut map: HashMap<(i64, i64), usize> = HashMap::with_capacity(vertices.len());
    let mut positions: Vec<[f32; 2]> = Vec::with_capacity(vertices.len());
    let mut remap: Vec<usize> = Vec::with_capacity(vertices.len());
    for &[x, y] in vertices {
        let key = ((x * 1024.0).round() as i64, (y * 1024.0).round() as i64);
        let id = *map.entry(key).or_insert_with(|| {
            let idx = positions.len();
            positions.push([x, y]);
            idx
        });
        remap.push(id);
    }
    (positions, remap)
}

fn outward_edge_normal(a: [f32; 2], b: [f32; 2], opposite: [f32; 2]) -> [f32; 2] {
    let e = sub2(b, a);
    let elen = len2(e);
    if elen <= 1e-6 {
        return [0.0, 0.0];
    }
    let mut n = [e[1] / elen, -e[0] / elen];
    // Ensure normal points strictly away from the triangle's interior opposite vertex.
    if dot2(n, sub2(opposite, a)) > 0.0 {
        n = [-n[0], -n[1]];
    }
    n
}

#[inline]
fn sub2(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[inline]
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn cross2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

#[inline]
fn len2(a: [f32; 2]) -> f32 {
    dot2(a, a).sqrt()
}
