struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>, // direction toward the light, ambient
    eye: vec4<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>,
           @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
           @location(3) z: vec4<f32>, @location(4) t: vec4<f32>,
           @location(5) color: vec4<f32>) -> Fragment {
    let world = mat4x4<f32>(x, y, z, t) * vec4<f32>(position, 1.0);
    return Fragment(camera.view_projection * world, world.xyz, color.rgb);
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let n = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let normal = select(-n, n, dot(n, camera.eye.xyz - in.world) >= 0.0);
    let diffuse = max(0.0, dot(normal, camera.light.xyz));
    return vec4<f32>(in.color * mix(diffuse, 1.0, camera.light.w), 1.0);
}
