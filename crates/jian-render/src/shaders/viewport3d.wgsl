struct Camera {
    view_projection: mat4x4<f32>,
    light: vec4<f32>, // direction toward the light, ambient
    eye: vec4<f32>,
    sun: mat4x4<f32>,
    fog: vec4<f32>,
    fog_end: vec4<f32>, // end distance, softbox enable, reserved, reserved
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
    @location(6) opacity: f32,
    @location(7) layer: vec4<f32>, // specular, coat weight, coat roughness, sheen weight
    @location(8) fabric: vec2<f32>, // sheen roughness, anisotropy
    @location(9) tint: vec4<f32>, // vertex color, strand coat
}

@vertex
fn vs_main(@location(0) position: vec3<f32>,
           @location(1) x: vec4<f32>, @location(2) y: vec4<f32>,
           @location(3) z: vec4<f32>, @location(4) t: vec4<f32>,
           @location(5) color: vec4<f32>, @location(6) uv: vec2<f32>, @location(7) normal: vec3<f32>,
           @location(8) occlusion: f32, @location(9) finish: vec4<f32>,
           @location(10) opacity: f32, @location(11) layer: vec4<f32>,
           @location(12) fabric: vec2<f32>, @location(13) tint: vec4<f32>) -> Fragment {
    let world = mat4x4<f32>(x, y, z, t) * vec4<f32>(position, 1.0);
    // Cofactor matrix handles nonuniform scale without inverting singular transforms.
    let cofactor = mat3x3<f32>(cross(y.xyz,z.xyz),cross(z.xyz,x.xyz),cross(x.xyz,y.xyz));
    return Fragment(camera.view_projection * world, world.xyz, color, uv, cofactor * normal, occlusion, finish, opacity, layer, fabric, tint);
}

@fragment
fn fs_main(in: Fragment) -> @location(0) vec4<f32> {
    // Face normals derived after non-uniform scale, for two-sided flat shading.
    let texel = textureSample(albedo, tex_sampler, in.uv);
    let surface = in.color.rgb * in.tint.rgb;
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
    // Preserve the area covered by subpixel threads as the camera moves.
    // A solid cutout still tests its original, full-resolution silhouette.
    var alpha = in.opacity;
    if (cutoff > 0.0) {
        if (in.opacity < 1.0) {
            alpha *= texel.a;
        } else if (textureSampleLevel(albedo, tex_sampler, in.uv, 0.0).a < cutoff) {
            discard;
        }
    }
    if (unlit) {return vec4<f32>(surface * texel.rgb,alpha);}
    let toward = normalize(camera.eye.xyz - in.world);
    let facing = dot(n, toward);
    var normal = select(-n, n, facing >= 0.0);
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
    var rgb = surface * texel.rgb * light * in.occlusion;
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
        let base = pow(max(surface*texel.rgb,vec3<f32>(0.0)),vec3<f32>(2.2));
        let specularWeight = in.layer.x;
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
        var energy = lit*pow(in.occlusion,1.8)+base*in.finish.z*2.6;
        if (camera.fog_end.y > 0.5) {
            // Broad source with a continuous terminator and a cool edge bounce.
            // Derive the frame from the view so highlights track a moving pose.
            let ndl = dot(normal,L);
            let wrap = smoothstep(-0.80, 1.13, ndl);
            let dome = 0.46 + 0.14*normal.y + 0.43*nv;
            let light_field = dome*camera.light.w + (0.085 + 0.64*wrap)*sunlight;
            let tangent = normalize(cross(V,select(vec3<f32>(0.,1.,0.),vec3<f32>(1.,0.,0.),abs(V.y)>0.96)));
            let side = dot(normal,tangent);
            let edge = pow(1.0-nv,3.4)*(0.25+1.43*side*side+0.22*normal.y);
            let bounce_key = smoothstep(0.10,1.0,side*0.93+normal.y*0.39);
            let velvet = mix(0.013,0.73,clamp(dot(base,vec3<f32>(0.26,0.60,0.14)),0.,1.));
            let satin = pow(nh, mix(90.0,5.0,rough))*(0.004+0.34*velvet);
            let bounce = vec3<f32>(0.85,0.92,1.0)*max(edge,0.0)*velvet;
            var soft = base*light_field + satin*sunlight*specularWeight + bounce + bounce_key*bounce_key*velvet*0.19;
            // A directional highlight follows the UV weave on polished cloth.
            // Smooth beads without a tangent receive a round light and an iridescent rim.
            let gloss = specularWeight * (1.0 - smoothstep(0.17,0.38,rough));
            if (gloss > 0.0) {
                let highlight = pow(nh, 72.0);
                let fiber = px*ty.y-py*tx.y;
                if (dot(fiber,fiber)>1e-15 && in.finish.w>=0.0) {
                    let axis=normalize(fiber);
                    let anisotropy=exp(-18.0*pow(abs(dot(axis,H)),2.0))*pow(nh,7.0);
                    soft += gloss*(0.14*highlight+anisotropy*0.38)*(vec3<f32>(0.58)+base*0.42);
                } else {
                    let fringe=pow(1.0-nv,1.8);
                    let pearl=mix(vec3<f32>(0.62,0.76,1.0),vec3<f32>(1.0,0.68,0.59),skylight);
                    soft += gloss*(0.60*highlight+0.24*fringe*pearl);
                }
            }
            let shade = pow(in.occlusion, 1.6);
            // A second diffuse bounce is tinted by the surface. Restrict
            // it to occluded areas and keep neutral finishes neutral.
            let albedo_peak = max(max(base.r,base.g),max(base.b,0.0001));
            let hue = mix(vec3<f32>(1.0),base/albedo_peak,smoothstep(0.06,0.4,albedo_peak));
            let reflected = mix(vec3<f32>(1.0),hue,0.84*(1.0-in.occlusion));
            energy = mix(soft*shade*reflected*reflected,energy,m) + base*in.finish.z*2.6*(1.0-m);
        }
        // Separate the cloth lobe from the clear top layer. Anisotropy
        // follows the material coordinates, including mirrored UV islands.
        let ao = in.occlusion * in.occlusion;
        if (in.fabric.y > 0.0 && dot(tangent,tangent)>1e-15) {
            let fiberT = normalize(tangent);
            let fiberB = cross(normal,fiberT);
            let stretch = 1.0 + 4.0*in.fabric.y;
            let hx = dot(fiberT,H)/stretch;
            let hy = dot(fiberB,H)*sqrt(stretch);
            let lobe = exp(-(hx*hx+hy*hy)/max(0.004,rough*rough*0.65))*nh;
            energy += (0.12+3.6*f0)*mix(specularWeight,1.0,m)*in.fabric.y*lobe*sunlight*ao;
        }
        if (in.layer.w>0.0) {
            let nap = in.fabric.x;
            let tint = mix(vec3<f32>(1.0),sqrt(base),0.68);
            let fuzz = pow(clamp(1.0-nv,0.0,1.0),mix(6.0,1.1,nap));
            let reflection = pow(clamp(1.0-hv,0.0,1.0),mix(5.0,1.4,nap));
            let weight = in.layer.w*(1.0-m);
            energy = energy*(1.0-0.13*weight) + weight*tint*ao*
                (fuzz*(0.42+0.15*camera.light.w)+reflection*sunlight*diffuse);
        }
        if (in.layer.y>0.0) {
            let cr = in.layer.z;
            let fresnel = 0.04 + 0.96*pow(clamp(1.0-nv,0.0,1.0),5.0);
            let coat = in.layer.y*fresnel;
            let direct = pow(nh,mix(360.0,4.0,cr*cr))*(1.0-0.88*cr);
            let band = exp(-pow(abs(refl.y-0.36)/(0.045+0.34*cr),2.0));
            let coatEnv = sky*(1.0-0.72*cr)+vec3<f32>(band*4.0*(1.0-cr));
            energy = energy*(1.0-coat)+ao*(coat*coatEnv+vec3<f32>(in.layer.y*direct*sunlight*0.68));
        }
        let film = energy/(1.0+max(energy-0.70,vec3<f32>(0.0))*0.74);
        rgb = pow(max(film,vec3<f32>(0.0)),vec3<f32>(1.0/2.2));
    }
    if (camera.fog_end.y > 0.5) {
        // Subtle matte grain. Pixel-locked to avoid noise flicker at rest.
        var seed = vec2<u32>(in.clip.xy);
        seed = ((seed >> vec2<u32>(4u)) ^ seed.yx) * vec2<u32>(2246822519u,3266489917u);
        let dither = f32((seed.x ^ seed.y) & 1023u) / 1023.0;
        rgb += (dither-0.5)*0.014;
    }
    if (camera.fog_end.x > camera.fog.w) {
        let depth = distance(camera.eye.xyz,in.world);
        rgb = mix(rgb,camera.fog.rgb,smoothstep(camera.fog.w,camera.fog_end.x,depth)*0.80);
    }
    return vec4<f32>(rgb, alpha);
}
