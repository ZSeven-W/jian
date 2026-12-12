// Tier-1 AtlasSprite shader: R8Unorm grayscale glyph/icon atlas with Gamma stem
// darkening + RGBA8Unorm color emoji/icon atlas. Premultiplied sRGB output.

struct ViewportUniform {
    size: vec2<f32>,
    inv_size: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_viewport: ViewportUniform;
@group(0) @binding(1) var t_transforms: texture_2d<f32>;
@group(0) @binding(2) var t_clips: texture_2d<f32>;

@group(1) @binding(0) var t_alpha_atlas: texture_2d<f32>;
@group(1) @binding(1) var t_color_atlas: texture_2d<f32>;
@group(1) @binding(2) var s_atlas: sampler;

struct SpriteInstance {
    @location(0) bounds: vec4<f32>,   // x, y, w, h
    @location(1) uv_rect: vec4<f32>,  // u0, v0, u1, v1
    @location(2) color: vec4<f32>,    // straight sRGB RGBA tint
    @location(3) ids: vec4<u32>,      // transform_id, clip_id, format (0=R8, 1=RGBA8), 0
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) screen_pos: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) clip_id: u32,
    @location(4) @interpolate(flat) format_kind: u32,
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

// Gamma stem darkening compensation for grayscale coverage glyphs in sRGB space.
fn apply_stem_darkening(cov: f32, fg_rgb: vec3<f32>) -> f32 {
    let luma = dot(fg_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    // Dark text on light backgrounds gets a slight perceptual boost (~gamma 0.85),
    // while bright text on dark backgrounds stays crisp (~gamma 1.15).
    let gamma = mix(0.85, 1.15, clamp(luma, 0.0, 1.0));
    return pow(clamp(cov, 0.0, 1.0), gamma);
}

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: SpriteInstance) -> VertexOutput {
    var q = vec2<f32>(0.0, 0.0);
    if (vid == 1u || vid == 3u || vid == 4u) {
        q.x = 1.0;
    }
    if (vid == 2u || vid == 4u || vid == 5u) {
        q.y = 1.0;
    }
    let world_local = inst.bounds.xy + q * inst.bounds.zw;
    let xf = load_transform(inst.ids.x);
    let screen_pos = apply_affine(xf, world_local);

    let ndc = vec2<f32>(
        screen_pos.x * u_viewport.inv_size.x * 2.0 - 1.0,
        1.0 - screen_pos.y * u_viewport.inv_size.y * 2.0
    );

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, q);
    out.screen_pos = screen_pos;
    out.color = inst.color;
    out.clip_id = inst.ids.y;
    out.format_kind = inst.ids.z;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let clip_cov = eval_clip_mask(in.clip_id, in.screen_pos);
    var out_color = vec4<f32>(0.0);

    // `textureSample` needs implicit derivatives, so WGSL only allows it in
    // uniform control flow: sampling inside the per-instance `format_kind`
    // branch makes Tint (Chrome WebGPU) reject the whole module. Sample both
    // atlases up front and branch on the results instead.
    let raw_cov = textureSample(t_alpha_atlas, s_atlas, in.uv).r;
    let texel = textureSample(t_color_atlas, s_atlas, in.uv);

    if (in.format_kind == 0u) {
        let darkened = apply_stem_darkening(raw_cov, in.color.rgb);
        let a = darkened * in.color.a * clip_cov;
        out_color = vec4<f32>(in.color.rgb * a, a);
    } else {
        let a = texel.a * in.color.a * clip_cov;
        out_color = vec4<f32>(texel.rgb * in.color.rgb * a, a);
    }

    if (out_color.a <= 1e-4) {
        discard;
    }
    return out_color;
}
