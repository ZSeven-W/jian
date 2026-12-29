# jian (CLI)

Command-line toolchain for the Jian runtime (`.op` files).

```bash
cargo install --path crates/jian-cli
jian --help
```

## Feature builds

| Build | Features | Commands / services |
| --- | --- | --- |
| Default desktop | `player` (default) | `check`, `pack`, `unpack`, `new`, `player`, `dev`, `perf`; wgpu event loop, durable storage, bounded HTTP/images, clipboard, open URL, feedback/confirm |
| Headless | `--no-default-features` | `check`, `pack`, `unpack`, `new`, `perf`; no window or system services |
| MCP | `mcp` (combine with `player` when disabling defaults) | Adds `--mcp` to `jian dev` for a stdio MCP server |
| ASP prod | `prod-asp` | Adds `--asp <path>` and `--asp-permission` to `jian player` |
| Compatibility alias | `wgpu-backend` | Alias for `player` retained for existing downstream builds |

The default feature is deliberately `player`; a headless CI container can use
`cargo build --locked -p jian --no-default-features`. The `mcp` and
`prod-asp` surfaces stay out of default builds. See [runtime support and
compatibility](../../docs/runtime-support.md) for the full matrix and
authorization requirements.

## Commands

| Command | What it does |
| --- | --- |
| `jian check PATH [--json] [--quiet]` | Parse and validate a `.op`; run offline semantic validation of actions, expressions, bindings, control flow, and state writes. Exit `0` clean, `1` warnings, `2` parse/I/O/semantic error. |
| `jian pack INPUT OUTPUT [--target pack\|wechat]` | Bundle a `.op` into `.op.pack` with `manifest.json`, or export a WeChat Mini Program directory with `--target wechat [--wasm PATH] [--appid ID]`. Supports `--include-fonts`, `--include-images`, `--aot`, and `--aot-viewport WxH`. |
| `jian unpack INPUT OUT_DIR` | Inverse of `pack`; guards against zip-slip. |
| `jian new NAME [--template counter\|form\|wechat] [--path DIR]` | Scaffold a project from an embedded template with `{{APP_NAME}}` / `{{APP_ID}}` substitution. |
| `jian player [OPTIONS] PATH` | Open a `.op` or `.op.pack` in a desktop window. Options: `--size WxH`, `--title`, `--icon`, `--fullscreen`, `--dpi`, `--debug-overlay`. With `--ui-shell` (plus optional `--ui-shell-out FILE` / `--ui-shell-tap X,Y`), uses the isolated offscreen `OpDslView` path rather than the real desktop host. |
| `jian dev [OPTIONS] PATH` | Run like `player`, watch the file, and hot-reload on save while preserving runtime state. Accepts the player window options and, with the `mcp` feature, `--mcp`. |
| `jian perf startup PATH [--runs N] [--format table\|json]` | Measure cold-start phase timings through the `StartupDriver` graph. |
| `jian perf compare BASELINE CURRENT [--threshold R] [--noise-floor-ms MS] [--format table\|json\|markdown] [--label NAME]` | Compare two startup JSON reports and fail on regressions above the threshold and noise floor. |

### `jian player --asp`

With `prod-asp`, `jian player` accepts `--asp <path>` (a local Unix socket or
Windows Named Pipe path, or `auto`) and `--asp-permission
<observe|act|full>`. The document must declare `app.capabilities`; TCP /
`host:port` forms are rejected. The player writes a per-process token file
alongside the listener for operator revoke/rotate.

### `jian check` diagnostics

Human mode writes semantic errors to stderr and warnings/summary to stdout.
`--json` writes one JSON object per line to stdout with no human text; a clean
run prints nothing. Semantic diagnostics use `kind: "semantic"` with
`detail.code`, `detail.path` (JSON Pointer), and `detail.message`; parse and
I/O failures use `parse_error` / `io_error`. `--quiet` only suppresses the
human success line. See [runtime support](../../docs/runtime-support.md#jian-check-diagnostic-format)
for details.

### Desktop services and storage

The default desktop build installs the shared service assembly unless the host
already supplied a service: bounded HTTP/images, lazy clipboard with trusted
activation, validated HTTP(S) open-URL handling, in-window toast/alert/confirm,
focus handling, sanitized diagnostics, and application-scoped persistent
storage for documents that declare `storage` and a non-empty `app.id`.
Storage partitions, limits, rename behavior, and error codes are documented in
[runtime support](../../docs/runtime-support.md#desktop-storage-isolation-and-persistence).

## Development checks

```bash
cargo test --locked -p jian --test cli_subcommands
cargo test --locked -p jian --features prod-asp
cargo test --locked -p jian --test desktop_storage_restart
cargo build --locked -p jian --no-default-features
cargo check --locked -p jian --no-default-features --features player,mcp
```

## License

MIT
