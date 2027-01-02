// Optional dielectric and fiber fragment stage. The vertex and shadow
// stages in viewport3d.wgsl are shared with the regular and matte passes.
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

fn visibility(p: vec3<f32>, diffuse: f32, geo: vec3<f32>, captured: bool) -> f32 {
    // Receiver displacement uses the geometric normal so fine normal-map
    // details cannot shift the silhouette. Remove its depth component.
    let l = camera.light.xyz;
    let offset = (geo-l*dot(geo,l)) * (camera.fog_end.z * (1.0-max(0.0,dot(-l,geo))));
    let clip = camera.sun * vec4<f32>(p+offset,1.0);
    let uv = clip.xy * vec2<f32>(0.5,-0.5) + vec2<f32>(0.5);
    if (clip.z <= 0.0 || clip.z >= 1.0 || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    let z = clip.z - max(0.00028, (1.0-diffuse)*0.00115);
    // Three adjacent linearly filtered comparisons produce weights
    // (1-f, 1, 1, f). Regroup in pairs, preserving the full 4x4 footprint.
    let size=vec2<f32>(textureDimensions(shadow_tex));
    let coord=uv*size-0.5;
    let frac=fract(coord);
    let anchor=floor(coord)+0.5;
    let wa=vec2<f32>(2.)-frac;
    let wb=vec2<f32>(1.)+frac;
    let a=(anchor-1.+1./wa)/size;
    let b=(anchor+1.+frac/wb)/size;
    let aa=textureSampleCompareLevel(shadow_tex,shadow_sampler,a,z);
    let ab=textureSampleCompareLevel(shadow_tex,shadow_sampler,vec2<f32>(a.x,b.y),z);
    let ba=textureSampleCompareLevel(shadow_tex,shadow_sampler,vec2<f32>(b.x,a.y),z);
    let bb=textureSampleCompareLevel(shadow_tex,shadow_sampler,b,z);
    let contact = ((aa*wa.x+ba*wb.x)*wa.y+(ab*wa.x+bb*wb.x)*wb.y)/9.;
    if (!captured) { return contact; }
    // A measured surface already includes broad studio illumination.
    // Keep a tight contact core and widen the penumbra as the blocker
    // moves away. The light has an orthographic depth span of four
    // radii for two radii in its image, hence the factor of two.
    let pixel = clamp(vec2<i32>(uv*size), vec2<i32>(0), vec2<i32>(size)-vec2<i32>(1));
    let blocker = textureLoad(shadow_tex, pixel, 0);
    let width = clamp(2.0*size.x*max(z-blocker, 0.0)*0.39, 2.4, 14.0);
    var disk = 0.0;
    // Deterministic symmetric pairs avoid temporal noise on thin folds.
    var dir = vec2<f32>(1.0, 0.0);
    for (var k=0; k<8; k+=1) {
        let ray = dir * sqrt((f32(k)+0.5)/8.0) * width / size;
        disk += textureSampleCompareLevel(shadow_tex, shadow_sampler, uv+ray, z);
        disk += textureSampleCompareLevel(shadow_tex, shadow_sampler, uv-ray, z);
        dir = vec2<f32>(-0.73737*dir.x-0.67549*dir.y, 0.67549*dir.x-0.73737*dir.y);
    }
    return mix(contact, disk * 0.0625, 0.74);
}

// Finite softboxes in reflection space. Project into the camera basis so
// highlights travel across the surface instead of sticking to UVs.
fn studio_panel(ray: vec3<f32>, forward: vec3<f32>, size: vec2<f32>, feather: f32) -> f32 {
    let h = normalize(vec3<f32>(forward.z, 0., -forward.x));
    let v = cross(forward, h);
    let face = dot(ray, forward);
    let pt = abs(vec2<f32>(dot(h, ray), dot(v, ray))) / max(face, 0.001);
    let reach = size + vec2<f32>(feather * 0.64);
    let local = pt / reach;
    let angle = 0.86*local.x*local.x + 0.38*local.y*local.y;
    let inner = exp(-2.85*angle);
    let halo = exp(-0.54*angle);
    let falloff = 1. - smoothstep(0.54*size, size+feather, pt);
    let shape = inner*0.548 + 0.139*halo + (0.314+0.058*cos(9.6*local.x))*falloff.x*falloff.y;
    return select(0., shape*smoothstep(0.,0.28,face), face > 0.);
}
fn coated_leather(base: vec3<f32>, R: vec3<f32>, nv: f32, nl: f32, shadow: f32,
                   occ: f32, layer: vec4<f32>, rough: f32, footprint: f32) -> vec3<f32> {
    let vp = camera.view_projection;
    let right = normalize(vec3<f32>(vp[0].x, vp[1].x, vp[2].x));
    let up = normalize(vec3<f32>(vp[0].y, vp[1].y, vp[2].y));
    let ray = vec3<f32>(dot(right, R), dot(up, R), dot(cross(right, up), R));
    let az = clamp(dot(right, camera.light.xyz), -0.9, 0.9);
    let softness = 0.012 + 0.487 * layer.z * layer.z + min(0.114, footprint * 0.892);
    let key = studio_panel(ray, normalize(vec3<f32>(-1.44*az-0.031, 0.501, 0.67)), vec2<f32>(0.241,0.526), softness);
    let rim = studio_panel(ray, normalize(vec3<f32>(1.265+0.214*az,0.317,-0.232)), vec2<f32>(0.137,0.77), softness);
    let edge = studio_panel(ray, normalize(vec3<f32>(-1.17,0.29,-0.37)), vec2<f32>(0.083,0.576), softness);
    let roof = studio_panel(ray, normalize(vec3<f32>(0.22,1.,-0.72)), vec2<f32>(0.657,0.096), softness*1.49);
    let window = studio_panel(ray, normalize(vec3<f32>(0.32,0.89,0.42)), vec2<f32>(0.176,0.111), softness*1.66);
    let f0 = 0.018 + layer.x * 0.055;
    let f = f0 + (1.-f0) * pow(1.-nv, 5.);
    let coat = layer.y * (1.-0.88*layer.z*layer.z);
    // Separate the sky and ground with a finite-width cyclorama. A bright
    // edge wash and a darker horizon give curvature to dark leather.
    let wrap = 0.032 + 0.169*smoothstep(-0.26,0.75,ray.y);
    let strip = exp(-pow(abs(ray.y-0.226+0.117*ray.x)/(0.046+0.174*rough),2.));
    let stripe = exp(-pow(abs(ray.x+0.19*ray.y+0.23)/(0.057+0.062*rough),2.));
    let illumination = 0.66 + 0.34*ray.z*ray.z;
    let horizon = illumination*(0.482*strip+0.241*stripe*smoothstep(-0.61,0.56,ray.y));
    let reflected = vec3<f32>(1.,0.947,0.896)*(wrap*0.476+horizon) +
        vec3<f32>(1.,0.986,0.967) * (key*8.71 + rim*5.42 + edge*2.86 + roof*3.39 + window*2.83);
    let diffuse = base*(0.22+0.73*camera.light.w+0.47*nl*shadow)*(1.-f*coat);
    let env = reflected*(coat*f+0.18*f0*(1.-rough))*mix(0.68,1.,shadow);
    return (diffuse + env) * occ;
}
fn hair_lamp(N: vec3<f32>, H: vec3<f32>, T: vec3<f32>, width: f32, delta: f32) -> vec2<f32> {
    let a = clamp(dot(T,H), -1., 1.);
    let b = clamp(dot(N,H), 0., 1.);
    let x = (a - delta*b) / width;
    let y = (a + 0.118*b) / (width*2.35);
    return vec2<f32>(exp(-x*x)*b*b, exp(-y*y)*b);
}

fn fiber_optics(base: vec3<f32>, N: vec3<f32>, V: vec3<f32>, L: vec3<f32>, T: vec3<f32>,
                occ: f32, light: f32, rough: f32, specular: f32, amount: f32) -> vec3<f32> {
    // Separate the reflection along the cuticle from the broader lobe
    // through the pigmented cortex. The portrait softboxes stay in the
    // camera basis; the key also follows the actual scene light.
    let vp = camera.view_projection;
    let right = normalize(vec3<f32>(vp[0].x, vp[1].x, vp[2].x));
    let up = normalize(vec3<f32>(vp[0].y, vp[1].y, vp[2].y));
    let H = normalize(V + L);
    let pigment = clamp(dot(sqrt(base),vec3<f32>(0.6,0.27,0.13))*6.4,0.,2.);
    let shift = 0.071+(pigment-1.)*0.047;
    let width = 0.067 + 0.173*rough;
    let key = hair_lamp(N,H,T,width,shift);
    let side = hair_lamp(N,normalize(V+0.76*right-0.146*up),T,width*0.93,shift);
    let rim = hair_lamp(N,normalize(V-1.11*right+0.296*up),T,width*1.12,shift);
    let shine = key*light+side*0.398+rim*0.634;
    let tint = vec3<f32>(0.382,0.273,0.176)+sqrt(base)*1.958;
    let glint = vec3<f32>(0.918,0.856,0.804)*shine.x*0.177 + tint*shine.y*0.086;
    let response = mix(0.25,1.34,pigment*0.665)*mix(0.363,1.,amount);
    let wrap = 0.283 + camera.light.w*0.434 + max(0.,dot(N,L))*0.482*light;
    let edge = pow(1.-clamp(dot(N,V),0.,1.),3.)*0.0083*tint;
    return (base*wrap + specular*glint*response + edge*amount)*occ;
}

// Nacre has a polished dielectric surface above a broadly scattering
// body. Average the thin-layer colours over the aperture rather than
// evaluating a sharp interference pattern on subpixel jewellery.
fn nacre_light(base: vec3<f32>, N: vec3<f32>, V: vec3<f32>, L: vec3<f32>,
               rough: f32, layer: vec4<f32>, ambient: f32, sunlight: f32,
               slope: f32) -> vec3<f32> {
    let nv = clamp(dot(N, V), 0.0, 1.0);
    let nl = clamp(dot(N, L), -1.0, 1.0);
    let refl = reflect(-V, N);
    let spread = clamp(slope * slope * 0.30, 0.0, 0.32);
    // Floor fill and key enter the nacre, scatter, and exit at the viewer.
    let scatter = smoothstep(-0.58, 1.16, nl);
    let return_light = ambient * (0.56 + 0.14 * N.y + 0.34 * nv);
    let tint = mix(vec3<f32>(1.09,0.96,0.93),vec3<f32>(0.965,1.0,1.07),
                   smoothstep(-0.48,0.86,N.y));
    let body = base * (tint * return_light + (0.085 + 0.57 * scatter) * sunlight);
    let facing = 1.0 - nv;
    let fresnel = 0.043 + 0.957 * pow(facing, 5.0);
    let orient = cos(vec3<f32>(0.02,2.114,4.208) + (nv * nv + 0.062 * refl.y) * 10.8);
    let luster = (1.0 - rough) * layer.x;
    let spectral = vec3<f32>(1.0) + 0.071 * orient * luster * (1.0 - spread);
    let through = body * spectral * (1.0 - 0.34 * fresnel * layer.y);
    // Integrated bright core and much wider return lobe. A projected
    // subpixel light gets a wider footprint with lower peak radiance.
    let delta = 1.0 - clamp(dot(refl,L), -1.0, 1.0);
    let size = 0.014 + 0.50 * rough * rough + 0.054 * layer.z;
    let core = exp(-delta/(size+spread)) * size/(size+spread);
    let broad = exp(-delta/(0.198+size+spread));
    let sky = smoothstep(-0.18, 0.91, refl.y);
    let cards = mix(vec3<f32>(1.0,0.81,0.72),vec3<f32>(0.88,0.96,1.07),sky);
    let bounce = exp(-abs(refl.y + 0.89) / (0.16 + 0.24 * rough + spread));
    let reflected = cards * ambient * (0.10 + sky*0.17 + bounce*0.30 + 0.18*fresnel);
    let glare = vec3<f32>(0.965,1.0,1.06) * core * (0.79 + 1.25*layer.y)
              + mix(sqrt(base),vec3<f32>(1.0),0.5) * broad * 0.455;
    return through + luster * (sunlight * glare + reflected);
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    let world = in.world_occ.xyz;
    let occlusion = in.world_occ.w;
    let color = load_inst(in.inst, 0);
    let inst_meta = load_inst(in.inst, 3);
    let optics_f = floor(inst_meta.w * 0.5);
    let optics = u32(optics_f);
    let opacity = inst_meta.w - 2.0 * optics_f;
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let surface = color.rgb * in.tint.rgb;
    let px = dpdx(world);
    let py = dpdy(world);
    let tx = dpdx(in.uv);
    let ty = dpdy(in.uv);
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
    if (unlit) {return vec4<f32>(surface * texel.rgb,alpha);}
    let finish = load_inst(in.inst, 1);
    let layer = load_inst(in.inst, 2);
    let gain = inst_meta.z < 0.0;
    let wrap_val = select(inst_meta.z, -1.0 - inst_meta.z, gain);
    let fabric = vec4<f32>(inst_meta.x, inst_meta.y, wrap_val, select(0.0, 1.0, gain));
    // Orthographic view rays are parallel. Recover the view axis from the
    // depth row so a moving part does not drag the studio highlights.
    let vp = camera.view_projection;
    let parallel = camera.fog_end.w > 0.5;
    let toward = normalize(select(camera.eye.xyz - world,
        -vec3<f32>(vp[0].z,vp[1].z,vp[2].z), parallel));
    let norm_px = max(length(dpdx(n)),length(dpdy(n)));
    let facing = dot(n, toward);
    var normal = select(-n, n, facing >= 0.0);
    let shadow_axis = normal;
    if (in.tint.a > 0.0) {
        // A strand has no back. Mirroring would light the far rim of a coat
        // from below and outline it in black, so ease the normal round to
        // the visible side while it keeps its direction in the view plane.
        let across = n - toward * facing;
        let lifted = min(0.5 * (facing + sqrt(facing * facing + 0.16)), 1.0);
        var strand = toward;
        if (dot(across, across) > 1e-8) {
            strand = normalize(across) * sqrt(max(1.0 - lifted * lifted, 0.0)) + toward * lifted;
        }
        normal = normalize(mix(normal, strand, in.tint.a));
    }
    let determinant = tx.x*ty.y-tx.y*ty.x;
    let raw_t = (px*ty.y-py*tx.y)*sign(determinant);
    let raw_b = (py*tx.x-px*ty.x)*sign(determinant);
    let tangent = raw_t-normal*dot(raw_t,normal);
    if (finish.w > 0.0 && dot(tangent,tangent)>1e-18) {
        let bump = textureSampleGrad(detail_map, tex_sampler, in.uv, tx, ty).xyz*2.0-1.0;
        let t = normalize(tangent);
        let b = cross(normal,t)*sign(dot(cross(normal,t),raw_b));
        // Measure both differential vectors in texels. UVs are normalized
        // independently on the two axes, including on packed strip atlases.
        let extent = vec2<f32>(textureDimensions(detail_map));
        let footprint = max(length(tx * extent), length(ty * extent));
        let strength = finish.w/(1.0+0.12*footprint);
        normal = normalize(normal*max(bump.z,0.15)+(t*bump.x+b*bump.y)*strength);
    }
    let diffuse = max(0.0, dot(normal, camera.light.xyz));
    var light = vec3<f32>(mix(diffuse, 1.0, camera.light.w));
    var sunlight = 1.0;
    if (camera.eye.w > 0.0) {
        let measured = camera.fog_end.y > 0.5 && in.radiance.a > 0.0;
        let lit = visibility(world, diffuse, shadow_axis, measured);
        // Avoid multiplying the baked fill by the new direct-light shadow.
        let protection = select(0.0, in.radiance.a, measured);
        sunlight = mix(lit, 1.0, protection * mix(0.54, 0.87, fabric.z));
        let fill = vec3<f32>(0.87,0.91,1.0) * camera.light.w;
        light = mix(fill,light,lit);
        let view = toward;
        let edge = pow(1.0-clamp(dot(view,normal),0.0,1.0),3.0);
        light += vec3<f32>(0.13,0.13,0.17) * edge * max(normal.y,0.0);
    }
    var rgb = surface * texel.rgb * light * occlusion;
    // Opt-in metallic/roughness lighting. The original flat material path
    // stays unchanged for clients that do not provide a surface finish.
    if (finish.x >= 0.0) {
        let m = finish.x;
        let rough = clamp(finish.y,0.12,1.0);
        let V = toward;
        let L = camera.light.xyz;
        let H = normalize(V+L);
        // The lifted strand normal can coincide with V. Round-off above
        // one would give the softbox fringe a negative base for pow.
        let nv = clamp(dot(normal,V),0.001,1.0);
        let nh = max(dot(normal,H),0.0);
        let hv = max(dot(H,V),0.0);
        let base = pow(max(surface*texel.rgb,vec3<f32>(0.0)),vec3<f32>(2.2));
        let specularWeight = layer.x;
        let f0 = mix(vec3<f32>(0.04*specularWeight),base,m);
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
        var energy = lit*pow(occlusion,1.8)+base*finish.z*2.6;
        let ao = occlusion*occlusion;
        // These are opt-in surfaces. Ordinary materials, captured scans
        // and the independent matte inspection pass keep their defaults.
        if (optics == 1u) {
            let leather = coated_leather(base,refl,nv,diffuse,sunlight,ao,layer,rough,norm_px);
            energy = mix(energy, leather, (1.-m)*smoothstep(0.,0.33,layer.y)) + base*finish.z;
        } else if (optics == 2u) {
            // A sheer knit is more opaque towards the silhouette. Apply
            // the longer optical path to the true texture coverage once.
            let path = 1. / (0.147 + 0.853*pow(nv,0.944));
            let transmission = pow(1.-clamp(alpha,0.,1.),path);
            // Keep actual yarn detail in the filtered texture. Repeating
            // a screen-space moire pattern obscures the transmission.
            alpha = clamp(1.-transmission, 0., 1.);
            let grazing = pow(1.-nv,2.63);
            let gloss = pow(nh,13.+(1.-rough)*22.)*(1.-0.71*grazing);
            let nylon = base*(0.399+0.37*diffuse*sunlight+0.26*camera.light.w);
            // The longer bounce card runs along the vertical axis. It
            // gives a soft reflected stripe even in the shadow of a fold.
            let right = normalize(vec3<f32>(vp[0].x,vp[1].x,vp[2].x));
            let slope = clamp(dot(normal,right),-1.,1.);
            let pick = clamp(-0.59*dot(L,right), -0.45,0.45);
            let span = (slope-pick)/(0.47+0.23*rough);
            let card = exp(-span*span)*(1.-grazing);
            let silk = vec3<f32>(0.98,0.935,0.89)*specularWeight*
                (0.048*gloss+0.015*pow(nv,2.1)+0.414*card);
            energy = ao*(nylon+silk*sunlight+0.009*layer.w*grazing) + base*finish.z;
        } else if (optics == 3u) {
            let along = raw_b-n*dot(raw_b,n);
            var T = cross(normal,vec3<f32>(0.,0.,1.));
            if (dot(along,along)>1e-14) { T=along; }
            if (dot(T,T)<1e-14) { T=vec3<f32>(0.,1.,0.); }
            let hair = fiber_optics(base,normal,V,L,normalize(T),ao,sunlight,rough,specularWeight,fabric.y);
            energy = mix(energy,hair,1.-m)+base*finish.z;
        } else if (optics == 4u) {
            let pearl = nacre_light(base,normal,V,L,rough,layer,camera.light.w,sunlight,norm_px);
            energy = mix(pearl*ao + base*finish.z*2.6,energy,m);
        }
        let film = energy/(1.0+max(energy-0.70,vec3<f32>(0.0))*0.74);
        rgb = pow(max(film,vec3<f32>(0.0)),vec3<f32>(1.0/2.2));
    }
    // Calibrated colours describe outgoing light. Mixing before the BRDF
    // would double-light highlights and turn the shadowed lining opaque.
    // Relative capture only changes exposure. It preserves paint,
    // dynamic lighting, tangent-space detail and the physical silhouette.
    let cast_weight = select(1.0, mix(0.71, 1.0, sunlight),
                      camera.eye.w > 0.0 && camera.fog_end.y > 0.5);
    let captured = select(in.radiance.rgb * color.rgb * cast_weight,
                          rgb * in.radiance.rgb * (255. / 128.), fabric.w > 0.5);
    rgb = mix(rgb, captured, in.radiance.a);
    if (camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, alpha);
}
