// Lean 10-scalar-varying 3D pipeline for standard meshes without vertex colors,
// strands, or calibrated capture radiance. Cuts TBDR parameter-buffer traffic
// by 72% and avoids compiling unused capture/PCSS paths.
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

fn eval_lights(world: vec3<f32>, n: vec3<f32>, v: vec3<f32>, base: vec3<f32>, f0: vec3<f32>, m: f32, rough: f32) -> vec3<f32> {
    let n_lights = u32(clamp(camera.env_cfg.x, 0.0, 8.0));
    var acc = vec3<f32>(0.0);
    let shin = mix(64.0, 4.0, rough);
    for (var i = 0u; i < 8u; i += 1u) {
        if (i >= n_lights) { break; }
        let lp = camera.lights_pos[i];
        let to_l = lp.xyz - world;
        let d2 = dot(to_l, to_l);
        let r2 = d2 / max(lp.w * lp.w, 1e-4);
        if (r2 >= 1.0) { continue; }
        let w = 1.0 - r2 * r2;
        var att = (w * w) / (d2 + 1.0);
        let l = to_l * inverseSqrt(max(d2, 1e-8));
        let sp = camera.lights_dir[i];
        if (sp.w > -1.5) {
            att *= smoothstep(sp.w, max(camera.lights_ext[i].x, sp.w + 0.001), dot(-l, sp.xyz));
        }
        let ndl = max(0.0, dot(n, l));
        let lc = camera.lights_col[i];
        let spec = pow(max(dot(n, normalize(v + l)), 0.0), shin) * (1.0 - rough * 0.7);
        acc += (base * (1.0 - m) * 0.84 + f0 * spec * 1.4) * (lc.rgb * (lc.w * att * ndl));
    }
    return acc;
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

fn gt_tonemap(col: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(gt_curve(col.r), gt_curve(col.g), gt_curve(col.b));
}

fn apply_world_fog(energy: vec3<f32>, world: vec3<f32>, V: vec3<f32>, L: vec3<f32>) -> vec3<f32> {
    if (camera.fog_end.x <= camera.fog.w) {
        return energy;
    }
    let fog_lin = pow(max(camera.fog.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
    let d_fog = max(0.0, distance(camera.eye.xyz, world) - 14.0);
    let k_fog = 1.24 / max(camera.fog_end.x, 20.0);
    var f_fog = (1.0 - exp(-pow(d_fog * k_fog, 1.35))) * 0.82;
    f_fog *= mix(1.0, 0.55, smoothstep(8.0, 34.0, world.y));
    let sun_side = pow(max(dot(-V, L), 0.0), 6.0);
    let fog_final = mix(fog_lin, mix(fog_lin, camera.sky_sun.rgb * 1.12, 0.48), sun_side * 0.52);
    return mix(energy, fog_final, clamp(f_fog, 0.0, 0.84));
}

fn grade_world_film(film: vec3<f32>) -> vec3<f32> {
    let luma = dot(film, vec3<f32>(0.2126, 0.7152, 0.0722));
    var g = mix(vec3<f32>(luma), film, 1.07);
    let sh_w = 1.0 - smoothstep(0.0, 0.45, luma);
    let hi_w = smoothstep(0.45, 1.0, luma);
    g += vec3<f32>(-0.008, 0.001, 0.015) * sh_w + vec3<f32>(0.012, 0.006, -0.006) * hi_w;
    return clamp(g, vec3<f32>(0.0), vec3<f32>(1.0));
}

@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var tex_sampler: sampler;
@group(1) @binding(2) var detail_map: texture_2d<f32>;

@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// Per-instance material parameters packed 4 texels per instance (256 instances
// per 1024-texel row): 0=color, 1=finish, 2=layer, 3=(fabric.xy, wrap_signed, opacity_optics).
@group(0) @binding(4) var inst_data: texture_2d<f32>;

fn load_inst(id: u32, slot: i32) -> vec4<f32> {
    let row = i32(id >> 8u);
    let col = i32((id & 255u) << 2u) + slot;
    return textureLoad(inst_data, vec2<i32>(col, row), 0);
}

fn affine(x: vec4<f32>, y: vec4<f32>, z: vec4<f32>) -> mat4x4<f32> {
    return mat4x4<f32>(vec4<f32>(x.xyz,0.), vec4<f32>(y.xyz,0.),
                       vec4<f32>(z.xyz,0.), vec4<f32>(x.w,y.w,z.w,1.));
}

fn visibility(p: vec3<f32>, diffuse: f32, geo: vec3<f32>) -> f32 {
    let l = camera.light.xyz;
    let offset = (geo-l*dot(geo,l)) * (camera.fog_end.z * (1.0-max(0.0,dot(-l,geo))));
    let clip = camera.sun * vec4<f32>(p+offset,1.0);
    let uv = clip.xy * vec2<f32>(0.5,-0.5) + vec2<f32>(0.5);
    if (clip.z <= 0.0 || clip.z >= 1.0 || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
        return 1.0;
    }
    let z = clip.z - max(0.00028, (1.0-diffuse)*0.00115);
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
    return ((aa*wa.x+ba*wb.x)*wa.y+(ab*wa.x+bb*wb.x)*wb.y)/9.;
}

struct LiteFragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_occ: vec4<f32>, // world.xyz, occlusion
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat, either) inst: u32,
}

@group(0) @binding(3) var<uniform> palette: array<mat4x4<f32>, 256>;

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
    return (cof * n) * select(1.0, -1.0, dot(b[0], cof[0]) < 0.0);
}

struct LiteVertex {
    @location(0) position: vec3<f32>,
    @location(1) x: vec4<f32>,
    @location(2) y: vec4<f32>,
    @location(3) z: vec4<f32>,
    @location(5) inst_id: u32,
    @location(6) uv: vec2<f32>,
    @location(7) normal_occlusion: vec4<f32>,
}

fn project_lite(v: LiteVertex, position: vec3<f32>, normal: vec3<f32>) -> LiteFragment {
    let world = affine(v.x, v.y, v.z) * vec4<f32>(position, 1.);
    let n = transformed_normal(mat3x3<f32>(v.x.xyz, v.y.xyz, v.z.xyz), normal);
    return LiteFragment(camera.view_projection * world, vec4<f32>(world.xyz, v.normal_occlusion.w),
                        n, v.uv, v.inst_id);
}

@vertex
fn vs_lite(v: LiteVertex) -> LiteFragment {
    return project_lite(v, v.position, v.normal_occlusion.xyz);
}

@vertex
fn vs_skin_lite(v: LiteVertex, s: Skin) -> LiteFragment {
    let transform = skin_matrix(s);
    let p = transform * vec4<f32>(v.position, 1.);
    let n = transformed_normal(mat3x3<f32>(transform[0].xyz,transform[1].xyz,transform[2].xyz),v.normal_occlusion.xyz);
    let len = dot(n,n);
    return project_lite(v, p.xyz, select(v.normal_occlusion.xyz, n * inverseSqrt(max(len,1e-20)), len>1e-20));
}

@fragment
fn fs_lite(in: LiteFragment) -> @location(0) vec4<f32> {
    let world = in.world_occ.xyz;
    let occlusion = in.world_occ.w;
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let px = dpdx(world);
    let py = dpdy(world);
    let tx = dpdx(in.uv);
    let ty = dpdy(in.uv);

    let color = load_inst(in.inst, 0);
    let inst_meta = load_inst(in.inst, 3);
    let opacity = inst_meta.w - 2.0 * floor(inst_meta.w * 0.5);
    let surface = color.rgb;
    let unlit = color.a < 0.0;
    let cutoff = select(color.a, -1.0 - color.a, unlit);
    var alpha = opacity;
    if (alpha_test && cutoff > 0.0) {
        if (opacity < 1.0) {
            alpha *= texel.a;
        } else if (textureSampleLevel(albedo, tex_sampler, in.uv, 0.0).a < cutoff) {
            discard;
        }
    }
    if (unlit) { return vec4<f32>(surface * texel.rgb, alpha); }

    let finish = load_inst(in.inst, 1);
    let layer = load_inst(in.inst, 2);
    let gain = inst_meta.z < 0.0;
    let wrap_val = select(inst_meta.z, -1.0 - inst_meta.z, gain);
    let fabric = vec4<f32>(inst_meta.x, inst_meta.y, wrap_val, select(0.0, 1.0, gain));

    let face = cross(px, py);
    let n = normalize(select(face, in.normal, dot(in.normal, in.normal) > 1e-16));
    var pore = 0.0;
    let vp = camera.view_projection;
    let parallel = camera.fog_end.w > 0.5;
    let toward = normalize(select(camera.eye.xyz - world,
        -vec3<f32>(vp[0].z,vp[1].z,vp[2].z), parallel));
    let facing = dot(n, toward);
    var normal = select(-n, n, facing >= 0.0);
    if (fabric.z > 0.0 && facing < 0.18) {
        var geometric = toward;
        if (dot(face,face) > 1e-18) {
            geometric = normalize(select(-face, face, dot(face,toward) >= 0.0));
        }
        let horizon = 1.0-smoothstep(-0.37,0.18,facing);
        let lift = max(0.0, 0.062-facing)*horizon;
        let curved = n + toward*lift;
        let bend = 1.0-smoothstep(-0.85,0.025,facing);
        let safe = mix(curved, geometric, bend);
        if (dot(safe, safe) > 1e-16) {
            normal = normalize(safe);
        }
    }
    let shadow_axis = select(select(-n,n,facing>=0.),normal,fabric.z > 0.0);
    let determinant = tx.x*ty.y-tx.y*ty.x;
    let raw_t = (px*ty.y-py*tx.y)*sign(determinant);
    let raw_b = (py*tx.x-px*ty.x)*sign(determinant);
    let tangent = raw_t-normal*dot(raw_t,normal);
    if (finish.w > 0.0 && dot(tangent,tangent)>1e-18) {
        var bump = textureSampleGrad(detail_map, tex_sampler, in.uv, tx, ty).xyz*2.0-1.0;
        let t = normalize(tangent);
        let b = cross(normal,t)*sign(dot(cross(normal,t),raw_b));
        let extent = vec2<f32>(textureDimensions(detail_map));
        let footprint = max(length(tx * extent), length(ty * extent));
        if (fabric.z > 0.0 && camera.fog_end.y > 0.5) {
            let grid = round(extent * clamp(1056.0/max(extent.x, extent.y), 1.0, 7.0));
            let p = fract(in.uv)*grid;
            let seed = sin(dot(floor(p), vec2<f32>(14.67, 71.551)));
            let jitter = fract(seed * vec2<f32>(2176.43, 7291.13)) - 0.5;
            let offset = fract(p) - 0.5 + 0.44*jitter;
            let relief = max(0.0, 1.0 - 19.0*dot(offset,offset));
            let spread = max(length(tx*grid), length(ty*grid));
            let weight = fabric.z*(1.0-smoothstep(0.16,0.97,spread))*relief;
            bump = vec3<f32>(bump.xy - 1.31*weight*offset, bump.z);
            pore = -weight*relief*clamp(finish.w,0.0,1.0);
        }
        let strength = finish.w/(1.0+0.12*footprint);
        normal = normalize(normal*max(bump.z,0.15)+(t*bump.x+b*bump.y)*strength);
    }
    let diffuse = max(0.0, dot(normal, camera.light.xyz));
    var light = vec3<f32>(mix(diffuse, 1.0, camera.light.w));
    var sunlight = 1.0;
    if (camera.eye.w > 0.0) {
        let lit = visibility(world, diffuse, shadow_axis);
        sunlight = lit;
        let fill = vec3<f32>(0.87,0.91,1.0) * camera.light.w;
        light = mix(fill,light,lit);
        let view = toward;
        let edge = pow(1.0-clamp(dot(view,normal),0.0,1.0),3.0);
        light += vec3<f32>(0.13,0.13,0.17) * edge * max(normal.y,0.0);
    }
    let world_sky = (camera.fog_end.y <= 0.5) && (camera.sky_horizon.w > 0.5);
    var rgb = surface * texel.rgb * light * occlusion;
    if (finish.x < 0.0 && (world_sky || camera.env_cfg.x > 0.0 || camera.env_cfg.z > 0.5)) {
        if (world_sky) {
            let base = pow(max(surface * texel.rgb, vec3<f32>(0.0)), vec3<f32>(2.2));
            let L = camera.light.xyz;
            let V = toward;
            let ibl = max(camera.env_cfg.w, 0.15);
            let hemi_up = mix(camera.sky_horizon.rgb, camera.sky_top.rgb, clamp(normal.y, 0.0, 1.0));
            let hemi_dn = mix(camera.sky_horizon.rgb, camera.sky_ground.rgb, clamp(-normal.y, 0.0, 1.0));
            let hemi = select(hemi_dn, hemi_up, normal.y >= 0.0);
            let shade_col = hemi * (camera.light.w * ibl * 1.15) * vec3<f32>(0.88, 0.95, 1.14);
            let sun_k = smoothstep(-0.28, 0.85, dot(normal, L)) * sunlight;
            var energy = base * mix(shade_col, shade_col * 0.48 + camera.sky_sun.rgb * 1.38, sun_k) * pow(occlusion, 1.4);
            if (camera.env_cfg.x > 0.0) {
                energy += eval_lights(world, normal, V, base, vec3<f32>(0.04), 0.0, 0.5) * occlusion;
            }
            energy = apply_world_fog(energy, world, V, L);
            let e = energy * max(camera.env_cfg.y, 0.01);
            let film = select(energy / (1.0 + max(energy - 0.70, vec3<f32>(0.0)) * 0.74), grade_world_film(gt_tonemap(e)), camera.env_cfg.z > 0.5);
            rgb = pow(max(film, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
        } else {
            var c = rgb;
            if (camera.env_cfg.x > 0.0) {
                c += eval_lights(world, normal, toward, surface * texel.rgb, vec3<f32>(0.18), 0.0, 0.5) * occlusion;
            }
            if (camera.env_cfg.z > 0.5) {
                let e = pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)) * max(camera.env_cfg.y, 0.01);
                c = pow(clamp((e * (2.51 * e + 0.03)) / (e * (2.43 * e + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
            }
            rgb = c;
        }
    }
    if (finish.x >= 0.0) {
        let m = finish.x;
        let rough = clamp(finish.y,0.12,1.0);
        let V = toward;
        let L = camera.light.xyz;
        let H = normalize(V+L);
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
        var sky = mix(vec3<f32>(0.20,0.16,0.16),vec3<f32>(1.36,1.54,1.87),skylight);
        let strip = exp(-pow(abs(refl.y-0.36)/(0.065+rough*0.22),2.0));
        let rim = pow(1.0-nv,4.0);
        var env = (sky+vec3<f32>(2.65*strip*(1.0-rough)))*(f0+(1.0-f0)*rim)*(1.0-rough*0.72);
        var indirect = mix(vec3<f32>(0.36,0.32,0.34),vec3<f32>(0.97,1.03,1.18),normal.y*0.5+0.5)*camera.light.w;
        if (camera.env_cfg.w > 0.0) {
            let ibl = camera.env_cfg.w;
            sky = select(mix(camera.sky_horizon.rgb, camera.sky_ground.rgb, -refl.y), mix(camera.sky_horizon.rgb, camera.sky_top.rgb, refl.y), refl.y >= 0.0) * ibl;
            let sun_r = pow(max(dot(refl, L), 0.0), mix(96.0, 4.0, rough)) * (1.0 - rough * 0.75);
            env = (sky + camera.sky_sun.rgb * sun_r * ibl * 1.8) * (f0 + (1.0 - f0) * rim) * (1.0 - rough * 0.62);
            indirect = select(mix(camera.sky_horizon.rgb, camera.sky_ground.rgb, -normal.y), mix(camera.sky_horizon.rgb, camera.sky_top.rgb, normal.y), normal.y >= 0.0) * camera.light.w * ibl;
        }
        var lit = vec3<f32>(0.0);
        if (world_sky) {
            let ndl = dot(normal, L);
            let cel_mix = smoothstep(0.66, 0.26, rough) * (1.0 - m);
            let soft_wrap = smoothstep(-0.28, 0.84, ndl);
            let cel_wrap = smoothstep(-0.04, 0.12, ndl);
            let sun_k = mix(soft_wrap, cel_wrap, cel_mix * 0.42) * sunlight;
            let shade_col = indirect * vec3<f32>(0.88, 0.96, 1.16) * 1.18;
            let sun_col = camera.sky_sun.rgb * 1.42;
            let ao_tint = mix(vec3<f32>(0.72, 0.79, 0.95), vec3<f32>(1.0), pow(occlusion, 1.45));
            lit = base * (1.0 - m) * mix(shade_col, shade_col * 0.46 + sun_col, sun_k) * ao_tint;
            lit += camera.sky_sun.rgb * diffuse * sunlight * spec * 2.2 * occlusion;
            lit += env * occlusion;
            let rim_fres = smoothstep(0.58, 0.88, 1.0 - nv);
            let back_align = 0.25 + 0.75 * max(dot(-V, L), 0.0);
            lit += camera.sky_sun.rgb * rim_fres * back_align * (0.28 * (1.0 - rough * 0.60)) * mix(0.32, 1.0, sunlight) * occlusion;
            if (layer.w > 0.25) {
                let back = pow(max(dot(V, -normalize(L + normal * 0.35)), 0.0), 3.4);
                lit += base * camera.sky_sun.rgb * back * (layer.w * 0.78) * mix(0.28, 1.0, sunlight);
            }
            if (camera.env_cfg.x > 0.0) {
                lit += eval_lights(world, normal, V, base, f0, m, rough) * occlusion;
            }
        } else {
            let key = vec3<f32>(1.0,0.91,0.80)*diffuse*sunlight;
            lit = base*(1.0-m)*(indirect+key*0.84)+key*spec*2.4+env;
            if (camera.env_cfg.x > 0.0) {
                lit += eval_lights(world, normal, V, base, f0, m, rough);
            }
        }
        var energy = select(lit*pow(occlusion,1.8)+base*finish.z*2.6, lit+base*finish.z*3.4, world_sky);
        if (camera.fog_end.y > 0.5) {
            let ndl = dot(normal,L);
            let wrap = smoothstep(-0.80, 1.13, ndl);
            let dome = 0.46 + 0.14*normal.y + 0.43*nv;
            let light_field = dome*camera.light.w + (0.085 + 0.64*wrap)*sunlight;
            let view_tangent = normalize(cross(V,select(vec3<f32>(0.,1.,0.),vec3<f32>(1.,0.,0.),abs(V.y)>0.96)));
            let side = dot(normal,view_tangent);
            let edge = pow(1.0-nv,3.4)*(0.25+1.43*side*side+0.22*normal.y);
            let bounce_key = smoothstep(0.10,1.0,side*0.93+normal.y*0.39);
            let velvet = mix(0.013,0.73,clamp(dot(base,vec3<f32>(0.26,0.60,0.14)),0.,1.));
            let satin = pow(nh, mix(90.0,5.0,rough))*(0.004+0.34*velvet);
            let bounce = vec3<f32>(0.85,0.92,1.0)*max(edge,0.0)*velvet;
            var soft = base*light_field + satin*sunlight*specularWeight + bounce + bounce_key*bounce_key*velvet*0.19;
            if (fabric.z > 0.0) {
                let wrapRGB = smoothstep(vec3<f32>(-1.10,-0.89,-0.78),
                                         vec3<f32>(1.19,1.17,1.14),vec3<f32>(ndl));
                let skyFill = camera.light.w*(0.76+0.095*normal.y+0.095*nv);
                let shadeLight = mix(sunlight, 1., 0.16*(1.-sunlight));
                let scatter = vec3<f32>(skyFill)+shadeLight*(0.091+0.581*wrapRGB);
                let fresnel = pow(1.-clamp(nv,0.,1.),4.);
                let highlight = pow(nh, mix(88.,7.,rough));
                let glint = specularWeight*(0.19*highlight*sunlight + fresnel*0.042);
                let spill = base*max(0.,0.048*side+0.017*normal.y);
                let transmission = vec3<f32>(1.0) + pore * vec3<f32>(0.118,0.158,0.163);
                let skin = base * scatter * transmission + spill + vec3<f32>(glint);
                soft = mix(soft, skin, fabric.z);
            }
            let gloss = specularWeight * (1.0 - smoothstep(0.17,0.38,rough));
            if (gloss > 0.0) {
                let highlight = pow(nh, 72.0);
                let fiber = px*ty.y-py*tx.y;
                if (dot(fiber,fiber)>1e-15 && finish.w>=0.0) {
                    let axis=normalize(fiber);
                    let anisotropy=exp(-18.0*pow(abs(dot(axis,H)),2.0))*pow(nh,7.0);
                    soft += gloss*(0.14*highlight+anisotropy*0.38)*(vec3<f32>(0.58)+base*0.42);
                } else {
                    let fringe=pow(1.0-nv,1.8);
                    let pearl=mix(vec3<f32>(0.62,0.76,1.0),vec3<f32>(1.0,0.68,0.59),skylight);
                    soft += gloss*(0.60*highlight+0.24*fringe*pearl);
                }
            }
            let shade = pow(occlusion, 1.6);
            let albedo_peak = max(max(base.r,base.g),max(base.b,0.0001));
            let hue = mix(vec3<f32>(1.0),base/albedo_peak,smoothstep(0.06,0.4,albedo_peak));
            let reflected = mix(vec3<f32>(1.0),hue,0.84*(1.0-occlusion));
            energy = mix(soft*shade*reflected*reflected,energy,m) + base*finish.z*2.6*(1.0-m);
        }
        let ao = occlusion * occlusion;
        if (fabric.y > 0.0 && dot(tangent,tangent)>1e-15) {
            let fiberT = normalize(tangent);
            let fiberB = cross(normal,fiberT);
            let stretch = 1.0 + 4.0*fabric.y;
            let hx = dot(fiberT,H)/stretch;
            let hy = dot(fiberB,H)*sqrt(stretch);
            let lobe = exp(-(hx*hx+hy*hy)/max(0.004,rough*rough*0.65))*nh;
            let fabric_spec = (0.12+3.6*f0)*mix(specularWeight,1.0,m)*lobe;
            energy += fabric_spec*fabric.y*sunlight*ao;
        }
        if (!world_sky && layer.w>0.0) {
            let nap = fabric.x;
            let tint_sheen = mix(vec3<f32>(1.0),sqrt(base),0.68);
            let fuzz = pow(clamp(1.0-nv,0.0,1.0),mix(6.0,1.1,nap));
            let reflection = pow(clamp(1.0-hv,0.0,1.0),mix(5.0,1.4,nap));
            let weight = layer.w*(1.0-m);
            energy = energy*(1.0-0.13*weight) + weight*tint_sheen*ao*
                (fuzz*(0.42+0.15*camera.light.w)+reflection*sunlight*diffuse);
        }
        if (layer.y>0.0) {
            let cr = layer.z;
            let fresnel = 0.04 + 0.96*pow(clamp(1.0-nv,0.0,1.0),5.0);
            let coat = layer.y*fresnel;
            let direct = pow(nh,mix(360.0,4.0,cr*cr))*(1.0-0.88*cr);
            if (world_sky) {
                let sun_glint = pow(nh, mix(520.0, 24.0, cr)) * (1.0 - 0.85 * cr) * 3.8;
                let coatEnv = sky * (1.0 - 0.52 * cr);
                energy = energy * (1.0 - coat * 0.88) + ao * (coat * coatEnv + camera.sky_sun.rgb * layer.y * (direct * 0.85 + sun_glint) * sunlight);
            } else {
                let band = exp(-pow(abs(refl.y-0.36)/(0.045+0.34*cr),2.0));
                let coatEnv = sky*(1.0-0.72*cr)+vec3<f32>(band*4.0*(1.0-cr));
                energy = energy*(1.0-coat)+ao*(coat*coatEnv+vec3<f32>(layer.y*direct*sunlight*0.68));
            }
        }
        let satinWeight = smoothstep(0.54,0.86,fabric.y) * smoothstep(0.16,0.38,layer.w) * (1.0-m);
        if (parallel && camera.fog_end.y > 0.5 && satinWeight > 0.0) {
            let sideAxis = normalize(vec3<f32>(vp[0].x,vp[1].x,vp[2].x));
            let sx = dot(normal,sideAxis);
            let main = clamp(1.21*dot(L,sideAxis),-0.84,0.84);
            let faceOut = facing >= 0.;
            let center = select(0.73*main, main, faceOut);
            let width = 0.125+rough*0.49;
            let ribbon = exp(-pow(abs(sx-center)/width,2.));
            let rimCard = exp(-pow(abs(sx+main*1.39)/(width*0.64),2.));
            let glossLevel = specularWeight*max(0.,1.0-rough)*sunlight;
            let dye = mix(base,sqrt(base)*0.56,0.12);
            let sheenTint = vec3<f32>(0.018) + sqrt(base)*vec3<f32>(0.91,0.49,0.55);
            let cloth = dye*(0.105+0.46*camera.light.w+0.22*diffuse)
                + sheenTint*glossLevel*(ribbon*1.58 + 0.48*rimCard);
            energy = mix(energy,cloth*select(0.765,1.,faceOut)*ao + base*finish.z, satinWeight);
        }
        if (world_sky) {
            energy = apply_world_fog(energy, world, V, L);
        }
        var film = energy/(1.0+max(energy-0.70,vec3<f32>(0.0))*0.74);
        if (camera.env_cfg.z > 0.5) {
            let e = energy * max(camera.env_cfg.y, 0.01);
            if (world_sky) {
                film = grade_world_film(gt_tonemap(e));
            } else {
                film = clamp((e * (2.51 * e + 0.03)) / (e * (2.43 * e + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
            }
        }
        rgb = pow(max(film,vec3<f32>(0.0)),vec3<f32>(1.0/2.2));
    }
    if (camera.fog_end.y > 0.5 && fabric.z <= 0.0) {
        var seed = vec2<u32>(in.clip.xy);
        seed = ((seed >> vec2<u32>(4u)) ^ seed.yx) * vec2<u32>(2246822519u,3266489917u);
        let dither = f32((seed.x ^ seed.y) & 1023u) / 1023.0;
        let weaveWeight = smoothstep(0.54,0.86,fabric.y)*smoothstep(0.16,0.38,layer.w);
        let weaveNoise = select(0.,weaveWeight*0.052,parallel);
        rgb += vec3<f32>((dither - 0.5) * (0.014 + weaveNoise));
    }
    if (!world_sky && camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, alpha);
}
