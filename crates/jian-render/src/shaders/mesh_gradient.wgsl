// Tier-2 MeshGradientBatch shader: rows x cols Gouraud color lattice clipped by a
// per-corner rounded rectangle SDF with Interleaved Gradient Noise dithering.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

struct MeshUniform {
    bounds: vec4<f32>, // x, y, w, h
    radii: vec4<f32>,  // tl, tr, br, bl
    info: vec4<f32>,   // opacity, 0, 0, 0
    ids: vec4<u32>,    // transform_id, clip_id, 0, 0
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

@group(1) @binding(0) var<uniform> u_mesh: MeshUniform;

struct MeshVertex {
    @location(0) local_pos: vec2<f32>,
    @location(1) color: vec4<f32>, // straight sRGB RGBA
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) color: vec4<f32>,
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

fn ign(pos: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pos, vec2<f32>(0.06711056, 0.00583715))));
}

@vertex
fn vs_main(v: MeshVertex) -> VertexOutput {
    let world_local = u_mesh.bounds.xy + v.local_pos;
    let xf = load_transform(u_mesh.ids.x);
    let screen_pos = apply_affine(xf, world_local);
    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = v.local_pos;
    out.screen_pos = screen_pos;
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let half_size = u_mesh.bounds.zw * 0.5;
    let max_r = min(half_size.x, half_size.y);
    let radii = clamp(u_mesh.radii, vec4<f32>(0.0), vec4<f32>(max_r));
    let d = sd_rounded_box(in.local_pos - half_size, half_size, radii);
    let aa = max(max(length(dpdx(in.local_pos)), length(dpdy(in.local_pos))), 1e-4);
    let cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
    let clip_cov = eval_clip_mask(u_mesh.ids.y, in.screen_pos);

    let dither = (ign(in.clip_pos.xy) - 0.5) / 255.0;
    let a = clamp(in.color.a * u_mesh.info.x * cov * clip_cov, 0.0, 1.0);
    if (a <= 1e-4) {
        discard;
    }
    let rgb = clamp(in.color.rgb * a + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, a);
}
