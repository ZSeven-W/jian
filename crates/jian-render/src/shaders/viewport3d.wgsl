override alpha_test: bool = true;

struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>, // direction toward the light, ambient
    eye: vec4<f32>,
    sun: mat4x4<f32>,
    fog: vec4<f32>,
    fog_end: vec4<f32>, // end distance, softbox, normal bias in world units, orthographic
}
@group(0) @binding(0) var<uniform> camera: Camera;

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

@vertex
fn vs_shadow(@location(0) p: vec3<f32>,
             @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
             @location(3) z: vec4<f32>) -> @builtin(position) vec4<f32> {
    return camera.sun * affine(x,y,z) * vec4<f32>(p, 1.0);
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

struct Fragment {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_occ: vec4<f32>, // world.xyz, occlusion
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>, // vertex color, strand coat
    @location(4) radiance: vec4<f32>, // display RGB, capture weight
    @location(5) @interpolate(flat, either) inst: u32,
}

// Rigid meshes keep their original vertex layout. Animated draws bind a
// palette in the vertex stage only (256 matrices fit a 16 KiB uniform block).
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
    // An inverse transpose preserves the sign even when the joint is mirrored.
    return (cof * n) * select(1.0, -1.0, dot(b[0], cof[0]) < 0.0);
}

@vertex
fn vs_shadow_skin(@location(0) p: vec3<f32>, @location(1) x: vec4<f32>,
                  @location(2) y: vec4<f32>, @location(3) z: vec4<f32>,
                  s: Skin) -> @builtin(position) vec4<f32> {
    let pos = skin_matrix(s) * vec4<f32>(p, 1.);
    return camera.sun * affine(x,y,z) * vec4<f32>(pos.xyz, 1.);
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

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    let world = in.world_occ.xyz;
    let occlusion = in.world_occ.w;
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let px = dpdx(world);
    let py = dpdy(world);
    let tx = dpdx(in.uv);
    let ty = dpdy(in.uv);

    let color = load_inst(in.inst, 0);
    let inst_meta = load_inst(in.inst, 3);
    let opacity = inst_meta.w - 2.0 * floor(inst_meta.w * 0.5);
    let surface = color.rgb * in.tint.rgb;
    // A negative instance value encodes an unlit texture and its cutoff.
    let unlit = color.a < 0.0;
    let cutoff = select(color.a, -1.0 - color.a, unlit);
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
    if (unlit) { return vec4<f32>(surface * texel.rgb, alpha); }

    let finish = load_inst(in.inst, 1);
    let layer = load_inst(in.inst, 2);
    let gain = inst_meta.z < 0.0;
    let wrap_val = select(inst_meta.z, -1.0 - inst_meta.z, gain);
    let fabric = vec4<f32>(inst_meta.x, inst_meta.y, wrap_val, select(0.0, 1.0, gain));

    let face = cross(px, py);
    let n = normalize(select(face, in.normal, dot(in.normal, in.normal) > 1e-16));
    var pore = 0.0;
    // Orthographic view rays are parallel. Recover the view axis from the
    // depth row so a moving part does not drag the studio highlights.
    let vp = camera.view_projection;
    let parallel = camera.fog_end.w > 0.5;
    let toward = normalize(select(camera.eye.xyz - world,
        -vec3<f32>(vp[0].z,vp[1].z,vp[2].z), parallel));
    let facing = dot(n, toward);
    var normal = select(-n, n, facing >= 0.0);
    // A posed, closed surface can have interpolated normals that turn
    // behind its visible tangent plane. A two-sided sign flip across that
    // line produces a dark island on thin skin folds. Roll toward the
    // visible geometric normal instead, only for scattering materials.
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
        var bump = textureSampleGrad(detail_map, tex_sampler, in.uv, tx, ty).xyz*2.0-1.0;
        let t = normalize(tangent);
        let b = cross(normal,t)*sign(dot(cross(normal,t),raw_b));
        // Measure both differential vectors in texels. UVs are normalized
        // independently on the two axes, including on packed strip atlases.
        let extent = vec2<f32>(textureDimensions(detail_map));
        let footprint = max(length(tx * extent), length(ty * extent));
        if (fabric.z > 0.0 && camera.fog_end.y > 0.5) {
            // Keep dimples on the bind UVs. Jitter each cell centre and
            // taper to zero inside the cell, before the wrap seam.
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
        if (camera.fog_end.y > 0.5) {
            // Broad source with a continuous terminator and a cool edge bounce.
            // Derive the frame from the view so highlights track a moving pose.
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
                // Approximate a wide source beneath a translucent dielectric.
                // Scatter red further into shadow, then cap the additive
                // grazing term. A white edge on every curved plane otherwise
                // overwhelms the albedo and the underlying cheek contour.
                let wrapRGB = smoothstep(vec3<f32>(-1.10,-0.89,-0.78),
                                         vec3<f32>(1.19,1.17,1.14),vec3<f32>(ndl));
                let skyFill = camera.light.w*(0.76+0.095*normal.y+0.095*nv);
                let shadeLight = mix(sunlight, 1., 0.16*(1.-sunlight));
                let scatter = vec3<f32>(skyFill)+shadeLight*(0.091+0.581*wrapRGB);
                let fresnel = pow(1.-clamp(nv,0.,1.),4.);
                let highlight = pow(nh, mix(88.,7.,rough));
                let glint = specularWeight*(0.19*highlight*sunlight + fresnel*0.042);
                let spill = base*max(0.,0.048*side+0.017*normal.y);
                // Micro-occlusion is applied to diffuse light before the
                // specular response. The sheen remains view dependent.
                let transmission = vec3<f32>(1.0) + pore * vec3<f32>(0.118,0.158,0.163);
                let skin = base * scatter * transmission + spill + vec3<f32>(glint);
                soft = mix(soft, skin, fabric.z);
            }
            // A directional highlight follows the UV weave on polished cloth.
            // Smooth beads without a tangent receive a round light and an iridescent rim.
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
            // A second diffuse bounce is tinted by the surface. Restrict
            // it to occluded areas and keep neutral finishes neutral.
            let albedo_peak = max(max(base.r,base.g),max(base.b,0.0001));
            let hue = mix(vec3<f32>(1.0),base/albedo_peak,smoothstep(0.06,0.4,albedo_peak));
            let reflected = mix(vec3<f32>(1.0),hue,0.84*(1.0-occlusion));
            energy = mix(soft*shade*reflected*reflected,energy,m) + base*finish.z*2.6*(1.0-m);
        }
        // Separate the cloth lobe from the clear top layer. Anisotropy
        // follows the material coordinates, including mirrored UV islands.
        let ao = occlusion * occlusion;
        if (fabric.y > 0.0 && dot(tangent,tangent)>1e-15) {
            let fiberT = normalize(tangent);
            let fiberB = cross(normal,fiberT);
            let stretch = 1.0 + 4.0*fabric.y;
            let hx = dot(fiberT,H)/stretch;
            let hy = dot(fiberB,H)*sqrt(stretch);
            let lobe = exp(-(hx*hx+hy*hy)/max(0.004,rough*rough*0.65))*nh;
            let fabric_spec = (0.12+3.6*f0)*mix(specularWeight,1.0,m)*lobe;
            // On paired longitudinal ribbons the tangent follows the
            // filament. Use a shifted, two-lobe cylindrical reflection.
            let th = dot(fiberT, H);
            let sigma = max(0.085, rough*0.35);
            let p = (th-0.080)/sigma;
            let s = (th+0.182)/(1.45*sigma);
            let strand_spec = specularWeight*(0.2+0.8*nh)*
                (vec3<f32>(0.33)*exp(-p*p)+sqrt(base)*0.38*exp(-s*s));
            energy += mix(fabric_spec, strand_spec, in.tint.a)*fabric.y*sunlight*ao;
        }
        if (layer.w>0.0) {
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
            let band = exp(-pow(abs(refl.y-0.36)/(0.045+0.34*cr),2.0));
            let coatEnv = sky*(1.0-0.72*cr)+vec3<f32>(band*4.0*(1.0-cr));
            energy = energy*(1.0-coat)+ao*(coat*coatEnv+vec3<f32>(layer.y*direct*sunlight*0.68));
        }
        // In an orthographic studio the two vertical light cards leave
        // narrow, tinted bands on woven satin. The underside receives only
        // attenuated bounce and the opposite card, not a mirror of the key.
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
    // The woven-cloth grain is unrelated to a strand's material. Keep
    // captured strand radiance intact, even for highly anisotropic hair.
    if (camera.fog_end.y > 0.5 && in.tint.a == 0.0 && fabric.z <= 0.0) {
        // Subtle matte grain. Pixel-locked to avoid noise flicker at rest.
        var seed = vec2<u32>(in.clip.xy);
        seed = ((seed >> vec2<u32>(4u)) ^ seed.yx) * vec2<u32>(2246822519u,3266489917u);
        let dither = f32((seed.x ^ seed.y) & 1023u) / 1023.0;
        let weaveWeight = smoothstep(0.54,0.86,fabric.y)*smoothstep(0.16,0.38,layer.w);
        let weaveNoise = select(0.,weaveWeight*0.052,parallel);
        // Fade the periodic thread above the sampling limit. Unfiltered
        // twists turn into moving bands across the curved inner wall.
        let axis = vec3<f32>(0.19,1.,0.02)*5.95;
        let thread = dot(world,axis);
        let phase = max(abs(dot(px,axis)),abs(dot(py,axis)));
        let amplitude = 1.0 - smoothstep(2.1,3.14,phase);
        let grain = fract(sin(dot(floor(world*1.55),vec3<f32>(19.39,45.27,23.11)))*1451.43)-0.5;
        let yarn = (sin(thread)*amplitude*0.01686+grain*0.060)*(0.43+0.57*clamp(rgb.r*2.318,0.,1.45));
        let fibers = smoothstep(0.44,0.60,fabric.y)*smoothstep(0.1,0.24,layer.w);
        rgb += mix(vec3<f32>((dither-0.5)*(0.014+weaveNoise)),
            vec3<f32>(1.,0.66,0.8)*fibers*yarn,in.radiance.a*(1.-fabric.w));
    }
    if (camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, alpha);
}
