// Liquid-glass refraction: resample a (blurred) backdrop as seen through a
// rounded-rect lens. Near the rim the sample point is pushed along the shape's
// normal, so the backdrop visibly bends there; red and blue are displaced by
// slightly different amounts for a thin chromatic fringe. Writes the layer
// pixel directly (premultiplied in, premultiplied out; no blending).

struct GlassUniform {
    // Glass shape in parent pixels: x, y, w, h.
    shape: vec4<f32>,
    // Corner radii in parent pixels: tl, tr, br, bl.
    radii: vec4<f32>,
    // strength (px at the rim), width (px band), dispersion (0..1), unused.
    params: vec4<f32>,
    // Parent-pixel origin of the layer being written.
    layer_origin: vec2<f32>,
    // Parent-pixel origin of the source texture's valid region.
    src_origin: vec2<f32>,
    // Source texture size (bucket) in pixels.
    src_size: vec2<f32>,
    // Size of the valid region inside the source texture.
    src_extent: vec2<f32>,
    // Optional second lobe the lens melts into (smooth union): x, y, w, h.
    shape2: vec4<f32>,
    radii2: vec4<f32>,
    // smooth-union radius, enabled (> 0.5), unused, unused.
    merge: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_glass: GlassUniform;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var t_unused: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOutput {
    var q = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        q.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        q.y = 1.0;
    }
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
    out.uv = q;
    return out;
}

// Signed distance to a rounded rect (negative inside), per-corner radii,
// each raised to at least `min_r`.
fn sd_rrect(p: vec2<f32>, shape: vec4<f32>, radii: vec4<f32>, min_r: f32) -> f32 {
    let half = shape.zw * 0.5;
    let rel = p - (shape.xy + half);
    var r = radii.w;
    if (rel.y < 0.0) {
        r = select(radii.x, radii.y, rel.x > 0.0);
    } else {
        r = select(radii.w, radii.z, rel.x > 0.0);
    }
    r = min(max(r, min_r), min(half.x, half.y));
    let q = abs(rel) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Polynomial smooth minimum: bridges two distance fields within `k` px.
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

// The lens: the main rounded rect, smoothly unioned with the second lobe
// when one is set.
fn sd_round_rect_min_r(p: vec2<f32>, min_r: f32) -> f32 {
    let d = sd_rrect(p, u_glass.shape, u_glass.radii, min_r);
    if (u_glass.merge.y < 0.5) {
        return d;
    }
    let d2 = sd_rrect(p, u_glass.shape2, u_glass.radii2, min_r);
    return smin(d, d2, max(u_glass.merge.x, 1e-3));
}

fn sd_round_rect(p: vec2<f32>) -> f32 {
    return sd_round_rect_min_r(p, 0.0);
}

fn sample_at(p: vec2<f32>) -> vec4<f32> {
    let lo = u_glass.src_origin + vec2<f32>(0.5);
    let hi = u_glass.src_origin + u_glass.src_extent - vec2<f32>(0.5);
    let sp = clamp(p, lo, hi);
    return textureSampleLevel(t_src, s_linear, (sp - u_glass.src_origin) / u_glass.src_size, 0.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.clip_pos.xy + u_glass.layer_origin;
    let strength = u_glass.params.x;
    let width = max(u_glass.params.y, 1e-3);
    let d = sd_round_rect(p);
    // Bend direction: the normal of the same shape with corners at least
    // `width` round. A sharper corner's distance field folds along its
    // diagonal once deeper than its radius, which would crease the lens.
    let e = 0.5;
    let grad = vec2<f32>(
        sd_round_rect_min_r(p + vec2<f32>(e, 0.0), width)
            - sd_round_rect_min_r(p - vec2<f32>(e, 0.0), width),
        sd_round_rect_min_r(p + vec2<f32>(0.0, e), width)
            - sd_round_rect_min_r(p - vec2<f32>(0.0, e), width),
    );
    let len = length(grad);
    let normal = select(vec2<f32>(0.0), grad / len, len > 1e-5);

    // 0 at the rim, 1 once `width` px inside; the lens bends hardest at the rim.
    let depth = clamp(-d / width, 0.0, 1.0);
    let falloff = (1.0 - depth) * (1.0 - depth);
    // Pull the sample inwards (positive strength): the rim magnifies what is
    // just inside it, which reads as a thick, curved edge.
    let offset = -normal * strength * falloff;

    let k = clamp(u_glass.params.z, 0.0, 1.0);
    let g = sample_at(p + offset);
    let r = sample_at(p + offset * (1.0 + k));
    let b = sample_at(p + offset * (1.0 - k));
    return vec4<f32>(r.r, g.g, b.b, g.a);
}
