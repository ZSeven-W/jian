# jian-host-web

Pure-Rust `wasm32-unknown-unknown` web host for Jian, built on `jian-gpu`
(WebGPU with WebGL2 fallback), `jian-render`, `jian-text`, and
`jian-platform::web_touch`. The crate has no `#[wasm_bindgen(start)]`; the
JavaScript loader initializes the module and calls the exported mount API
explicitly. **No CanvasKit initialization is used by the Rust host.**

## Build and checks

```sh
cargo check --locked -p jian-host-web --target wasm32-unknown-unknown
wasm-pack build crates/jian-host-web --target web --out-name jian_host_web
```

The wasm export in `wgpu_mount` exposes `mount_jian(canvas, document, options)`
returning a handle with `setDocument` and `dispose`. `WgpuWebBackend` also
provides Rust-level pointer, keyboard-inset/IME, ARIA, font-registry, and
resize seams; the JavaScript handle does not yet expose all of those
interactive seams.

## Browser services and limits

`WebServices` installs browser adapters for network requests, storage,
images, clipboard, and platform open-URL handling. Requests respect the
runtime's capability gate; clipboard and open-URL operations rely on fresh
browser user activation and can expire across awaited work, so put
activation-sensitive actions before timers/network awaits.

Known limits:

- CSS transforms on the mounted canvas are unsupported; pointer mapping assumes
  an untransformed CSS box. Resize with ordinary CSS width/height rules.
- Browser interaction/E2E is not part of the current CI matrix; CI checks wasm
  compilation and clippy. See
  [examples/gallery/README.md](examples/gallery/README.md) for the manual
  responsive gallery smoke flow.
- The `packages/jian-web` TypeScript wrapper still contains a legacy optional
  script-injection path for older integrations and was not verified as a
  pure-Rust loader in this phase. Treat the Rust host and its wasm export as the
  verified surface; migrate the wrapper before claiming pure-Rust npm loading.
- The overall platform status is tracked in
  [runtime support and compatibility](../../docs/runtime-support.md).

## Tests

The crate currently has Rust unit tests for font registry/touch constants and
is checked for `wasm32` compilation. Browser manual checks are described in the
gallery README rather than a `wasm-pack test` target.
