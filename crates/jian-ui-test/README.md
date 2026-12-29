# Headless Jian UI scenarios

`jian-ui-test` is an unpublished development crate for a mounted Rust view. Layout and input run in process without a display server, a GPU adapter or a native window. The optional PNG capture uses wgpu. Your view still runs application code, so inject test services where necessary.

## Run the Gallery

From the Jian workspace root, run the two deterministic fixtures and the target resolution tests.

```sh
cargo test --locked -p jian-ui-test --test scenarios
cargo test --locked -p jian-ui --test headless_targets
cargo run --quiet --locked -p jian-ui-test --example gallery -- crates/jian-ui-test/scenarios/forms.json --inspect
cargo run --quiet --locked -p jian-ui-test --example gallery -- crates/jian-ui-test/scenarios/narrow.json --png target/narrow.png
```

The example starts with a fresh 1180 × 820 Gallery. Its stdout is one JSON report. Exit 0 means all steps passed. Exit 1 means the first failing step stopped the plan. Exit 2 means invalid input or a runner error. An optional screenshot failure preserves any earlier assertion failure. `--inspect` includes final layout keys and named controls with logical [x, y, width, height] bounds, omitting input values. `--png` renders another frame after the last attempted step. Use synthetic data for both.

For repeated native captures, pass one `jian_render::OffscreenRenderer` to `TestAppContext::render_wgpu_rgba8_with` per suite. The single-frame `render_wgpu_rgba8` still creates a fresh renderer. Compare both paths locally with `cargo run --locked -p jian-gallery --example capture_compare`. This checks exact RGBA equality for each pair on the same machine and reports microseconds for each six-tab pass, alternating which path runs first. Timings apply to the local device and build profile.

## Drive another view

Add the local `jian-ui-test` crate as a dev dependency alongside the matching checkout of `jian-ui`. Mount your application's real root instead of the Gallery in [the example](examples/gallery.rs). The [integration tests](tests/scenarios.rs) also verify model state after replay.

```rust,ignore
let mut cx = jian_ui::TestAppContext::new(800., 600.);
let view = cx.new_entity(|ctx| MyEditor::new(ctx));
cx.mount_root_view(&view);
let plan = jian_ui_test::Scenario::parse(include_str!("rename.json")).unwrap();
let report = plan.run(&mut cx);
assert!(report.ok, "{report:?}");
```

## Scenario format

A plan contains a nonempty `steps` array. Unknown fields and unknown operations fail parsing. Steps use the following fields in addition to `op`.

| Operation | Fields | Contract |
| --- | --- | --- |
| `click` | `id` | Unique native string ID with a click listener. |
| `click_role` | `role`, `label` | Exact, unique AccessKit role and label linked to a native hitbox. |
| `key` | `key` | One keystroke such as `ctrl-a`, `backspace` or `shift-tab`. |
| `text` | `text` | Nonempty committed text to a focused editable control. Verify the resulting value separately. |
| `resize` | `width`, `height` | Integer logical pixels, 1 through 4096. Preserves the host scale. |
| `expect` | `role`, `label`, optional `value`, `focused`, `disabled` | Exactly one semantic node. The value is an exact string and flags are booleans. |
| `expect_size` | `id`, `min_width`, `min_height` | Minimum layout size in logical pixels. Use zero for one unconstrained dimension. |
| `expect_absent` | `id` | ID no longer present in the layout. Clipping alone does not count as absence. |

Roles use AccessKit's camelCase names, including `button`, `textInput` and `tab`. JSON IDs refer to string IDs. Use the Rust API for integer and tuple IDs. A click uses the center of the clipped hitbox inside the viewport. A blocked center fails even if an edge is exposed. An embedded `.op` node can be inspected, but the runner does not synthesize native listeners for it.

The [form fixture](scenarios/forms.json) checks focus, Unicode editing and resize. The [narrow fixture](scenarios/narrow.json) checks the responsive header. For asynchronous work use a Rust test with the application's own clock or completion event. These scenarios neither advance native timers nor drive the operating system IME.
