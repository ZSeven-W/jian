//! `RenderScene` — retained/rebuilt scene instruction stream supporting both
//! direct primitive submission (for `jian-ui::Element::paint`) and cached subtree
//! reuse (forward-compat §1.4), plus `PainterSceneAdapter` and `GpuRenderBackend`.

use crate::types::{
    Affine2D, AtlasSpritePrimitive, BlendMode, ClipShape, Color4, CustomShaderPrimitive,
    GlassParams, ImageQuadPrimitive, LinePrimitive, MaskMode, MeshGradientPrimitive, RectF,
    SdfQuadPrimitive, ShadowPrimitive, VectorPathPrimitive,
};

/// Single scene operation in painter's order.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneOp {
    // State stack
    Save,
    Restore,
    ConcatTransform(Affine2D),
    PushClip(ClipShape),

    // Tier-1 primitives
    SdfQuad(SdfQuadPrimitive),
    /// Contiguous solid primitives sharing paint and drawing state.
    SolidRects {
        items: std::sync::Arc<[(jian_widgets::Rect, f32)]>,
        color: Color4,
    },
    AnalyticShadow(ShadowPrimitive),
    AtlasSprite(AtlasSpritePrimitive),
    ImageQuad(ImageQuadPrimitive),
    /// Isolated color/depth pass, composited here in painter order.
    Viewport3d(RectF, std::sync::Arc<jian_widgets::scene3d::Scene3d>),
    CrispLine(LinePrimitive),

    // Tier-2 primitives
    VectorPath(VectorPathPrimitive),
    MeshGradient(MeshGradientPrimitive),
    CustomShader(CustomShaderPrimitive),

    // Tier-2 RenderPassGraph layers
    PushCompositeLayer {
        bounds: Option<RectF>,
        opacity: f32,
        blend_mode: BlendMode,
    },
    PushBlurLayer {
        bounds: Option<RectF>,
        sigma: f32,
    },
    PushBackdropBlurLayer {
        sigma: f32,
        /// Refract the blurred backdrop through this glass shape.
        glass: Option<GlassParams>,
    },
    PushMaskSourceLayer {
        mode: MaskMode,
    },
    PopLayer,

    /// Render `scene` into the retained offscreen layer `key` before this
    /// frame draws (see `crate::cached_layers`). Draws nothing in place.
    RenderLayer(Box<LayerRender>),
}

/// A retained offscreen layer (re)built at the start of the frame that
/// records it; drawn by an [`SceneOp::ImageQuad`] keyed
/// [`crate::cached_layer_image_key`].
#[derive(Debug, Clone)]
pub struct LayerRender {
    pub key: u64,
    pub width_px: u32,
    pub height_px: u32,
    /// Physical-pixel scene with its origin at the layer's top-left.
    pub scene: RenderScene,
}

impl PartialEq for LayerRender {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.width_px == other.width_px
            && self.height_px == other.height_px
            && self.scene.ops == other.scene.ops
    }
}

/// Reusable recorded subtree of scene operations that can be spliced into a
/// frame without re-building its ops (Program II §1.4 forward-compatibility).
#[derive(Debug, Clone, Default)]
pub struct CachedSubtree {
    pub id: u64,
    pub content_hash: u64,
    pub ops: Vec<SceneOp>,
}

/// Backend-neutral scene instruction list rendered by [`crate::GpuRenderer`].
#[derive(Debug, Clone)]
pub struct RenderScene {
    pub clear_color: Color4,
    pub ops: Vec<SceneOp>,
}

impl Default for RenderScene {
    fn default() -> Self {
        Self::new(Color4::TRANSPARENT)
    }
}

impl RenderScene {
    pub fn new(clear_color: Color4) -> Self {
        Self {
            clear_color,
            ops: Vec::new(),
        }
    }

    pub fn clear(&mut self, clear_color: Color4) {
        self.clear_color = clear_color;
        self.ops.clear();
    }

    pub fn ops(&self) -> &[SceneOp] {
        &self.ops
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub fn push(&mut self, op: SceneOp) {
        self.ops.push(op);
    }

    pub fn append_subtree(&mut self, subtree: &CachedSubtree) {
        self.ops.extend(subtree.ops.iter().cloned());
    }

    pub fn save(&mut self) {
        self.ops.push(SceneOp::Save);
    }

    pub fn restore(&mut self) {
        self.ops.push(SceneOp::Restore);
    }

    pub fn concat_transform(&mut self, affine: Affine2D) {
        self.ops.push(SceneOp::ConcatTransform(affine));
    }

    pub fn push_clip(&mut self, clip: ClipShape) {
        self.ops.push(SceneOp::PushClip(clip));
    }

    pub fn push_sdf_quad(&mut self, quad: SdfQuadPrimitive) {
        self.ops.push(SceneOp::SdfQuad(quad));
    }

    pub fn push_shadow(&mut self, shadow: ShadowPrimitive) {
        self.ops.push(SceneOp::AnalyticShadow(shadow));
    }

    pub fn push_sprite(&mut self, sprite: AtlasSpritePrimitive) {
        self.ops.push(SceneOp::AtlasSprite(sprite));
    }

    pub fn push_image(&mut self, img: ImageQuadPrimitive) {
        self.ops.push(SceneOp::ImageQuad(img));
    }

    pub fn push_line(&mut self, line: LinePrimitive) {
        self.ops.push(SceneOp::CrispLine(line));
    }

    pub fn push_path(&mut self, path: VectorPathPrimitive) {
        self.ops.push(SceneOp::VectorPath(path));
    }

    pub fn push_mesh_gradient(&mut self, mesh: MeshGradientPrimitive) {
        self.ops.push(SceneOp::MeshGradient(mesh));
    }

    pub fn push_custom_shader(&mut self, shader: CustomShaderPrimitive) {
        self.ops.push(SceneOp::CustomShader(shader));
    }

    pub fn push_composite_layer(
        &mut self,
        bounds: Option<RectF>,
        opacity: f32,
        blend_mode: BlendMode,
    ) {
        self.ops.push(SceneOp::PushCompositeLayer {
            bounds,
            opacity,
            blend_mode,
        });
    }

    pub fn push_blur_layer(&mut self, bounds: Option<RectF>, sigma: f32) {
        self.ops.push(SceneOp::PushBlurLayer { bounds, sigma });
    }

    pub fn push_backdrop_blur_layer(&mut self, sigma: f32) {
        self.ops
            .push(SceneOp::PushBackdropBlurLayer { sigma, glass: None });
    }

    pub fn push_glass_layer(&mut self, sigma: f32, glass: GlassParams) {
        self.ops.push(SceneOp::PushBackdropBlurLayer {
            sigma,
            glass: Some(glass),
        });
    }

    pub fn push_mask_source_layer(&mut self, mode: MaskMode) {
        self.ops.push(SceneOp::PushMaskSourceLayer { mode });
    }

    pub fn pop_layer(&mut self) {
        self.ops.push(SceneOp::PopLayer);
    }

    /// This scene recorded in logical px, scaled to a `dpi`-times larger
    /// physical target (a Retina window is `dpi == 2`). A scale of 1 (or a
    /// non-finite one) returns the scene unchanged.
    pub fn into_dpi_scaled(self, dpi: f32) -> RenderScene {
        if !dpi.is_finite() || (dpi - 1.0).abs() <= 1e-4 {
            return self;
        }
        let mut scaled = RenderScene::new(self.clear_color);
        scaled.save();
        scaled.concat_transform(Affine2D::scale(dpi, dpi));
        scaled.ops.extend(self.ops);
        scaled.restore();
        scaled
    }
}
