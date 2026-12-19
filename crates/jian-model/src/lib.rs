//! Editable named parts for AI-assisted modeling. The interchange boundary is
//! standard GLB so the compiler can run separately from the shipping game.
use jian_ui::scene3d::{EulerRot, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod geometry;
mod glb;
#[cfg(not(target_arch = "wasm32"))]
pub mod preview;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub name: String,
    /// 1..256 uniquely named parts. Parents may appear in any order.
    pub parts: Vec<Part>,
    #[serde(default)]
    pub clips: Vec<Animation>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Group,
    #[default]
    Box,
    Sphere,
    Cylinder,
    Cone,
    Torus,
    Lathe,
    Mesh,
}

fn white() -> String {
    "#ffffff".into()
}
fn one() -> [f32; 3] {
    [1.; 3]
}
fn segments() -> usize {
    20
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub id: String,
    #[serde(default)]
    pub kind: Shape,
    #[serde(default)]
    pub parent: Option<String>,
    /// Local joint position, Y up. Camera looks toward -Z.
    #[serde(default)]
    pub at: [f32; 3],
    /// Local Euler XYZ in degrees.
    #[serde(default)]
    pub rotate: [f32; 3],
    /// Shift geometry relative to its pivot. Children use the pivot.
    #[serde(default)]
    pub offset: [f32; 3],
    /// XYZ dimensions. Does not rescale descendants.
    #[serde(default = "one")]
    pub size: [f32; 3],
    /// sRGB #RRGGBB
    #[serde(default = "white")]
    pub color: String,
    #[serde(default)]
    pub pattern: Option<Pattern>,
    /// Embedded PNG or JPEG encoded as base64. Multiplies color.
    #[serde(default)]
    pub image: Option<String>,
    /// 6..64 around a curved shape.
    #[serde(default = "segments")]
    pub segments: usize,
    /// Lathe cross-section pairs `[radius,y]`, bottom to top, in local units.
    #[serde(default)]
    pub profile: Vec<[f32; 2]>,
    /// Custom triangle mesh in local units.
    #[serde(default)]
    pub vertices: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
    #[serde(default)]
    pub uv: Vec<[f32; 2]>,
    /// Skin weight of the parent at the bottom, tapering to 0 at the top.
    #[serde(default)]
    pub blend_parent: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    Stripes,
    Checks,
    Dots,
    Wood,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Animation {
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Rotate,
    Translate,
    Scale,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub part: String,
    pub channel: Channel,
    /// `[seconds, x, y, z]` in ascending order, absolute local values. Rotations in degrees.
    pub keys: Vec<[f32; 4]>,
}

fn rotation([x, y, z]: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        x.to_radians(),
        y.to_radians(),
        z.to_radians(),
    )
}

impl Recipe {
    /// Compile a self-contained, textured and rigged GLB, then validate
    /// with the same decoder used by the game before accepting any edit.
    pub fn compile(&self) -> Result<Vec<u8>, String> {
        let bytes = glb::compile(self)?;
        jian_ui::scene3d::Model3d::from_bytes(&bytes)?;
        Ok(bytes)
    }
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() > 8 * 1024 * 1024 {
            return Err("recipe exceeds 8 MiB".into());
        }
        serde_json::from_slice(data).map_err(|e| e.to_string())
    }
}
