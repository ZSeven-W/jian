//! `jian-render` — Unified pure-Rust two-tier WGSL GPU renderer for Jian,
//! OpenPencil, and Zode.
//!
//! # Architecture
//! - **Zero Compute Shaders**: 100% compatible with WebGL2 and mobile GLES3.
//! - **Premultiplied sRGB Gamma-space blending**: never uses `*-Srgb` views.
//! - **Tier-1** instanced WGSL pipelines: `SdfQuad` (with `GradientRampAtlas` +
//!   IGN dither + >512 batch flush), `AnalyticShadow` (closed-form `erf`),
//!   `AtlasSprite` (`etagere`-packed `R8Unorm` with Gamma stem darkening +
//!   `Rgba8Unorm`), `ImageQuad` (5 fit modes + affine UV + 7-param color
//!   adjustments), and `CrispLine` (AA + dashed strokes).
//! - **Tier-2** pipelines: `VectorPathBatch` (`kurbo` + `lyon`, `4x MSAA`,
//!   8-bit nested GPU Stencil Clip stack), `MeshGradientBatch`, `CustomShaderPass`
//!   (WGSL + built-in `turbulence` + legacy SkSL -> GLSL 450 -> `naga` static
//!   safety guard), and `RenderPassGraph` (16 `BlendMode`s, `DstIn` Alpha &
//!   Luminance masks, Dual-Kawase blur & `BackdropBlur`).
//! - **Dual Adapters**: [`GpuRenderBackend`] (`jian_core::render::RenderBackend`)
//!   and [`PainterSceneAdapter`] (`jian_widgets::Painter`).

pub mod atlas;
pub mod backend_adapter;
pub mod cached_layers;
pub mod command_recorder;
pub mod custom_shader;
pub mod error;
mod flush;
mod flush_prepare;
mod frame_buffers;
mod glass_pass;
pub mod gradient_atlas;
pub mod image_cache;
pub mod offscreen;
pub mod painter_adapter;
mod painter_adapter_helpers;
mod painter_adapter_layers;
pub mod path_aa_fringe;
pub mod path_cache;
pub mod pipeline_types;
pub mod pipelines;
pub mod render_pass_graph;
pub mod renderer;
mod renderer_backdrop;
mod renderer_layer_clip;
mod renderer_layers;
mod renderer_prep;
mod renderer_sprites;
pub mod scene;
pub mod shader_guard;
pub mod sksl_compat;
pub mod tables;
pub mod text_engine;
mod text_engine_cache;
pub mod text_fallback;
mod two_gen_cache;
pub mod types;
mod viewport3d;
mod viewport_material;

pub use atlas::{AtlasEntry, GlyphAndIconAtlas};
pub use backend_adapter::{GpuRenderBackend, GpuSurface};
pub use cached_layers::cached_layer_image_key;
pub use command_recorder::SceneCommandRecorder;
pub use custom_shader::CustomShaderCache;
pub use error::RenderError;
pub use gradient_atlas::{GradientRampAtlas, GRADIENT_RAMP_ROWS, GRADIENT_RAMP_WIDTH};
pub use image_cache::GpuImageCache;
#[cfg(not(target_arch = "wasm32"))]
pub use offscreen::{render_draw_ops_rgba8, render_painter_rgba8};
pub use offscreen::{OffscreenConfig, OffscreenFrame, OffscreenRenderError, OffscreenRenderer};
pub use painter_adapter::PainterSceneAdapter;
pub use painter_adapter_layers::MAX_CACHED_LAYER_EDGE_PX;
pub use path_aa_fringe::{build_aa_fringe_mesh, plain_path_vertices, AaFringePolicy};
pub use path_cache::{
    oval_segments, parse_svg_path, parse_svg_path_in_rect, parse_svg_path_scaled,
    parse_svg_path_scaled_cached, polygon_segments, rounded_rect_segments, PathMesh, PathMeshCache,
};
pub use pipeline_types::PathVertex;
pub use renderer::GpuRenderer;
pub use scene::{CachedSubtree, LayerRender, RenderScene, SceneOp};
pub use shader_guard::{
    compile_legacy_sksl_to_wgsl, validate_and_audit_module, validate_and_audit_wgsl,
    ShaderAuditStats, MAX_CONST_LOOP_ITERATIONS, MAX_IR_EXPRESSIONS, MAX_SHADER_NODES_PER_FRAME,
};
pub use sksl_compat::{preprocess_sksl_to_glsl450, PreprocessedSksl, SkslUniformSlot};
pub use text_engine::JianTextEngine;
pub use text_fallback::{FallbackTextRasterizer, TextRasterizer};
pub use types::{
    Affine2D, AtlasSpritePrimitive, AtlasUpload, BlendMode, ClipShape, Color4, CornerRadii,
    CustomShaderPrimitive, CustomShaderSource, FillRule, GlassLobe, GlassParams, GradientStopF,
    ImageColorAdjustments, ImageFitMode, ImageQuadPrimitive, LinePrimitive, LinearGradientDef,
    MaskMode, MeshGradientPrimitive, PathSeg, QuadFill, RadialGradientDef, RectF, SdfQuadPrimitive,
    ShaderUniformBinding, ShadowKind, ShadowPrimitive, SpriteFormat, StrokeCap, StrokeJoin,
    StrokeStyle, VectorPathPrimitive,
};

#[cfg(test)]
mod shader_invariant_tests {
    use super::validate_and_audit_wgsl;

    #[test]
    fn clay_and_material_stages_share_the_vertex_contract() {
        let vert = include_str!("shaders/viewport3d_vert.wgsl");
        let material = include_str!("shaders/viewport3d.wgsl");
        let clay = include_str!("shaders/clay3d.wgsl");
        let optics = include_str!("shaders/optics3d.wgsl");
        for key in ["struct Fragment {", "struct Camera {"] {
            let contract =
                |shader: &'static str| shader.split_once(key).unwrap().1.split_once('}').unwrap().0;
            assert_eq!(contract(vert), contract(material));
            assert_eq!(contract(material), contract(clay));
            assert_eq!(contract(material), contract(optics));
        }
    }

    #[test]
    fn rectangular_detail_maps_measure_screen_derivatives_in_texels() {
        for shader in [
            include_str!("shaders/viewport3d.wgsl"),
            include_str!("shaders/viewport3d_lite.wgsl"),
            include_str!("shaders/optics3d.wgsl"),
        ] {
            let compact: String = shader.split_whitespace().collect();
            assert!(compact.contains("letextent=vec2<f32>(textureDimensions(detail_map));"));
            assert!(compact.contains("letfootprint=max(length(tx*extent),length(ty*extent));"));
        }
    }

    #[test]
    fn all_bundled_wgsl_shaders_are_valid_and_contain_zero_compute_shaders() {
        let shaders = [
            ("clay3d.wgsl", include_str!("shaders/clay3d.wgsl")),
            ("viewport3d.wgsl", include_str!("shaders/viewport3d.wgsl")),
            (
                "viewport3d_vert.wgsl",
                include_str!("shaders/viewport3d_vert.wgsl"),
            ),
            (
                "viewport3d_lite.wgsl",
                include_str!("shaders/viewport3d_lite.wgsl"),
            ),
            ("optics3d.wgsl", include_str!("shaders/optics3d.wgsl")),
            ("shadow3d.wgsl", include_str!("shaders/shadow3d.wgsl")),
            ("skybox3d.wgsl", include_str!("shaders/skybox3d.wgsl")),
            ("sdf_quad.wgsl", include_str!("shaders/sdf_quad.wgsl")),
            (
                "analytic_shadow.wgsl",
                include_str!("shaders/analytic_shadow.wgsl"),
            ),
            (
                "atlas_sprite.wgsl",
                include_str!("shaders/atlas_sprite.wgsl"),
            ),
            ("image_quad.wgsl", include_str!("shaders/image_quad.wgsl")),
            ("crisp_line.wgsl", include_str!("shaders/crisp_line.wgsl")),
            ("vector_path.wgsl", include_str!("shaders/vector_path.wgsl")),
            (
                "mesh_gradient.wgsl",
                include_str!("shaders/mesh_gradient.wgsl"),
            ),
            ("turbulence.wgsl", include_str!("shaders/turbulence.wgsl")),
            ("composite.wgsl", include_str!("shaders/composite.wgsl")),
            ("kawase_blur.wgsl", include_str!("shaders/kawase_blur.wgsl")),
            (
                "glass_refract.wgsl",
                include_str!("shaders/glass_refract.wgsl"),
            ),
        ];
        for (name, src) in shaders {
            assert!(
                !src.contains("@compute"),
                "shader {name} violates ZERO Compute Shaders invariant"
            );
            let res = validate_and_audit_wgsl(src);
            assert!(res.is_ok(), "shader {name} failed naga validation: {res:?}");
        }
    }
}
