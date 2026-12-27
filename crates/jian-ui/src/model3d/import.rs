use super::*;
use crate::scene3d::{decode_texture, Texture3d, Wrap3d};
use base64::{engine::general_purpose::STANDARD, Engine};
use gltf::{
    accessor::{DataType as Ty, Dimensions as Dim},
    animation::util::ReadOutputs,
    mesh::Mode,
    texture::{MagFilter, WrappingMode},
    Gltf, Semantic,
};

const BUDGET: usize = 128 * 1024 * 1024;
fn resource(
    uri: &str,
    resolve: &mut impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (prefix, content) = data.split_once(',').ok_or("bad data URI")?;
        if !prefix.ends_with(";base64") {
            return Err("expected base64 data URI".into());
        }
        STANDARD.decode(content).map_err(|e| e.to_string())
    } else {
        resolve(uri)
    }
}

impl Model3d {
    /// GLB and glTF with embedded buffers and images. No filesystem or network access.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::from_bytes_with(bytes, |uri| {
            Err(format!("missing external resource: {uri}"))
        })
    }
    /// Resolve external buffers/images using application-supplied bytes.
    pub fn from_bytes_with(
        bytes: &[u8],
        mut resolve: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        if bytes.len() > BUDGET {
            return Err("asset too large".into());
        }
        let Gltf {
            document: doc,
            mut blob,
        } = Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut remaining = BUDGET;
        let mut buffers = vec![];
        for buffer in doc.buffers() {
            let buf = match buffer.source() {
                gltf::buffer::Source::Bin => blob.take().ok_or("missing binary chunk")?,
                gltf::buffer::Source::Uri(uri) => resource(uri, &mut resolve)?,
            };
            if buf.len() < buffer.length() {
                return Err("truncated buffer".into());
            }
            remaining = remaining
                .checked_sub(buf.len())
                .ok_or("buffer budget exceeded")?;
            buffers.push(buf);
        }
        let data = |b: gltf::Buffer<'_>| buffers.get(b.index()).map(Vec::as_slice);
        let view_bytes = |v: gltf::buffer::View<'_>| {
            let end = v.offset().checked_add(v.length())?;
            data(v.buffer())?.get(v.offset()..end)
        };
        for v in doc.views() {
            view_bytes(v).ok_or("buffer view out of range")?;
        }
        for a in doc.accessors() {
            let v = a.view().ok_or("accessor without a buffer view")?;
            if a.sparse().is_some() {
                return Err("sparse accessors are unsupported".into());
            }
            let stride = v.stride().unwrap_or(a.size());
            if a.count() == 0
                || a.count() > 4_000_000
                || stride < a.size()
                || stride
                    .checked_mul(a.count() - 1)
                    .and_then(|n| n.checked_add(a.offset()))
                    .and_then(|n| n.checked_add(a.size()))
                    .is_none_or(|end| end > v.length())
            {
                return Err("invalid accessor bounds".into());
            }
        }
        let mut images = vec![];
        for img in doc.images() {
            let tex = match img.source() {
                gltf::image::Source::View { view, .. } => Texture3d::streamed(
                    view_bytes(view).ok_or("bad image view")?.to_vec(),
                    decode_texture,
                )?,
                gltf::image::Source::Uri { uri, .. } => {
                    Texture3d::streamed(resource(uri, &mut resolve)?, decode_texture)?
                }
            };
            let [w, h] = tex.size();
            remaining = remaining
                .checked_sub(w as usize * h as usize * 4)
                .ok_or("texture budget exceeded")?;
            images.push(tex);
        }
        let mut nodes = vec![];
        for n in doc.nodes() {
            let (t, r, s) = n.transform().decomposed();
            let local = Local {
                translation: t.into(),
                scale: s.into(),
                rotation: Quat::from_array(r).normalize(),
            };
            if !local.translation.is_finite()
                || !local.rotation.is_finite()
                || !local.scale.is_finite()
            {
                return Err("invalid node transform".into());
            }
            nodes.push(Node {
                name: n.name().unwrap_or("").into(),
                local,
                parent: None,
            });
        }
        if nodes.len() > 65536 {
            return Err("too many nodes".into());
        }
        let mut children = vec![vec![]; nodes.len()];
        for n in doc.nodes() {
            for c in n.children() {
                if nodes[c.index()].parent.replace(n.index()).is_some() {
                    return Err("multiple parents".into());
                }
                children[n.index()].push(c.index());
            }
        }
        let mut order: Vec<_> = (0..nodes.len())
            .filter(|&i| nodes[i].parent.is_none())
            .collect();
        let mut active = vec![false; nodes.len()];
        if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
            for n in scene.nodes() {
                active[n.index()] = true;
            }
        } else {
            active.fill(true);
        }
        let mut i = 0;
        while i < order.len() {
            let parent = order[i];
            for &child in &children[parent] {
                active[child] |= active[parent];
                order.push(child);
            }
            i += 1;
        }
        if order.len() != nodes.len() {
            return Err("node cycle".into());
        }
        let mut skins = vec![];
        for skin in doc.skins() {
            let joints: Vec<_> = skin.joints().map(|j| j.index()).collect();
            let inverse: Vec<_> = if let Some(acc) = skin.inverse_bind_matrices() {
                if acc.size() != 64 || acc.count() != joints.len() {
                    return Err("invalid inverse bind matrices".into());
                }
                skin.reader(data)
                    .read_inverse_bind_matrices()
                    .ok_or("missing bind matrices")?
                    .map(|m| Mat4::from_cols_array_2d(&m))
                    .collect()
            } else {
                vec![Mat4::IDENTITY; joints.len()]
            };
            if joints.is_empty() || inverse.iter().any(|m| !m.is_finite()) {
                return Err("invalid skin".into());
            }
            skins.push(Skin {
                joints: joints.into_iter().zip(inverse).collect(),
            });
        }
        let mut parts = vec![];
        for n in doc.nodes().filter(|n| active[n.index()]) {
            let Some(mesh) = n.mesh() else { continue };
            for p in mesh.primitives() {
                if p.mode() != Mode::Triangles {
                    return Err("only triangle lists are supported".into());
                }
                if p.indices().is_some_and(|a| {
                    a.dimensions() != Dim::Scalar
                        || !matches!(a.data_type(), Ty::U8 | Ty::U16 | Ty::U32)
                }) {
                    return Err("invalid triangle indices".into());
                }
                for (semantic, accessor) in p.attributes() {
                    let (kind, dim) = (accessor.data_type(), accessor.dimensions());
                    let valid = match semantic {
                        Semantic::Positions | Semantic::Normals => {
                            dim == Dim::Vec3 && kind == Ty::F32
                        }
                        Semantic::Colors(_) => {
                            matches!(dim, Dim::Vec3 | Dim::Vec4)
                                && match kind {
                                    Ty::F32 => !accessor.normalized(),
                                    Ty::U8 | Ty::U16 => accessor.normalized(),
                                    _ => false,
                                }
                        }
                        Semantic::Joints(_) => dim == Dim::Vec4 && matches!(kind, Ty::U8 | Ty::U16),
                        Semantic::Weights(_) => {
                            dim == Dim::Vec4 && matches!(kind, Ty::U8 | Ty::U16 | Ty::F32)
                        }
                        Semantic::TexCoords(_) => {
                            dim == Dim::Vec2 && matches!(kind, Ty::U8 | Ty::U16 | Ty::F32)
                        }
                        _ => true,
                    };
                    if !valid {
                        return Err(format!("invalid {semantic:?} attribute format"));
                    }
                }
                let reader = p.reader(data);
                let pos = p
                    .get(&gltf::Semantic::Positions)
                    .ok_or("missing positions")?;
                if pos.size() != 12 || pos.data_type() != gltf::accessor::DataType::F32 {
                    return Err("expected XYZ float positions".into());
                }
                let count = pos.count();
                if p.get(&Semantic::Colors(0))
                    .is_some_and(|a| a.count() != count)
                {
                    return Err("vertex color count mismatch".into());
                }
                let index_count = p.indices().map_or(count, |a| a.count());
                remaining = remaining
                    .checked_sub(count * 64 + index_count * 4)
                    .ok_or("geometry budget exceeded")?;
                let positions = reader
                    .read_positions()
                    .ok_or("invalid positions")?
                    .collect();
                let indices = reader
                    .read_indices()
                    .map_or_else(|| (0..count as u32).collect(), |v| v.into_u32().collect());
                let mut mesh = Mesh3d::new(positions, indices)?;
                if let Some(normals) = reader.read_normals() {
                    mesh = mesh.with_normals(normals.collect())?;
                }
                let material = p.material();
                let surface = material.pbr_metallic_roughness();
                let [r, g, b, a] = surface.base_color_factor();
                let encode = |x: f32| {
                    if x <= 0.0031308 {
                        12.92 * x
                    } else {
                        1.055 * x.powf(1. / 2.4) - 0.055
                    }
                };
                if let Some(colors) = reader.read_colors(0) {
                    // glTF vertex RGB is linear, while the vertex-tint stream
                    // stores display RGB. Its fourth byte controls strands, not
                    // glTF alpha. Never pass opaque alpha through as fur.
                    let channel = |v: f32| (255.0 * encode(v.clamp(0.0, 1.0))).round() as u8;
                    mesh = mesh.with_colors(
                        colors
                            .into_rgb_f32()
                            .map(|[r, g, b]| [channel(r), channel(g), channel(b), 0])
                            .collect(),
                    )?;
                }
                let color = Color {
                    r: encode(r),
                    g: encode(g),
                    b: encode(b),
                    a,
                };
                let cutoff = material.alpha_cutoff().unwrap_or(0.5);
                let mask = material.alpha_mode() == gltf::material::AlphaMode::Mask;
                if mask && a < cutoff {
                    continue;
                }
                if let Some(info) = surface.base_color_texture() {
                    let texture = info.texture();
                    let mut tex: Texture3d = images[texture.source().index()].clone();
                    let s = texture.sampler();
                    tex.wrap = [s.wrap_s(), s.wrap_t()].map(|v| match v {
                        WrappingMode::ClampToEdge => Wrap3d::Clamp,
                        WrappingMode::MirroredRepeat => Wrap3d::Mirror,
                        WrappingMode::Repeat => Wrap3d::Repeat,
                    });
                    tex.nearest = s.mag_filter() == Some(MagFilter::Nearest);
                    if mask {
                        tex.cutoff = if a > 0. { cutoff / a } else { 0. };
                    }
                    let uv = reader
                        .read_tex_coords(info.tex_coord())
                        .ok_or("missing texture coordinates")?;
                    mesh = mesh.with_uvs(uv.into_f32().collect())?.with_texture(tex)?;
                } else if let Some(uv) = reader.read_tex_coords(0) {
                    mesh = mesh.with_uvs(uv.into_f32().collect())?;
                }
                let binding = if let Some(skin) = n.skin() {
                    let len = skins[skin.index()].joints.len();
                    let joints: Vec<_> = reader
                        .read_joints(0)
                        .ok_or("missing JOINTS_0")?
                        .into_u16()
                        .collect();
                    let mut weights: Vec<_> = reader
                        .read_weights(0)
                        .ok_or("missing WEIGHTS_0")?
                        .into_f32()
                        .collect();
                    if joints.len() != count || weights.len() != count {
                        return Err("joint/weight count mismatch".into());
                    }
                    for (js, ws) in joints.iter().zip(&mut weights) {
                        let sum: f32 = ws.iter().sum();
                        if !sum.is_finite()
                            || sum <= 0.
                            || ws.iter().any(|&w| w < 0.)
                            || js
                                .iter()
                                .zip(ws.iter())
                                .any(|(&j, &w)| w > 0. && j as usize >= len)
                        {
                            return Err("invalid skin weights or joint index".into());
                        }
                        for w in ws {
                            *w /= sum;
                        }
                    }
                    Some(Binding {
                        skin: skin.index(),
                        weights,
                        joints,
                    })
                } else {
                    None
                };
                parts.push(Part {
                    name: material.name().or_else(|| n.name()).unwrap_or("").into(),
                    node: n.index(),
                    mesh,
                    color,
                    binding,
                });
            }
        }
        if parts.is_empty() {
            return Err("no triangle meshes in scene".into());
        }
        let mut clips = vec![];
        for animation in doc.animations() {
            let mut tracks = vec![];
            let mut duration = 0_f32;
            for channel in animation.channels() {
                let sampler = channel.sampler();
                use gltf::animation::Property as Path;
                let out = sampler.output();
                let valid = match channel.target().property() {
                    Path::MorphTargetWeights => continue,
                    Path::Rotation => {
                        out.dimensions() == Dim::Vec4 && !matches!(out.data_type(), Ty::U32)
                    }
                    Path::Translation | Path::Scale => {
                        out.dimensions() == Dim::Vec3 && out.data_type() == Ty::F32
                    }
                };
                if !valid {
                    return Err("invalid key data format".into());
                }
                remaining = remaining
                    .checked_sub(out.count() * 16 + sampler.input().count() * 4)
                    .ok_or("animation budget exceeded")?;
                if sampler.input().data_type() != Ty::F32
                    || sampler.input().dimensions() != Dim::Scalar
                {
                    return Err("invalid key times".into());
                }
                let reader = channel.reader(data);
                let times: Vec<_> = reader.read_inputs().ok_or("missing key times")?.collect();
                if times.is_empty()
                    || times.iter().any(|t| !t.is_finite() || *t < 0.)
                    || times.windows(2).any(|w| w[0] >= w[1])
                {
                    return Err("expected increasing finite key times".into());
                }
                let (property, keys): (Property, Vec<Vec4>) =
                    match reader.read_outputs().ok_or("missing key data")? {
                        ReadOutputs::Translations(v) => (
                            Property::Translation,
                            v.map(|p| Vec3::from(p).extend(0.)).collect(),
                        ),
                        ReadOutputs::Scales(v) => (
                            Property::Scale,
                            v.map(|p| Vec3::from(p).extend(0.)).collect(),
                        ),
                        ReadOutputs::Rotations(v) => {
                            (Property::Rotation, v.into_f32().map(Vec4::from).collect())
                        }
                        ReadOutputs::MorphTargetWeights(_) => continue,
                    };
                let interpolation = sampler.interpolation();
                let k = if interpolation == Interpolation::CubicSpline {
                    3
                } else {
                    1
                };
                if keys.len() != times.len() * k
                    || keys.iter().any(|v| !v.is_finite())
                    || (property == Property::Rotation
                        && keys
                            .iter()
                            .skip(k / 2)
                            .step_by(k)
                            .any(|v| v.length_squared() < 1e-12))
                {
                    return Err("invalid animation key data".into());
                }
                duration = duration.max(*times.last().unwrap());
                tracks.push(Track {
                    node: channel.target().node().index(),
                    property,
                    interpolation,
                    times,
                    keys,
                });
            }
            clips.push(Clip3d {
                name: animation.name().unwrap_or("").into(),
                duration,
                tracks,
            });
        }
        Ok(Self {
            nodes,
            order,
            parts,
            skins,
            clips,
        })
    }
}
