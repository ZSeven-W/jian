// Tier-1 CrispLine shader: anti-aliased line segments & dashed strokes in pixel space.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

struct LineInstance {
    @location(0) endpoints: vec4<f32>, // x0, y0, x1, y1
    @location(1) color: vec4<f32>,     // straight sRGB RGBA
    @location(2) params: vec4<f32>,    // width, dash_len, gap_len, dash_offset
    @location(3) ids: vec4<u32>,       // transform_id, clip_id, cap (0=butt,1=round), 0
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) seg_coord: vec2<f32>, // x = distance along segment, y = signed perpendicular distance
    @location(1) screen_pos: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,    // width, dash_len, gap_len, dash_offset
    @location(4) @interpolate(flat) seg_len: f32,
    @location(5) @interpolate(flat) clip_id: u32,
    @location(6) @interpolate(flat) cap: u32,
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

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: LineInstance) -> VertexOutput {
    var q = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        q.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        q.y = 1.0;
    }

    let xf = load_transform(inst.ids.x);
    let p0 = apply_affine(xf, inst.endpoints.xy);
    let p1 = apply_affine(xf, inst.endpoints.zw);
    let delta = p1 - p0;
    let seg_len = max(length(delta), 1e-4);
    let dir = delta / seg_len;
    let normal = vec2<f32>(-dir.y, dir.x);

    let half_w = max(inst.params.x * 0.5, 0.5);
    let pad = half_w + 2.0;
    let along = mix(-pad, seg_len + pad, q.x);
    let perp = mix(-pad, pad, q.y);
    let screen_pos = p0 + dir * along + normal * perp;

    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.seg_coord = vec2<f32>(along, perp);
    out.screen_pos = screen_pos;
    out.color = inst.color;
    out.params = inst.params;
    out.seg_len = seg_len;
    out.clip_id = inst.ids.y;
    out.cap = inst.ids.z;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let half_w = max(in.params.x * 0.5, 0.5);
    var dist: f32;
    if (in.cap == 1u) {
        // Round cap capsule distance
        let clamped_x = clamp(in.seg_coord.x, 0.0, in.seg_len);
        dist = length(vec2<f32>(in.seg_coord.x - clamped_x, in.seg_coord.y)) - half_w;
    } else {
        // Butt cap box distance
        let dx = max(-in.seg_coord.x, in.seg_coord.x - in.seg_len);
        let dy = abs(in.seg_coord.y) - half_w;
        dist = max(dx, dy);
    }
    var cov = 1.0 - smoothstep(-0.5, 0.5, dist);

    // Analytic dashed stroke evaluation
    let dash_len = in.params.y;
    let gap_len = in.params.z;
    if (dash_len > 0.0 && gap_len > 0.0) {
        let period = dash_len + gap_len;
        let phase = (in.seg_coord.x + in.params.w) - floor((in.seg_coord.x + in.params.w) / period) * period;
        let dash_dist = max(-phase, phase - dash_len);
        let dash_cov = 1.0 - smoothstep(-0.5, 0.5, dash_dist);
        cov = cov * dash_cov;
    }

    let clip_cov = eval_clip_mask(in.clip_id, in.screen_pos);
    let a = clamp(in.color.a * cov * clip_cov, 0.0, 1.0);
    if (a <= 1e-4) {
        discard;
    }
    return vec4<f32>(in.color.rgb * a, a);
}
