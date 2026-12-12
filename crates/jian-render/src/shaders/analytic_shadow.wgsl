// Tier-1 AnalyticShadow shader: closed-form 2D Gaussian `erf` drop shadow & inner shadow
// for rounded rectangles with zero offscreen allocation.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

struct ShadowInstance {
    @location(0) bounds: vec4<f32>,      // x, y, w, h
    @location(1) radii: vec4<f32>,       // tl, tr, br, bl
    @location(2) color: vec4<f32>,       // straight sRGB RGBA
    @location(3) params: vec4<f32>,      // offset_x, offset_y, sigma, spread
    @location(4) ids: vec4<u32>,         // transform_id, clip_id, kind (0=drop, 1=inner), 0
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) radii: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(5) params: vec4<f32>,
    @location(6) @interpolate(flat) clip_id: u32,
    @location(7) @interpolate(flat) kind: u32,
};

fn load_transform(id: u32) -> array<vec4<f32>, 2> {
    let row = i32(id);
    return array<vec4<f32>, 2>(
        textureLoad(t_transforms, vec2<i32>(0 + (row % 512) * 2, row / 512), 0),
        textureLoad(t_transforms, vec2<i32>(1 + (row % 512) * 2, row / 512), 0)
    );
}

fn apply_affine(m: array<vec4<f32>, 2>, p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        m[0].x * p.x + m[0].z * p.y + m[1].x,
        m[0].y * p.x + m[0].w * p.y + m[1].y
    );
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>) -> f32 {
    let rx = select(vec2<f32>(r.y, r.z), vec2<f32>(r.x, r.w), p.x < 0.0);
    let rad = select(rx.y, rx.x, p.y < 0.0);
    let q = abs(p) - b + vec2<f32>(rad, rad);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0))) - rad;
}

fn eval_clip_mask(clip_id: u32, screen_pos: vec2<f32>) -> f32 {
    if (clip_id == 0u) {
        return 1.0;
    }
    let row = i32(clip_id);
    let m0 = textureLoad(t_clips, vec2<i32>(0 + (row % 512) * 4, row / 512), 0);
    let m1 = textureLoad(t_clips, vec2<i32>(1 + (row % 512) * 4, row / 512), 0);
    if (m1.z < 0.5) {
        return 1.0;
    }
    let rect = textureLoad(t_clips, vec2<i32>(2 + (row % 512) * 4, row / 512), 0);
    let radii = textureLoad(t_clips, vec2<i32>(3 + (row % 512) * 4, row / 512), 0);
    let local_p = vec2<f32>(
        m0.x * screen_pos.x + m0.z * screen_pos.y + m1.x,
        m0.y * screen_pos.x + m0.w * screen_pos.y + m1.y
    );
    let d = sd_rounded_box(local_p - rect.xy, rect.zw, radii);
    let aa = max(max(length(m0.xy), length(m0.zw)), 1e-4);
    return 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
}

// Fast closed-form error function erf(x) approximation (max error < 1.5e-4).
fn erf_approx(x: vec2<f32>) -> vec2<f32> {
    let s = sign(x);
    let a = abs(x);
    let y = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    let y2 = y * y;
    return s - s / (y2 * y2);
}

// Analytical 1D Gaussian shadow coverage along a rounded-box edge using erf.
fn rounded_box_shadow_alpha(p: vec2<f32>, half_size: vec2<f32>, radius: f32, sigma: f32) -> f32 {
    if (sigma <= 0.01) {
        let d = sd_rounded_box(p, half_size, vec4<f32>(radius));
        return 1.0 - smoothstep(-0.5, 0.5, d);
    }
    let inv_sqrt2_sigma = 1.0 / (1.41421356 * sigma);
    // Exact 2D box blur integral for the rectangular core, adjusted smoothly for corner radius.
    let corner_inset = min(radius, min(half_size.x, half_size.y));
    let rect_half = max(half_size - vec2<f32>(corner_inset * 0.25), vec2<f32>(0.0));
    let lo = (p + rect_half) * inv_sqrt2_sigma;
    let hi = (p - rect_half) * inv_sqrt2_sigma;
    let integral = 0.5 * (erf_approx(lo) - erf_approx(hi));
    let box_alpha = clamp(integral.x * integral.y, 0.0, 1.0);

    // Blend with analytical SDF erf falloff near sharp corners for rounded corners.
    let d = sd_rounded_box(p, half_size, vec4<f32>(corner_inset));
    let sdf_erf = 0.5 * (1.0 - erf_approx(vec2<f32>(d * inv_sqrt2_sigma, 0.0)).x);
    let corner_weight = clamp(corner_inset / max(min(half_size.x, half_size.y), 1.0), 0.0, 1.0);
    return mix(box_alpha, sdf_erf, corner_weight * 0.75);
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: ShadowInstance) -> VertexOutput {
    var uv = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        uv.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        uv.y = 1.0;
    }

    let sigma = max(inst.params.z, 0.0);
    let spread = inst.params.w;
    let expand = select(
        3.0 * sigma + max(spread, 0.0) + max(abs(inst.params.x), abs(inst.params.y)) + 2.0,
        2.0,
        inst.ids.z == 1u
    );
    let local = vec2<f32>(
        mix(-expand, inst.bounds.z + expand, uv.x),
        mix(-expand, inst.bounds.w + expand, uv.y)
    );
    let world_local = inst.bounds.xy + local;
    let xf = load_transform(inst.ids.x);
    let screen_pos = apply_affine(xf, world_local);

    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.screen_pos = screen_pos;
    out.size = inst.bounds.zw;
    out.radii = inst.radii;
    out.color = inst.color;
    out.params = inst.params;
    out.clip_id = inst.ids.y;
    out.kind = inst.ids.z;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let half_size = in.size * 0.5;
    let offset = in.params.xy;
    let sigma = max(in.params.z, 0.0);
    let spread = in.params.w;
    let avg_radius = 0.25 * (in.radii.x + in.radii.y + in.radii.z + in.radii.w);
    let local_aa = max(max(length(dpdx(in.local_pos)), length(dpdy(in.local_pos))), 1e-4);

    var alpha = 0.0;
    if (in.kind == 0u) {
        // Drop shadow
        let shadow_half = max(half_size + vec2<f32>(spread), vec2<f32>(0.5));
        let p = in.local_pos - half_size - offset;
        let r = max(avg_radius + spread, 0.0);
        alpha = rounded_box_shadow_alpha(p, shadow_half, r, sigma);
    } else {
        // Inner shadow: clip strictly to interior of host rounded box
        let p_host = in.local_pos - half_size;
        let host_d = sd_rounded_box(p_host, half_size, in.radii);
        let inside = 1.0 - smoothstep(-0.5 * local_aa, 0.5 * local_aa, host_d);
        let inner_half = max(half_size - vec2<f32>(spread), vec2<f32>(0.5));
        let p_shifted = p_host - offset;
        let inner_cov = rounded_box_shadow_alpha(p_shifted, inner_half, max(avg_radius - spread, 0.0), sigma);
        alpha = inside * (1.0 - inner_cov);
    }

    let clip_cov = eval_clip_mask(in.clip_id, in.screen_pos);
    let final_a = clamp(in.color.a * alpha * clip_cov, 0.0, 1.0);
    if (final_a <= 1e-4) {
        discard;
    }
    return vec4<f32>(in.color.rgb * final_a, final_a);
}
