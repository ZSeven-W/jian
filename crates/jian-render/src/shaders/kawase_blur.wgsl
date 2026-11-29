// Tier-2 Dual-Kawase blur shader (downsample 5-tap + upsample 8-tap) for
// large-radius Blur layers and BackdropBlur. Pure fragment shader (zero compute).

struct KawaseUniform {
    texel_offset: vec2<f32>, // offset * (1 / src_bucket_size)
    uv_max: vec2<f32>,       // clamp upper UV to avoid bleeding past logical region
    uv_scale: vec2<f32>,     // logical_src / bucket_src
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_kawase: KawaseUniform;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var s_linear: sampler;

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

fn sample_clamped(uv: vec2<f32>) -> vec4<f32> {
    let clamped = clamp(uv, vec2<f32>(0.0), u_kawase.uv_max);
    return textureSample(t_src, s_linear, clamped);
}

@fragment
fn fs_down(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv * u_kawase.uv_scale;
    let d = u_kawase.texel_offset;
    var sum = sample_clamped(uv) * 4.0;
    sum = sum + sample_clamped(uv + vec2<f32>(-d.x, -d.y));
    sum = sum + sample_clamped(uv + vec2<f32>( d.x, -d.y));
    sum = sum + sample_clamped(uv + vec2<f32>(-d.x,  d.y));
    sum = sum + sample_clamped(uv + vec2<f32>( d.x,  d.y));
    return sum * 0.125;
}

@fragment
fn fs_up(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv * u_kawase.uv_scale;
    let d = u_kawase.texel_offset;
    var sum = vec4<f32>(0.0);
    sum = sum + sample_clamped(uv + vec2<f32>(-d.x * 2.0, 0.0));
    sum = sum + sample_clamped(uv + vec2<f32>(-d.x,  d.y)) * 2.0;
    sum = sum + sample_clamped(uv + vec2<f32>(0.0,   d.y * 2.0));
    sum = sum + sample_clamped(uv + vec2<f32>( d.x,  d.y)) * 2.0;
    sum = sum + sample_clamped(uv + vec2<f32>( d.x * 2.0, 0.0));
    sum = sum + sample_clamped(uv + vec2<f32>( d.x, -d.y)) * 2.0;
    sum = sum + sample_clamped(uv + vec2<f32>(0.0,  -d.y * 2.0));
    sum = sum + sample_clamped(uv + vec2<f32>(-d.x, -d.y)) * 2.0;
    return sum / 12.0;
}
