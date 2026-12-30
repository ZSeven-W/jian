# Native HarmonyOS PC host

`PcWindow` owns a Jian UI application, GPU renderer and one desktop surface. An ArkUI XComponent supplies an OHNativeWindow. The adapter is selected against that surface via wgpu EGL/GLES. The Rust UI and document runtime render directly to the swapchain.

The host takes **physical pixels** for framebuffer dimensions and a positive display scale. Send logical viewport coordinates for mouse, wheel and touch. A zero-size resize pauses rendering without discarding the root view. Destroy the host on the owning UI thread before releasing its window.

## Mount a Rust root

```rust,ignore
// The ArkUI shell owns the native window and guarantees its lifetime.
let mut pc = unsafe { PcWindow::from_native_window(window, width_px, height_px, density)? };
let root = pc.ui_mut().new_entity(MyView::new);
pc.ui_mut().mount_root_view(&root);
pc.frame()?;
```

Use `pc.load(source)` to mount a self-contained .op file, `pc.input(event)` to dispatch input and `pc.pump(elapsed_ms)` for document timers. A failed parse leaves the previous view mounted. `pc.accessibility()` exposes the projected semantic tree. A system ScreenReader provider is not wired into this shell.

Enable the `pc-shell` feature to build the packaged native N-API entry points, Gallery and 3D example. The [DevEco project and build steps](../../packaging/harmony-pc/README.md) describe packaging. Use the repository checkout for this host.

```sh
cargo test --locked -p jian-host-ohos --features pc-shell
cargo check --locked --target aarch64-unknown-linux-ohos -p jian-host-ohos --features pc-shell
```
