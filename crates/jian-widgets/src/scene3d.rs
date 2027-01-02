//! Platform-neutral geometry shared by the GPU pass and pointer picking.
//! Right-handed world, +Y up. Screen coordinates are logical pixels, Y down.
pub use crate::texture3d::{Texture3d, Wrap3d};
use crate::{Color, Point2D, Rect};
pub use glam::{EulerRot, Mat3, Mat4, Quat, Vec3, Vec4};
mod bounds;
mod dual;
mod optics;
pub use optics::SurfaceOptics;
mod fibers;
mod loft;
mod radiance;
pub use radiance::RadianceViews;
mod shadow;
pub use shadow::stable_shadow_volume;
mod skin;
mod source;
pub use fibers::FiberCoat;
pub use skin::VertexWeights;
pub use source::MeshSource;
use std::sync::{Arc, OnceLock};

/// Perspective or orthographic camera. Angles are in radians. Depth is in WebGPU's 0..1 range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera3d {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y: f32,
    /// Vertical field in world units for a parallel projection.
    /// None retains the existing perspective field of view.
    pub orthographic_height: Option<f32>,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0., 0., 5.),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45_f32.to_radians(),
            orthographic_height: None,
            near: 0.05,
            far: 500.,
        }
    }
}

impl Camera3d {
    /// Returns None for a degenerate camera or viewport.
    pub fn view_projection(&self, aspect: f32) -> Option<Mat4> {
        let forward = (self.target - self.eye).try_normalize()?;
        let up = self.up.try_normalize()?;
        if forward.cross(up).length_squared() < 1e-10
            || !(aspect > 0.
                && aspect.is_finite()
                && self.near > 0.
                && self.far > self.near
                && self.far.is_finite()
                && self.fov_y > 0.
                && self.fov_y < std::f32::consts::PI)
        {
            return None;
        }
        let projection = match self.orthographic_height {
            None => Mat4::perspective_rh(self.fov_y, aspect, self.near, self.far),
            Some(height) => {
                let y = height * 0.5;
                let x = y * aspect;
                if !(x.is_finite() && x > 0. && y > 0.) {
                    return None;
                }
                Mat4::orthographic_rh(-x, x, -y, y, self.near, self.far)
            }
        };
        let vp = projection * Mat4::look_at_rh(self.eye, self.target, up);
        vp.is_finite().then_some(vp)
    }

    /// World-space span of the viewport through a point; use for handles
    /// and contact radii specified in logical pixels.
    pub fn vertical_span_at(&self, point: Vec3) -> f32 {
        self.orthographic_height.unwrap_or_else(|| {
            let depth = (point - self.eye).dot((self.target - self.eye).normalize_or_zero());
            2. * (self.fov_y * 0.5).tan() * depth
        })
    }

    /// Project a world-space anchor to a UI position. Does not test occlusion.
    pub fn project(&self, bounds: Rect, world: Vec3) -> Option<Point2D> {
        let vp = self.view_projection(bounds.size.x / bounds.size.y)?;
        let ndc = vp.project_point3(world);
        if !ndc.is_finite()
            || ndc.x.abs() > 1.
            || ndc.y.abs() > 1.
            || !(0.0..=1.0).contains(&ndc.z)
            || bounds.size.min_element() <= 0.
        {
            return None;
        }
        Some(bounds.origin + Point2D::new(1. + ndc.x, 1. - ndc.y) * 0.5 * bounds.size)
    }
}

/// Per-draw surface response. Texture colors use the same display RGB as
/// the widget; the optional normal map stores tangent-space XYZ in RGB.
#[derive(Debug, Clone, PartialEq)]
pub struct Finish3d {
    /// Uniform opacity, independent of a texture's binary cutout mask.
    pub opacity: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub emission: f32,
    pub normal_scale: f32,
    pub normal_map: Option<Texture3d>,
}

/// Extra lobes of a layered surface, in the unit interval. The defaults
/// retain the existing single-layer shading and require no new textures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reflectance3d {
    pub specular: f32,
    pub clearcoat: f32,
    pub coat_roughness: f32,
    pub sheen: f32,
    pub sheen_roughness: f32,
    pub anisotropy: f32,
}
impl Default for Reflectance3d {
    fn default() -> Self {
        Self {
            specular: 1.,
            clearcoat: 0.,
            coat_roughness: 0.15,
            sheen: 0.,
            sheen_roughness: 0.45,
            anisotropy: 0.,
        }
    }
}

type GpuPose = (Arc<[VertexWeights]>, Arc<[Mat4]>);

/// Immutable indexed triangles. Cloning shares both geometry and GPU buffers.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh3d {
    gpu_pose: Option<GpuPose>,
    bounds: (Vec3, Vec3),
    positions: Arc<[[f32; 3]]>,
    indices: Arc<[u32]>,
    uvs: Option<Arc<[[f32; 2]]>>,
    normals: Option<Arc<[[f32; 3]]>>,
    texture: Option<Texture3d>,
    finish: Option<Finish3d>,
    reflectance: Reflectance3d,
    diffusion: f32,
    optics: SurfaceOptics,
    radiance_gain: bool,
    occlusion: Option<Arc<[f32]>>,
    colors: Option<Arc<[[u8; 4]]>>,
    has_strands: bool,
    alpha_core: bool,
    radiance: Option<Arc<[[u8; 4]]>>,
    views: Option<RadianceViews>,
}

impl Mesh3d {
    /// Indices are triples into finite XYZ positions. Both faces are visible.
    pub fn new(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Result<Self, &'static str> {
        if indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || indices.len() > u32::MAX as usize
            || indices.iter().any(|&i| i as usize >= positions.len())
        {
            return Err("expected complete triangles with in-range indices");
        }
        if !positions.iter().flatten().all(|x| x.is_finite()) {
            return Err("mesh coordinates must be finite");
        }
        Ok(Self {
            gpu_pose: None,
            bounds: bounds::local(&positions),
            positions: positions.into(),
            indices: indices.into(),
            uvs: None,
            normals: None,
            texture: None,
            finish: None,
            reflectance: Reflectance3d::default(),
            diffusion: 0.,
            optics: SurfaceOptics::default(),
            radiance_gain: false,
            occlusion: None,
            colors: None,
            has_strands: false,
            alpha_core: false,
            radiance: None,
            views: None,
        })
    }

    /// Blend a broad, softly scattering dielectric response into studio
    /// lighting. Zero keeps the original opaque material response.
    pub fn with_diffusion(mut self, value: f32) -> Result<Self, &'static str> {
        if !(0.0..=1.).contains(&value) {
            return Err("diffusion must lie in 0..1");
        }
        self.diffusion = value;
        Ok(self)
    }

    pub fn diffusion(&self) -> f32 {
        self.diffusion
    }

    /// Interpret the optional radiance ring as relative display-space
    /// gain (128 is unity). The underlying material remains fully lit.
    pub fn with_radiance_gain(mut self, enabled: bool) -> Self {
        self.radiance_gain = enabled;
        self
    }

    pub fn radiance_gain(&self) -> bool {
        self.radiance_gain
    }

    pub fn reflectance(&self) -> Reflectance3d {
        self.reflectance
    }

    /// Configure dielectric reflection, clear lacquer, grazing cloth fibers
    /// and highlights along the UV tangent. Applied to meshes with a finish.
    pub fn with_reflectance(mut self, r: Reflectance3d) -> Result<Self, &'static str> {
        if [
            r.specular,
            r.clearcoat,
            r.coat_roughness,
            r.sheen,
            r.sheen_roughness,
            r.anisotropy,
        ]
        .into_iter()
        .any(|v| !(0.0..=1.).contains(&v))
        {
            return Err("reflectance parameters must lie in 0..1");
        }
        self.reflectance = r;
        Ok(self)
    }

    pub fn opacity(&self) -> f32 {
        self.finish.as_ref().map_or(1.0, |f| f.opacity)
    }

    /// Opt-in, immutable rest mesh with a per-instance joint palette.
    /// Bindings are checked once when the asset is loaded.
    pub fn bind_skin(
        mut self,
        weights: Arc<[VertexWeights]>,
        joints: usize,
    ) -> Result<Self, &'static str> {
        if joints == 0 || joints > 256 || weights.len() != self.positions.len() {
            return Err("invalid rig size");
        }
        if weights.iter().any(|w| {
            w.ids.iter().any(|j| *j as usize >= joints)
                || w.weights.iter().any(|v| !(0.0..=1.0).contains(v))
                || (w.weights.iter().sum::<f32>() - 1.).abs() > 1e-4
        }) {
            return Err("invalid joint weights");
        }
        self.gpu_pose = Some((weights, vec![Mat4::IDENTITY; joints].into()));
        Ok(self)
    }
    /// Copy a validated binding and pose between views of the same rest vertices.
    /// This keeps the receiving mesh's own material and normals.
    pub fn reuse_skin(&mut self, source: &Self) -> Result<(), &'static str> {
        if !Arc::ptr_eq(&self.positions, &source.positions) {
            return Err("different rest vertices");
        }
        self.gpu_pose = Some(source.gpu_pose.clone().ok_or("unbound mesh")?);
        Ok(())
    }

    /// Update only the pose. Bind vertices and GPU weight buffers remain shared.
    pub fn pose_skin(&mut self, pose: &[Mat4]) -> Result<(), &'static str> {
        let (_, palette) = self.gpu_pose.as_mut().ok_or("unbound mesh")?;
        if pose.len() != palette.len()
            || pose
                .iter()
                .any(|m| !m.is_finite() || !m.row(3).abs_diff_eq(Vec4::W, 1e-4))
        {
            return Err("invalid joint palette");
        }
        *palette = Arc::from(pose);
        Ok(())
    }
    /// Optional four-influence bindings and the current mesh-space palette.
    pub fn joints(&self) -> Option<(&[VertexWeights], &[Mat4])> {
        self.gpu_pose.as_ref().map(|(b, p)| (&**b, &**p))
    }
    /// Local center and half-extents, before any GPU skinning.
    pub fn local_bounds(&self) -> (Vec3, Vec3) {
        self.bounds
    }

    pub fn positions(&self) -> &[[f32; 3]] {
        &self.positions
    }
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }

    pub fn with_uvs(mut self, uvs: Vec<[f32; 2]>) -> Result<Self, &'static str> {
        if uvs.len() != self.positions.len() || !uvs.iter().flatten().all(|v| v.is_finite()) {
            return Err("expected one finite UV per vertex");
        }
        self.uvs = Some(uvs.into());
        Ok(self)
    }

    pub fn with_normals(mut self, normals: Vec<[f32; 3]>) -> Result<Self, &'static str> {
        if normals.len() != self.positions.len() || !normals.iter().flatten().all(|v| v.is_finite())
        {
            return Err("expected one finite normal per vertex");
        }
        self.normals = Some(normals.into());
        Ok(self)
    }

    pub fn with_texture(mut self, texture: Texture3d) -> Result<Self, &'static str> {
        if self.uvs.is_none() {
            return Err("texture requires UV coordinates");
        }
        if !(0.0..=1.0).contains(&texture.cutoff) {
            return Err("invalid alpha cutoff");
        }
        self.texture = Some(texture);
        Ok(self)
    }

    pub fn with_occlusion(mut self, visibility: Vec<f32>) -> Result<Self, &'static str> {
        if visibility.len() != self.positions.len()
            || visibility.iter().any(|v| !(0.0..=1.).contains(v))
        {
            return Err("expected one ambient visibility factor in 0..1 per vertex");
        }
        self.occlusion = Some(visibility.into());
        Ok(self)
    }
    pub fn occlusion(&self) -> Option<&[f32]> {
        self.occlusion.as_deref()
    }

    /// Optional calibrated display RGB and its blend weight at each vertex.
    /// These values are independent of albedo and never change the geometry.
    pub fn with_radiance(mut self, samples: Vec<[u8; 4]>) -> Result<Self, &'static str> {
        if samples.len() != self.positions.len() {
            return Err("expected one radiance sample per vertex");
        }
        self.views = None;
        self.radiance = Some(samples.into());
        Ok(self)
    }

    pub fn radiance(&self) -> Option<&[[u8; 4]]> {
        self.radiance.as_deref()
    }

    /// Tint every vertex. RGB is display color and multiplies the object's
    /// color. The fourth byte says how far the surface is a coat of strands:
    /// at 0 a normal facing away from the camera is mirrored, as on a sheet
    /// seen from behind; at 255 it bends to the silhouette, so a strand keeps
    /// the light of the skin it grows from.
    pub fn with_colors(mut self, colors: Vec<[u8; 4]>) -> Result<Self, &'static str> {
        if colors.len() != self.positions.len() {
            return Err("expected one color per vertex");
        }
        self.has_strands = colors.iter().any(|c| c[3] != 0);
        self.colors = Some(colors.into());
        Ok(self)
    }
    /// Cached when authoring the immutable tint stream, so a viewport
    /// never has to walk all vertices to decide its sampling density.
    pub fn has_strands(&self) -> bool {
        self.has_strands
    }
    pub fn colors(&self) -> Option<&[[u8; 4]]> {
        self.colors.as_deref()
    }
    pub fn finish(&self) -> Option<&Finish3d> {
        self.finish.as_ref()
    }
    pub fn with_finish(mut self, finish: Finish3d) -> Result<Self, &'static str> {
        if [
            finish.opacity,
            finish.metallic,
            finish.roughness,
            finish.emission,
        ]
        .into_iter()
        .any(|v| !(0.0..=1.).contains(&v))
            || !(0.0..=4.).contains(&finish.normal_scale)
            || (finish.normal_map.is_some() && self.uvs.is_none())
        {
            return Err("invalid finish or missing UVs");
        }
        self.finish = Some(finish);
        Ok(self)
    }
    pub fn texture(&self) -> Option<&Texture3d> {
        self.texture.as_ref()
    }
    pub fn uvs(&self) -> Option<&[[f32; 2]]> {
        self.uvs.as_deref()
    }
    pub fn normals(&self) -> Option<&[[f32; 3]]> {
        self.normals.as_deref()
    }

    /// Preserve topology, UVs and material while applying a deformed pose.
    pub fn with_positions(mut self, positions: Vec<[f32; 3]>) -> Result<Self, &'static str> {
        if positions.len() != self.positions.len()
            || !positions.iter().flatten().all(|v| v.is_finite())
        {
            return Err("invalid deformed positions");
        }
        self.bounds = bounds::local(&positions);
        self.positions = positions.into();
        Ok(self)
    }

    /// Shared unit cube centered at the origin, with separate UVs on all six faces.
    pub fn cube() -> Self {
        static CUBE: OnceLock<Mesh3d> = OnceLock::new();
        CUBE.get_or_init(|| {
            let mut vertices = Vec::new();
            let mut uvs = Vec::new();
            let mut indices = Vec::new();
            for face in [
                [1, 0, 2, 3],
                [4, 5, 7, 6],
                [0, 4, 6, 2],
                [5, 1, 3, 7],
                [0, 1, 5, 4],
                [6, 7, 3, 2],
            ] {
                let n = vertices.len() as u32;
                vertices
                    .extend(face.map(|i| [1, 2, 4].map(|b| if i & b == 0 { -0.5 } else { 0.5 })));
                uvs.extend([[0., 1.], [1., 1.], [1., 0.], [0., 0.]]);
                indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
            }
            Self::new(vertices, indices).unwrap().with_uvs(uvs).unwrap()
        })
        .clone()
    }
}

/// An opaque, flat-shaded mesh instance. Assign the same ID to parts of one game object.
#[derive(Debug, Clone, PartialEq)]
pub struct Object3d {
    pub id: u64,
    /// Transparent fragments of the same layer share a sort depth.
    /// Draw order within the group follows scene order. Opaque meshes ignore it.
    pub blend_group: Option<u64>,
    pub mesh: Mesh3d,
    pub transform: Mat4,
    /// RGB albedo. Alpha is ignored. Hide objects by removing them from the scene.
    pub color: Color,
}

impl Object3d {
    pub fn new(id: u64, mesh: Mesh3d, transform: Mat4, color: Color) -> Self {
        Self {
            id,
            blend_group: None,
            mesh,
            transform,
            color,
        }
    }

    pub fn cuboid(id: u64, center: Vec3, size: Vec3, color: Color) -> Self {
        Self::new(
            id,
            Mesh3d::cube(),
            Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center),
            color,
        )
    }

    /// The render and pick paths skip the same malformed transforms.
    pub fn is_affine(&self) -> bool {
        self.transform.is_finite() && self.transform.row(3) == glam::Vec4::W
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit3d {
    pub id: u64,
    pub triangle: usize,
    pub uv: Option<[f32; 2]>,
    pub position: Vec3,
    /// World-space face normal pointing toward the eye.
    pub normal: Vec3,
}

/// Dynamic point light or cone spotlight in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointLight3d {
    pub position: Vec3,
    pub color: Color,
    /// Luminous intensity multiplier (typical 0.5..12.0).
    pub intensity: f32,
    /// Smooth attenuation cutoff radius in world units (> 0).
    pub radius: f32,
    /// Optional cone direction for a spotlight (world unit vector).
    pub direction: Option<Vec3>,
    /// Cosine of outer spotlight cone angle (`<= -1.5` for omnidirectional point lights).
    pub outer_cos: f32,
    /// Cosine of inner full-intensity spotlight cone angle.
    pub inner_cos: f32,
}

impl PointLight3d {
    pub fn point(position: Vec3, color: Color, intensity: f32, radius: f32) -> Self {
        Self {
            position,
            color,
            intensity,
            radius,
            direction: None,
            outer_cos: -2.0,
            inner_cos: -2.0,
        }
    }

    pub fn spot(
        position: Vec3,
        direction: Vec3,
        color: Color,
        intensity: f32,
        radius: f32,
        outer_angle_rad: f32,
        inner_angle_rad: f32,
    ) -> Self {
        let outer = outer_angle_rad.clamp(0.02, std::f32::consts::PI).cos();
        let inner = inner_angle_rad
            .clamp(0.01, outer_angle_rad.clamp(0.02, std::f32::consts::PI))
            .cos();
        Self {
            position,
            color,
            intensity,
            radius,
            direction: Some(direction.normalize_or_zero()),
            outer_cos: outer,
            inner_cos: inner,
        }
    }
}

/// Procedural skybox and hemisphere IBL reflection parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky3d {
    pub top: Color,
    pub horizon: Color,
    pub ground: Color,
    pub sun_color: Color,
    /// Angular size of the procedural solar disc in `1 - dot(dir, sun)` units (typical 0.002..0.06).
    pub sun_size: f32,
    /// Specular and indirect IBL reflection strength multiplier (typical 0.5..2.0).
    pub ibl_intensity: f32,
}

impl Default for Sky3d {
    fn default() -> Self {
        Self {
            top: Color::rgb_u8(28, 72, 148),
            horizon: Color::rgb_u8(152, 196, 232),
            ground: Color::rgb_u8(46, 44, 48),
            sun_color: Color::rgb_u8(255, 240, 206),
            sun_size: 0.012,
            ibl_intensity: 1.0,
        }
    }
}

/// Optional HDR tone mapping curve applied to 3D viewport lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tonemap3d {
    /// Legacy Jian 3D film curve (default; pixel-exact with prior releases).
    #[default]
    Legacy,
    /// ACES Filmic HDR tone mapping with configurable exposure.
    Aces,
}

/// A viewport with a transparent background (or optional procedural skybox). The light vector points toward the sun.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene3d {
    pub camera: Camera3d,
    pub light_direction: Vec3,
    /// Unlit fraction of the base color, clamped to 0..1.
    pub ambient: f32,
    /// Use a broad key and two soft edge lights on PBR surfaces.
    pub softbox: bool,
    /// Preview geometry with neutral diffuse lighting, independent of the paint.
    /// Mesh opacity, cut-out coverage, skinning and ambient occlusion remain active.
    pub clay: bool,
    /// Optional fixed directional-light shadow volume (world center, half width).
    /// Opaque meshes cast shadows. Cutout meshes receive them but do not cast.
    pub shadow: Option<(Vec3, f32)>,
    /// Optional fog color and start/end distances from the camera.
    pub fog: Option<(Color, f32, f32)>,
    /// Up to 8 dynamic point or spot lights evaluated in world space.
    pub point_lights: Vec<PointLight3d>,
    /// Optional procedural skybox & hemisphere IBL reflection override.
    pub sky: Option<Sky3d>,
    /// HDR tone mapping curve (`Legacy` by default for pixel-exact compatibility).
    pub tonemap: Tonemap3d,
    /// Linear exposure multiplier applied when `Tonemap3d::Aces` is active (default `1.0`).
    pub exposure: f32,
    /// Optional elapsed scene time in seconds for animated 3D shader effects.
    pub time: f32,
    pub objects: Vec<Object3d>,
}

impl Default for Scene3d {
    fn default() -> Self {
        Self {
            camera: Camera3d::default(),
            light_direction: Vec3::new(-0.45, 1., 0.6),
            ambient: 0.52,
            softbox: false,
            clay: false,
            shadow: None,
            fog: None,
            point_lights: Vec::new(),
            sky: None,
            tonemap: Tonemap3d::Legacy,
            exposure: 1.0,
            time: 0.0,
            objects: Vec::new(),
        }
    }
}

impl Scene3d {
    /// Nearest visible triangle on the camera ray through a logical UI point.
    /// Restrict the segment to the same near/far planes as the GPU.
    pub fn pick(&self, bounds: Rect, point: Point2D) -> Option<Hit3d> {
        if !bounds.contains(point) || bounds.size.min_element() <= 0. {
            return None;
        }
        let inverse = self
            .camera
            .view_projection(bounds.size.x / bounds.size.y)?
            .inverse();
        let p = (point - bounds.origin) / bounds.size;
        let ndc = Point2D::new(2. * p.x - 1., 1. - 2. * p.y);
        let start = inverse.project_point3(ndc.extend(0.));
        let forward = (self.camera.target - self.camera.eye).try_normalize()?;
        let ray = if self.camera.orthographic_height.is_some() {
            forward
        } else {
            (start - self.camera.eye).try_normalize()?
        };
        let mut closest = (self.camera.far - self.camera.near) / ray.dot(forward);
        let mut hit = None;
        for object in self
            .objects
            .iter()
            .filter(|o| o.is_affine() && o.mesh.opacity() > 0.)
        {
            // Picking happens on demand. Preserve rest geometry for the render
            // cache while testing the exact pose drawn by the vertex shader.
            let posed;
            let mesh = if let Some((weights, palette)) = object.mesh.joints() {
                let Ok(p) = object.mesh.skinned(weights, palette) else {
                    continue;
                };
                posed = p;
                &posed
            } else {
                &object.mesh
            };
            if !bounds::intersects(mesh.local_bounds(), object.transform, start, ray, closest) {
                continue;
            }
            let positions = mesh.positions();
            let vertex = |i: u32| {
                object
                    .transform
                    .transform_point3(positions[i as usize].into())
            };
            for (triangle, &[ia, b, c]) in object.mesh.indices.as_chunks::<3>().0.iter().enumerate()
            {
                let a = vertex(ia);
                let ab = vertex(b) - a;
                let ac = vertex(c) - a;
                let h = ray.cross(ac);
                let det = ab.dot(h);
                if det == 0. {
                    continue;
                }
                let s = start - a;
                let u = s.dot(h) / det;
                if !(0.0..=1.0).contains(&u) {
                    continue;
                }
                let q = s.cross(ab);
                let v = ray.dot(q) / det;
                let distance = ac.dot(q) / det;
                if v >= 0. && u + v <= 1. && distance >= 0. && distance < closest {
                    let uv = object.mesh.uvs().map(|uvs| {
                        let convert = |i: u32| Point2D::from(uvs[i as usize]);
                        (convert(ia) * (1. - u - v) + convert(b) * u + convert(c) * v).to_array()
                    });
                    if let (Some(uv), Some(tex)) = (uv, object.mesh.texture()) {
                        if !tex.visible(uv) {
                            continue;
                        }
                    }
                    closest = distance;
                    hit = Some(Hit3d {
                        id: object.id,
                        triangle,
                        uv,
                        position: start + ray * distance,
                        normal: ab.cross(ac).normalize_or_zero() * det.signum(),
                    });
                }
            }
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_diffusion_is_bounded_and_uses_shared_geometry() {
        let base = Mesh3d::cube();
        assert_eq!(base.diffusion(), 0.);
        let soft = base.clone().with_diffusion(0.93).unwrap();
        assert_eq!(soft.diffusion(), 0.93);
        assert_eq!(soft.positions().as_ptr(), base.positions().as_ptr());
        for x in [-0.01, 1.01, f32::NAN, f32::INFINITY] {
            assert!(base.clone().with_diffusion(x).is_err());
        }
    }

    #[test]
    fn strand_flag_tracks_replacement_and_radiance() {
        let base = Mesh3d::cube();
        let n = base.positions().len();
        assert!(!base.has_strands());
        let mut tint = vec![[120, 90, 70, 0]; n];
        tint[n - 1][3] = 255;
        let m = base
            .with_colors(tint)
            .unwrap()
            .with_radiance(vec![[0; 4]; n])
            .unwrap();
        assert!(m.has_strands());
        assert!(!m
            .clone()
            .with_colors(vec![[0; 4]; n])
            .unwrap()
            .has_strands());
        assert!(m.has_strands());
    }

    #[test]
    fn calibrated_radiance_keeps_geometry_and_base_colors_intact() {
        let base = Mesh3d::cube();
        let n = base.positions().len();
        assert!(base.clone().with_radiance(vec![[0; 4]; n - 1]).is_err());
        let samples = vec![[128, 64, 80, 240]; n];
        let lit = base.clone().with_radiance(samples.clone()).unwrap();
        assert!(base.radiance().is_none());
        assert_eq!(lit.radiance().unwrap(), samples.as_slice());
        assert_eq!(lit.colors(), base.colors());
        assert!(std::ptr::eq(lit.positions(), base.positions()));
        assert!(std::ptr::eq(lit.indices(), base.indices()));
    }

    #[test]
    fn orthographic_off_axis_picking_and_scale_match_at_every_depth() {
        let mut scene = Scene3d::default();
        scene.camera.orthographic_height = Some(6.);
        let rect = Rect::xywh(17., 23., 600., 300.);
        let screen = Point2D::new(417., 123.);
        for z in [-15., -2., 1.] {
            let p = Vec3::new(2., 1., z);
            assert!(scene.camera.project(rect, p).unwrap().distance(screen) < 0.001);
            assert_eq!(scene.camera.vertical_span_at(p), 6.);
            scene.objects.push(Object3d::cuboid(
                scene.objects.len() as u64,
                p,
                Vec3::splat(0.4),
                Color::RED,
            ));
            assert_eq!(
                scene.pick(rect, screen).unwrap().id,
                scene.objects.len() as u64 - 1
            );
        }
        assert!(scene.pick(rect, screen + Point2D::new(12., 0.)).is_none());
        for h in [0., -0.1, f32::NAN, f32::INFINITY] {
            scene.camera.orthographic_height = Some(h);
            assert!(scene.camera.view_projection(2.).is_none());
        }
    }

    #[test]
    fn reject_malformed_geometry_and_cameras() {
        assert!(Mesh3d::new(vec![[0.; 3]], vec![]).is_err());
        assert!(Mesh3d::new(vec![[0.; 3]], vec![0, 1, 2]).is_err());
        assert!(Mesh3d::new(vec![[f32::NAN; 3]], vec![0; 3]).is_err());
        for camera in [
            Camera3d {
                near: 0.,
                ..Default::default()
            },
            Camera3d {
                far: 0.01,
                ..Default::default()
            },
            Camera3d {
                up: Vec3::Z,
                ..Default::default()
            },
            Camera3d {
                eye: Vec3::ZERO,
                ..Default::default()
            },
            Camera3d {
                fov_y: f32::NAN,
                ..Default::default()
            },
        ] {
            assert!(camera.view_projection(1.).is_none());
        }
    }

    #[test]
    fn transformed_custom_mesh_projection_round_trip() {
        let mesh = Mesh3d::new(
            vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
            vec![0, 1, 2],
        )
        .unwrap();
        let center = Vec3::new(0.8, 0.5, -0.6);
        let rotation = Quat::from_rotation_y(0.7);
        let transform =
            Mat4::from_scale_rotation_translation(Vec3::new(1.8, 0.65, 1.), rotation, center);
        let scene = Scene3d {
            objects: vec![Object3d::new(123, mesh, transform, Color::RED)],
            ..Default::default()
        };
        let bounds = Rect::xywh(37., 19., 580., 213.);
        let p = scene.camera.project(bounds, center).unwrap();
        let hit = scene.pick(bounds, p).unwrap();
        assert_eq!(hit.id, 123);
        assert!(hit.position.distance(center) < 1e-4);
        assert!(hit.normal.distance(rotation * Vec3::Z) < 1e-4);
        assert!(scene.pick(bounds, Point2D::ZERO).is_none());
        assert!(scene.pick(bounds, bounds.origin).is_none());
        assert!(scene.pick(Rect::ZERO, Point2D::ZERO).is_none());
    }

    #[test]
    fn reject_hits_outside_depth_range() {
        let mut scene = Scene3d {
            camera: Camera3d {
                near: 1.,
                far: 5.,
                ..Default::default()
            },
            ..Default::default()
        };
        let bounds = Rect::xywh(0., 0., 100., 100.);
        for z in [4.6, -1., 6.] {
            let p = Vec3::Z * z;
            assert!(scene.camera.project(bounds, p).is_none());
            scene
                .objects
                .push(Object3d::cuboid(1, p, Vec3::splat(0.2), Color::RED));
        }
        assert!(scene.pick(bounds, Point2D::splat(50.)).is_none());
    }
}
