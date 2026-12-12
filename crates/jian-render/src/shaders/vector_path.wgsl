// Tier-2 VectorPathBatch shader: renders lyon-tessellated paths with 4x MSAA,
// 8-bit GPU Stencil clip stack support, solid/linear/radial gradient fills, and ClipScope.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

struct PathUniform {
    color: vec4<f32>,      // straight sRGB RGBA
    bounds: vec4<f32>,     // x, y, w, h for normalized gradient coords
    grad_params: vec4<f32>,// linear:(sx,sy,ex,ey); radial:(cx,cy,rx,ry)
    paint_meta: vec4<f32>, // fill_mode (0=solid,1=lin,2=rad), grad_row, opacity, 0
    ids: vec4<u32>,        // transform_id, clip_id, 0, 0
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;
@group(0) @binding(3) var t_grad_atlas: texture_2d<f32>;
@group(0) @binding(4) var s_grad_atlas: sampler;

@group(1) @binding(0) var<uniform> u_path: PathUniform;

struct VertexInput {
    @location(0) pos: vec2<f32>,
    // [normal_x, normal_y, shift_px, coverage]:
    // 4x MSAA & stencil vertices carry [0, 0, 0, 1]; 1x AA Fringe vertices carry
    // local outward unit normal, screen-space pixel shift (+/-0.5 * miter), and coverage.
    @location(1) aa_data: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) aa_coverage: f32,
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
fn vs_main(v: VertexInput) -> VertexOutput {
    let xf = load_transform(u_path.ids.x);
    var screen_pos = apply_affine(xf, v.pos);
    let n_local = v.aa_data.xy;
    let shift_px = v.aa_data.z;
    if (abs(shift_px) > 1e-5 && dot(n_local, n_local) > 1e-8) {
        // Cofactor matrix of linear part [[a, c], [b, d]] maps local normals to
        // perpendicular screen-space directions under rotation, scale, and skew.
        let a = xf[0].x;
        let b = xf[0].y;
        let c = xf[0].z;
        let d = xf[0].w;
        let det = a * d - b * c;
        let det_sign = select(-1.0, 1.0, det >= 0.0);
        let n_screen = vec2<f32>(
            (d * n_local.x - b * n_local.y) * det_sign,
            (-c * n_local.x + a * n_local.y) * det_sign
        );
        let n_len = length(n_screen);
        if (n_len > 1e-6) {
            screen_pos = screen_pos + (n_screen / n_len) * shift_px;
        }
    }
    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );
    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.local_pos = v.pos;
    out.screen_pos = screen_pos;
    out.aa_coverage = v.aa_data.w;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let fill_mode = i32(u_path.paint_meta.x + 0.5);
    let opacity = u_path.paint_meta.z;
    var color_premul = vec4<f32>(0.0);

    if (fill_mode == 0) {
        let a = u_path.color.a * opacity;
        color_premul = vec4<f32>(u_path.color.rgb * a, a);
    } else {
        let size = max(u_path.bounds.zw, vec2<f32>(1e-4));
        let uv_norm = (in.local_pos - u_path.bounds.xy) / size;
        var t = 0.0;
        if (fill_mode == 1) {
            let s = u_path.grad_params.xy;
            let e = u_path.grad_params.zw;
            let d = e - s;
            let denom = max(dot(d, d), 1e-6);
            t = clamp(dot(uv_norm - s, d) / denom, 0.0, 1.0);
        } else {
            let c = u_path.grad_params.xy;
            let r = max(u_path.grad_params.zw, vec2<f32>(1e-4));
            t = clamp(length((uv_norm - c) / r), 0.0, 1.0);
        }
        let v = (u_path.paint_meta.y + 0.5) / 512.0;
        let sample = textureSampleLevel(t_grad_atlas, s_grad_atlas, vec2<f32>(t, v), 0.0);
        let dither = (ign(in.clip_pos.xy) - 0.5) / 255.0;
        color_premul = vec4<f32>(
            clamp(sample.rgb * opacity + vec3<f32>(dither), vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(sample.a * opacity, 0.0, 1.0)
        );
    }

    let clip_cov = eval_clip_mask(u_path.ids.y, in.screen_pos);
    let aa_cov = clamp(in.aa_coverage, 0.0, 1.0);
    return color_premul * (clip_cov * aa_cov);
}
