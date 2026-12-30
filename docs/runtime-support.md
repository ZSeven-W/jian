# Runtime support and compatibility

This page describes the runtime behavior of workspace version **0.5.0**. It is
the canonical reference for the capability matrix, desktop storage isolation,
action/state syntax, `jian check` diagnostics, and migration risks referenced
from [README](../README.md) and the crate READMEs.

## Capability matrix

### CLI surfaces

| Surface | Build / feature | Default | Authorization | Status |
| --- | --- | --- | --- | --- |
| Desktop player / dev | `jian` default feature `player`; enables desktop event loop, wgpu backend, HTTP/images, clipboard, feedback | On | Host trust allowlist for declared sensitive capabilities plus fresh, single-use interaction grants (document generation, 5 s TTL, effect-scoped) for clipboard/open-URL actions; hot-reload added capabilities require explicit host authorization | Implemented; core/desktop/CLI regression tests pass on macOS with simulated input/fake services; real window input, OS clipboard/opener/IME, and manual GUI acceptance were not run in this environment |
| Headless CLI | `cargo build -p jian --no-default-features`; `check`, `pack`, `unpack`, `new`, `perf` | Off when disabling default features | None | Implemented and tested; no `dev` / `player`, window, network, clipboard, or storage session |
| MCP | CLI feature `mcp`; `jian dev --mcp` | Off | Same action policy and capability checks as the loaded document | Optional; compile-checked with `player,mcp`; `jian-action-surface` has an MCP smoke test under `mcp` |
| ASP dev | `jian-asp` feature `dev-asp` (default for the standalone crate); optional `jian-host-desktop/dev-asp` | Not built into the `jian` CLI | Host/session token; full debug verbs | Library surface implemented; not exposed as a CLI flag in this tree |
| ASP prod | CLI feature `prod-asp`; `jian player --asp <path> [--asp-permission observe\|act\|full]` | Off | Requires `app.capabilities`; per-user token file, local-only transport | Optional; Unix socket path tested on macOS; Windows Named Pipe implementation exists but was not executed locally |
| Offscreen UI shell | `jian player --ui-shell` | Available in desktop builds | Isolated offscreen path | Intended for automation/layout summaries, not a substitute for real desktop or system-permission acceptance |

### Desktop host services

The shared CLI assembly in `crates/jian-cli/src/desktop_services.rs` installs
these adapters only when the runtime still has its placeholder service. This
preserves host-injected services (Preview, MCP, ASP, embedders).

| Capability | Wiring and limits | Authorization / behavior | Verification |
| --- | --- | --- | --- |
| HTTP fetch | `DesktopNetworkClient`: 4 worker threads, bounded queue of 16, 30 s total timeout including queue wait, at most 3 redirects (HTTP/HTTPS only), 4 MiB response limit, bounded streaming reads. Queued requests carry a deadline and drop-triggered cancellation; canceled/expired queued jobs are skipped before network I/O. A request already handed to reqwest may reach the peer and its result cannot undo remote effects | Requires `network` in `app.capabilities` **and** the host trust allowlist; errors go through existing failure/on_error paths | Local HTTP server tests for methods, headers, JSON/text/empty/non-success statuses, timeout, limits, saturated-queue cancellation, queue-inclusive timeout, and document-switch cancellation; trust-denied tests assert zero server hits |
| Remote images | `DesktopImageResolver` uses the same bounded queue, cancellation, 30 s total timeout, and deadline policy with a 64 MiB image cap; local and embedded resources stay on the existing local path. Trust/capability is re-checked at dispatch as well as admission | Requires `network` and host trust authorization before a remote request; denied requests never reach the resolver | Local HTTP image tests including saturated-queue cancellation and trust-denial zero-hit checks; real window pixels were not captured in automation |
| Text clipboard | `DesktopClipboard` over `arboard`, lazily initialized on first use; initialization failure is remembered and reported without exiting the window | Requires `clipboard` and a fresh single-use host grant issued only at meaningful native input points (mouse press, non-repeat key press, touch start), bound to document generation, 5 s TTL, and effect; delayed, replayed, expired, wrong-document, focus-lost, or missing grants are rejected with no fallback. Copy prefers an installed EffectSink and falls back only on Unsupported | Fake-backend tests cover UTF-8, lazy failure, no-activation, expired, wrong-document, replay, second-operation re-confirmation, and single invocation; real OS clipboard not automated |
| Open URL | `DesktopOpenUrl` accepts only absolute HTTP(S) URLs with a host; rejects credentials, malformed hosts/ports, backslashes, control characters, and other schemes; invokes OS opener with argv (no shell string) | Requires `network` plus the same fresh single-use interaction grant. `Accepted` means the opener accepted the request, not that the page loaded; desktop `Rejected`/`Unavailable`/`Failed` block the success chain and `Cancelled` uses `ActionError::Aborted`, so success markers do not run when no link opened. Embedded Preview EffectSink rejection keeps its previous warning+Ok contract | Recording-opener tests for one open, zero opens on no-activation/expired/replay/wrong-doc/invalid URL, failure behavior, URL escaping, chain-blocking, and Preview EffectSink compatibility; real browser launch not automated |
| Toast / alert / confirm | `DesktopFeedback` renders non-blocking in-window overlays; timed toasts expire without blocking input; alerts can be dismissed; confirm resolves once | No capability gate; unavailable feedback reports `Unavailable` instead of user cancellation | Unit tests for timed toast, overlay alert, confirm/cancel branches, window close/reload cleanup |
| Focus / keyboard | `focus` and `blur` use the existing focus/IME path; `dismiss_keyboard` has no software keyboard on desktop and emits a diagnostic warning | Host-side focus state; IME request seams exist | Focus/IME state tests; interactive IME composition was not automated |
| WebSocket | No desktop/CLI adapter in this phase | `ws_connect` / `ws_send` / `ws_close` remain capability-gated and fail with an explicit WebSocket unsupported diagnostic | Tests assert the diagnostic; no live WebSocket transport |
| System notification / share / vibrate / haptic | Registered core platform actions, no desktop adapter | Capability-gated; without an adapter they emit a payload-safe unsupported diagnostic | Core/desktop action tests; not implemented as OS integrations in this phase |
| Camera / microphone / location / credentials vault / WASM logic modules | Not implemented in this phase | Not silently emulated | Not verified; `call` with the default null logic provider fails as service unavailable |
| Desktop storage | `PersistentStorage` is installed before first layout and restored on reload | Requires `storage`, a non-empty `app.id` and host authorization. New capabilities on reload require an explicit grant. | Temporary directories, fault injection, cancellation, reloads, revocation, separate writer and reader processes, and initial layout for AOT packs. GUI restart checks remain manual. |

### Other hosts and targets

| Target | Build / feature | Default | Authorization | Status |
| --- | --- | --- | --- | --- |
| Web host | `jian-host-web` on `wasm32-unknown-unknown`, default `wgpu-backend` (pure-Rust WebGPU/WebGL2, `jian-gpu` / `jian-render` / `jian-text`) | Crate default | Browser services implement network, storage, image, clipboard, and platform; clipboard and open-URL require fresh browser activation | Rust/wasm target check is the gate; browser interaction/E2E is not part of current CI. The `packages/jian-web` TypeScript wrapper still contains a legacy optional script-injection path and was not verified as a pure-Rust loader here |
| WeChat Mini Program | `jian-host-wechat` on `wasm32-unknown-unknown`; DOM-free, no `wasm-bindgen`, Canvas 2D + `WXWebAssembly` | Library | `app.capabilities`; `wx.*` bridge services | CI workflow builds a <=600 KiB Brotli runtime and runs `@zseven-w/jian-wechat` E2E; not executed in this local run |
| HarmonyOS PC / 2in1 | ARM64 native [Stage host](../packaging/harmony-pc/README.md) with NDK custom drawing, N-API and Rust wgpu | DevEco archive or source build | Local .op files, Gallery, PC input, ArkWeb overlays, status bar extension and QuickBar tasks (API 22+) | Cross-compiled and packaged as unsigned HAP. Window contracts pass on host. Device GPU, OS input method, desktop services and signing remain unverified |
| iOS player | `jian-engine-ffi` (default features `wgpu-backend`, `textlayout`; `debug-hooks` opt-in for debug fault seams) + SwiftUI/UIKit shell | Default archive features | Engine capability requests bridged to HTTP/image, confirm, clipboard, open URL | Source-contract validation passes; simulator/device build and link were not executed (no iOS target/toolchain in this environment) |
| Android player | `jian-jni` (default features `wgpu-backend`, `textlayout`; `debug-hooks` test builds only) + Kotlin shell | Default library features | HTTP/image, confirm, open URL implemented; clipboard returns not supported; debug hooks only in debug builds | Metadata/docs/shell checks pass; NDK, APK, emulator, and device acceptance were not executed (missing `cargo-ndk`/NDK) |
| Gallery / 3D examples | `jian-gallery` default `desktop`; needs wgpu graphics device for interactive scenes | Desktop demo | Local only | Existing automated tests are part of the workspace test run; interactive game/recording commands were not run here |

## Desktop storage isolation and persistence

Storage is enabled only when the document declares the `storage` capability,
has a non-empty `app.id`, and the host trust policy authorizes `storage`. The
desktop CLI treats an explicitly opened local source as trusted for its initial
declared capabilities only; capabilities added by hot reload remain denied
until an explicit host authorization, and denied requests create no partition
directory. Without these conditions the CLI logs a warning and disables the
service. Other hosts (Web, WeChat, mobile) keep their own storage services and
never receive the desktop backend.

- **Partition identity**: desktop mode (`dev` or `player`), the canonical
  document source path, and `app.id`. The directory name is the BLAKE3 hex
  digest of `jian-storage-partition-v1\0` + mode + `\0` + lossless path bytes +
  `\0` + app ID. The app version is not part of the identity.
- **Location**:
  - macOS: `$HOME/Library/Application Support/Jian/storage/v1/<mode>/<digest>/`
  - Windows: `%LOCALAPPDATA%\Jian\storage\v1\<mode>\<digest>\` (falls back to `APPDATA`)
  - Linux: `$XDG_DATA_HOME/Jian/storage/v1/<mode>/<digest>/`, or `$HOME/.local/share/Jian/storage/v1/<mode>/<digest>/`
- **Files and locking**: `snapshot.json` (format version 1) and
  `storage.lock`. A single background worker serializes operations through a
  bounded queue (capacity 64), and an OS file lock gives one writer per
  partition. A second instance gets `storage_busy`; it never falls back to an
  empty or in-memory success. Symlink partitions/files are rejected and the
  directory is restricted to the current user on Unix.
- **Limits and commit**: at most 4 MiB of encoded partition data and 256 UTF-8
  bytes per key. Writes build a candidate snapshot, write a unique temporary
  file in the same directory, fsync it, atomically replace the previous file,
  and fsync the parent directory where supported. Only the confirmed worker
  reply publishes state and resumes dependent actions. A queued write whose
  caller future was dropped/revoked before the worker starts is skipped and
  never commits; a request already being committed is a distinct boundary and
  may still complete.
- **Failures (pre-replace vs post-replace)**: write/sync/replace failures before
  replacement keep the old file, leave runtime state unchanged, block the
  success chain, and run `on_error` once. After the snapshot file has been
  atomically replaced, a parent-sync failure returns `storage_unconfirmed`
  while the worker/disk hold the new committed snapshot; the runtime
  mirror/cache is resynchronized from the backend and the failure is reported
  distinctly (never as rolled back or confirmed). Corrupted snapshots and
  future format versions preserve the original bytes and return an error
  instead of clearing or overwriting them. Error codes are `storage_busy`,
  `storage_io`, `storage_limit`, `storage_corrupted`,
  `storage_future_version`, `storage_invalid_scope`, `storage_invalid_key`,
  `storage_unavailable`, and `storage_unconfirmed`.
- **Reload, trust and permission changes**: a hot reload with the same mode,
  source, and `app.id` atomically validates/stages the document and layout,
  reuses the backend/lock without blocking the UI thread, and queues an
  snapshot read on the storage worker. If another write reaches the mirror
  while a snapshot is pending, the runtime retries before applying it.
  Changing `app.id` during reload is rejected with a restart instruction and
  keeps the old document, state and lock. When a storage session is bound,
  `DesktopHost::open_file` requires the same canonical source path. Open a
  different file in a new session, even when its application ID matches.
  Revoking storage closes the backend and skips unstarted writes. An operation
  already committing may finish before the lock is released. The host wakes
  the event loop to clear the mirror and cache on the next pump. Reauthorize
  and reload to restore saved values. Tests cover separate writer and reader
  processes for dev and player, and in-process startup for AOT packs.
- **Rename and move impact**: moving, copying, or renaming the source file (or
  switching between a raw `.op` and a packed `.op.pack`, or between `dev` and
  `player`) changes the partition identity. Data is not migrated or shared
  automatically; copy it explicitly with a trusted host if needed.
- **Data scope and migration**: this is ordinary preference storage, not a
  credential vault and not encrypted. The previous empty backend wrote no
  durable data, so there is no legacy migration. `StateEntry.persist`
  auto-persistence is not defined in this phase; use the storage actions.

## Action and state syntax

- A document's action list is a JSON array of single-key action objects, for
  example `[{"set": {"$app.count": "$app.count + 1"}}]`. Action names and
  required fields are checked offline by `jian check` and again by the runtime
  factory.
- State path grammar is `$scope` followed by `.key` or `[index]` /
  `["quoted key"]` segments. Bracket contents are scanned outside quotes and
  escapes, so quoted keys may contain `]`; content immediately after a closing
  bracket requires a separator (`.` or `[`), so ambiguous forms such as
  `$app.obj[0]field` are rejected. Named scopes are `$app` (with `$state` as
  the app-scope alias), `$page`, `$self`, `$vars`, plus read-only
  `$route`, `$storage`, and `$viewport`. Writes require an explicit writable
  scope and a named first segment; array indexes must be non-negative and fit
  in the platform index type. `$route`/`$storage` writes fail; a single-segment
  `$viewport` write keeps the historical runtime warning and no-op, while
  nested `$viewport` writes fail as read-only. Offline validation reports all
  read-only targets as errors.
- Nested `set` copies the existing root value, validates every segment, and
  commits the root once; a failure leaves the root unchanged and emits no
  update. An existing parent object may receive a new leaf key, but missing
  intermediate containers are not created automatically. Static validation now
  matches this rule (new final key allowed, missing intermediate rejected) and
  probes every `oneOf` candidate when composing path types, so union results
  are order-independent. Array out-of-bounds, negative/overflowing indexes,
  empty segments, trailing dots, and container mismatches return structured
  errors without expanding arrays or panicking.
- `toggle` accepts only a target that may be boolean across all `oneOf`
  candidates; dynamic/missing paths remain conservatively accepted. `delete`
  writes `null` and does not remove array elements or shift indices. `reset`
  dispatches to state reset for `$`-prefixed targets and navigation reset
  otherwise. `fetch.into`, `fetch.loading`, `paste.into`, and `call.into`
  share the same write path; missing optional fields are distinct from present
  non-string values, which report a structured `invalid_field` at the actual
  field pointer. Cancellation/reload clears only the corresponding loading key.
- Expressions use the Tier-1 expression language (for example
  `"$app.count + 1"` or template strings with backticks); bindings refresh
  after root writes in both ordinary and responsive state modes. Preview and
  external host policies keep their existing ability to allow safe sibling
  actions after a policy rejection.

## `jian check` diagnostic format

- Exit code `0`: clean; `1`: warnings only; `2`: any parse, I/O, or semantic
  error. `--quiet` only suppresses the human success line; warnings and errors
  still print.
- Human mode writes semantic errors to stderr and warnings/summary to stdout;
  `--json` writes one JSON object per diagnostic line to stdout with no human
  text or color. A clean JSON run prints nothing.
- Semantic diagnostics use `kind: "semantic"` and a detail object with stable
  `code`, JSON Pointer `path`, and `message`, plus optional `node_id`,
  `action`, and `field`:

```json
{"severity":"error","kind":"semantic","detail":{"code":"unknown_action","path":"/children/1/events/onTap/0","message":"Unknown action 'not_an_action'","node_id":"save"}}
```

- Stable semantic codes include `unknown_action`, `invalid_expression`,
  `missing_field`, `invalid_field`, `invalid_action`, `missing_capability`,
  `missing_context`, `invalid_state_path`, `read_only_target`,
  `state_type_mismatch`, `max_depth_exceeded`, `missing_document_id`, and
  `internal_error`. Parse and I/O failures in JSON mode emit
  `kind: "parse_error"` or `kind: "io_error"` with `detail.message`.
- Existing load warnings and screen-projection warnings keep their previous
  kinds and severity; semantic diagnostics are ordered stably and paths escape
  JSON Pointer special characters.

## Compatibility and migration risks

- **Unavailable storage is no longer silent success**: `NullStorageBackend` now
  returns `storage_unavailable` for writes, deletes, and clears. Tests and
  embedders that need mutable storage must inject an explicit backend.
- **Full storage mirror is opt-in**: only the desktop storage session enables
  the complete state mirror for non-responsive documents; other hosts retain
  their previous behavior.
- **Nested state writes broaden accepted documents**: nested `toggle` is now
  accepted (an old preview-only rejection test was updated intentionally).
  Invalid writes remain atomic failures.
- **Stricter checks can fail old scripts**: `jian check` may exit `2` for
  deterministic semantic errors that previously exited `0`. Update scripts to
  handle exit codes `0/1/2` and parse NDJSON from `--json`.
- **Desktop URL opening is stricter**: only absolute HTTP(S) URLs with a host
  are accepted, and desktop opening requires a fresh single-use interaction
  grant plus `network`. Rejected/cancelled/unavailable/failed outcomes stop
  the success chain on desktop (Preview EffectSink rejection retains warning+Ok
  compatibility). `open_url` acceptance is not a guarantee that the external
  page loaded.
- **Clipboard requires a fresh single-use grant**: scheduled, automated,
  delayed/expired, replayed, wrong-document, focus-lost, reload-spawned, or
  missing-activation chains are rejected; there is no fallback to an unguarded
  clipboard path, and a second sensitive operation requires a new interaction.
- **Host trust allowlist gates declared capabilities**: capability declaration
  is necessary but not sufficient on desktop. Hot-reload additions (including
  storage/network/clipboard) are denied with a trust warning and zero
  requests/disk access until an explicit host authorization.
- **Feedback outcome changed for hosts without feedback**: a missing feedback
  service reports `Unavailable` rather than silently acting as user cancel;
  desktop toast/alert/confirm are in-window overlays and do not open native
  blocking dialogs.
- **Diagnostics are sanitized**: action diagnostics carry fixed codes/reasons
  and action names only; payloads, URLs, clipboard text, storage keys, and
  platform bodies are not printed. Repeated failures are bounded/rate-limited.
- **Storage format**: snapshot format version 1 is the only writable format.
  Future versions are preserved and rejected; do not downgrade by deleting the
  original file. Reverting the desktop storage wiring before reverting the
  backend prevents accidental access.
- **Platform gaps are explicit**: WebSocket, OS notification/share/vibration,
  camera/microphone/location/credential-vault, and WASM logic modules are not
  implemented in this phase and report unsupported/unavailable rather than
  pretending success. Real desktop GUI, OS clipboard/opener, IME, and mobile
  device builds remain manual/CI verification items.


## Reproducible checks

```bash
python3 scripts/check-docs.py
bash scripts/check-mobile-metadata.sh
cargo test --locked -p jian-core -p jian-ops-schema
cargo test --locked -p jian-host-desktop --features network,clipboard,feedback
cargo test --locked -p jian --test cli_subcommands
cargo test --locked -p jian --features prod-asp
cargo build --locked -p jian --no-default-features
cargo build --locked -p jian
```
