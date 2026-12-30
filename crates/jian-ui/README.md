# `jian-ui`

GPUI-style pure-Rust UI framework for **Jian**, **OpenPencil**, and **Zode**, backed by `taffy 0.5`, `jian-render` (`wgpu`, zero Compute Shaders, zero Skia), `jian-text`, and `jian-a11y` (`accesskit 0.24`).

## Architecture

### 1. Entity Arena, Single-Borrow Lease Guard & `cx.defer(...)`
- `App` owns all stateful models and views inside a typed entity arena addressed by strong `Entity<T>` and weak `WeakEntity<T>` handles (`AnyEntity` / `AnyView` for type erasure).
- **Single-Borrow Lease Guard**: Calling `entity.update(app, |state, cx| ...)` removes `T` from its slot for the duration of the closure and restores it via a panic-safe RAII `RestoreGuard`. Reentrant `update` of the same `Entity<T>` panics explicitly (or returns `UiError::ReentrantEntityBorrow` via `try_update`).
- **Deferred Mutation Queue (`cx.defer`)**: Schedule follow-up or cross-entity mutations via `cx.defer(|state, cx| ...)`. Deferred callbacks drain in FIFO waves inside `App::flush_effects()` after the active lease unwinds.
- **Reactivity**: `cx.notify()` invalidates observers (`cx.observe`); `cx.emit(event)` delivers typed events to subscribers (`cx.subscribe`). Subscriptions cancel automatically on drop unless `.detach()` is called.

### 2. 3-Phase Element Pipeline (`request_layout -> prepaint -> paint`)
- `Element` separates layout (`taffy 0.5`), hit-testing/focus/event/a11y registration (`prepaint`), and GPU command emission (`paint` via `jian_widgets::Painter` / `jian_render::PainterSceneAdapter`).
- `Render` drives stateful `Entity<V>` views; `RenderOnce` drives move-once stateless components with zero entity allocation.
- Fluent style DSL: `div()`, `h_flex()`, `v_flex()`, `text()`, `deferred()`, and the `Styled` trait (`flex`/`grid`, spacing, sizing, background, borders, radii, shadows, overflow, hover/active/focus refinements, pointer/keyboard/action handlers).

### 3. Window, Focus, Actions, Portals & Accessibility
- **Portal Stack (`defer_draw` / `deferred()`)**: Overlays paint in ascending `priority` order after the base tree and hit-test **before** lower siblings in reverse paint order (`HitboxBehavior::BlockMouse` stops propagation behind backdrops).
- **Focus & Actions**: `FocusHandle` tracks `Tab`/`Shift-Tab` focus traversal and modal `focus_trap()`. Declarative `actions!(namespace, [Save, Undo])` + `KeyBinding` / `KeyContext` resolve hierarchical shortcuts in `Keymap`.
- **Accessibility**: `Window::build_a11y_tree_update()` merges `jian-ui` element semantics and embedded `OpDslView` subtrees into a unified `accesskit::TreeUpdate`.

### 4. `OpDslView` & Single Reactive Boundary
`OpDslView` embeds `jian_core::Runtime` as a standard `Render` view for direct `.op` DSL execution, hot-reload state preservation (`hot_reload_str`), and `.op` `semantics` -> `jian-a11y` projection.

- **Strict One-Way Boundary**: `jian_core::Signal<T>` stays strictly inside `.op`'s `Runtime::state`. Whenever `.op` signals, widgets, or timers mutate (`Runtime::pump` / `Runtime::mutation_counter()`), `OpDslView` bridges the dirty signal **in one direction only** to `Entity<OpDslView>` via `cx.notify()`.

## Quick Example

```rust
use jian_ui::prelude::*;
use jian_ui::TestAppContext;

struct CounterView { count: i32 }

impl Render for CounterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        h_flex()
            .p(12.0)
            .gap(8.0)
            .child(text(format!("Count: {}", self.count)))
            .child(div().id("inc").on_click(move |_, _, app| {
                let _ = weak.update(app, |this, cx| {
                    this.count += 1;
                    cx.notify();
                });
            }).child(text("+1")))
    }
}
```

## Native browser and desktop commands

The [HarmonyOS PC host](../../packaging/harmony-pc/README.md) implements the browser and desktop menu integration. Rust views reserve a logical rectangle with a unique ID. A headless run exposes its full and clipped bounds through `Window::web_views()`. Other hosts need a native browser adapter to display the page.

```rust
use jian_ui::prelude::*;

let panel = div().size_full()
    .on_action::<DesktopCommand>(|cmd, _, _| {
        if cmd.id != "help" { return false }
        println!("Help selected");
        true
    })
    .child(web_view("guide", WebContent::Html("<h1>Help</h1>".into())).h(200.));
```

Register the matching menu ID in the PC project's `desktop/Actions.ets`. Native browser overlays sit above the canvas, so hide them while presenting overlapping Rust dialogs. No browser is started for a headless test.

## Headless interaction tests

With a mounted view, `TestAppContext::click_on("inc")` locates the element on a fresh frame, checks its visible hitbox and returns a post-click snapshot. Use `click_by_role(Role::Button, "Save")` for a unique accessible name. Assert an observable state change after dispatch. The optional [scenario runner](../jian-ui-test/README.md) replays JSON against a mounted Rust view. Its Gallery example can inspect named controls and capture PNGs.

## Verification

```bash
cargo test -p jian-ui
cargo clippy --no-deps -p jian-ui --all-targets -- -D warnings
cargo check --target wasm32-unknown-unknown -p jian-ui
cargo check --target aarch64-unknown-linux-ohos -p jian-ui
```
