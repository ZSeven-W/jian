//! Local software X11 sessions can present flat UI before loading a GPU driver.
//! Use a separate connection to avoid consuming events from winit's queue.
mod shared;
use super::{DesktopGallery, DesktopGalleryError, WgpuWindowHost, Window};
use jian_render::renderer::PixmapFrames;
use jian_render::JianTextEngine;
use jian_ui::wgpu_host::PreparedWindow;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;
use winit::event_loop::EventLoopProxy;

// Wake on success, device error or panic without an idle polling timer.
struct WakeWhenDone(Option<EventLoopProxy<()>>);
impl Drop for WakeWhenDone {
    fn drop(&mut self) {
        if let Some(proxy) = self.0.take() {
            let _ = proxy.send_event(());
        }
    }
}
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::xproto::{ConnectionExt, CreateGCAux, ImageFormat, ImageOrder, VisualClass},
    rust_connection::RustConnection,
};

pub(super) struct LocalDisplay {
    conn: RustConnection,
    screen: usize,
    pub wake: Option<EventLoopProxy<()>>,
    fonts: Option<JoinHandle<Arc<JianTextEngine>>>,
}

impl LocalDisplay {
    pub fn software() -> Option<Self> {
        if !std::env::var("DISPLAY").is_ok_and(|s| s.starts_with(':'))
            || std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var_os("WGPU_ADAPTER_NAME").is_some()
        {
            return None;
        }
        // A machine can have a DRM display controller unrelated to this X
        // server. Query the server that will receive the actual drawable.
        let (conn, screen) = x11rb::connect(None).ok()?;
        let dri3 = conn.query_extension(b"DRI3").ok()?.reply().ok()?.present;
        let dri2 = conn.query_extension(b"DRI2").ok()?.reply().ok()?.present;
        if std::env::var_os("JIAN_TRACE_PRESENT").is_some() {
            eprintln!("jian-display dri3={dri3} dri2={dri2}");
        }
        if dri3 || dri2 {
            return None;
        }
        let fonts = std::thread::Builder::new()
            .name("jian-x11-fonts".into())
            .spawn(|| {
                let engine = Arc::new(JianTextEngine::new());
                // Load the default UI face alongside native window creation.
                engine.measure_text_family_styled("Hg", 14., "sans-serif", 400, false);
                engine
            })
            .ok();
        Some(Self {
            conn,
            screen,
            fonts,
            wake: None,
        })
    }
}

pub(super) struct Presenter {
    conn: RustConnection,
    window: u32,
    gc: u32,
    depth: u8,
    buffer: Option<(u32, u16, u16)>,
    raster: PixmapFrames,
    shared: shared::Transfer,
    warm_layers: bool,
    ready: bool,
    cache_requested: bool,
    wake: Option<EventLoopProxy<()>>,
    fonts: Option<JoinHandle<Arc<JianTextEngine>>>,
    preparing: Option<std::thread::JoinHandle<Result<PreparedWindow, jian_gpu::GpuError>>>,
}

impl Presenter {
    pub fn open(display: LocalDisplay, window: &Window, warm_layers: bool) -> Option<Self> {
        let window = match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(w) => u32::try_from(w.window).ok()?,
            RawWindowHandle::Xcb(w) => w.window.get(),
            _ => return None,
        };
        let LocalDisplay {
            conn,
            screen,
            fonts,
            wake,
        } = display;
        let attrs = conn.get_window_attributes(window).ok()?.reply().ok()?;
        let setup = conn.setup();
        let depth = setup
            .roots
            .get(screen)?
            .allowed_depths
            .iter()
            .find(|d| {
                d.visuals.iter().any(|v| {
                    v.visual_id == attrs.visual
                        && v.class == VisualClass::TRUE_COLOR
                        && (v.red_mask, v.green_mask, v.blue_mask) == (0xff0000, 0xff00, 0xff)
                })
            })?
            .depth;
        if !matches!(depth, 24 | 32)
            || setup.image_byte_order != ImageOrder::LSB_FIRST
            || !setup
                .pixmap_formats
                .iter()
                .any(|f| f.depth == depth && f.bits_per_pixel == 32 && f.scanline_pad == 32)
        {
            return None;
        }
        let gc = conn.generate_id().ok()?;
        conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))
            .ok()?
            .check()
            .ok()?;
        conn.prefetch_maximum_request_bytes();
        Some(Self {
            conn,
            window,
            gc,
            depth,
            buffer: None,
            raster: PixmapFrames::default(),
            shared: shared::Transfer::default(),
            warm_layers,
            fonts,
            wake,
            ready: false,
            cache_requested: false,
            preparing: None,
        })
    }

    pub fn create_host(&mut self, width: u32, height: u32, scale: f32) -> WgpuWindowHost {
        match self.fonts.take().and_then(|worker| worker.join().ok()) {
            Some(fonts) => WgpuWindowHost::new_scene_with_text_engine(width, height, scale, fonts),
            None => WgpuWindowHost::new_scene_only(width, height, scale),
        }
    }

    pub fn worker_finished(&mut self) -> bool {
        self.ready = true;
        self.cache_requested
    }

    pub fn draw(
        &mut self,
        host: &mut WgpuWindowHost,
        window: &Window,
    ) -> Result<bool, DesktopGalleryError> {
        let start = std::env::var_os("JIAN_TRACE_PRESENT").map(|_| Instant::now());
        // A caching hint changes how content is stored, not what is
        // visible. Paint it directly first. On the next ready event, rebuild
        // the current view (which may have changed) with retained layers.
        let can_cache = self.ready && self.cache_requested;
        let scene = if !can_cache && (self.warm_layers || self.preparing.is_some()) {
            let (scene, deferred) = host.record_uncached_scene()?;
            self.cache_requested = deferred;
            scene
        } else {
            self.cache_requested = false;
            host.render_scene()?.0
        };
        let recorded = start.map(|t| t.elapsed().as_micros()).unwrap_or_default();
        let size = host.physical_size();
        if let Some((bytes, reused)) = self.publish(window, (size.width, size.height), &scene) {
            self.shared.remember(scene);
            if let Some(start) = start {
                let elapsed = start.elapsed().as_micros();
                eprintln!("jian-present frame={} path=x11 record_us={recorded} upload_copy_us={} total_us={elapsed} bytes={bytes} transport={} reused={reused}",
                    host.frame_count(),elapsed-recorded, self.shared.name());
            }
            if std::mem::take(&mut self.warm_layers) {
                if let Some(config) = super::vulkan_preparation(DesktopGallery::gpu_config()) {
                    // No window, events or app state are accessed by the worker.
                    let fonts = host.window().text_engine().clone();
                    let wake = WakeWhenDone(self.wake.take());
                    self.preparing = std::thread::Builder::new()
                        .name("jian-prepare-layers".into())
                        .spawn(move || {
                            let _wake = wake;
                            PreparedWindow::for_layers(
                                config,
                                jian_gpu::SurfaceFormat::Bgra8Unorm,
                                fonts,
                            )
                        })
                        .ok();
                }
            }
            if self.cache_requested && (self.ready || self.preparing.is_none()) {
                window.request_redraw();
            }
            return Ok(true);
        }
        self.raster.invalidate();
        if start.is_some() {
            eprintln!("jian-present fallback={:?}", self.raster.fallback());
        }
        // Keep the original view and the exact recorded frame. Once attached
        // every subsequent frame uses wgpu, even if it becomes simple again.
        if let Some(worker) = self.preparing.take() {
            let ready = worker.is_finished();
            if let Ok(Ok(resources)) = worker.join() {
                resources.install_gpu(host);
            }
            if let Some(start) = start {
                eprintln!(
                    "jian-promotion prepared={} ready={ready} elapsed_us={}",
                    host.is_gpu_ready(),
                    start.elapsed().as_micros()
                );
            }
        }
        // Retain the normal initialization and backend fallback if the worker
        // could not start, did not find an adapter or panicked.
        host.initialize_gpu(DesktopGallery::gpu_config())
            .map_err(jian_ui::WgpuHostError::from)?;
        DesktopGallery::attach(window, host)?;
        Ok(host.draw_recorded_if_visible(scene, || window.pre_present_notify())?)
    }

    fn publish(
        &mut self,
        window: &Window,
        size: (u32, u32),
        scene: &jian_render::RenderScene,
    ) -> Option<(usize, bool)> {
        if let Some(buffer) = self.shared.reuse(size, scene, &mut self.raster) {
            window.pre_present_notify();
            if buffer.present(&self.conn, self.window, self.gc, self.depth) {
                return Some((0, true));
            }
            self.shared.disable(&self.conn);
            self.raster.invalidate();
        }
        let mut update = self.raster.update(size, scene)?;
        let (width, height) = (u16::try_from(size.0).ok()?, u16::try_from(size.1).ok()?);
        let conn = &self.conn;
        let buffer = self.shared.buffer(conn, width, height, &update);
        if let Some(buffer) = buffer {
            if buffer.write(&update).is_ok() {
                window.pre_present_notify();
                if buffer.present(conn, self.window, self.gc, self.depth) {
                    return Some((update.bytes.len(), false));
                }
            }
            // Recompose from scratch on a transport error. An ordinary
            // pixmap has never seen the partial updates in the shared one.
            self.shared.disable(conn);
            self.raster.invalidate();
            update = self.raster.update(size, scene)?;
        }
        let pixmap = match self.buffer {
            Some((id, w, h)) if (w, h) == (width, height) => id,
            _ => {
                let next = conn.generate_id().ok()?;
                conn.create_pixmap(self.depth, next, self.window, width, height)
                    .ok()?
                    .check()
                    .ok()?;
                if let Some((id, _, _)) = self.buffer.replace((next, width, height)) {
                    conn.free_pixmap(id).ok()?.check().ok()?;
                }
                next
            }
        };
        // Fill a server-side pixmap in whole rows, then expose it with one
        // CopyArea. A failed upload never publishes a partial frame.
        if !update.bytes.is_empty() {
            let stride = usize::from(update.width) * 4;
            let rows = conn.maximum_request_bytes().checked_sub(32)? / stride;
            if rows == 0 {
                return None;
            }
            let mut y = update.y as i16;
            for chunk in update.bytes.chunks(rows * stride) {
                let count = (chunk.len() / stride) as u16;
                conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    pixmap,
                    self.gc,
                    update.width,
                    count,
                    update.x as i16,
                    y,
                    0,
                    self.depth,
                    chunk,
                )
                .ok()?
                .check()
                .ok()?;
                y += count as i16;
            }
        }
        // Expose events may invalidate the whole window even if the UI is unchanged.
        window.pre_present_notify();
        conn.copy_area(pixmap, self.window, self.gc, 0, 0, 0, 0, width, height)
            .ok()?
            .check()
            .ok()?;
        Some((update.bytes.len(), false))
    }
}
// Closing our private connection frees its GC and backing pixmap.
