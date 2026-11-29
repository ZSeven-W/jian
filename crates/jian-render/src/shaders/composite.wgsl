// Tier-2 Composite shader: implements all 16 W3C ImageBlendModes plus
// DstIn Alpha mask (mode 16) and DstIn Luminance mask (mode 17) in Premultiplied sRGB space.

struct CompositeUniform {
    // uv_offset + uv_scale map [0..1] quad UVs into source & backdrop sub-rects
    src_uv_offset: vec2<f32>,
    src_uv_scale: vec2<f32>,
    dst_uv_offset: vec2<f32>,
    dst_uv_scale: vec2<f32>,
    opacity: f32,
    mode: u32, // 0..15 = BlendMode, 16 = DstInAlphaMask, 17 = DstInLuminanceMask
    _pad0: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> u_comp: CompositeUniform;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var t_dst: texture_2d<f32>;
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

fn lum(c: vec3<f32>) -> f32 {
    return 0.3 * c.r + 0.59 * c.g + 0.11 * c.b;
}

fn clip_color(c_in: vec3<f32>) -> vec3<f32> {
    var c = c_in;
    let l = lum(c);
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    if (n < 0.0) {
        c = vec3<f32>(l) + ((c - vec3<f32>(l)) * l) / max(l - n, 1e-5);
    }
    if (x > 1.0) {
        c = vec3<f32>(l) + ((c - vec3<f32>(l)) * (1.0 - l)) / max(x - l, 1e-5);
    }
    return c;
}

fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    let d = l - lum(c);
    return clip_color(c + vec3<f32>(d));
}

fn sat(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
}

fn set_sat(c_in: vec3<f32>, s: f32) -> vec3<f32> {
    let cmin = min(c_in.r, min(c_in.g, c_in.b));
    let cmax = max(c_in.r, max(c_in.g, c_in.b));
    let span = cmax - cmin;
    if (span <= 1e-5) {
        return vec3<f32>(0.0);
    }
    return (c_in - vec3<f32>(cmin)) * (s / span);
}

fn blend_channel_overlay(b: f32, s: f32) -> f32 {
    if (b <= 0.5) {
        return 2.0 * b * s;
    }
    return 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
}

fn blend_channel_soft_light(b: f32, s: f32) -> f32 {
    if (s <= 0.5) {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    var d: f32;
    if (b <= 0.25) {
        d = ((16.0 * b - 12.0) * b + 4.0) * b;
    } else {
        d = sqrt(max(b, 0.0));
    }
    return b + (2.0 * s - 1.0) * (d - b);
}

fn blend_channel_color_dodge(b: f32, s: f32) -> f32 {
    if (b <= 0.0) {
        return 0.0;
    }
    if (s >= 1.0) {
        return 1.0;
    }
    return min(1.0, b / max(1.0 - s, 1e-5));
}

fn blend_channel_color_burn(b: f32, s: f32) -> f32 {
    if (b >= 1.0) {
        return 1.0;
    }
    if (s <= 0.0) {
        return 0.0;
    }
    return 1.0 - min(1.0, (1.0 - b) / max(s, 1e-5));
}

fn eval_blend(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch (mode) {
        case 0u: { return s; } // Normal
        case 1u: { return min(b, s); } // Darken
        case 2u: { return b * s; } // Multiply
        case 3u: { return b + s - b * s; } // Screen
        case 4u: {
            return vec3<f32>(
                blend_channel_overlay(b.r, s.r),
                blend_channel_overlay(b.g, s.g),
                blend_channel_overlay(b.b, s.b)
            );
        }
        case 5u: { return max(b, s); } // Lighten
        case 6u: { return abs(b - s); } // Difference
        case 7u: { return set_lum(set_sat(s, sat(b)), lum(b)); } // Hue
        case 8u: { return set_lum(set_sat(b, sat(s)), lum(b)); } // Saturation
        case 9u: { return set_lum(s, lum(b)); } // Color
        case 10u: { return set_lum(b, lum(s)); } // Luminosity
        case 11u: {
            return vec3<f32>(
                blend_channel_soft_light(b.r, s.r),
                blend_channel_soft_light(b.g, s.g),
                blend_channel_soft_light(b.b, s.b)
            );
        }
        case 12u: {
            return vec3<f32>(
                blend_channel_color_dodge(b.r, s.r),
                blend_channel_color_dodge(b.g, s.g),
                blend_channel_color_dodge(b.b, s.b)
            );
        }
        case 13u: {
            return vec3<f32>(
                blend_channel_color_burn(b.r, s.r),
                blend_channel_color_burn(b.g, s.g),
                blend_channel_color_burn(b.b, s.b)
            );
        }
        case 14u: {
            // HardLight = Overlay(s, b)
            return vec3<f32>(
                blend_channel_overlay(s.r, b.r),
                blend_channel_overlay(s.g, b.g),
                blend_channel_overlay(s.b, b.b)
            );
        }
        case 15u: { return b + s - 2.0 * b * s; } // Exclusion
        default: { return s; }
    }
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let src_raw = textureSample(t_src, s_linear, u_comp.src_uv_offset + in.uv * u_comp.src_uv_scale) * u_comp.opacity;
    let dst_raw = textureSample(t_dst, s_linear, u_comp.dst_uv_offset + in.uv * u_comp.dst_uv_scale);

    // Mode 16: DstIn Alpha mask (t_src = mask, t_dst = content to mask)
    if (u_comp.mode == 16u) {
        return dst_raw * clamp(src_raw.a, 0.0, 1.0);
    }

    // Mode 17: DstIn Luminance mask (luminance * alpha modulates content)
    if (u_comp.mode == 17u) {
        let mask_rgb = select(vec3<f32>(0.0), src_raw.rgb / max(src_raw.a, 1e-5), src_raw.a > 1e-5);
        let luma = dot(clamp(mask_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
        let mask_val = clamp(luma * src_raw.a, 0.0, 1.0);
        return dst_raw * mask_val;
    }

    let sa = clamp(src_raw.a, 0.0, 1.0);
    let da = clamp(dst_raw.a, 0.0, 1.0);

    if (u_comp.mode == 0u) {
        return src_raw + dst_raw * (1.0 - sa);
    }

    let s_rgb = select(vec3<f32>(0.0), clamp(src_raw.rgb / max(sa, 1e-5), vec3<f32>(0.0), vec3<f32>(1.0)), sa > 1e-5);
    let d_rgb = select(vec3<f32>(0.0), clamp(dst_raw.rgb / max(da, 1e-5), vec3<f32>(0.0), vec3<f32>(1.0)), da > 1e-5);
    let blended = eval_blend(u_comp.mode, d_rgb, s_rgb);

    // W3C premultiplied Porter-Duff source-over with non-separable blend function B(Cb, Cs):
    // Co = (1 - da) * Cs_premul + (1 - sa) * Cb_premul + sa * da * B(Cb, Cs)
    let out_rgb = (1.0 - da) * src_raw.rgb + (1.0 - sa) * dst_raw.rgb + sa * da * blended;
    let out_a = sa + da * (1.0 - sa);
    return vec4<f32>(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(out_a, 0.0, 1.0));
}
