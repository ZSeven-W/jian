<div align="center">

  <img src="./assets/logo.png" alt="Jian logo" width="128" />

# Jian · 简

### *One `.op` file. A native window. AI in the loop. Pure Rust.*

Jian loads a single declarative document and turns it into a real, interactive,
hot-reloading, AI-controllable application — without a JS runtime, without a
DOM, without an Electron tax.

![License](https://img.shields.io/badge/license-MIT-blue.svg)
![Rust](https://img.shields.io/badge/rust-1.90%2B-orange.svg)
![Workspace](https://img.shields.io/badge/version-0.5.0-purple.svg)
![Platforms](https://img.shields.io/badge/macOS%20%7C%20Linux%20%7C%20Windows%20%7C%20HarmonyOS%20PC-native-success)
![MCP](https://img.shields.io/badge/MCP-rmcp%20stdio-9cf)
![Status](https://img.shields.io/badge/status-pre--release-yellow.svg)

[**Quick start**](#-quick-start) ·
[**Runtime matrix**](docs/runtime-support.md) ·
[**Architecture**](#-architecture) ·
[**AI surface**](#-ai-action-surface) ·
[**Development**](#-development)

</div>

---

## ✨ Highlights

- 🦀 **Pure-Rust runtime** — `winit` · `wgpu` · `jian-text` · `taffy` · `rstar`.
  No JS, no DOM, no V8, no legacy software renderer.
- 📄 **One file is the app** — state, layout, bindings, events, capabilities
  and storage declarations all live in `.op`.
- ⚡ **Solid-style reactivity** — `Signal<T>` + `Effect`, fine-grained,
  single-threaded, allocation-light.
- 🎯 **Real gesture arena** — Tap · LongPress · Swipe · Scroll · multi-pointer
  **Pinch & Rotate**, with bubble-style hit dispatch.
- 🎨 **GPU-native rendering** — pure-Rust `wgpu` + `jian-render` +
  `jian-text`; per-corner radii, gradients, shadows, image cache, Lucide icons,
  and shaped text measurement.
- **Programmatic control** — every interactive node derives a
  `<scope>.<slug>_<hash4>` action; `jian dev --mcp` exposes them over a real
  MCP stdio server. The optional `prod-asp` feature exposes a local ASP endpoint.
- 🚀 **Typed cold-start pipeline** — three-stage `StartupDriver` (`DataPath`
  pre-window · `Visual` first-redraw · `Background` post-paint), per-platform
  budget tests, `jian perf startup` + `jian perf compare`, and AOT initial
  layout pre-baking via `jian pack --aot`.
- 🔁 **Hot reload that keeps state** — `jian dev app.op` reparses on save
  without losing your counter / form / scroll position.
- 🛡️ **Capability-gated I/O** — declared up-front in `app.capabilities`; the
  gate refuses anything the document did not ask for.
- 🪟 **Desktop services with explicit boundaries** — durable application-scoped
  storage, bounded HTTP and remote images, trusted-activation clipboard and
  open-URL actions, in-window toast/alert/confirm, focus handling, and
  payload-safe diagnostics. See [Runtime support and
  compatibility](docs/runtime-support.md).
- 🧪 **Reproducible verification** — CI runs formatting, clippy, Linux/macOS/
  Windows tests, wasm checks, the ASP feature matrix, WeChat WASM/E2E, and the
  startup-budget workflow.

> **Verified scope:** this tree targets workspace `0.5.0`. The capability
> matrix distinguishes default, optional, authorization-gated, unimplemented,
> and untested features — see [docs/runtime-support.md](docs/runtime-support.md).

## UI intents for AI clients

A Jian view can publish a small set of named actions, editable fields and
public status values. A client sees which operations are available on the
current frame, checks a proposed action and receives only the changes. The
native host API runs on the UI thread without starting a model or a server.

Try the [intent walkthrough](docs/agent-intents.md) in this checkout.

```sh
cargo run --locked -p jian-ui-test -- context --app editor
cargo run --locked -p jian-ui-test -- mcp --agent-only --app editor
```

## Headless UI testing and app starters

The separate [jian-ui-test](crates/jian-ui-test/README.md) command drives native Rust views and local .op documents. Record assertions, inspect hit paths over stdio MCP, compare fixed-font screenshots and profile incremental layout.

```sh
cargo install --locked jian-ui-test
jian-ui-test run @editor
jian-ui-test run @embedded
jian-ui-test market
jian-ui-test new counter my-counter
```

The four platform archives include both CLIs, sample plans, an offline catalog and the [testing](.agents/skills/jian-ui-test/SKILL.md) and [app development](.agents/skills/jian-ui-app/SKILL.md) skills. Production builds of `jian` keep the debug protocol out of their dependency graph.

## Native HarmonyOS PC

The [PC host](packaging/harmony-pc/README.md) renders Rust views and .op documents through wgpu and an NDK custom node with NativeDrawing. The Stage shell provides keyboard, mouse, wheel, touch and IME input. Built-in desktop integrations include embedded ArkWeb views, a system tray panel and QuickBar tasks on supported PCs. Use the matching DevEco archive from the GitHub release with `jian pack app.op out --target harmony-pc --harmony-host Jian-PC`, or build the ARM64 HAP from source.

```sh
rustup target add aarch64-unknown-linux-ohos
scripts/build-harmony-pc.sh
cargo run --locked -p jian -- pack packaging/harmony-pc/examples/counter.op target/counter-pc --target harmony-pc
```

The source build produces an unsigned HAP and needs a local signing profile for device installation.

## 3D viewports in Rust

[用 AI 做一个会跳的 3D 角色](crates/jian-model/README.md) · [Editable rabbit model](crates/jian-model/examples/rabbit.json)

Run `cargo run --release -p jian-gallery -- --mochi` to dress the rabbit
and jump between cloud cakes. Use `jian-model` to turn named parts into
a textured, animated GLB via the CLI or a local MCP server.

[![Mochi in Jian UI](crates/jian-model/docs/mochi.jpg)](crates/jian-model/README.md)

The [Jian UI 3D guide](crates/jian-ui/VIEWPORT_3D.md) shows how to place a
perspective scene inside a regular layout and pick individual triangles.
Run the playable island example with `cargo run -p jian-gallery -- --island`.

## 🎬 Hello, Counter

Jian apps are JSON. This one renders, lays out, hit-tests, and is hot-reloadable
the moment you save (top-level `version` is required):

```json
{
  "formatVersion": "1.0",
  "version": "1.0.0",
  "id": "demo.counter",
  "app": { "name": "Counter", "version": "0.1.0", "id": "demo.counter" },
  "state": { "count": { "type": "int", "default": 0 } },
  "children": [{
    "type": "frame", "id": "root", "width": 480, "height": 320,
    "fill": [{ "type": "solid", "color": "#f5f7fa" }],
    "children": [
      { "type": "text", "id": "label", "x": 40, "y": 60,
        "width": 400, "height": 60, "fontSize": 40, "fontWeight": 700,
        "content": "Count: 0",
        "bindings": { "content": "`Count: ${$app.count}`" } },

      { "type": "rectangle", "id": "btn", "x": 140, "y": 180,
        "width": 200, "height": 64, "cornerRadius": 12,
        "fill": [{ "type": "solid", "color": "#1e88e5" }],
        "events": { "onTap": [{ "set": { "$app.count": "$app.count + 1" } }] }
      }
    ]
  }]
}
```

```bash
cargo run --locked -p jian -- dev counter.op             # live-reload window
cargo run --locked -p jian --features mcp -- dev counter.op --mcp   # enable MCP
```

> No build step. No bundler. No transpiler. The CLI parses the file, builds
> the runtime, hands it to a real `winit` window, and starts watching the
> file for saves.

## 🤔 Why Jian?

|                   | Electron / Tauri + React | Flutter / Compose   | **Jian**                                |
| ----------------- | ------------------------ | ------------------- | --------------------------------------- |
| Distribution unit | bundled JS / wasm        | compiled binary     | **single `.op` JSON**                   |
| Reactive model    | VDOM diff                | rebuild + keys      | **fine-grained signals**                |
| Authoring loop    | bundle → reload          | rebuild → restart   | **save → reparse, state preserved**     |
| Automation        | bolt-on per app          | bolt-on per app     | **derived MCP/ASP surface, opt-in**     |
| Renderer          | webview / Impeller       | Skia / Skia         | **pure-Rust wgpu + jian-text**          |
| Runtime cost      | JS engine + DOM          | Dart VM + framework | **Rust binary, ~1 process**             |

Jian sits where "fast tools" meet "fast UIs": you ship the runtime once, then
distribute applications as **content** (`.op` files), not as bundles. Hosts
include the desktop CLI, a pure-Rust WebGPU/WebGL2 web target, a DOM-free WeChat
Mini Program target, and mobile C/JNI embeddings.

## 🏗 Architecture

```text
                    ┌───────────────────────┐
                    │   .op   (Pen Schema)  │
                    └───────────┬───────────┘
                                │ parse
                                ▼
   ┌──────────────────────────────────────────────────────────┐
   │ jian-ops-schema  ── Pen Schema, JSON Schema + ops.ts      │
   └──────────────────────────────────────────────────────────┘
                                │
                                ▼
   ┌──────────────────────────────────────────────────────────┐
   │ jian-core                                                │
   │  • Runtime  • Signal/Effect  • StateGraph (7 scopes)     │
   │  • Tier-1 expressions  • Tier-2 Action DSL               │
   │  • Capability gate  • R-tree spatial  • Gesture arena    │
   │  • taffy flexbox  • MeasureBackend (estimate | jian-text)│
   │  • offline validation + startup driver                   │
   └──────┬───────────────────────────────┬───────────────────┘
          │                               │
          ▼                               ▼
   ┌────────────────┐            ┌──────────────────────────┐
   │ jian-gpu       │            │ jian-action-surface      │
   │ jian-render    │            │  derive · list · execute │
   │ jian-text      │            │  state-gate · audit      │
   │ wgpu + shaping │            │  rate-limit · MCP (rmcp) │
   └────────┬───────┘            └────────────┬─────────────┘
            │                                 │
            ▼                                 ▼
   ┌──────────────────────────────────────────────────────────┐
   │ jian-host-desktop  (winit · wgpu · desktop services)     │
   │  storage persistence · HTTP/images · clipboard · open URL│
   │  feedback/confirm · diagnostics · wake coalescing        │
   └────────────────────────────┬─────────────────────────────┘
                                │
                                ▼
   ┌──────────────┐    ┌────────────────┐    ┌──────────────┐
   │  jian player │    │  jian dev      │    │ jian dev     │
   │  (window)    │    │  (+hot reload) │    │  --mcp (+AI) │
   └──────────────┘    └────────────────┘    └──────────────┘
```

See [docs/runtime-support.md](docs/runtime-support.md) for the complete platform
and service matrix, storage isolation details, action/state syntax, diagnostic
format, and compatibility notes.

## 🚀 Quick Start

```bash
# 1. install the CLI from crates.io (Rust 1.90+)
cargo install --locked jian

# 2. scaffold (templates: counter, form, wechat)
jian new my-app && cd my-app

# 3. validate a document (exit 0 clean, 1 warnings, 2 errors)
jian check app.op

# 4. run it in a real window
jian player app.op

# 5. author loop — hot-reload on every save, runtime state survives
jian dev app.op

# 6. AI in the loop — same as `dev`, plus stdio MCP for tools/list + tools/call
#    (needs the `mcp` feature: cargo install --locked jian --features mcp)
jian dev app.op --mcp
```

Additional CLI feature builds:

```bash
cargo build --locked -p jian --no-default-features   # headless check/pack/unpack/new/perf
cargo build --locked -p jian --features prod-asp     # player --asp <path>
```

Working from a clone instead: `git clone https://github.com/ZSeven-W/jian.git`,
then replace `jian` with `cargo run --locked -p jian --` in the commands above.

Depending on the crates from your own project:

```toml
[dependencies]
jian-core = "0.2"
jian-text = "0.2" # optional pure-Rust shaping/measurement backend
```

Embedding the runtime directly:

```rust
use jian_core::Runtime;

let mut rt = Runtime::new();
rt.load_str(&std::fs::read_to_string("app.op")?)?;
rt.build_layout((800.0, 600.0))?;
rt.rebuild_spatial();

let hits = rt.spatial.hit(jian_core::geometry::point(50.0, 50.0));
```

Plug in pure-Rust shaped text metrics:

```rust
use jian_text::JianMeasure;

rt.build_layout_with(std::rc::Rc::new(JianMeasure::new()), (800.0, 600.0))?;
```

## 📦 Crates

| Crate                     | What it does |
| ------------------------- | ------------ |
| **`jian-ops-schema`**     | Canonical Pen Schema for `.op` / `.op.pack`, JSON Schema + TypeScript bindings, version negotiation, AOT layout/default-state/expression formats, and font plan scanning. |
| **`jian-core`** | Runtime kernel: `Runtime`, `Signal<T>` + `Effect`, `StateGraph` (`$app` / `$page` / `$self` / `$route` / `$storage` / `$viewport` / `$vars`), Tier-1 expressions, Tier-2 Action DSL, capability gate, gesture arena, taffy flexbox, R-tree spatial index, offline validation, and the typed three-stage `StartupDriver`. |
| **`jian-gpu` / `jian-render`** | Pure-Rust `wgpu` GPU context and two-tier WGSL renderer (no compute shaders). |
| **`jian-text`** | Pure-Rust typography, shaping, measurement, text geometry, and glyph rasterization (`parley` / `fontique` / `skrifa` / `harfrust`). |
| **`jian-ui` / `jian-kit` / `jian-widgets`** | GPUI-style pure-Rust UI framework, component library, embedded `OpDslView`, and cross-platform widgets. |
| **`jian-host-desktop`** | `winit` 0.30 + `wgpu` desktop host: pointer/keyboard translators, event-loop wake coalescing, durable application-scoped storage, bounded HTTP/images, clipboard, open-URL adapter, in-window feedback/confirm, diagnostics, native menus/deep-link seams, and `jian-player`. |
| **`jian-host-ohos`** | HarmonyOS PC host with NativeDrawing and OHNativeWindow paths for Rust views and local .op documents. |
| **`jian-host-web`** | Pure-Rust WebGPU/WebGL2 `wasm32-unknown-unknown` host with browser service adapters and touch/IME/ARIA contracts. |
| **`jian-host-wechat`** | DOM-free, zero-`wasm-bindgen` `WXWebAssembly` + `<canvas type="2d">` runtime host for WeChat Mini Programs (`packages/jian-wechat`, `packaging/wechat-miniprogram`). |
| **`jian-engine-ffi` / `jian-jni`** | Stable C ABI and Android JNI marshalling for iOS/Android embeddings. |
| **`jian-asp`** | NDJSON over stdio, Unix sockets and Windows named pipes. Use `dev-asp` for debugging or `prod-asp` for the limited interaction commands. |
| **`jian-action-surface`** | Stable action IDs, live `RuntimeStateGate`, synthetic dispatch, audit and rate limits, and an optional MCP stdio bridge. |
| **`jian-model`** | Named-part 3D model authoring, GLB compilation, previews, simulation, and local MCP tools. |
| **`jian` (CLI)** | `check [--json] [--quiet]` · `pack [--aot] [--include-fonts] [--include-images] [--target wechat --wasm PATH]` · `unpack` · `new [--template counter|form|wechat]` · `player [--ui-shell]` · `dev [--mcp]` · `perf startup/compare`. |

## 📱 WeChat Mini Program

Jian compiles to a lightweight (`<= 600 KiB` Brotli) pure C-ABI
`WXWebAssembly` binary (`jian-host-wechat`) paired with a Mini Program
`<canvas type="2d">` SDK (`packages/jian-wechat`) and a native `<input>` /
`<textarea>` IME overlay proxy:

```bash
# 1. Build the compressed WXWebAssembly runtime (requires wasm32-unknown-unknown; optional wasm-opt + brotli)
bash scripts/build-wechat-wasm.sh /tmp/jian-wechat-dist

# 2. Scaffold and export a .op app to a ready-to-open Mini Program directory
cargo run --locked -p jian -- new wx-app --template wechat
cargo run --locked -p jian -- pack wx-app/app.op ./wx-dist --target wechat --wasm /tmp/jian-wechat-dist/jian_host_wechat.wasm.br

# 3. Or open packaging/wechat-miniprogram/ directly in WeChat DevTools
```

## 🤖 AI Action Surface

Jian advertises a **derived, gated, audited** action surface to any AI client.
Two delivery channels share the same `<scope>.<verb>_<slug>_<hash4>` action
ids (so a client can swap channels without re-learning names):

```bash
# MCP — wide schemas per tool; local stdio server; opt-in `mcp` feature.
cargo run --locked -p jian --features mcp -- dev app.op --mcp

# ASP prod — flat {id, events} rows; local-only Unix socket / Named Pipe;
# explicit revoke + rotate; opt-in `prod-asp` feature.
cargo run --locked -p jian --features prod-asp -- player app.op --asp auto
# Configure the client with the printed socket path and <socket>.token.
```

Under the hood, every interactive node becomes a tool. Names follow
`<scope>.<slug>_<hash4>` — `<hash4>` is four hex chars derived from
`(node.id, BUILD_SALT)` and is dropped when the author sets
`semantics.aiName`:

| Node | Action name shape |
| ---- | ----------------- |
| `events.onTap` on `<button id="signup-cta">` | `home.signup_cta_a3f7` |
| `bindings["bind:value"] = $state.email` on `<text-input>` | `home.set_email_b012` |
| `events.onScroll` / `onReachEnd` on `<list>` | `home.load_more_c4d5` |
| `events.onPanStart` + `onPanEnd` on a card | `home.swipe_{left,right,up,down}_e6f7` (4) |
| `events.onSubmit` on a `<form>` | `home.submit_<slug>_<hash4>` |
| `route = { push: "/checkout" }` on a link | `home.open_checkout_<hash4>` |
| `semantics.aiName = "checkout"` on the same link | `home.checkout` (no `_<hash4>`) |

- **Static availability** comes from the schema (`AvailabilityStatic::Available`
  / `ConfirmGated` / `StaticHidden`). `confirm:` / `fetch DELETE|POST` /
  `storage_clear` / `storage_wipe` flip a node to `ConfirmGated` until the
  author opts back in with `semantics.aiHidden: false`.
- **Live state-gate** (`RuntimeStateGate`) drops actions whose source node or
  any ancestor evaluates `bindings.visible == false` or
  `bindings.disabled == true` against the live `StateGraph`.
- **Authorship overrides** (`aiAliases`) survive both `list` and `execute`;
  alias hits are audited with `alias_used: true`.
- **Dispatch coverage:** Tap, Confirm, Dismiss, SetValue, and OpenRoute are
  wired against the live `Runtime`. DoubleTap, LongPress, Submit, Swipe*,
  Scroll, and LoadMore are listed but return `ExecutionFailed(handler_error)`
  until their dedicated host-driver paths land.
- **Audit log + rate limit (10 calls/sec/session) + same-action concurrency
  cap + swipe throttle** are first-class.
- The `RuntimeDispatcher` wraps `&mut Runtime`, while a `SinkDispatcher` keeps
  unit tests free of `winit`.

> Build-time stable names: the `_<hash4>` suffix comes from `BUILD_SALT`
> baked in by `crates/jian-core/build.rs` (priority: `JIAN_BUILD_SALT`
> env override → `<git-short-16>-<cargo-semver>` → `<cargo-semver>` alone).
> `jian dev --mcp` prints the resolved source string on attach so prompt caches
> can key on it.

See [crates/jian-action-surface/README.md](crates/jian-action-surface/README.md)
and [crates/jian-asp/README.md](crates/jian-asp/README.md) for protocol details.

## 🛠 Development

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo test --locked --workspace --doc

# Feature-specific verification
cargo test --locked -p jian-asp --features dev-asp
cargo test --locked -p jian --features prod-asp
cargo check --locked -p jian --no-default-features --features player,mcp
cargo check --locked --target wasm32-unknown-unknown -p jian-core -p jian-host-web -p jian-host-wechat

# Docs and mobile metadata checks
python3 scripts/check-docs.py
bash scripts/check-mobile-metadata.sh

cargo run -p jian-ops-schema --bin export_schema
cargo run -p jian-ops-schema --features export-ts --bin export_ts

# Cold-start instrumentation
cargo run --release -p jian -- perf startup app.op --runs 20
cargo run --release -p jian -- perf startup app.op --runs 20 --format json > current.json
cargo run --release -p jian -- perf compare baseline.json current.json \
    --threshold 0.15 --noise-floor-ms 1.0 --label macos-aarch64

# AOT pre-bake (writes aot/initial_layout.bin + aot/default_state.bin
# into the .op.pack — runtime preloads both to skip ComputeFirstLayout
# and re-seed StateGraph defaults from the canonical snapshot)
cargo run --release -p jian -- pack --aot --aot-viewport 800x600 app.op out.op.pack
```

CI runs formatting and clippy on Linux, tests across Linux/macOS/Windows, wasm
compile checks, ASP feature builds, WeChat WASM/E2E, action-surface dependency
isolation, and the startup-budget regression workflow. Check
[.github/workflows/](.github/workflows/) for the exact matrix.

## 📌 Status and limitations

Workspace version `0.5.0` is pre-release. The default desktop CLI supports
`dev`/`player`, durable storage, HTTP/images, clipboard, open URL, and
in-window feedback/confirm with the boundaries documented in
[docs/runtime-support.md](docs/runtime-support.md). Headless builds, MCP, and
ASP are separate opt-in features.

Not implemented in this phase: WebSocket transport, system notification/share/
vibration adapters, camera/microphone/location/credential vault, and WASM logic
modules. Real desktop GUIs, OS clipboard/opener/IME, and mobile device builds
require manual or platform CI verification; see the runtime support page for
the current verification status.

Historical release notes live in the crate `CHANGELOG.md` files.

## 📚 Docs

- [Runtime support and compatibility](docs/runtime-support.md)
- [CLI reference](crates/jian-cli/README.md)
- [Core runtime](crates/jian-core/README.md)
- [Desktop host](crates/jian-host-desktop/README.md)
- [Web host](crates/jian-host-web/README.md)
- [Action surface](crates/jian-action-surface/README.md) and [ASP](crates/jian-asp/README.md)
- [Schema](crates/jian-ops-schema/README.md) and [bindings/ops.schema.json](crates/jian-ops-schema/bindings/ops.schema.json)

## 📜 License

MIT — see [LICENSE](LICENSE).

<div align="center">
<sub>built with 🦀, <code>winit</code>, <code>wgpu</code>, <code>jian-text</code>, <code>taffy</code>, and one stubborn <code>.op</code> file.</sub>
</div>
