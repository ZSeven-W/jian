// Shared full-feature 3D vertex stage (rigid & skinned) for viewport3d, clay3d, and optics3d.

struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>, // direction toward the light, ambient
    eye: vec4<f32>,
    sun: mat4x4<f32>,
    fog: vec4<f32>,
    fog_end: vec4<f32>, // end distance, softbox, normal bias in world units, orthographic
    env_cfg: vec4<f32>, // x=light_count, y=exposure, z=tonemap(0=legacy,1=aces), w=ibl_intensity
    sky_top: vec4<f32>, // rgb=zenith, w=sun_size
    sky_horizon: vec4<f32>, // rgb=horizon, w=sky_enabled
    sky_ground: vec4<f32>, // rgb=ground, w=time
    sky_sun: vec4<f32>, // rgb=sun_color, w=0
    inv_vp: mat4x4<f32>,
    lights_pos: array<vec4<f32>, 8>, // xyz=position, w=radius
    lights_col: array<vec4<f32>, 8>, // rgb=color, w=intensity
    lights_dir: array<vec4<f32>, 8>, // xyz=spot_dir, w=outer_cos (<= -1.5 => point)
    lights_ext: array<vec4<f32>, 8>, // x=inner_cos
}
@group(0) @binding(0) var<uniform> camera: Camera;

// Rigid meshes keep their original vertex layout. Animated draws bind a
// palette in the vertex stage only (256 matrices fit a 16 KiB uniform block).
@group(0) @binding(3) var<uniform> palette: array<mat4x4<f32>, 256>;

fn affine(x: vec4<f32>, y: vec4<f32>, z: vec4<f32>) -> mat4x4<f32> {
    return mat4x4<f32>(vec4<f32>(x.xyz,0.), vec4<f32>(y.xyz,0.),
                       vec4<f32>(z.xyz,0.), vec4<f32>(x.w,y.w,z.w,1.));
}

struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_occ: vec4<f32>, // world.xyz, occlusion
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>, // vertex color, strand coat
    @location(4) radiance: vec4<f32>, // display RGB, capture weight
    @location(5) @interpolate(flat, either) inst: u32,
}

struct Skin {
    @location(14) joints: vec4<u32>,
    @location(15) weights: vec4<f32>,
}

fn skin_matrix(s: Skin) -> mat4x4<f32> {
    return palette[s.joints.x] * s.weights.x + palette[s.joints.y] * s.weights.y
         + palette[s.joints.z] * s.weights.z + palette[s.joints.w] * s.weights.w;
}

fn transformed_normal(b: mat3x3<f32>, n: vec3<f32>) -> vec3<f32> {
    let cof = mat3x3<f32>(cross(b[1], b[2]), cross(b[2], b[0]), cross(b[0], b[1]));
    // An inverse transpose preserves the sign even when the joint is mirrored.
    return (cof * n) * select(1.0, -1.0, dot(b[0], cof[0]) < 0.0);
}

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) x: vec4<f32>,
    @location(2) y: vec4<f32>,
    @location(3) z: vec4<f32>,
    @location(4) params: vec2<f32>, // capture fraction, weight
    @location(5) inst_id: u32,
    @location(6) uv: vec2<f32>,
    @location(7) normal_occlusion: vec4<f32>,
    @location(8) radiance: vec4<f32>,
    @location(10) next_view: vec4<f32>,
    @location(13) tint: vec4<f32>,
}

// Blend in display space, before rasterization. Quantize to the same
// RGBA8 precision as a precomputed single-view map.
fn capture(v: Vertex) -> vec4<f32> {
    if (v.params.x < -1.5) { return vec4<f32>(0.); }
    if (v.params.x < 0.) { return v.radiance; }
    let a = v.radiance;
    let b = v.next_view;
    let wa = (1. - v.params.x) * (0.24 + 0.76 * a.a);
    let wb = v.params.x * (0.24 + 0.76 * b.a);
    let rgb = (wa * a.rgb + wb * b.rgb) / (wa + wb);
    return vec4<f32>(floor(rgb * 255. + 0.5) / 255., v.params.y);
}

fn project(v: Vertex, position: vec3<f32>, normal: vec3<f32>) -> Fragment {
    let world = affine(v.x, v.y, v.z) * vec4<f32>(position, 1.);
    let n = transformed_normal(mat3x3<f32>(v.x.xyz, v.y.xyz, v.z.xyz), normal);
    return Fragment(camera.view_projection * world, vec4<f32>(world.xyz, v.normal_occlusion.w),
                    n, v.uv, v.tint, capture(v), v.inst_id);
}

@vertex
fn vs_main(v: Vertex) -> Fragment {
    return project(v, v.position, v.normal_occlusion.xyz);
}

@vertex
fn vs_skin(v: Vertex, s: Skin) -> Fragment {
    let transform = skin_matrix(s);
    let p = transform * vec4<f32>(v.position, 1.);
    let n = transformed_normal(mat3x3<f32>(transform[0].xyz,transform[1].xyz,transform[2].xyz),v.normal_occlusion.xyz);
    let len = dot(n,n);
    return project(v, p.xyz, select(v.normal_occlusion.xyz, n * inverseSqrt(max(len,1e-20)), len>1e-20));
}
