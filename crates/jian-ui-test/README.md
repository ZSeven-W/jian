# Jian UI Test

Drive a mounted native Jian UI view or a local `.op` document in process. Logical input and assertions need neither a window nor a GPU. PNG capture needs a working wgpu adapter. The production `jian` player and this development tool are separate executables.

## Try it

Use the release archive or install from crates.io. In the Jian checkout, substitute `cargo run --locked -p jian-ui-test --` for the executable.

```sh
cargo install --locked jian-ui-test
jian-ui-test run @editor --record editor-regression.json
jian-ui-test run editor-regression.json --app editor --inspect --out artifacts
jian-ui-test run @forms
jian-ui-test run @narrow
jian-ui-test run @embedded
jian-ui-test inspect --op app.op
jian-ui-test audit --app editor
```

Each CLI run starts a new 1180 × 820 logical window. The built-in roots are `gallery` (default), `forms`, `workspace`, `island` and `editor`. The bundled `@editor` plan selects the editor automatically. `--op` mounts your document. Standalone CLI processes do not attach to arbitrary applications.

The runner writes JSON on stdout. Exit 0 means success. Exit 1 means an assertion or an interaction failed. Exit 2 indicates a malformed plan, invalid arguments or a runner error. An assertion failure keeps its step number if optional capture also fails. `--out DIR` writes report.json and attempts failure.png on failure. Use a fresh directory. `--png FILE.png` explicitly requests a screenshot, including on success. A screenshot renders another frame at the current virtual time.

## Replay contract

```json
{
  "steps": [
    {"op":"click_role","role":"textInput","label":"Layer name","within":"editor"},
    {"op":"key","key":"ctrl-a"},
    {"op":"ime","preedit":"tu"},
    {"op":"ime","commit":"图层"},
    {"op":"click","id":"rename"},
    {"op":"expect","role":"image","label":"Layer","value":"图层"}
  ]
}
```

Unknown steps and fields fail parsing. The plan limit is 4096 steps. JSON IDs refer to string IDs. The Rust API also accepts integer and tuple IDs. Roles use AccessKit camelCase names. The optional `within` field selects an ancestor ID. Duplicate matches are errors.

| Operation | Fields | Behavior |
| --- | --- | --- |
| `click` | `id`, optional `fallback` | Click the visible center through actual input routing. A recorded fallback names the role, label and optional ancestor. |
| `click_role` | `role`, `label`, optional `within` | Require a unique native or embedded semantic target. |
| `key`, `text` | `key` or `text` respectively | Dispatch a keystroke such as `shift-tab` or commit text to the focused field. Assert the resulting value. |
| `ime`, `expect_preedit` | `preedit` and/or `commit`, or `text` for the assertion | Test composition without a system IME candidate window. |
| `resize` | `width`, `height`, optional `scale` | Logical dimensions of 1–4096, scale 0.5–4, maximum physical edge 8192. |
| `hover`, `touch` | `id` | Move to a native target or tap a native click listener. |
| `scroll`, `drag` | `id`, `dx`, `dy` | Pixel deltas. Drag also accepts `steps` from 1 to 128 and `touch: true`. Positive wheel delta moves toward the top. |
| `advance` | `ms` | Advance virtual time and pump mounted documents. |
| `wait_for` | `role`, `label`, `timeout_ms`, optional `within`, `value` | Wait up to 60,000 virtual milliseconds. Report the first failure and pending deadlines. |
| `expect` | `role`, `label`, optional `within`, `value`, `visible`, `disabled`, `focused` | Match one node with the requested properties. Visibility uses clipping and hit testing at the visible center. |
| `expect_size` | `id`, `min_width`, `min_height` | Native logical layout size before viewport clipping. |
| `expect_absent`, `expect_blocked` | `id` | Distinguish removal from a semantic control intercepted by another layer. |
| `expect_state` | `key`, `value`, optional `within` | Compare a top-level .op app state value. Scope by the document host ID. |
| `expect_caret` | `visible` | Check the virtual blink phase. |

Native Input receives one text or IME commit as one undoable edit. It converts
each tab or line break to a space, treating CRLF as one break. TextArea
keeps tabs and normalizes CRLF and CR to LF. A physical `tab` key moves focus.
Navigation and deletion operate on grapheme clusters. Selection offsets stay
in UTF-16 units. Use `ctrl-z` or `cmd-z` to undo an edit and `ctrl-shift-z` or
`cmd-shift-z` to redo. History retains up to 128 edits and 1 MiB of changes
per field. Replacing the value programmatically or making an edit over the
byte budget resets history.

See [the editor plan](scenarios/editor.json) and [the embedded example](scenarios/embedded.json). `--record FILE` captures explicit inputs and generates assertions for changed controls. The runner verifies the generated plan in a fresh session before writing a new file. Review generated expectations for business correctness. `--repair FILE` only substitutes an explicitly recorded, unique semantic fallback for a missing ID. Disabled, blocked or ambiguous targets still fail.

`jian-ui-test fix-op source.op --out candidate.op --width 390 --height 844` adjusts eligible, absolutely positioned tap rectangles to a 44 px minimum and clamps them inside the parent. It skips uncertain overlaps, verifies edited controls by remounting, and writes a new file. Review edits and replay the original scenario against the candidate.

## Drive an application

Use `jian-ui-test = { version = "0.4", default-features = false }` under dev-dependencies for the lightweight runner. Mount the same root used by your application.

```rust,ignore
let mut cx = jian_ui::TestAppContext::new(800., 600.);
let root = cx.new_entity(MyEditor::new);
cx.mount_root_view(&root);
let plan = jian_ui_test::Scenario::parse(include_str!("interaction.json")).unwrap();
let report = plan.run(&mut cx);
assert!(report.ok, "{report:?}");
```

Hosts can schedule named virtual callbacks with `window.schedule_after` and cancel them with `cancel_scheduled`. Advance with `window.advance_time(ms, &mut app)`. This drives the window timeline, caret phase and embedded runtime pumps. External processes and operating system clocks keep running normally. Custom elements should use `Window::register_a11y_hitbox` for semantic clicks.

Inject `fixtures::MemoryStore` and `fixtures::FakeHttp` or pass `--fixtures file.json` with a mounted document. Unknown requests fail locally. The runner does not grant undeclared capabilities. Native view code can still call real services, so use test doubles and synthetic data.

```json
{"storage":{"name":"demo"},"http":[{"method":"GET","url":"https://example.invalid/items","status":200,"body":[1,2]}]}
```

## Inspector and MCP

Launch `jian-ui-test mcp --app editor` or `jian-ui-test mcp --op app.op` as a local stdio MCP server. Use one session for successive actions. In a development executable with the tools feature, pass a mounted context to `tools::session::Session::from_context` and run `tools::protocol::serve` on the UI thread.

| Tool | Purpose |
| --- | --- |
| `ui_inspect`, `ui_audit` | Stable keys, roles, ancestry, hit paths, blockers, focus and target-size diagnostics. |
| `ui_run`, `ui_recording` | Execute steps against the live session. Set `record` explicitly to retain synthetic inputs and inferred assertions. |
| `ui_repair`, `ui_fix_op` | Replay with semantic fallback or return a corrected document copy in memory. |
| `ui_screenshot`, `ui_asp_inspect` | PNG readback and read-only ASP inspection of embedded documents. |

The server takes newline-delimited JSON-RPC over stdin. It opens no TCP listener. The tool set has no shell or arbitrary file-write command. Labels, inspection output, recorded input, document copies and screenshots can contain private data. Use fixtures. Keep development instrumentation out of production binaries.

## Visual regression and performance

```sh
jian-ui-test matrix --out semantic
jian-ui-test matrix --png --font fonts/Roboto-Regular.ttf --font fonts/SourceHanSansCN-Regular.otf --out reference
jian-ui-test matrix --png --font fonts/Roboto-Regular.ttf --font fonts/SourceHanSansCN-Regular.otf --baseline reference --out actual
jian-ui-test profile --gpu --runs 20
jian-ui-test stress --runs 20 --gpu
```

Use installed font paths or the files under `crates/jian-host-web/assets/fonts/` in the checkout. The matrix runs 48 combinations of four themes, three densities, two widths and English long text or Chinese input. Pixel comparison requires explicit fonts, a matching environment and distinct directories. Changed pixels are highlighted in `.diff.png`. The per-channel `--threshold` defaults to zero. CI compares two passes on the same runner to detect nondeterminism. Retain a reviewed reference directory for cross-revision comparisons.

The profiler compares full and retained layout on the Gallery workspace with its 100k-row virtual list, the form and the 3D island. It reports frame, layout, prepaint, paint recording, hit testing, text metrics, optional GPU submission plus readback, process RSS when available, and output equality. Timings include overlapping subphases. Use `Window::set_incremental_layout(true)` to retain Taffy nodes. Call `Div::cache_paint(key, revision)` only on self-contained layers and update the revision whenever their visual content changes. Reuse an offscreen renderer across frames with `render_wgpu_rgba8_with`.

## Component market and design system

```sh
jian-ui-test market --html components.html --export catalog.json
jian-ui-test market selection
jian-ui-test tokens --theme hc-dark --density touch --out tokens.json
jian-ui-test new counter my-counter --tokens tokens.json
cd my-counter
cargo test
cargo run
```

The offline catalog supports eight native starter kinds. Share a data-only catalog and use `--catalog FILE` with `market` or `new`. A custom entry selects a built-in template and supplies a label, category and version. New projects include a native root, tokens, component metadata, a JSON interaction and a Rust test. They require a new destination. For local development set `--local /path/to/jian`.

The `jian-kit` feature `design-tokens` exposes `tokens::tokens` and `tokens::apply`. Theme names are dark, light, hc-dark and hc-light. Density is compact, default or touch. Customize semantic colors, corner radii and focus width. Metrics and contrast are derived when exporting a preset. Use the bundled jian-ui-test and jian-ui-app skills in a skills directory supported by your agent.

## Performance checks

Run `jian-ui-test profile --explain --runs 3` to inspect a separate headless
pass over the Gallery tabs, editor, text composition, list scrolling and 3D
island. The `diagnostics.samples` array gives the scene operation count,
raster eligibility, planned BGRA upload bytes and dirty rectangle in physical
pixels. Unsupported frames show the fallback reason and zero-based operation
index. The CPU planner does not create a native window. Its output does not
measure device or network traffic.

Run `jian-ui-test stress --runs 20` for a headless check. It builds a moving
window of at most 25 rows in a million-row list, dispatches Chinese composition
and key events in memory, checks empty pointer moves, shares one text engine
across eight independent scene hosts and sends repeated and changed .op
documents. The optional `--gpu` flag exercises 10,000 rectangles during pan
and zoom and a glass overlay on an animated 3D view. It only uses offscreen
textures. GPU timings include readback. The first GPU pass warms the pipelines.

The JSON uses nanoseconds for CPU and GPU durations and bytes for process RSS
when available. In-process key dispatch excludes the OS and display. Empty
pointer redraw counts measure scheduling decisions, not power consumption.
The test fails on incorrect behavior. Absolute timing varies by adapter and load.

The separate Hosted window regression workflow runs on GitHub-hosted Ubuntu
with a private Xvfb display, local X11 raster presentation and Mesa Vulkan. The fixture checks its runner
environment before creating a window. The controller verifies the client's
PID, title and focus. Three launches and 60 Return events measure mapping,
appearance of all 100 cell backgrounds and input-to-color change, including
X11 readback. The same frames are checked for visible labels after reading
the clock. The JSON reports whether the first and all launches reach a full
grid in under 350 ms, and whether key P50 and P95 are below 10 and 16.67 ms.
These timing targets are reported separately from functional failures on
shared hosts. Set `JIAN_TRACE_PRESENT=1` in a hosted job for per-frame
acquisition, recording, submission and presentation times in microseconds.
On CPU Vulkan adapters supporting surface uploads, solid rectangles
with pixel-aligned or fractional edges, strokes, rounded clips, drop shadows, axis-aligned
separators and grayscale glyphs can use a single upload. Unsupported effects
retain the standard renderer. In local X11 sessions without the DRI2 and DRI3 extensions,
event-driven views can submit the same pixels through a backing pixmap
while the host is still scene-only. The first unsupported scene initializes
wgpu and submits the recorded frame once, retaining application state.
Apps expecting cached layers can use `jian_gallery::desktop::run_view_with_gpu_warmup`.
It starts Vulkan device and pipeline preparation on a worker after the first
software X11 presentation. On software Vulkan a private 16 × 16 offscreen
pass also exercises layer composition to trigger first-use compilation. Ordinary `run_view` keeps its lazy behavior.
A cache hint can be painted directly while preparation runs. The host
then requests one redraw to build the layer from the latest state. Other
unsupported effects can still wait for unfinished preparation.
The hosted grid opts into this mode and reports the transition separately.
After the 60 measured Return events, the job separately checks rounded
corners, changing and restoring one cell, and a cached layer that needs wgpu.
For a native X11 session it verifies both compact uploads and the transition
to the general renderer. The last trial includes these additional timings. Logs and JSON are attached to the workflow run.
Keep results separate from physical displays and other machines.
