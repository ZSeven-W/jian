// Built-in WGSL fractal turbulence shader replacing Skia's `turbulence` preset.
// Pure vertex + fragment WGSL (zero compute shaders).

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

struct TurbulenceUniform {
    bounds: vec4<f32>,   // x, y, w, h
    radii: vec4<f32>,    // tl, tr, br, bl
    color_a: vec4<f32>,  // low color (straight sRGB)
    color_b: vec4<f32>,  // high color (straight sRGB)
    params: vec4<f32>,   // freq_x, freq_y, seed, opacity
    info: vec4<u32>,     // transform_id, clip_id, octaves (1..8), 0
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

@group(1) @binding(0) var<uniform> u_turb: TurbulenceUniform;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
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

fn hash21(p_in: vec2<f32>, seed: f32) -> f32 {
    var p = fract(p_in * vec2<f32>(123.34, 456.21) + vec2<f32>(seed * 0.137));
    p = p + vec2<f32>(dot(p, p + vec2<f32>(45.32)));
    return fract(p.x * p.y);
}

fn value_noise(p: vec2<f32>, seed: f32) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i + vec2<f32>(0.0, 0.0), seed);
    let b = hash21(i + vec2<f32>(1.0, 0.0), seed);
    let c = hash21(i + vec2<f32>(0.0, 1.0), seed);
    let d = hash21(i + vec2<f32>(1.0, 1.0), seed);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOutput {
    var q = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        q.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        q.y = 1.0;
    }
    let local = q * u_turb.bounds.zw;
    let world_local = u_turb.bounds.xy + local;
    let xf = load_transform(u_turb.info.x);
    let screen_pos = apply_affine(xf, world_local);
    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = local;
    out.screen_pos = screen_pos;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let octaves = min(max(u_turb.info.z, 1u), 8u);
    var freq = max(u_turb.params.xy, vec2<f32>(0.005));
    var amp = 0.5;
    var norm = 0.0;
    var acc = 0.0;
    var p = in.local_pos * freq;
    for (var i = 0u; i < 8u; i = i + 1u) {
        if (i >= octaves) {
            break;
        }
        acc = acc + amp * value_noise(p, u_turb.params.z + f32(i) * 7.13);
        norm = norm + amp;
        p = p * 2.0;
        amp = amp * 0.5;
    }
    let n = clamp(acc / max(norm, 1e-4), 0.0, 1.0);
    let c = mix(u_turb.color_a, u_turb.color_b, n);

    let half_size = u_turb.bounds.zw * 0.5;
    let max_r = min(half_size.x, half_size.y);
    let radii = clamp(u_turb.radii, vec4<f32>(0.0), vec4<f32>(max_r));
    let d = sd_rounded_box(in.local_pos - half_size, half_size, radii);
    let aa = max(max(length(dpdx(in.local_pos)), length(dpdy(in.local_pos))), 1e-4);
    let cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
    let clip_cov = eval_clip_mask(u_turb.info.y, in.screen_pos);

    let a = clamp(c.a * u_turb.params.w * cov * clip_cov, 0.0, 1.0);
    if (a <= 1e-4) {
        discard;
    }
    return vec4<f32>(c.rgb * a, a);
}
