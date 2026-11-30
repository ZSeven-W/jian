# Jian WeChat Mini Program Host

Run `.op` applications natively inside WeChat Mini Program (`WXWebAssembly` + `<canvas type="2d">` + native `<input>` IME proxy + `wx.*` services).

## Quick Start

1. Build the compressed `jian_host_wechat.wasm.br` runtime into `wasm/`:

   ```bash
   bash ../../scripts/build-wechat-wasm.sh ./wasm
   ```

   Or export directly from any `.op` file using `jian`:

   ```bash
   jian pack app.op ./dist-wx --target wechat --wasm ./wasm/jian_host_wechat.wasm.br
   ```

2. Open this directory (`packaging/wechat-miniprogram` or your `jian pack --target wechat` output) in **WeChat DevTools**.

## Architecture Notes

- **Zero `wasm-bindgen` / zero DOM**: `jian-host-wechat` exposes raw C-ABI `jian_wx_*` symbols and imports only `env.jian_wx_measure_text`.
- **Size Budget**: `jian_host_wechat.wasm.br` is gated in CI to `<= 600 KiB`, fitting comfortably inside WeChat's 2 MiB package limit.
- **Native IME Proxy**: Tapping a Jian `text_input` emits `imeOverlay` bounds and renders a transparent native `<input>` / `<textarea>` over the canvas for CJK pinyin composition and system keyboard suggestions.
