// Dedicated shadow depth-only vertex shader (rigid & skinned).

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
@group(0) @binding(3) var<uniform> palette: array<mat4x4<f32>, 256>;

fn affine(x: vec4<f32>, y: vec4<f32>, z: vec4<f32>) -> mat4x4<f32> {
    return mat4x4<f32>(vec4<f32>(x.xyz,0.), vec4<f32>(y.xyz,0.),
                       vec4<f32>(z.xyz,0.), vec4<f32>(x.w,y.w,z.w,1.));
}

struct Skin {
    @location(14) joints: vec4<u32>,
    @location(15) weights: vec4<f32>,
}

fn skin_matrix(s: Skin) -> mat4x4<f32> {
    return palette[s.joints.x] * s.weights.x + palette[s.joints.y] * s.weights.y
         + palette[s.joints.z] * s.weights.z + palette[s.joints.w] * s.weights.w;
}

@vertex
fn vs_shadow(@location(0) p: vec3<f32>,
             @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
             @location(3) z: vec4<f32>) -> @builtin(position) vec4<f32> {
    return camera.sun * affine(x,y,z) * vec4<f32>(p, 1.0);
}

@vertex
fn vs_shadow_skin(@location(0) p: vec3<f32>, @location(1) x: vec4<f32>,
                  @location(2) y: vec4<f32>, @location(3) z: vec4<f32>,
                  s: Skin) -> @builtin(position) vec4<f32> {
    let pos = skin_matrix(s) * vec4<f32>(p, 1.);
    return camera.sun * affine(x,y,z) * vec4<f32>(pos.xyz, 1.);
}
