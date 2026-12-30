//! Optional per-frame metrics. Logical layout and paint recording exclude GPU submission.
use super::Window;
use jian_render::JianTextEngine;
use std::sync::Arc;

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameMetrics {
    pub layout_us: u64,
    pub prepaint_us: u64,
    pub paint_us: u64,
    pub measure_ns: u64,
    pub gpu_submit_readback_us: u64,
    pub measured_labels: usize,
    pub layout_nodes: usize,
    pub reused_nodes: usize,
    pub cached_paints: usize,
    pub painted_layers: usize,
}

#[derive(Default)]
pub(crate) struct Timer {
    #[cfg(not(target_arch = "wasm32"))]
    start: Option<std::time::Instant>,
}
impl Timer {
    pub(crate) fn elapsed(&self) -> u64 {
        self.elapsed_ns() / 1000
    }
    pub(crate) fn elapsed_ns(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(start) = self.start {
            return start.elapsed().as_nanos() as u64;
        }
        0
    }
}
impl Window {
    pub fn set_profiling(&mut self, enabled: bool) {
        self.profile = enabled.then(FrameMetrics::default);
    }
    pub fn frame_metrics(&self) -> Option<FrameMetrics> {
        self.profile
    }
    pub(crate) fn timer(&self) -> Timer {
        #[cfg(not(target_arch = "wasm32"))]
        if self.profile.is_some() {
            return Timer {
                start: Some(std::time::Instant::now()),
            };
        }
        Timer::default()
    }
    /// Retain Taffy nodes and invalidate changed styles and their ancestors only.
    pub fn set_incremental_layout(&mut self, enabled: bool) {
        self.layout_tree.set_incremental(enabled);
    }
    /// Set the font engine before mounting a view. Also use it for the offscreen renderer.
    pub fn set_text_engine(&mut self, engine: Arc<JianTextEngine>) {
        self.text_engine = std::cell::OnceCell::from(engine);
        self.layout_tree.clear();
    }
}
