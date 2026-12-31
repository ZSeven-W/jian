# Give an agent a small, explicit UI surface

Jian applications can declare what an agent may request in the same Rust
view that handles a person's input. The application still owns business
authorization. No model, network connection or background inspector starts
when you add a hint.

## Try it locally without a desktop

From the repository root, build the development CLI and run its editor example.

```sh
cargo build --locked -p jian-ui-test
target/debug/jian-ui-test context --app editor
target/debug/jian-ui-test mcp --agent-only --app editor
```

The first command after the build shows a one-shot context. The MCP server
starts a new in-memory session. It does not attach to an existing application.
Connect an MCP client using the executable and arguments above, or pipe the
[included JSON-RPC example](../crates/jian-ui-test/scenarios/intents.jsonl)
to the last command. No API key, screenshots or system input are needed.

1. Call `ui_context` with `{}`. The editor advertises `tool.move`, `layer.name`,
   `layer.rename` and other developer-named intents. Read the current revision.
2. Check `ui_act` with `{"revision":1,"intent":"tool.move","op":"click","preview":true}`.
   Preview checks availability without executing a handler or predicting its effects.
3. Remove `preview` and submit with the same revision. The response includes
   `applied`, the next revision, changed entries and removed names. Verify
   that `current-tool` now has the public value `move`. A successful click
   alone does not establish a business outcome.
4. Call `ui_context` with `{"since":2}` to check for changes. The server
   retains only the current and previous snapshot. Older cursors receive a
   full context. Re-observe after a stale-revision error.
5. For text input, click `layer.name`, then send `op: "commit"` with the
   new revision and a text string of 1–16,384 UTF-8 bytes. Commit inserts
   at the selection. The result signals a value change without returning
   the text. Use synthetic input in tests.

The editor exposes opening a deletion dialog and canceling it. Confirmation
is intentionally absent from the agent surface. A blocked or disabled action
cannot be activated. The restricted server refuses raw test tools even if
a client calls them without listing them first. The ordinary developer
server still offers raw automation, inspection and screenshots. Treat it
as trusted tooling.

## Declare native controls

```rust
use jian_kit::{Button, Input};
use jian_ui::prelude::*;

let name = Input::new("layer-name", field)
    .label("Layer name")
    .agent(AgentHint::Input("layer.name", "Edit the draft layer name"));

let save = Button::new("save", "Save")
    .agent(AgentHint::Action("layer.save", "Apply the draft"))
    .on_click(move |_, _, app| save_draft(app));

let status = div()
    .id("sync-state")
    .a11y_role(jian_ui::accesskit::Role::Status)
    .a11y_value("saved")
    .agent(AgentHint::PublicStatus("layer.sync"));
```

Use a unique, stable intent name with 1–128 ASCII letters, digits, dots,
hyphens or underscores. Descriptions are static application strings.
`PublicStatus` publishes a value only on a visible Status node. Declare only
non-sensitive values. Unmarked controls are excluded. `AgentHint::Private`
suppresses explicit external bindings for that node. Each child has its own
policy. Accessibility, app logs and other development tools remain separate.

## Integrate a live Rust host

```rust
use jian_ui::AgentOperation;

host.enable_agent_intents(true);
// After a normal render completes, read the current view on the UI thread.
let frame = host.agent_frame()?;
if frame.controls.get("layer.save").is_some_and(|c| c.can_click) {
    // Perform application-specific permission checks before dispatch.
    host.apply_agent_intent(frame.revision, "layer.save", AgentOperation::Click)?;
    // Schedule a redraw before requesting another frame.
}
```

Frame revisions belong to one host. Every new render replaces the offer.
A mutation, dispatched action or mutable host access can invalidate the last
frame. The host checks focus, hit testing, occlusion and availability before
dispatch. Read snapshots on demand. When disabled, the host keeps no live
intent index and starts no server. Authorize the client separately and run
callbacks on the UI thread.

## Integrate a development session

Mount a real view with `Session::from_context`, then call
`protocol::serve_agent`. Use `Session::bind_agent("go", AgentHint::Action(
"counter.add", "Increment counter"))` to opt a known semantic ID into that
session. This also supports clicks in embedded .op views. Embedded text commits
are not exposed through this interface. The CLI does not infer a grant from an
arbitrary document's labels. An unannotated app may legitimately return an
empty context.

The development session checks the latest semantic snapshot on every call.
It rejects duplicate intents, ambiguous controls and stale revisions, even
when a private field value changed behind a visible input. Every accepted
action consumes a revision. The full view tree is not included in receipts.
See [integration tests](../crates/jian-ui-test/tests/agent.rs) for the
editor, live host, embedded document and restricted stdio examples.
