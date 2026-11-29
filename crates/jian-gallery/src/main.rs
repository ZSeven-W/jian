#[cfg(all(
    feature = "desktop",
    not(any(
        target_arch = "wasm32",
        target_env = "ohos",
        target_os = "android",
        target_os = "ios"
    ))
))]
fn main() -> Result<(), winit::error::EventLoopError> {
    jian_gallery::desktop::run()
}

#[cfg(not(all(
    feature = "desktop",
    not(any(
        target_arch = "wasm32",
        target_env = "ohos",
        target_os = "android",
        target_os = "ios"
    ))
)))]
fn main() {
    println!("jian-gallery built without the desktop runner for this target");
}
