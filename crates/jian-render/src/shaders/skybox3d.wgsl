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

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let near_h = camera.inv_vp * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_h = camera.inv_vp * vec4<f32>(in.ndc, 1.0, 1.0);
    let near_p = near_h.xyz / max(abs(near_h.w), 1e-6) * sign(near_h.w);
    let far_p = far_h.xyz / max(abs(far_h.w), 1e-6) * sign(far_h.w);
    let dir = normalize(far_p - near_p);

    let y = clamp(dir.y, -1.0, 1.0);
    let upper = mix(camera.sky_horizon.rgb, camera.sky_top.rgb, pow(max(y, 0.0), 0.58));
    let lower = mix(camera.sky_horizon.rgb, camera.sky_ground.rgb, pow(max(-y, 0.0), 0.45));
    var col = select(lower, upper, y >= 0.0);

    let sun_dir = camera.light.xyz;
    if (dot(sun_dir, sun_dir) > 0.01 && camera.sky_top.w > 0.0) {
        let s = max(dot(dir, normalize(sun_dir)), 0.0);
        let radius = max(camera.sky_top.w, 0.0005);
        let disc = smoothstep(1.0 - radius, 1.0 - radius * 0.25, s);
        let halo = pow(s, 24.0) * 0.35 + pow(s, 180.0) * 0.75;
        col += camera.sky_sun.rgb * (disc * 2.2 + halo);
    }

    if (camera.env_cfg.z > 0.5) {
        col = aces_filmic(col * max(camera.env_cfg.y, 0.01));
    } else {
        col = col / (1.0 + max(col - 0.85, vec3<f32>(0.0)) * 0.65);
    }
    let rgb = pow(max(col, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(rgb, 1.0);
}
