// Fullscreen procedural skybox pass drawn at z = 0.99999 with LessEqual depth
// after opaque geometry so Early-Z skips occluded screen pixels.

struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>,
    eye: vec4<f32>,
    sun: mat4x4<f32>,
    fog: vec4<f32>,
    fog_end: vec4<f32>,
    env_cfg: vec4<f32>,
    sky_top: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_ground: vec4<f32>,
    sky_sun: vec4<f32>,
    inv_vp: mat4x4<f32>,
    lights_pos: array<vec4<f32>, 8>,
    lights_col: array<vec4<f32>, 8>,
    lights_dir: array<vec4<f32>, 8>,
    lights_ext: array<vec4<f32>, 8>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    return SkyOut(vec4<f32>(x, y, 0.99999, 1.0), vec2<f32>(x, y));
}

fn gt_curve(x: f32) -> f32 {
    let P = 1.0;
    let a = 1.0;
    let m = 0.22;
    let l = 0.4;
    let c = 1.33;
    let l0 = ((P - m) * l) / a;
    let S0 = m + l0;
    let S1 = m + a * l0;
    let C2 = (a * P) / (P - S1);
    let CP = -C2 / P;
    let vx = max(x, 0.0);
    let w0 = 1.0 - smoothstep(0.0, m, vx);
    let w2 = step(m + l0, vx);
    let w1 = 1.0 - w0 - w2;
    let T = m * pow(vx / m, c);
    let L = m + a * (vx - m);
    let S = P - (P - S1) * exp(CP * (vx - S0));
    return clamp(T * w0 + L * w1 + S * w2, 0.0, 1.0);
}

fn gt_tonemap(x: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(gt_curve(x.r), gt_curve(x.g), gt_curve(x.b));
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn noise2d(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var acc = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 4; i += 1) {
        acc += noise2d(p) * amp;
        p = rot * p * 2.06 + vec2<f32>(17.3, 9.2);
        amp *= 0.48;
    }
    return acc;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let near_h = camera.inv_vp * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_h = camera.inv_vp * vec4<f32>(in.ndc, 1.0, 1.0);
    let near_p = near_h.xyz / max(abs(near_h.w), 1e-6) * sign(near_h.w);
    let far_p = far_h.xyz / max(abs(far_h.w), 1e-6) * sign(far_h.w);
    let dir = normalize(far_p - near_p);

    let y = clamp(dir.y, -1.0, 1.0);
    let time = camera.sky_ground.w;
    let upper = mix(camera.sky_horizon.rgb, camera.sky_top.rgb, pow(max(y, 0.0), 0.56));
    let lower = mix(camera.sky_horizon.rgb, camera.sky_ground.rgb, pow(max(-y, 0.0), 0.42));
    var col = select(lower, upper, y >= 0.0);

    // Subtle atmospheric horizon band so distant mountains dissolve smoothly into sky.
    let horiz_glow = exp(-abs(y) * 9.5);
    col = mix(col, camera.sky_horizon.rgb * 1.06, horiz_glow * 0.28);

    let sky_luma = dot(camera.sky_top.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let night = 1.0 - smoothstep(0.035, 0.20, sky_luma);
    let has_sun = dot(camera.light.xyz, camera.light.xyz) > 0.01;
    let sun_dir = select(vec3<f32>(0.0, 1.0, 0.0), normalize(camera.light.xyz), has_sun);
    let s = max(dot(dir, sun_dir), 0.0);

    // Starry night sky, Milky Way ribbon, and luminous moon.
    if (night > 0.01 && y > 0.01) {
        let dome_fade = smoothstep(0.01, 0.22, y) * night;
        // Diagonal Milky Way dust & nebula band.
        let mw_axis = normalize(vec3<f32>(0.52, 0.48, -0.70));
        let mw_dist = abs(dot(dir, mw_axis));
        let mw_band = exp(-mw_dist * mw_dist * 16.0);
        let mw_uv = dir.xz / (y + 0.35) * 2.2;
        let mw_n = fbm4(mw_uv + vec2<f32>(1.4, -0.8));
        let mw_core = mw_band * smoothstep(0.32, 0.85, mw_n) * dome_fade;
        col += vec3<f32>(0.14, 0.24, 0.44) * mw_core * 0.65;
        col += vec3<f32>(0.30, 0.36, 0.62) * pow(mw_core, 2.0) * 0.45;

        // Two-tier crisp starfield projected onto sky dome cells.
        let sky_p = dir.xz / (y + 0.42);
        let cell1 = floor(sky_p * 78.0);
        let f1 = fract(sky_p * 78.0) - 0.5;
        let r1 = hash21(cell1);
        let jitter1 = vec2<f32>(hash21(cell1 + 13.7), hash21(cell1 + 41.3)) - 0.5;
        let d1 = length(f1 - jitter1 * 0.62);
        if (r1 > 0.945) {
            let tw = 0.72 + 0.28 * sin(time * (1.8 + r1 * 3.0) + r1 * 62.8);
            let mag = smoothstep(0.18, 0.01, d1) * tw * (0.7 + (r1 - 0.945) * 18.0);
            let tint = mix(vec3<f32>(0.76, 0.88, 1.0), vec3<f32>(1.0, 0.92, 0.76), fract(r1 * 73.1));
            col += tint * mag * dome_fade * 1.45;
        }
        let cell2 = floor(sky_p * 165.0 + vec2<f32>(19.0, 7.0));
        let f2 = fract(sky_p * 165.0 + vec2<f32>(19.0, 7.0)) - 0.5;
        let r2 = hash21(cell2);
        let d2 = length(f2);
        if (r2 > 0.955) {
            let mag2 = smoothstep(0.22, 0.02, d2) * (0.4 + mw_band * 0.85);
            col += vec3<f32>(0.82, 0.90, 1.0) * mag2 * dome_fade * 0.75;
        }
    }

    // Solar or lunar disc + multi-tier atmospheric Mie halo.
    if (has_sun && camera.sky_top.w > 0.0) {
        let radius = max(camera.sky_top.w, 0.0005);
        let disc = smoothstep(1.0 - radius, 1.0 - radius * 0.22, s);
        let day_halo = pow(s, 8.0) * 0.14 + pow(s, 48.0) * 0.34 + pow(s, 280.0) * 0.85;
        let moon_halo = pow(s, 14.0) * 0.16 + pow(s, 96.0) * 0.42;
        let day_col = camera.sky_sun.rgb * (disc * 2.4 + day_halo);
        let moon_tint = mix(camera.sky_sun.rgb, vec3<f32>(0.80, 0.90, 1.0), 0.55);
        let moon_col = moon_tint * (disc * 1.85 + moon_halo * 0.72);
        col += mix(day_col, moon_col, night);
    }

    // Two-layer painted anime clouds with sunlit crests and cool sky-tinted undersides.
    if (y > 0.015) {
        let cloud_fade = smoothstep(0.015, 0.20, y) * smoothstep(0.99, 0.52, y);
        let dome_uv = dir.xz / (y + 0.19);

        // Layer 1: crisp painted anime cumulus puffs with sunlit ivory crests & cool sky-blue bellies.
        let drift1 = vec2<f32>(time * 0.010, -time * 0.0045);
        let uv1 = dome_uv * 0.48 + drift1;
        let warp = vec2<f32>(fbm4(uv1 * 0.78 + vec2<f32>(4.1, 1.7)), fbm4(uv1 * 0.78 + vec2<f32>(-2.8, 6.3)));
        let d1 = fbm4(uv1 + (warp - 0.5) * 0.58);
        let cumulus = smoothstep(0.50, 0.65, d1);

        // Sample toward sun direction for sculptural painted cloud shading.
        let sun_step = sun_dir.xz * 0.14;
        let d1_lit = fbm4(uv1 + (warp - 0.5) * 0.58 + sun_step);
        let crest = clamp(0.56 + (d1 - d1_lit) * 3.8 + y * 0.24, 0.0, 1.0);
        let silver = pow(s, 7.0) * (1.0 - cumulus * 0.45);

        let cloud_lit_day = mix(vec3<f32>(1.08, 1.06, 1.02), camera.sky_sun.rgb * 1.28, 0.42);
        let cloud_shd_day = mix(camera.sky_horizon.rgb * 0.72, camera.sky_top.rgb * 0.74, 0.52) * vec3<f32>(0.86, 0.92, 1.12);
        let cloud_lit_night = mix(camera.sky_horizon.rgb, camera.sky_sun.rgb, 0.45) * 0.85;
        let cloud_shd_night = camera.sky_top.rgb * 0.72;
        let c_lit = mix(cloud_lit_day, cloud_lit_night, night);
        let c_shd = mix(cloud_shd_day, cloud_shd_night, night);
        let cumulus_col = mix(c_shd, c_lit, smoothstep(0.22, 0.78, crest)) + camera.sky_sun.rgb * silver * (0.44 * (1.0 - night * 0.65));

        // Layer 2: wispy high-altitude cirrus streaks.
        let drift2 = vec2<f32>(-time * 0.007, time * 0.005);
        let uv2 = vec2<f32>(dome_uv.x * 0.95, dome_uv.y * 0.34) + drift2;
        let cirrus = smoothstep(0.58, 0.84, fbm4(uv2 + vec2<f32>(11.2, -5.4))) * 0.34;
        let cirrus_col = mix(c_lit * 0.92, camera.sky_horizon.rgb * 1.1, 0.35);

        let cirrus_a = cirrus * cloud_fade * (1.0 - night * 0.45);
        let cumulus_a = cumulus * cloud_fade * (0.86 - night * 0.44);
        col = mix(col, cirrus_col, cirrus_a);
        col = mix(col, cumulus_col, cumulus_a);
    }

    if (camera.env_cfg.z > 0.5) {
        let e = col * max(camera.env_cfg.y, 0.01);
        col = gt_tonemap(e);
    } else {
        col = col / (1.0 + max(col - 0.85, vec3<f32>(0.0)) * 0.65);
    }
    let rgb = pow(max(col, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(rgb, 1.0);
}
