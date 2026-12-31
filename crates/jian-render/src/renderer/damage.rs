//! Retain only simple UI frames. The stored MSAA image belongs to the host,
//! never to a rotating swapchain. A resize changes the view identity.
use super::*;
use crate::types::{ClipShape, QuadFill, SdfQuadPrimitive};

pub(super) struct History {
    view: wgpu::TextureView,
    size: (u32, u32),
    scene: RenderScene,
}

pub(super) struct Damage {
    pub scissor: (u32, u32, u32, u32),
    scale: f32,
    wash: SceneOp,
}

// Only the outer DPI transform may change coordinates. State changes,
// stencil, gradients (which may flush), and non-local effects use a full pass.
fn eligible(scene: &RenderScene) -> Option<f32> {
    if scene.clear_color.a != 1. || scene.ops.len() > 16_384 {
        return None;
    }
    let mut scale = 1.;
    let mut depth = 0usize;
    for (i, op) in scene.ops.iter().enumerate() {
        match op {
            SceneOp::Save => depth += 1,
            SceneOp::Restore => {
                depth = depth.checked_sub(1)?;
                if depth == 0 && scale != 1. && i + 1 != scene.ops.len() {
                    return None;
                }
            }
            SceneOp::ConcatTransform(m) if i == 1 && depth == 1 => {
                scale = m.0[0];
                if !(0.25..=8.).contains(&scale) || *m != Affine2D::scale(scale, scale) {
                    return None;
                }
            }
            SceneOp::PushClip(ClipShape::Rect(_)) => {}
            SceneOp::SdfQuad(q) if matches!(q.fill, QuadFill::Solid(_) | QuadFill::None) => {}
            SceneOp::AtlasSprite(s) if s.upload.is_some() => {}
            _ => return None,
        }
    }
    (depth == 0).then_some(scale)
}

// Physical bounds include the SDF vertex fringe, stroke and sample rounding.
fn bounds(op: &SceneOp, scale: f32) -> Option<[f32; 4]> {
    let (r, pad) = match op {
        SceneOp::SdfQuad(q) => (q.rect, 2. + q.stroke_width.abs() * 0.5),
        SceneOp::AtlasSprite(s) => (s.rect, 0.),
        _ => return None,
    };
    if !(r.w >= 0. && r.h >= 0. && pad <= 65536.)
        || r.to_array()
            .into_iter()
            .any(|v| !v.is_finite() || v.abs() > 65536.)
    {
        return None;
    }
    let p = pad * scale + 2.;
    Some([
        r.x * scale - p,
        r.y * scale - p,
        (r.x + r.w) * scale + p,
        (r.y + r.h) * scale + p,
    ])
}

impl Damage {
    fn between(old: &RenderScene, new: &RenderScene, scale: f32, size: (u32, u32)) -> Option<Self> {
        if new.clear_color != old.clear_color {
            return None;
        }
        let (a, b) = (&old.ops, &new.ops);
        let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let (a, b) = (&a[prefix..], &b[prefix..]);
        let suffix = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let (mut x, mut y, mut r, mut d) = (size.0, size.1, 0, 0);
        for op in a[..a.len() - suffix].iter().chain(&b[..b.len() - suffix]) {
            let [l, t, right, bottom] = bounds(op, scale)?;
            x = x.min(l.floor() as u32);
            y = y.min(t.floor() as u32);
            r = r.max(right.ceil() as u32);
            d = d.max(bottom.ceil() as u32);
        }
        // Avoid the edge pixels of an opaque root fill folded into LoadOp::Clear.
        // Skip the optimization for widespread damage and unchanged/expose frames.
        if x < 3
            || y < 3
            || r >= size.0.saturating_sub(2)
            || d >= size.1.saturating_sub(2)
            || r <= x
            || d <= y
            || 2 * u64::from(r - x) * u64::from(d - y) >= u64::from(size.0) * u64::from(size.1)
        {
            return None;
        }
        let wash = SceneOp::SdfQuad(SdfQuadPrimitive {
            rect: RectF::new(-8., -8., size.0 as f32 + 16., size.1 as f32 + 16.),
            radii: CornerRadii::ZERO,
            fill: QuadFill::Solid(new.clear_color),
            stroke_color: Color4::TRANSPARENT,
            stroke_width: 0.,
            opacity: 1.,
        });
        Some(Self {
            scissor: (x, y, r - x, d - y),
            scale,
            wash,
        })
    }

    fn intersects(&self, op: &SceneOp) -> bool {
        let Some([l, t, r, b]) = bounds(op, self.scale) else {
            return true;
        };
        let (x, y, w, h) = self.scissor;
        l < (x + w) as f32 && t < (y + h) as f32 && r > x as f32 && b > y as f32
    }
}

pub(super) fn ops<'a>(
    scene: &'a RenderScene,
    damage: Option<&'a Damage>,
) -> impl Iterator<Item = &'a SceneOp> {
    damage.map(|d| &d.wash).into_iter().chain(
        scene
            .ops
            .iter()
            .filter(move |op| damage.is_none_or(|d| d.intersects(op))),
    )
}

impl GpuRenderer {
    /// Last partial pass in physical pixels. None means a full render.
    pub fn last_damage(&self) -> Option<(u32, u32, u32, u32)> {
        self.last_damage
    }

    /// Present into a persistent host-owned MSAA attachment. Single-sample
    /// swapchain views are always drawn in full. Keep exclusive access to
    /// the attachment between calls or invalidate via [Self::forget_frame].
    #[allow(clippy::too_many_arguments)]
    pub fn present_ui(
        &mut self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        color: &wgpu::TextureView,
        render: &wgpu::TextureView,
        resolve: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        samples: u32,
        scene: RenderScene,
    ) -> Result<(), RenderError> {
        self.sync_epoch(ctx);
        if ctx.capabilities().device_type == wgpu::DeviceType::Cpu
            && ctx.capabilities().backend == wgpu::Backend::Vulkan
        {
            if self.software.upload(ctx, texture, size, format, &scene) {
                self.forget_frame();
                self.software.submitted = true;
                return Ok(());
            }
            if self.compose_layers(ctx, texture, color, size, format, &scene)? {
                // Both paths bypass the persistent multisample attachment.
                self.forget_frame();
                return Ok(());
            }
        }
        self.retained(
            ctx,
            texture,
            color,
            render,
            resolve,
            depth,
            size,
            format,
            samples,
            scene,
            samples > 1 && resolve.is_some(),
            |encoder| {
                ctx.queue().submit(Some(encoder.finish()));
                Ok(())
            },
        )
    }

    /// Capture a frame on an exclusively owned offscreen target, including
    /// single-sample targets. Reuse the same target between frames.
    pub fn capture_ui(
        &mut self,
        ctx: &GpuContext,
        target: &OffscreenTarget,
        scene: RenderScene,
    ) -> Result<jian_gpu::offscreen::CaptureFrame, RenderError> {
        self.retained(
            ctx,
            target.color_texture(),
            target.color_view(),
            target.render_view(),
            target.resolve_target(),
            target.depth_stencil_view(),
            (target.width(), target.height()),
            target.format().to_wgpu(),
            target.sample_count(),
            scene,
            true,
            |encoder| Ok(target.submit_and_readback(ctx, encoder)?),
        )
    }

    /// Invalidate preserved contents after an external write or detachment.
    pub fn forget_frame(&mut self) {
        self.software.submitted = false;
        self.history = None;
        self.last_damage = None;
    }

    #[allow(clippy::too_many_arguments)]
    fn retained<T>(
        &mut self,
        ctx: &GpuContext,
        texture: &wgpu::Texture,
        color: &wgpu::TextureView,
        render: &wgpu::TextureView,
        resolve: Option<&wgpu::TextureView>,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        format: wgpu::TextureFormat,
        samples: u32,
        scene: RenderScene,
        persistent: bool,
        submit: impl FnOnce(wgpu::CommandEncoder) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        self.sync_epoch(ctx);
        let scale = if persistent { eligible(&scene) } else { None };
        let damage = scale.and_then(|scale| {
            let old = self.history.as_ref()?;
            if old.view != *render || old.size != size {
                return None;
            }
            Damage::between(&old.scene, &scene, scale, size)
        });
        let output = self.render_with_submit(
            ctx,
            texture,
            color,
            render,
            resolve,
            depth,
            size,
            format,
            samples,
            &scene,
            damage.as_ref(),
            submit,
        )?;
        if scale.is_some() && !self.missing_glyph {
            self.history = Some(History {
                view: render.clone(),
                size,
                scene,
            });
        }
        self.last_damage = damage.map(|d| d.scissor);
        Ok(output)
    }
}
