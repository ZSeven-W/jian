//! Standalone developer executable. It is deliberately independent from the player.
#[cfg(not(target_arch = "wasm32"))]
mod cli;
#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    cli::entry()
}
#[cfg(target_arch = "wasm32")]
fn main() {}
