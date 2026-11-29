//! Pure-Rust WebGPU/WebGL2 web host for Jian (`jian-gpu` + `jian-render` +
//! `jian-text` + `jian-platform::web_touch`, zero CanvasKit / zero Skia).

pub mod services;
pub mod wgpu_web;

pub use wgpu_web::wgpu_mount::{mount_jian, JianHandle};
pub use wgpu_web::{WgpuWebBackend, WgpuWebError, WgpuWebFontRegistry};
