use super::*;
#[derive(Clone)]
pub(crate) struct StencilClipEntry {
    pub segments: Vec<PathSeg>,
    pub fill_rule: FillRule,
    pub transform: Affine2D,
}

#[derive(Clone)]
pub(super) struct SavedState {
    pub(super) transform: Affine2D,
    pub(super) analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
    pub(super) stencil_depth: usize,
}

pub(crate) enum ActiveLayerKind {
    Composite {
        opacity: f32,
        blend_mode: BlendMode,
    },
    /// Top-level composite layer batched into the shared root-sized `ScratchBatch`.
    ScratchComposite {
        layer_rect: (u32, u32, u32, u32),
        opacity: f32,
        blend_mode: BlendMode,
        scratch_dirty: DirtyState,
    },
    Blur {
        sigma: f32,
    },
    BackdropBlur,
    MaskSource {
        mode: MaskMode,
    },
}

pub(crate) struct ActiveLayer {
    pub kind: ActiveLayerKind,
    pub texture: TransientTexture,
    /// Root-space pixel bounding box `(x, y, width, height)` of this layer.
    pub bbox: (u32, u32, u32, u32),
    /// Whether this layer's transient texture still needs a `LoadOp::Clear`.
    pub needs_clear: bool,
    pub saved_transform: Affine2D,
    pub saved_stencil_stack: Vec<StencilClipEntry>,
    pub saved_analytic_clip: Option<(Affine2D, RectF, CornerRadii)>,
    pub saved_pending: Vec<PendingDraw>,
    pub saved_dirty: DirtyState,
}
