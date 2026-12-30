# jian-core

Core of the Jian UI framework: document runtime, fine-grained signals, scene
graph, layout (via taffy), spatial index (via rstar), viewport, Tier-1
expression language, Tier-2 Action DSL, gesture arena, **capability gate**,
offline validation, startup driver, and the `RenderBackend` /
`LogicProvider` extension traits.

## Usage

```rust
use jian_core::Runtime;

let src = std::fs::read_to_string("app.op")?;
let mut rt = Runtime::new();
rt.load_str(&src)?;
rt.build_layout((800.0, 600.0))?;
rt.rebuild_spatial();
```

## Tier 1 Expression Language

Compile a source expression into bytecode and evaluate it against a
`StateGraph`. Fine-grained subscriptions happen automatically.

```rust
use jian_core::expression::Expression;

let expr = Expression::compile("`Count: ${$app.count * 2}`")?;
let (v, warnings) = expr.eval(&state_graph, None, None);
```

## Tier 2 Action DSL

An action list is a JSON array of single-key objects. `execute_list_async`
drives them through an async pipeline; hosts call it with a runtime
`ActionContext` (or use `Runtime` dispatch):

```json
[
  { "set": { "$app.count": "$app.count + 1" } },
  { "if": {
      "expr": "$app.count >= $app.target",
      "then": [
          { "toast": "\"Done!\"" },
          { "push": "\"/stats\"" }
      ]
  }}
]
```

Registered actions:

- **State**: `set` (shorthand and target/value forms, including nested object
  keys and array indexes), `toggle`, `delete` (writes `null`), `reset` (state
  or navigation dispatch)
- **Control flow**: `if`, `abort`, `delay`, `for_each`, `parallel`, `race`
- **Navigation**: `push`, `replace`, `pop`, `reset` (router), `open_url`
- **Network**: `fetch` with `loading` / `into` / `on_error`; WebSocket actions
  `ws_connect`, `ws_send`, `ws_close` (host transport still unsupported on
  today's desktop CLI)
- **Clipboard**: `copy`, `paste` (capability-gated; desktop requires fresh
  trusted activation)
- **Storage**: `storage_set`, `storage_clear`, `storage_wipe`
- **UI feedback**: `toast`, `alert`, `confirm`
- **Focus/window**: `focus`, `blur`, `dismiss_keyboard`
- **Runtime-node mutation**: `show`, `hide`, `toggle_visibility`,
  `scroll_to`, `animate`, `play_motion`
- **Platform hooks**: `vibrate`, `haptic`, `share`, `notify` (registered and
  capability-gated; hosts without an adapter report unsupported diagnostics)
- **Tier 3**: `call` dispatches through `LogicProvider`

Platform service traits (`NetworkClient` / `StorageBackend` / `Router` /
`FeedbackSink` / `AsyncFeedback` / `ClipboardService` / `PlatformService`)
have `Null*` implementations in `services::null_impls`. In particular,
`NullStorageBackend` now returns `storage_unavailable` for writes, deletes, and
clears; inject an explicit backend when mutable storage is required.

### State paths and nested writes

State paths use `$app`, `$page`, `$self`, `$vars` (writable named scopes),
`$state` as an alias for `$app`, and read-only `$route`, `$storage`, and
`$viewport`. Nested writes use `.key`, `[index]`, or quoted keys such as
`["weird-key"]`; failed segment validation leaves the root unchanged. See
[the runtime support page](../../docs/runtime-support.md#action-and-state-syntax)
for the shared grammar, `toggle`/`delete` rules, and context restrictions.

### Offline validation

`jian_core::validation::validate_document` walks pages, nested components,
events, bindings, lifecycle hooks, control flow, and state writes without
executing actions or touching host services. It returns ordered
`ValidationDiagnostic` values with stable codes, JSON Pointer paths, and
optional node/action/field metadata used by `jian check`.

## Gesture Arena

`Runtime` owns a `PointerRouter` that turns low-level `PointerEvent`s into
high-level `SemanticEvent`s (`Tap`, `Pan*`, `LongPress`, `Hover*`, two-pointer
Scale/Rotate, …) and fires the node's matching `events.*` ActionList through
the Tier 2 interpreter.

```rust
use jian_core::{Runtime, gesture::{PointerEvent, PointerPhase}};

let mut rt = Runtime::new();
rt.load_str(&src)?;
rt.build_layout((800.0, 600.0))?;
rt.rebuild_spatial();

rt.dispatch_pointer(PointerEvent::simple(
    1, PointerPhase::Down, jian_core::geometry::point(100.0, 50.0)));
rt.dispatch_pointer(PointerEvent::simple(
    1, PointerPhase::Up,   jian_core::geometry::point(100.0, 50.0)));
// onTap fired; $app.count bumped.

rt.tick(std::time::Instant::now()); // drive LongPress timers each frame
```

Arena arbitration follows Flutter's convention: recognizers start `Possible`;
`Pan` claims on drag past its slop; `LongPress` claims on a held timer;
`Tap` only claims on the Up event if no other recognizer has moved first.
A node (or any ancestor on the hit path) can opt out with
`"gestures": { "rawPointer": true }` — its subtree then receives
`SemanticEvent::RawPointer` directly with no arena arbitration.

## Security & Capabilities

Jian enforces a two-layer security model:

1. **CapabilityGate** (Runtime layer) — every IO action
   (`fetch` / `storage_*` / `open_url` / `copy` / `paste` / platform hooks)
   calls `ctx.capabilities.check(needed, action_name)` *before* running its
   side effect. Checks are written to an `AuditLog` with a bounded ring buffer.
2. **PermissionBroker** (OS UX layer) — handles user-facing consent for OS
   permissions. Trait-only in `jian-core`; hosts supply their own brokers.
   Desktop clipboard and open-URL actions additionally require a fresh trusted
   activation id from a user input event.

Build a runtime whose gate is populated from the `.op`'s declared
`app.capabilities`:

```rust
let schema = jian_ops_schema::load_str(src)?.value;
let rt = jian_core::Runtime::new_from_document(schema)?;

// Every IO action is checked. Inspect the audit log at any time:
for entry in rt.audit.as_deref().unwrap().snapshot() {
    println!("{:?} {:?} -> {:?}", entry.action, entry.needed, entry.verdict);
}
```

A `.op` without `app.capabilities` has an empty declaration set: every IO
action returns `CapabilityDenied` and the denial is audited.
`Runtime::new()` keeps a permissive `DummyCapabilityGate` for tests.

### Binding

`BindingEffect` attaches an Expression to a mutation callback:

```rust
use jian_core::{BindingEffect, expression::Expression};

let _b = BindingEffect::new(
    &rt.effects, expr, rt.state.clone(), None, None,
    |v, _warnings| { /* write into SceneNode property */ },
);
```

## Status

Workspace version `0.5.0`. Rendering is pure Rust (`wgpu` + `jian-text`); the
core is host-agnostic and ships offline validation, nested state writes,
persistent-storage contracts, sanitized action diagnostics, and startup/AOT
support. See [runtime support and compatibility](../../docs/runtime-support.md)
for host-specific behavior and known gaps.

## License

MIT
