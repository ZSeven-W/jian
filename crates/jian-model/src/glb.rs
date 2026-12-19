use super::*;
use crate::geometry::Geometry;
use base64::{engine::general_purpose::STANDARD, Engine};
use image::ImageEncoder;
use jian_ui::scene3d::Mat4;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
}

impl Writer {
    fn view(&mut self, data: &[u8]) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(data);
        self.views
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":data.len()}));
        self.views.len() - 1
    }
    fn accessor(&mut self, bytes: &[u8], n: usize, ty: &str, component: u32) -> usize {
        let view = self.view(bytes);
        self.accessors
            .push(json!({"bufferView":view,"componentType":component,"count":n,"type":ty}));
        self.accessors.len() - 1
    }
    fn floats<const N: usize>(&mut self, values: &[[f32; N]], ty: &str) -> usize {
        let raw = values
            .iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>();
        self.accessor(&raw, values.len(), ty, 5126)
    }
    fn material(&mut self, p: &Part) -> Result<usize, String> {
        let c = p
            .color
            .strip_prefix('#')
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("expected #RRGGBB")?;
        let [r, g, b] = [0, 2, 4].map(|i| {
            let x = u8::from_str_radix(&c[i..i + 2], 16).unwrap() as f32 / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        });
        let mut surface =
            json!({"baseColorFactor":[r,g,b,1.0],"metallicFactor":0.0,"roughnessFactor":0.74});
        let data = match (&p.image, p.pattern) {
            (Some(_), Some(_)) => return Err("choose either pattern or image".into()),
            (Some(encoded), None) => Some(STANDARD.decode(encoded).map_err(|e| e.to_string())?),
            (_, Some(pattern)) => Some(pattern_png(pattern)?),
            _ => None,
        };
        if let Some(data) = data {
            let mime = match image::guess_format(&data).map_err(|e| e.to_string())? {
                image::ImageFormat::Png => "image/png",
                image::ImageFormat::Jpeg => "image/jpeg",
                _ => return Err("embedded image must be PNG or JPEG".into()),
            };
            let view = self.view(&data);
            let i = self.images.len();
            self.images.push(json!({"bufferView":view,"mimeType":mime}));
            self.textures.push(json!({"source":i}));
            surface["baseColorTexture"] = json!({"index":i});
        }
        self.materials
            .push(json!({"name":p.id,"pbrMetallicRoughness":surface,"doubleSided":true}));
        Ok(self.materials.len() - 1)
    }

    fn primitive(
        &mut self,
        p: &Part,
        joint: usize,
        parent: usize,
        world: Mat4,
        mut g: Geometry,
    ) -> Result<Value, String> {
        let material = self.material(p)?;
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        let mut weights = vec![];
        let mut joints = vec![];
        for pos in &mut g.positions {
            let blend = p.blend_parent * (0.5 - (pos[1] - p.offset[1]) / p.size[1]).clamp(0., 1.);
            weights.push([1. - blend, blend, 0., 0.]);
            joints.extend(
                [
                    if blend < 1. { joint as u16 } else { 0 },
                    if blend > 0. { parent as u16 } else { 0 },
                    0,
                    0,
                ]
                .into_iter()
                .flat_map(u16::to_le_bytes),
            );
            let v = world.transform_point3((*pos).into());
            low = low.min(v);
            high = high.max(v);
            *pos = v.to_array();
        }
        let first_attribute = self.views.len();
        let xyz = self.floats(&g.positions, "VEC3");
        self.accessors[xyz]["min"] = json!(low.to_array());
        self.accessors[xyz]["max"] = json!(high.to_array());

        let joint_indices = self.accessor(&joints, weights.len(), "VEC4", 5123);
        let weights = self.floats(&weights, "VEC4");
        let mut attributes = json!({"POSITION":xyz,"JOINTS_0":joint_indices,"WEIGHTS_0":weights});
        if p.image.is_some() || p.pattern.is_some() || !p.uv.is_empty() {
            attributes["TEXCOORD_0"] = json!(self.floats(&g.uv, "VEC2"));
        }
        if !g.normals.is_empty() {
            for n in &mut g.normals {
                *n = world
                    .transform_vector3((*n).into())
                    .normalize_or_zero()
                    .to_array();
            }
            attributes["NORMAL"] = json!(self.floats(&g.normals, "VEC3"));
        }
        for view in &mut self.views[first_attribute..] {
            view["target"] = json!(34962);
        }
        let indices = self.accessor(
            &g.indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<_>>(),
            g.indices.len(),
            "SCALAR",
            5125,
        );
        self.views.last_mut().unwrap()["target"] = json!(34963);
        Ok(json!({"attributes":attributes,"indices":indices,"material":material}))
    }

    fn animation(&mut self, clip: &Animation, ids: &HashMap<&str, usize>) -> Result<Value, String> {
        let mut samplers = vec![];
        let mut channels = vec![];
        let mut targets = HashSet::new();
        if clip.tracks.is_empty() {
            return Err("empty animation".into());
        }
        for track in &clip.tracks {
            let node = *ids
                .get(track.part.as_str())
                .ok_or_else(|| format!("unknown animated part {}", track.part))?;
            let keys = &track.keys;
            if keys.is_empty()
                || keys[0][0] < 0.
                || keys.windows(2).any(|pair| pair[0][0] >= pair[1][0])
                || keys
                    .iter()
                    .flatten()
                    .any(|x| !x.is_finite() || x.abs() > 1e6)
            {
                return Err(format!("invalid keys on {}", track.part));
            }
            let times: Vec<_> = keys.iter().map(|k| [k[0]]).collect();
            let input = self.floats(&times, "SCALAR");
            self.accessors[input]["min"] = json!(times[0]);
            self.accessors[input]["max"] = json!(times.last());
            let xyz: Vec<_> = keys.iter().map(|&[_, x, y, z]| [x, y, z]).collect();
            let (path, output) = match track.channel {
                Channel::Rotate => (
                    "rotation",
                    self.floats(
                        &xyz.iter()
                            .map(|&v| rotation(v).to_array())
                            .collect::<Vec<_>>(),
                        "VEC4",
                    ),
                ),
                Channel::Translate => ("translation", self.floats(&xyz, "VEC3")),
                Channel::Scale => ("scale", self.floats(&xyz, "VEC3")),
            };
            if !targets.insert((node, path)) {
                return Err("duplicate animation channel".into());
            }
            channels.push(json!({"sampler":samplers.len(),"target":{"node":node,"path":path}}));
            samplers.push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
        }
        Ok(json!({"name":clip.name,"samplers":samplers,"channels":channels}))
    }
}

fn pattern_png(pattern: Pattern) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    for y in 0..128i32 {
        for x in 0..128i32 {
            let value = match pattern {
                Pattern::Checks => {
                    if (x / 16 + y / 16) % 2 == 0 {
                        255
                    } else {
                        144
                    }
                }
                Pattern::Stripes => {
                    if y % 24 < 8 {
                        131
                    } else {
                        255
                    }
                }
                Pattern::Dots => {
                    if (x % 24 - 12).pow(2) + (y % 24 - 12).pow(2) < 26 {
                        134
                    } else {
                        255
                    }
                }
                Pattern::Wood => {
                    (219. + 24. * (y as f32 * 0.8 + (x as f32 * 0.11).sin()).sin()) as u8
                }
            };
            data.extend([value, value, value, 255]);
        }
    }
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&data, 128, 128, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

pub fn compile(recipe: &Recipe) -> Result<Vec<u8>, String> {
    let parts = &recipe.parts;
    let n = parts.len();
    if !(1..=256).contains(&n) || recipe.name.trim().is_empty() {
        return Err("name and 1..256 parts required".into());
    }
    let mut ids = HashMap::new();
    for (i, p) in parts.iter().enumerate() {
        if p.id.trim().is_empty() || ids.insert(p.id.as_str(), i).is_some() {
            return Err(format!("empty or duplicate part id {:?}", p.id));
        }
        if p.at
            .iter()
            .chain(&p.rotate)
            .chain(&p.offset)
            .chain(&p.size)
            .any(|x| !x.is_finite() || x.abs() > 1e4)
            || p.size.iter().any(|&v| v <= 0.)
            || !(0.0..=1.).contains(&p.blend_parent)
        {
            return Err(format!("{}: invalid transform or skin weight", p.id));
        }
    }
    let mut children = vec![Vec::new(); n + 1];
    let mut parents = vec![];
    let mut nodes = vec![];
    let mut globals = vec![Mat4::IDENTITY; n + 1];
    for (i, p) in parts.iter().enumerate() {
        let parent = match p.parent.as_deref() {
            None => n,
            Some(name) => *ids
                .get(name)
                .ok_or_else(|| format!("{}: missing parent {name}", p.id))?,
        };
        children[parent].push(i);
        parents.push(parent);
        let q = rotation(p.rotate);
        nodes.push(json!({"name":p.id,"translation":p.at,"rotation":q.to_array()}));
        globals[i] = Mat4::from_rotation_translation(q, p.at.into());
    }
    nodes.push(json!({"name":"Skeleton"}));
    let mut stack = vec![n];
    let mut seen = 0;
    while let Some(parent) = stack.pop() {
        seen += 1;
        if !children[parent].is_empty() {
            nodes[parent]["children"] = json!(children[parent]);
        }
        for &i in &children[parent] {
            globals[i] = globals[parent] * globals[i];
            stack.push(i);
        }
    }
    if seen != n + 1 {
        return Err("cycle in part hierarchy".into());
    }
    let mut out = Writer::default();
    let mut primitives = vec![];
    let mut vertex_count = 0;
    for (i, p) in parts.iter().enumerate() {
        if p.kind == Shape::Group {
            continue;
        }
        let geometry = Geometry::new(p).map_err(|e| format!("{}: {e}", p.id))?;
        vertex_count += geometry.positions.len();
        if vertex_count > 300000 {
            return Err("model exceeds 300000 vertices".into());
        }
        primitives.push(
            out.primitive(p, i, parents[i], globals[i], geometry)
                .map_err(|e| format!("{}: {e}", p.id))?,
        );
    }
    if primitives.is_empty() {
        return Err("at least one visible part required".into());
    }
    let ibm = out.floats(
        &globals
            .iter()
            .map(|m| m.inverse().to_cols_array())
            .collect::<Vec<_>>(),
        "MAT4",
    );
    nodes.push(json!({"name":recipe.name,"mesh":0,"skin":0}));
    let mut clips = vec![];
    let mut names = HashSet::new();
    for clip in &recipe.clips {
        if clip.name.trim().is_empty() || !names.insert(&clip.name) {
            return Err("invalid or duplicate clip name".into());
        }
        clips.push(out.animation(clip, &ids)?);
    }
    let mut doc = json!({
        "asset":{"version":"2.0","generator":"Jian Model"},
        "scene":0,"scenes":[{"nodes":[n,n+1]}],"nodes":nodes,
        "skins":[{"skeleton":n,"joints":(0..=n).collect::<Vec<_>>(),"inverseBindMatrices":ibm}],
        "meshes":[{"name":recipe.name,"primitives":primitives}],"materials":out.materials,
        "buffers":[{"byteLength":out.bytes.len()}],"bufferViews":out.views,"accessors":out.accessors
    });
    if !clips.is_empty() {
        doc["animations"] = json!(clips);
    }
    if !out.images.is_empty() {
        doc["images"] = json!(out.images);
        doc["textures"] = json!(out.textures);
    }
    let mut header = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while !header.len().is_multiple_of(4) {
        header.push(b' ');
    }
    while !out.bytes.len().is_multiple_of(4) {
        out.bytes.push(0);
    }
    let mut glb = b"glTF".to_vec();
    for i in [
        2,
        (28 + header.len() + out.bytes.len()) as u32,
        header.len() as u32,
    ] {
        glb.extend(i.to_le_bytes());
    }
    glb.extend(b"JSON");
    glb.extend(header);
    glb.extend((out.bytes.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(out.bytes);
    Ok(glb)
}
