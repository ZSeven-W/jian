# jian-host-desktop

`winit` + `wgpu` + `jian-text` desktop host for the Jian runtime. It translates
OS window events into `jian_core::gesture::PointerEvent`s and keyboard events,
wires desktop platform services into the runtime, owns the pure-Rust render
presenter, and drains diagnostics, reloads, background wakeups, and feedback
requests in the event loop.

## Pieces

| Module | What it does |
| --- | --- |
| `host` | `DesktopHost` — owns `Runtime`, `HostConfig`, optional storage session, feedback/effect state, reload/MCP/ASP drains |
| `pointer` / `keyboard` | Scale-aware winit input translation to Jian pointer/key events |
| `scene` / `wgpu_presenter` | Binding-aware scene walk and pure-Rust `wgpu` surface presentation |
| `services::storage_persistent` / `storage_session` | Application-scoped durable JSON snapshot backend, file lock, atomic commits, and document reload lifecycle |
| `services::network` / `image_resolver` | Bounded HTTP client and remote image resolver (worker cap, queue, timeout, redirect/body limits) |
| `services::clipboard` | Lazy `arboard` text clipboard adapter with trusted-activation enforcement |
| `services::open_url` | Strict HTTP(S) URL validation and parameterized OS opener adapter |
| `services::feedback` / `confirm_overlay` | Non-blocking in-window toast, closable alert, and one-shot confirm overlay |
| `services::effect_sink` / `open_url` / `router` / `storage` | Effect queue handling, URL routing/navigation, and in-memory fallback services |
| `diagnostics` / `wake` | Payload-safe, rate-limited action diagnostics and event-loop wake coalescing |
| `updater` / `menus` / `deeplink` / `app_delegate` / `win_deeplink*` | Optional updater backend, menu spec, and platform deep-link seams |
| `run.rs` / `run_drains.rs` | Event loop, reload application, wake handling, ASP/MCP drains, and shutdown |
| `bin/` | `jian-player PATH` — loads a `.op` and reports node count |

## Feature flags

| Feature | Default | Effect |
| --- | --- | --- |
| `wgpu-backend` | **on** | Compatibility marker for the always-compiled pure-Rust `wgpu` + `jian-text` backend |
| `run` | off | Event-loop helper/compatibility marker enabled by the CLI `player` feature |
| `textlayout` | off | Compatibility marker for shaped text; `with_jian_measure()` is available without extra dependencies |
| `clipboard` | off | Pulls in `arboard` and exposes `DesktopClipboard` |
| `network` | off | Pulls in `reqwest`/`futures-channel` and exposes `DesktopNetworkClient` / `DesktopImageResolver` |
| `feedback` | off | Enables `DesktopFeedback` overlay wiring (in-window, non-blocking) |
| `updater` | off | Enables the GitHub-Releases updater backend over `self_update` |
| `menus` | off | Pulls in `muda` for native menu integration |
| `mcp` | off | Wires `jian-action-surface` MCP drain into the run loop |
| `dev-asp` / `prod-asp` | off | Opt-in ASP debug/prod session support from `jian-asp` |

The crate defaults stay headless-friendly for unit tests. The CLI's `player`
feature (on by default) enables `run`, `network`, `clipboard`, and `feedback`
and adds the shared service assembly from `crates/jian-cli/src/desktop_services.rs`.

## Text measurement

Hosts can install the pure-Rust shaping backend from `jian-text` once at startup:

```rust
let host = DesktopHost::new(runtime, "MyApp")
    .with_default_menu()
    .with_jian_measure();

// Or swap it in place after constructing the host:
host.install_jian_measure();

// Custom font configuration:
let measure = std::rc::Rc::new(jian_text::JianMeasure::new());
runtime.build_layout_with(measure, (800.0, 600.0))?;
```

`jian-text` replaces the old estimator with `parley` + `fontique` shaping and
handles `auto`, `fixed-width`, and `fixed-width-height` text growth semantics.
See [runtime support and compatibility](../../docs/runtime-support.md) for host
service limits and verification status.

## Desktop storage and services

Documents that declare `storage` and a non-empty `app.id` get a durable
partition under the platform user data directory. The backend uses a bounded
single-file JSON snapshot, an OS file lock, a background worker, and atomic
temp-file replacement; reloads with the same identity reuse the session, while
ID changes are rejected and permission revocation clears the mirror/cache. See
[desktop storage isolation](../../docs/runtime-support.md#desktop-storage-isolation-and-persistence)
for paths, limits, error codes, and rename impact.

The CLI assembly only installs a desktop adapter when the runtime still has its
placeholder service, so Preview, MCP, ASP, and embedders keep their injected
implementations. HTTP/images, clipboard, open URL, feedback/confirm, and focus
behavior are described in the same runtime support document.

## Verification

```bash
cargo test --locked -p jian-host-desktop
cargo test --locked -p jian-host-desktop --features network,clipboard,feedback
cargo test --locked -p jian-host-desktop --test desktop_storage
cargo test --locked -p jian-host-desktop --test startup_budget
```

Real GUI windows, OS clipboard/opener, IME composition, and native menus are
manual checks; automated tests cover the adapters with local servers and fake
backends. WebSocket transport and OS notification/share vibration adapters are
not implemented in this phase.

## License

MIT
