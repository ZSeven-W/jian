//! Web / `wasm32` (and cross-platform headless) entrypoint for Gallery 2.0
//! backed by [`jian_ui::WgpuWindowHost`].
//!
//! Compiles cleanly on `wasm32-unknown-unknown`, `aarch64-unknown-linux-ohos`,
//! mobile, and desktop with zero browser-only crates required at the core layer.

use jian_a11y::accesskit::TreeUpdate;
use jian_gpu::GpuConfig;
use jian_kit::{Density, ThemeMode};
use jian_render::RenderScene;
use jian_ui::{
    Entity, FrameReport, Modifiers, MouseButton, Point2D, WgpuHostResult, WgpuWindowHost,
};

use crate::gallery_shell::{Gallery2App, GalleryTab};

/// Cross-platform / `wasm32` host wrapper mounting [`Gallery2App`] on
/// [`WgpuWindowHost`].
pub struct WebGalleryHost {
    host: WgpuWindowHost,
    gallery: Entity<Gallery2App>,
}

impl WebGalleryHost {
    /// Synchronously create a `wasm32`-ready scene host for immediate first-frame
    /// layout, event handling, `RenderScene` generation, and AccessKit emission.
    pub fn new(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        let mut host =
            WgpuWindowHost::new_scene_only(physical_width, physical_height, scale_factor);
        let gallery = host
            .new_entity(|cx| Gallery2App::new(cx).expect("load built-in Gallery 2.0 .op showcase"));
        host.mount_root_view(&gallery);
        Ok(Self { host, gallery })
    }

    /// Asynchronously initialize a WebGPU / WebGL2 `WgpuWindowHost` (works on
    /// `wasm32` and native).
    pub async fn new_webgpu_async(
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<Self> {
        let mut config = GpuConfig::headless();
        config.label = "jian-gallery2-webgpu".to_owned();
        let mut host =
            WgpuWindowHost::new_async(config, physical_width, physical_height, scale_factor)
                .await?;
        let gallery = host
            .new_entity(|cx| Gallery2App::new(cx).expect("load built-in Gallery 2.0 .op showcase"));
        host.mount_root_view(&gallery);
        Ok(Self { host, gallery })
    }

    pub fn host(&self) -> &WgpuWindowHost {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut WgpuWindowHost {
        &mut self.host
    }

    pub fn gallery(&self) -> &Entity<Gallery2App> {
        &self.gallery
    }

    pub fn resize(
        &mut self,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> WgpuHostResult<()> {
        self.host
            .resize(physical_width, physical_height, scale_factor)
    }

    pub fn set_tab(&mut self, tab: GalleryTab) {
        self.host
            .update_entity(&self.gallery, |g, cx| g.set_tab(tab, cx));
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.host
            .update_entity(&self.gallery, |g, cx| g.set_theme_mode(mode, cx));
    }

    pub fn set_density(&mut self, density: Density) {
        self.host
            .update_entity(&self.gallery, |g, cx| g.set_density(density, cx));
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        self.host.mouse_move(Point2D::new(x, y), Modifiers::empty())
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, button: MouseButton) -> bool {
        self.host
            .mouse_down(Point2D::new(x, y), button, Modifiers::empty(), 1)
    }

    pub fn mouse_up(&mut self, x: f32, y: f32, button: MouseButton) -> bool {
        self.host
            .mouse_up(Point2D::new(x, y), button, Modifiers::empty())
    }

    pub fn click(&mut self, x: f32, y: f32) -> bool {
        self.host.click(Point2D::new(x, y))
    }

    pub fn scroll_wheel(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        self.host
            .scroll_wheel(Point2D::new(x, y), dx, dy, Modifiers::empty())
    }

    pub fn key_down(&mut self, key: &str, modifiers: Modifiers) -> bool {
        self.host.key_down(key, modifiers, false)
    }

    /// Record a full Gallery 2.0 `RenderScene` and unified `accesskit::TreeUpdate`.
    pub fn render_scene_frame(&mut self) -> WgpuHostResult<(RenderScene, FrameReport)> {
        self.host.render_scene()
    }

    /// Build the latest `accesskit::TreeUpdate` (ready for `SpatialAriaMirror` on Web).
    pub fn a11y_tree(&mut self) -> TreeUpdate {
        self.host.build_a11y_tree_update()
    }
}
