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
    // `jian-gallery --mobile` plays the Liquid Glass mobile demo instead.
    if std::env::args().any(|a| a == "--mobile") {
        jian_gallery::desktop::run_mobile()
    } else if std::env::args().any(|a| a == "--mochi") {
        jian_gallery::desktop::run_mochi()
    } else if std::env::args().any(|a| a == "--island") {
        jian_gallery::desktop::run_island()
    } else {
        jian_gallery::desktop::run()
    }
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
