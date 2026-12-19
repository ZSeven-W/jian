// Tier-1 ImageQuad shader: Fill/Fit/Crop/Tile/Stretch placement, Affine2 UV transform,
// tile_scale, rounded-rect corner clipping, and inline 7-parameter color adjustments
// (exposure, contrast, saturation, temperature, tint, highlights, shadows).

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

struct ImageUniform {
    bounds: vec4<f32>,     // x, y, w, h
    radii: vec4<f32>,      // tl, tr, br, bl
    uv_affine0: vec4<f32>, // a, b, c, d
    uv_affine1: vec4<f32>, // tx, ty, tile_scale, mode (0=Fill,1=Fit,2=Crop,3=Tile,4=Stretch,5=PremultipliedStretch)
    adj0: vec4<f32>,       // exposure, contrast, saturation, temperature (normalized -1..1)
    adj1: vec4<f32>,       // tint, highlights, shadows, opacity
    info: vec4<u32>,       // transform_id, clip_id, img_w, img_h
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

@group(1) @binding(0) var<uniform> u_img: ImageUniform;
@group(1) @binding(1) var t_image: texture_2d<f32>;
@group(1) @binding(2) var s_image: sampler;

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

fn apply_color_adjustments(rgb_in: vec3<f32>, adj0: vec4<f32>, adj1: vec4<f32>) -> vec3<f32> {
    var rgb = rgb_in;
    // 1. Exposure [-1, 1] -> +/- 2 stops
    rgb = rgb * pow(2.0, adj0.x * 2.0);
    // 2. Contrast [-1, 1]
    let c_factor = 1.0 + adj0.y;
    rgb = (rgb - vec3<f32>(0.5)) * c_factor + vec3<f32>(0.5);
    // 3. Temperature [-1, 1] (warm +R/-B, cool -R/+B)
    rgb.r = rgb.r + adj0.w * 0.15;
    rgb.b = rgb.b - adj0.w * 0.15;
    // 4. Tint [-1, 1] (magenta +R/+B -G, green +G)
    rgb.g = rgb.g - adj1.x * 0.15;
    // 5. Highlights [-1, 1]
    let luma = dot(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    let hi_mask = smoothstep(0.5, 1.0, luma);
    rgb = rgb + vec3<f32>(adj1.y * 0.35 * hi_mask);
    // 6. Shadows [-1, 1]
    let sh_mask = 1.0 - smoothstep(0.0, 0.5, luma);
    rgb = rgb + vec3<f32>(adj1.z * 0.35 * sh_mask);
    // 7. Saturation [-1, 1]
    let luma2 = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma2), rgb, 1.0 + adj0.z);
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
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
    let local = q * u_img.bounds.zw;
    let world_local = u_img.bounds.xy + local;
    let xf = load_transform(u_img.info.x);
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
    let size = max(u_img.bounds.zw, vec2<f32>(1e-4));
    let norm = in.local_pos / size;
    let mode = i32(u_img.uv_affine1.w + 0.5);

    // Apply UV affine transform
    var uv = vec2<f32>(
        u_img.uv_affine0.x * norm.x + u_img.uv_affine0.z * norm.y + u_img.uv_affine1.x,
        u_img.uv_affine0.y * norm.x + u_img.uv_affine0.w * norm.y + u_img.uv_affine1.y
    );

    var in_bounds = 1.0;
    if (mode == 3) {
        // Tile mode using tile_scale and image pixel dimensions
        let img_dim = max(vec2<f32>(f32(u_img.info.z), f32(u_img.info.w)) * max(u_img.uv_affine1.z, 1e-3), vec2<f32>(1.0));
        uv = fract(in.local_pos / img_dim);
    } else if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        if (mode == 1) {
            // Fit mode letterboxes outside [0, 1]
            in_bounds = 0.0;
        } else {
            uv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
        }
    }

    let sampled = textureSample(t_image, s_image, uv);
    let adjusted_rgb = apply_color_adjustments(sampled.rgb, u_img.adj0, u_img.adj1);

    let half_size = size * 0.5;
    let max_r = min(half_size.x, half_size.y);
    let radii = clamp(u_img.radii, vec4<f32>(0.0), vec4<f32>(max_r));
    let d = sd_rounded_box(in.local_pos - half_size, half_size, radii);
    let aa = max(max(length(dpdx(in.local_pos)), length(dpdy(in.local_pos))), 1e-4);
    let shape_cov = 1.0 - smoothstep(-0.5 * aa, 0.5 * aa, d);
    let clip_cov = eval_clip_mask(u_img.info.y, in.screen_pos);

    let alpha = sampled.a * u_img.adj1.w * shape_cov * clip_cov * in_bounds;
    if (alpha <= 1e-4) {
        discard;
    }
    if (mode == 5) {
        return sampled * (u_img.adj1.w * shape_cov * clip_cov * in_bounds);
    }
    return vec4<f32>(adjusted_rgb * alpha, alpha);
}
