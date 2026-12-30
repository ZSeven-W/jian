//! `jian-host-desktop` — pure-Rust `winit` + `wgpu` + `jian-text` desktop host
//! for the Jian runtime.
//!
//! Wires [`jian_core::Runtime`] into a real OS window:
//! - [`mod@pointer`] translates `winit::event::WindowEvent` mouse / touch
//!   input into `jian_core::gesture::PointerEvent`.
//! - [`keyboard`] translates `winit::event::KeyEvent` into a neutral
//!   key-string + `Modifiers` pair.
//! - [`services`] ships host-agnostic implementations of the Plan 4
//!   platform service traits (clipboard / storage / router).
//! - [`host`] + [`wgpu_presenter`] own the end-to-end loop: `wgpu` swapchain
//!   presentation, event dispatch, and frame scheduling.

#[cfg(target_os = "macos")]
pub mod app_delegate;
pub mod app_icon;
#[cfg(target_os = "macos")]
pub mod apple_event_receiver;
pub mod confirm_overlay;
pub mod deeplink;
pub mod diagnostics;
pub mod host;
#[cfg(test)]
mod host_tests;
pub mod keyboard;
pub mod menus;
pub mod pointer;
pub mod scene;
pub mod services;
pub mod startup;
#[path = "startup_visual_wgpu.rs"]
pub mod startup_visual;
pub mod storage_session;
pub mod trust;
pub mod trusted_input;
pub mod updater;
pub mod wake;
pub mod wgpu_presenter;
#[cfg(target_os = "windows")]
pub mod win_deeplink;
#[cfg(target_os = "windows")]
pub mod win_deeplink_pipe;
#[cfg(target_os = "windows")]
pub mod win_deeplink_receiver;

mod run;
mod run_drains;
#[cfg(test)]
mod run_tests;

pub use host::DesktopHost;
pub use menus::{MenuItem, MenuSpec};
pub use scene::collect_draws;
pub use storage_session::DesktopStorageSession;

mod reduced_motion;
