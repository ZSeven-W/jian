struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>, // direction toward the light, ambient
    eye: vec4<f32>,
    sun: mat4x4<f32>,
    fog: vec4<f32>,
    fog_end: vec4<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var tex_sampler: sampler;

@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

@vertex
fn vs_shadow(@location(0) p: vec3<f32>,
             @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
             @location(3) z: vec4<f32>, @location(4) t: vec4<f32>) -> @builtin(position) vec4<f32> {
    return camera.sun * mat4x4<f32>(x,y,z,t) * vec4<f32>(p, 1.0);
}

fn visibility(p: vec3<f32>, diffuse: f32) -> f32 {
    let clip = camera.sun * vec4<f32>(p,1.0);
    let uv = clip.xy * vec2<f32>(0.5,-0.5) + vec2<f32>(0.5);
    if (clip.z <= 0.0 || clip.z >= 1.0 || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    let z = clip.z - max(0.00028, (1.0-diffuse)*0.00115);
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_tex));
    var lit = 0.0;
    for (var y = -1; y<=1; y++) {
        for (var x = -1; x<=1; x++) {
            let d = vec2<f32>(f32(x),f32(y)) * texel;
            lit += textureSampleCompareLevel(shadow_tex,shadow_sampler,uv+d,z);
        }
    }
    return lit/9.0;
}

struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) normal: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>,
           @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
           @location(3) z: vec4<f32>, @location(4) t: vec4<f32>,
           @location(5) color: vec4<f32>, @location(6) uv: vec2<f32>, @location(7) normal: vec3<f32>) -> Fragment {
    let world = mat4x4<f32>(x, y, z, t) * vec4<f32>(position, 1.0);
    // Cofactor matrix handles nonuniform scale without inverting singular transforms.
    let cofactor = mat3x3<f32>(cross(y.xyz,z.xyz),cross(z.xyz,x.xyz),cross(x.xyz,y.xyz));
    return Fragment(camera.view_projection * world, world.xyz, color, uv, cofactor * normal);
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let face = cross(dpdx(in.world), dpdy(in.world));
    let n = normalize(select(face, in.normal, dot(in.normal,in.normal)>1e-16));
    // A negative instance value encodes an unlit texture and its cutoff.
    let unlit = in.color.a < 0.0;
    let cutoff = select(in.color.a, -1.0-in.color.a, unlit);
    if (texel.a < cutoff) { discard; }
    if (unlit) {return vec4<f32>(in.color.rgb * texel.rgb,1.0);}
    let normal = select(-n, n, dot(n, camera.eye.xyz - in.world) >= 0.0);
    let diffuse = max(0.0, dot(normal, camera.light.xyz));
    var light = vec3<f32>(mix(diffuse, 1.0, camera.light.w));
    if (camera.eye.w > 0.0) {
        let lit = visibility(in.world,diffuse);
        let fill = vec3<f32>(0.87,0.91,1.0) * camera.light.w;
        light = mix(fill,light,lit);
        let view = normalize(camera.eye.xyz - in.world);
        let edge = pow(1.0-clamp(dot(view,normal),0.0,1.0),3.0);
        light += vec3<f32>(0.13,0.13,0.17) * edge * max(normal.y,0.0);
    }
    var rgb = in.color.rgb * texel.rgb * light;
    if (camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,in.world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, 1.0);
}
