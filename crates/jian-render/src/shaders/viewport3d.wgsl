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
@group(1) @binding(2) var detail_map: texture_2d<f32>;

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
    @location(4) occlusion: f32,
    @location(5) finish: vec4<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>,
           @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
           @location(3) z: vec4<f32>, @location(4) t: vec4<f32>,
           @location(5) color: vec4<f32>, @location(6) uv: vec2<f32>, @location(7) normal: vec3<f32>,
           @location(8) occlusion: f32, @location(9) finish: vec4<f32>) -> Fragment {
    let world = mat4x4<f32>(x, y, z, t) * vec4<f32>(position, 1.0);
    // Cofactor matrix handles nonuniform scale without inverting singular transforms.
    let cofactor = mat3x3<f32>(cross(y.xyz,z.xyz),cross(z.xyz,x.xyz),cross(x.xyz,y.xyz));
    return Fragment(camera.view_projection * world, world.xyz, color, uv, cofactor * normal, occlusion, finish);
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let px = dpdx(in.world);
    let py = dpdy(in.world);
    let tx = dpdx(in.uv);
    let ty = dpdy(in.uv);
    let bump = textureSample(detail_map, tex_sampler, in.uv).xyz*2.0-1.0;
    let face = cross(px,py);
    let n = normalize(select(face, in.normal, dot(in.normal,in.normal)>1e-16));
    // A negative instance value encodes an unlit texture and its cutoff.
    let unlit = in.color.a < 0.0;
    let cutoff = select(in.color.a, -1.0-in.color.a, unlit);
    if (texel.a < cutoff) { discard; }
    if (unlit) {return vec4<f32>(in.color.rgb * texel.rgb,1.0);}
    var normal = select(-n, n, dot(n, camera.eye.xyz - in.world) >= 0.0);
    let determinant = tx.x*ty.y-tx.y*ty.x;
    let raw_t = (px*ty.y-py*tx.y)*sign(determinant);
    let raw_b = (py*tx.x-px*ty.x)*sign(determinant);
    let tangent = raw_t-normal*dot(raw_t,normal);
    if (in.finish.w > 0.0 && dot(tangent,tangent)>1e-18) {
        let t = normalize(tangent);
        let b = cross(normal,t)*sign(dot(cross(normal,t),raw_b));
        // Suppress shimmer as the texel footprint gets smaller than a pixel.
        let footprint = max(length(tx),length(ty))*f32(textureDimensions(detail_map).x);
        let strength = in.finish.w/(1.0+0.12*footprint);
        normal = normalize(normal*max(bump.z,0.15)+(t*bump.x+b*bump.y)*strength);
    }
    let diffuse = max(0.0, dot(normal, camera.light.xyz));
    var light = vec3<f32>(mix(diffuse, 1.0, camera.light.w));
    var sunlight = 1.0;
    if (camera.eye.w > 0.0) {
        let lit = visibility(in.world,diffuse);
        sunlight = lit;
        let fill = vec3<f32>(0.87,0.91,1.0) * camera.light.w;
        light = mix(fill,light,lit);
        let view = normalize(camera.eye.xyz - in.world);
        let edge = pow(1.0-clamp(dot(view,normal),0.0,1.0),3.0);
        light += vec3<f32>(0.13,0.13,0.17) * edge * max(normal.y,0.0);
    }
    var rgb = in.color.rgb * texel.rgb * light * in.occlusion;
    // Opt-in metallic/roughness lighting. The original flat material path
    // stays unchanged for clients that do not provide a surface finish.
    if (in.finish.x >= 0.0) {
        let m = in.finish.x;
        let rough = clamp(in.finish.y,0.12,1.0);
        let V = normalize(camera.eye.xyz-in.world);
        let L = camera.light.xyz;
        let H = normalize(V+L);
        let nv = max(dot(normal,V),0.001);
        let nh = max(dot(normal,H),0.0);
        let hv = max(dot(H,V),0.0);
        let base = pow(max(in.color.rgb*texel.rgb,vec3<f32>(0.0)),vec3<f32>(2.2));
        let f0 = mix(vec3<f32>(0.04),base,m);
        let f = f0+(1.0-f0)*pow(1.0-hv,5.0);
        let a2 = rough*rough*rough*rough;
        let denom = nh*nh*(a2-1.0)+1.0;
        let D = a2/(3.14159*denom*denom);
        let k = (rough+1.0)*(rough+1.0)*0.125;
        let spec = D*f*0.25/max((nv*(1.0-k)+k)*(diffuse*(1.0-k)+k),0.0001);
        let refl = reflect(-V,normal);
        let skylight = smoothstep(-0.48,0.72,refl.y);
        let sky = mix(vec3<f32>(0.20,0.16,0.16),vec3<f32>(1.36,1.54,1.87),skylight);
        let strip = exp(-pow(abs(refl.y-0.36)/(0.065+rough*0.22),2.0));
        let rim = pow(1.0-nv,4.0);
        let env = (sky+vec3<f32>(2.65*strip*(1.0-rough)))*(f0+(1.0-f0)*rim)*(1.0-rough*0.72);
        let indirect = mix(vec3<f32>(0.36,0.32,0.34),vec3<f32>(0.97,1.03,1.18),normal.y*0.5+0.5)*camera.light.w;
        let key = vec3<f32>(1.0,0.91,0.80)*diffuse*sunlight;
        let lit = base*(1.0-m)*(indirect+key*0.84)+key*spec*2.4+env;
        let energy = lit*pow(in.occlusion,1.8)+base*in.finish.z*2.6;
        let film = energy/(1.0+max(energy-0.70,vec3<f32>(0.0))*0.74);
        rgb = pow(max(film,vec3<f32>(0.0)),vec3<f32>(1.0/2.2));
    }
    if (camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,in.world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, 1.0);
}
