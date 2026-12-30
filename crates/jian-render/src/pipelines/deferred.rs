//! Per-device and per-target caches. Shader modules shared by multiple passes
//! (paths, blend modes, blur) are also initialized only once. All GPU calls
//! happen on the thread that uses the pipeline, including on WebGL.
use super::*;
#[cfg(target_arch = "wasm32")]
use std::rc::Rc as Shared;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as Shared;
use std::{borrow::Borrow, ops::Deref, sync::OnceLock};

pub(crate) type DrawPipelines = PipelineSet<Deferred<StencilPair>, Deferred<wgpu::RenderPipeline>>;

#[cfg(not(target_arch = "wasm32"))]
type Factory<T> = Box<dyn Fn() -> T + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type Factory<T> = Box<dyn Fn() -> T>;

pub(crate) struct Deferred<T> {
    compiled: OnceLock<T>,
    factory: Factory<T>,
}

impl<T> Deferred<T> {
    fn new(
        #[cfg(not(target_arch = "wasm32"))] build: impl Fn() -> T + Send + Sync + 'static,
        #[cfg(target_arch = "wasm32")] build: impl Fn() -> T + 'static,
    ) -> Self {
        Self {
            compiled: OnceLock::new(),
            factory: Box::new(build),
        }
    }
}

impl<T> Deref for Deferred<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.compiled.get_or_init(&self.factory)
    }
}

impl<T> Borrow<T> for Deferred<T> {
    fn borrow(&self) -> &T {
        self
    }
}

// Capture only the handles required by this pass. Clones are wgpu handles,
// not copies of the underlying resource. Never capture the whole set.
macro_rules! on_demand {
    ($device:ident, $($resource:ident),+; $create:expr) => {{
        let $device = $device.clone();
        $(let $resource = $resource.clone();)+
        Deferred::new(move || {
            let $device = &$device;
            $create
        })
    }};
}

impl DrawPipelines {
    pub(crate) fn deferred(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let global_bgl = create_global_bgl(device, false);
        let global_grad_bgl = create_global_bgl(device, true);
        let atlas_bgl = create_atlas_bgl(device);
        let image_bgl = create_image_bgl(device);
        let uniform_bgl = create_single_uniform_bgl(device);
        let composite_bgl = create_composite_bgl(device);
        let kawase_bgl = create_kawase_bgl(device);

        let load = |label: &'static str, src: &'static str| {
            let device = device.clone();
            Shared::new(Deferred::new(move || {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(label),
                    source: wgpu::ShaderSource::Wgsl(src.into()),
                })
            }))
        };

        let sdf_quad_mod = load(
            "jian-sdf-quad-wgsl",
            include_str!("../shaders/sdf_quad.wgsl"),
        );
        let shadow_mod = load(
            "jian-analytic-shadow-wgsl",
            include_str!("../shaders/analytic_shadow.wgsl"),
        );
        let sprite_mod = load(
            "jian-atlas-sprite-wgsl",
            include_str!("../shaders/atlas_sprite.wgsl"),
        );
        let image_mod = load(
            "jian-image-quad-wgsl",
            include_str!("../shaders/image_quad.wgsl"),
        );
        let line_mod = load(
            "jian-crisp-line-wgsl",
            include_str!("../shaders/crisp_line.wgsl"),
        );
        let path_mod = load(
            "jian-vector-path-wgsl",
            include_str!("../shaders/vector_path.wgsl"),
        );
        let mesh_mod = load(
            "jian-mesh-gradient-wgsl",
            include_str!("../shaders/mesh_gradient.wgsl"),
        );
        let turb_mod = load(
            "jian-turbulence-wgsl",
            include_str!("../shaders/turbulence.wgsl"),
        );
        let comp_mod = load(
            "jian-composite-wgsl",
            include_str!("../shaders/composite.wgsl"),
        );
        let kawase_mod = load(
            "jian-kawase-blur-wgsl",
            include_str!("../shaders/kawase_blur.wgsl"),
        );
        let glass_mod = load(
            "jian-glass-refract-wgsl",
            include_str!("../shaders/glass_refract.wgsl"),
        );
        let glass_refract = on_demand!(device, composite_bgl, glass_mod; build_fullscreen_pipeline(
            device,
            "glass-refract",
            &composite_bgl,
            &glass_mod,
            "fs_main",
            format,
            sample_count,
            None,
            true,
        ));

        let sdf_quad = on_demand!(device, global_grad_bgl, sdf_quad_mod; build_stencil_pair(
            device,
            "sdf-quad",
            &[Some(&global_grad_bgl)],
            &sdf_quad_mod,
            &[sdf_quad_layout()],
            format,
            sample_count,
        ));
        let analytic_shadow = on_demand!(device, global_bgl, shadow_mod; build_stencil_pair(
            device,
            "analytic-shadow",
            &[Some(&global_bgl)],
            &shadow_mod,
            &[shadow_layout()],
            format,
            sample_count,
        ));
        let atlas_sprite = on_demand!(device, global_bgl, atlas_bgl, sprite_mod; build_stencil_pair(
            device,
            "atlas-sprite",
            &[Some(&global_bgl), Some(&atlas_bgl)],
            &sprite_mod,
            &[sprite_layout()],
            format,
            sample_count,
        ));
        let image_quad = on_demand!(device, global_bgl, image_bgl, image_mod; build_stencil_pair(
            device,
            "image-quad",
            &[Some(&global_bgl), Some(&image_bgl)],
            &image_mod,
            &[],
            format,
            sample_count,
        ));
        let crisp_line = on_demand!(device, global_bgl, line_mod; build_stencil_pair(
            device,
            "crisp-line",
            &[Some(&global_bgl)],
            &line_mod,
            &[line_layout()],
            format,
            sample_count,
        ));
        let vector_path = on_demand!(device, global_grad_bgl, uniform_bgl, path_mod; build_stencil_pair(
            device,
            "vector-path",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            &[path_vertex_layout()],
            format,
            sample_count,
        ));
        let stencil_push = on_demand!(device, global_grad_bgl, uniform_bgl, path_mod; build_stencil_mask_pipeline(
            device,
            "stencil-push",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            format,
            sample_count,
            wgpu::StencilOperation::IncrementClamp,
        ));
        let stencil_pop = on_demand!(device, global_grad_bgl, uniform_bgl, path_mod; build_stencil_mask_pipeline(
            device,
            "stencil-pop",
            &[Some(&global_grad_bgl), Some(&uniform_bgl)],
            &path_mod,
            format,
            sample_count,
            wgpu::StencilOperation::DecrementClamp,
        ));
        let mesh_gradient = on_demand!(device, global_bgl, uniform_bgl, mesh_mod; build_stencil_pair(
            device,
            "mesh-gradient",
            &[Some(&global_bgl), Some(&uniform_bgl)],
            &mesh_mod,
            &[mesh_vertex_layout()],
            format,
            sample_count,
        ));
        let turbulence = on_demand!(device, global_bgl, uniform_bgl, turb_mod; build_stencil_pair(
            device,
            "turbulence",
            &[Some(&global_bgl), Some(&uniform_bgl)],
            &turb_mod,
            &[],
            format,
            sample_count,
        ));

        let composite_replace = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-replace",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            1,
            None,
            false,
        ));
        let composite_replace_target = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-replace-target",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            None,
            true,
        ));
        let composite_over = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-over",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(PREMULTIPLIED_SRGB_BLEND),
            true,
        ));
        // Fixed-function Premultiplied sRGB Screen: src + (1 - src) * dst
        let screen_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_screen = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-screen",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(screen_blend),
            true,
        ));
        // Fixed-function Premultiplied sRGB Multiply (exact when backdrop alpha == 1):
        // dst * src + (1 - src.a) * dst
        let multiply_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_multiply = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-multiply",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(multiply_blend),
            true,
        ));
        // Fixed-function additive Plus/Add blend
        let plus_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let composite_plus = on_demand!(device, composite_bgl, comp_mod; build_fullscreen_pipeline(
            device,
            "composite-plus",
            &composite_bgl,
            &comp_mod,
            "fs_main",
            format,
            sample_count,
            Some(plus_blend),
            true,
        ));
        let kawase_down = on_demand!(device, kawase_bgl, kawase_mod; build_fullscreen_pipeline(
            device,
            "kawase-down",
            &kawase_bgl,
            &kawase_mod,
            "fs_down",
            format,
            1,
            None,
            false,
        ));
        let kawase_up = on_demand!(device, kawase_bgl, kawase_mod; build_fullscreen_pipeline(
            device,
            "kawase-up",
            &kawase_bgl,
            &kawase_mod,
            "fs_up",
            format,
            1,
            None,
            false,
        ));

        Self {
            format,
            sample_count,
            global_bgl,
            global_grad_bgl,
            atlas_bgl,
            image_bgl,
            uniform_bgl,
            composite_bgl,
            kawase_bgl,
            sdf_quad,
            analytic_shadow,
            atlas_sprite,
            image_quad,
            crisp_line,
            vector_path,
            stencil_push,
            stencil_pop,
            mesh_gradient,
            turbulence,
            composite_replace,
            composite_replace_target,
            composite_over,
            composite_screen,
            composite_multiply,
            composite_plus,
            kawase_down,
            kawase_up,
            glass_refract,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_draws_do_not_compile_effects_and_reuse_the_pair() {
        let ctx = jian_gpu::GpuContext::new_headless(jian_gpu::GpuConfig::headless()).unwrap();
        let pipes = DrawPipelines::deferred(ctx.device(), wgpu::TextureFormat::Rgba8Unorm, 1);
        assert!(pipes.sdf_quad.compiled.get().is_none());
        let first = pipes.sdf_quad.pick(false);
        assert!(std::ptr::eq(first, pipes.sdf_quad.pick(false)));
        let _text = pipes.atlas_sprite.pick(false);
        assert!(pipes.atlas_sprite.compiled.get().is_some());
        assert!(pipes.glass_refract.compiled.get().is_none());
        assert!(pipes.mesh_gradient.compiled.get().is_none());
        assert!(pipes.kawase_up.compiled.get().is_none());
        assert!(pipes.turbulence.compiled.get().is_none());
        assert!(pipes.composite_plus.compiled.get().is_none());
        // Validate the eager API and every pass even in a small test suite.
        let _all = PipelineSet::new(ctx.device(), wgpu::TextureFormat::Rgba8Unorm, 1);
    }
}
