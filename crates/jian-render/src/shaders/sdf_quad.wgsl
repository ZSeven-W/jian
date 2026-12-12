// Tier-1 SdfQuad shader: instanced per-corner rounded rectangles, solid/linear/radial
// gradients via GradientRampAtlas with Interleaved Gradient Noise dither, border strokes,
// Affine2 transforms, and analytic ClipScope SDF clipping.
// ZERO compute shaders; Premultiplied sRGB Gamma-space output.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;
@group(0) @binding(3) var t_grad_atlas: texture_2d<f32>;
@group(0) @binding(4) var s_grad_atlas: sampler;

struct InstanceInput {
    @location(0) bounds: vec4<f32>,        // x, y, w, h
    @location(1) radii: vec4<f32>,         // tl, tr, br, bl
    @location(2) fill_color: vec4<f32>,    // straight sRGB RGBA
    @location(3) stroke_color: vec4<f32>,  // straight sRGB RGBA
    @location(4) stroke_params: vec4<f32>, // stroke_width, fill_mode (0=solid,1=lin,2=rad), grad_row, opacity
    @location(5) grad_params: vec4<f32>,   // linear:(sx,sy,ex,ey) norm; radial:(cx,cy,rx,ry) norm
    @location(6) ids: vec4<u32>,           // transform_id, clip_id, flags, 0
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) radii: vec4<f32>,
    @location(4) fill_color: vec4<f32>,
    @location(5) stroke_color: vec4<f32>,
    @location(6) stroke_params: vec4<f32>,
    @location(7) grad_params: vec4<f32>,
    @location(8) @interpolate(flat) clip_id: u32,
};

fn load_transform(id: u32) -> array<vec4<f32>, 2> {
    let row = i32(id);
    let r0 = textureLoad(t_transforms, vec2<i32>(0 + (row % 512) * 2, row / 512), 0);
    let r1 = textureLoad(t_transforms, vec2<i32>(1 + (row % 512) * 2, row / 512), 0);
    return array<vec4<f32>, 2>(r0, r1);
}

fn apply_affine(m: array<vec4<f32>, 2>, p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        m[0].x * p.x + m[0].z * p.y + m[1].x,
        m[0].y * p.x + m[0].w * p.y + m[1].y
    );
}

// Signed distance to a rounded box centered at origin with half-extents `b`
// and corner radii `r = vec4(tl, tr, br, bl)`.
fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: vec4<f32>) -> f32 {
    // Select quadrant radius:
    // p.x < 0 -> left (tl if p.y < 0 else bl)
    // p.x >= 0 -> right (tr if p.y < 0 else br)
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
    let rect = textureLoad(t_clips, vec2<i32>(2 + (row % 512) * 4, row / 512), 0); // cx, cy, hx, hy
    let radii = textureLoad(t_clips, vec2<i32>(3 + (row % 512) * 4, row / 512), 0);
    let local_p = vec2<f32>(
        m0.x * screen_pos.x + m0.z * screen_pos.y + m1.x,
        m0.y * screen_pos.x + m0.w * screen_pos.y + m1.y
    );
    let d = sd_rounded_box(local_p - rect.xy, rect.zw, radii);
    let aa = max(max(length(m0.xy), length(m0.zw)), 1e-4);
    return 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
}

// Interleaved Gradient Noise (Jimenez 2014) in [0, 1].
fn ign(pos: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pos, vec2<f32>(0.06711056, 0.00583715))));
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VertexOutput {
    // 6-vertex unit quad covering [0, 1] x [0, 1]
    var uv = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        uv.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        uv.y = 1.0;
    }

    // Pad by stroke half-width + 2px AA margin
    let pad = inst.stroke_params.x * 0.5 + 2.0;
    let local = vec2<f32>(
        mix(-pad, inst.bounds.z + pad, uv.x),
        mix(-pad, inst.bounds.w + pad, uv.y)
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
    out.fill_color = inst.fill_color;
    out.stroke_color = inst.stroke_color;
    out.stroke_params = inst.stroke_params;
    out.grad_params = inst.grad_params;
    out.clip_id = inst.ids.y;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let half_size = in.size * 0.5;
    let max_r = min(half_size.x, half_size.y);
    let radii = clamp(in.radii, vec4<f32>(0.0), vec4<f32>(max_r));
    let p = in.local_pos - half_size;
    let dist = sd_rounded_box(p, half_size, radii);
    let aa = max(max(length(dpdx(in.local_pos)), length(dpdy(in.local_pos))), 1e-4);

    let fill_mode = i32(in.stroke_params.y + 0.5);
    let stroke_width = in.stroke_params.x;
    let opacity = in.stroke_params.w;

    var fill_premul = vec4<f32>(0.0);
    if (fill_mode == 0) {
        let a = in.fill_color.a * opacity;
        fill_premul = vec4<f32>(in.fill_color.rgb * a, a);
    } else {
        let uv_norm = in.local_pos / max(in.size, vec2<f32>(1e-4));
        var t = 0.0;
        if (fill_mode == 1) {
            let s = in.grad_params.xy;
            let e = in.grad_params.zw;
            let d = e - s;
            let denom = max(dot(d, d), 1e-6);
            t = clamp(dot(uv_norm - s, d) / denom, 0.0, 1.0);
        } else {
            let c = in.grad_params.xy;
            let r = max(in.grad_params.zw, vec2<f32>(1e-4));
            let delta = (uv_norm - c) / r;
            t = clamp(length(delta), 0.0, 1.0);
        }
        let v = (in.stroke_params.z + 0.5) / 512.0;
        let sample = textureSampleLevel(t_grad_atlas, s_grad_atlas, vec2<f32>(t, v), 0.0);
        // Apply +-0.5/255 Interleaved Gradient Noise dither to prevent banding.
        let dither = (ign(in.clip_pos.xy) - 0.5) / 255.0;
        let rgb = clamp(sample.rgb * opacity + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
        let a = clamp(sample.a * opacity, 0.0, 1.0);
        fill_premul = vec4<f32>(rgb, a);
    }

    let fill_cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, dist);
    var out_color = fill_premul * fill_cov;

    if (stroke_width > 0.0 && in.stroke_color.a > 0.0) {
        let half_sw = stroke_width * 0.5;
        let stroke_dist = abs(dist) - half_sw;
        let stroke_cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, stroke_dist);
        let sa = in.stroke_color.a * opacity * stroke_cov;
        let stroke_premul = vec4<f32>(in.stroke_color.rgb * sa, sa);
        // Composite stroke over fill (Premultiplied sRGB)
        out_color = stroke_premul + out_color * (1.0 - stroke_premul.a);
    }

    let clip_cov = eval_clip_mask(in.clip_id, in.screen_pos);
    out_color = out_color * clip_cov;
    if (out_color.a <= 1e-4) {
        discard;
    }
    return out_color;
}
