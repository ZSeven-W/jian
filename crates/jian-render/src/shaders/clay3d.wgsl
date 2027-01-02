// Fragment-only inspection pass. The regular vertex stage and depth pass
// remain in viewport3d.wgsl, including skinning, camera and material bindings.
override alpha_test: bool = true;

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

@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var tex_sampler: sampler;
@group(1) @binding(2) var detail_map: texture_2d<f32>;

@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var inst_data: texture_2d<f32>;

fn load_inst(id: u32, slot: i32) -> vec4<f32> {
    let row = i32(id >> 8u);
    let col = i32((id & 255u) << 2u) + slot;
    return textureLoad(inst_data, vec2<i32>(col, row), 0);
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

// Low-amplitude plaster finish for softbox clay only. Sample a
// volume at two scales and fade each octave before the Nyquist limit.
fn clay_random(q: vec3<f32>) -> f32 {
    let a = fract(q * vec3<f32>(0.1031,0.1030,0.0973));
    let b = a + dot(a, a.yzx + 33.33);
    return fract((b.x + b.y) * b.z);
}
fn clay_height(q: vec3<f32>) -> f32 {
    let cell = floor(q);
    let t = fract(q);
    let u = t * t * (3.0 - 2.0 * t);
    let a = vec3<f32>(1.0,0.0,0.0);
    let b = vec3<f32>(0.0,1.0,0.0);
    let c = vec3<f32>(0.0,0.0,1.0);
    let x = mix(clay_random(cell), clay_random(cell+a),u.x);
    let y = mix(clay_random(cell+b), clay_random(cell+a+b),u.x);
    let z = mix(clay_random(cell+c), clay_random(cell+a+c),u.x);
    let w = mix(clay_random(cell+b+c), clay_random(cell+a+b+c),u.x);
    return mix(mix(x,y,u.y),mix(z,w,u.y),u.z) - 0.5;
}


// A wide studio key needs a penumbra on both sides of the blocker edge.
// Estimate its distance over a disk instead of changing filter radius
// discontinuously at the first unblocked texel. Use the local receiver
// plane so that a wide filter does not shadow a tilted flat surface.
fn clay_visibility(p: vec3<f32>, normal: vec3<f32>) -> f32 {
    let sun = camera.sun;
    let clip = (sun * vec4<f32>(p, 1.0)).xyz;
    let uv = clip.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
    let border = min(uv, 1.0-uv);
    if (clip.z <= 0.0 || clip.z >= 1.0 || min(border.x, border.y) <= 0.0) {
        return 1.0;
    }
    let size = vec2<f32>(textureDimensions(shadow_tex));
    let Ns = (sun * vec4<f32>(normal, 0.0)).xyz;
    let n = normalize(Ns * vec3<f32>(1.0, -1.0, -4.0));
    let slope = 0.5*n.xy/max(n.z, 0.26);
    let bias = (0.76+0.88*length(slope))/size.x;
    let z = clip.z - bias;
    var a = vec2<f32>(0.97437, 0.22495);
    var sum = 0.0;
    var w = 0.0;
    // Uniformly distributed taps, fixed in light space to avoid grain crawl.
    for (var i=0; i<16; i+=1) {
        let step = (1.25+f32(i)*2.12) * a / size;
        let xy = clamp(vec2<i32>((uv+step)*size),vec2<i32>(0),vec2<i32>(size)-1);
        let sample_pos = (vec2<f32>(xy)+0.5)/size;
        let dist = z+dot(sample_pos-uv,slope)-textureLoad(shadow_tex,xy,0);
        let weight = smoothstep(0.,0.006,dist);
        sum += weight * max(0.,dist);
        w += weight;
        a = vec2<f32>(-0.73737*a.x-0.67549*a.y,0.67549*a.x-0.73737*a.y);
    }
    let radius = clamp(2.0*size.x*sum*0.34/max(w,1.6),2.1,48.0);
    var disk = 0.0;
    a = vec2<f32>(1.0,0.0);
    for (var i=0; i<32; i+=1) {
        let step = a * sqrt((f32(i)+0.5)/32.0) * radius / size;
        disk += textureSampleCompareLevel(shadow_tex,shadow_sampler,uv+step,z+dot(slope,step));
        a = vec2<f32>(-0.73737*a.x-0.67549*a.y,0.67549*a.x-0.73737*a.y);
    }
    let coverage = smoothstep(0.0,0.045,min(border.x,border.y));
    return mix(1.0,disk/32.0,coverage*smoothstep(-0.08,0.32,n.z));
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    let world = in.world_occ.xyz;
    let occlusion = in.world_occ.w;
    let color = load_inst(in.inst, 0);
    let inst_meta = load_inst(in.inst, 3);
    let opacity = inst_meta.w - 2.0 * floor(inst_meta.w * 0.5);
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let px = dpdx(world);
    let py = dpdy(world);
    let face = cross(px,py);
    let n = normalize(select(face, in.normal, dot(in.normal,in.normal)>1e-16));
    // A negative instance value encodes an unlit texture and its cutoff.
    let unlit = color.a < 0.0;
    let cutoff = select(color.a, -1.0-color.a, unlit);
    // Preserve the area covered by subpixel threads as the camera moves.
    // A solid cutout still tests its original, full-resolution silhouette.
    var alpha = opacity;
    if (alpha_test && cutoff > 0.0) {
        if (opacity < 1.0) {
            alpha *= texel.a;
        } else if (textureSampleLevel(albedo, tex_sampler, in.uv, 0.0).a < cutoff) {
            discard;
        }
    }
    // Orthographic view rays are parallel. Recover the view axis from the
    // depth row so a moving part does not drag the studio highlights.
    let vp = camera.view_projection;
    let parallel = camera.fog_end.w > 0.5;
    let toward = normalize(select(camera.eye.xyz - world,
        -vec3<f32>(vp[0].z,vp[1].z,vp[2].z), parallel));
    // The same neutral material on every visible part. Do not sample
    // painted normals, fibre shine, view gains or the albedo for lighting.
    // Keep fragment coverage and orient the actual geometry towards the eye.
    // A smooth normal may cross the eye tangent before its triangle
    // does. Orient the entire side by the geometric face, then lift
    // only the backwards part of the interpolant to the horizon.
    var geom = toward;
    if (dot(face,face) > 1e-20) {
        geom = normalize(select(-face,face,dot(face,toward)>=0.0));
    }
    let ns = select(-n,n,dot(n,geom)>=0.0);
    let f0 = dot(ns,toward);
    let horizon = (1.0-smoothstep(-0.26,0.12,f0))*max(0.0,0.067-f0);
    let surf = normalize(ns+toward*horizon);
    let f = dot(surf,toward);
    let key = camera.light.xyz;
    let nl = dot(surf, key);
    var vis = 1.0;
    if (camera.eye.w > 0.) {
        vis = mix(0.585, 1.0, clay_visibility(world, surf));
    }
    // Integrate a broad overhead emitter. A continuous diffuse ramp
    // avoids a contour at the terminator. Use a small cool grazing fill
    // without returning a mirror-like border on recessed surfaces.
    let up = clamp(surf.y, -1., 1.);
    let nv = clamp(abs(f), 0., 1.);
    let wrap = smoothstep(-0.71, 1.18, nl);
    let sky = 0.82 + 0.16 * up + 0.083 * nv;
    let fill = camera.light.w * sky;
    let h = normalize(key + toward);
    let highlight = clamp(dot(h, surf), 0.0, 1.0);
    let satin = 0.068 * pow(highlight, 21.) + 0.033 * pow(highlight, 8.);
    let fringe = 0.034 * (1.0 - nv) * (1.0 - nv) * (0.88 + 0.26 * up);
    let incident = 0.040 + fill * 0.598 + (0.743 * wrap + satin) * vis + fringe;
    let soft = incident * pow(clamp(occlusion, 0.0, 1.0), 1.71);
    var value = pow(max(soft, 0.0), 1.0 / 2.2);
    if (camera.fog_end.y > 0.5) {
        let foot = max(length(px),length(py));
        let grain = clay_height(world * 13.9) * (1.0-smoothstep(0.028,0.086,foot))
            + 0.77*clay_height(world * 29.1) * (1.0-smoothstep(0.012,0.042,foot));
        let falloff = 0.978 + 0.046 * up;
        value = value*falloff + (0.012 + 0.041*value) * grain;
    }
    return vec4<f32>(vec3<f32>(0.696, 0.683, 0.671) * value, alpha);
}
