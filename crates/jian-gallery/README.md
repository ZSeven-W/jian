# `jian-gallery` 2.0

Interactive 7-platform showcase application built on [`jian-ui`](../jian-ui/README.md) and [`jian-kit`](../jian-kit/README.md), demonstrating all 25 pure-Rust components alongside a live embedded `.op` DSL runtime (`OpDslView`) on `wgpu` with zero Skia.

## Showcase Tabs (`Gallery2App`)

1. **Controls**: `Button` (all 5 variants, 3 sizes, loading/disabled), `IconButton`, `Tabs`, `Accordion`, `Markdown`.
2. **Forms & Design Inputs**: `Input` (UTF-16), `TextArea`, `ScrubInput` (`px`/`%`), `ColorPicker`, `Select`, `Combobox`.
3. **Overlays & Portals**: `Popover`, `DropdownMenu`, `ContextMenu`, `Dialog` (modal focus trap + Escape dismiss), `Sheet` (side/bottom drawer), `Tooltip`, `Toast` / `ToastStack` (`LiveAnnounceQueue`).
4. **Workspace**: `SplitPane`, `DockArea`, `VirtualList` (100,000 rows, O(visible)), `VirtualTree`, `ScrollArea`, `CanvasSurface` (custom GPU paint + `22px` touch handle hook), `TimelineView`.
5. **Live `.op` (`OpDslView`)**: Runs real `.op` DSL side-by-side with Rust `jian-kit` host controls, exercising one-way `.op` `$app.taps` Signal -> `cx.notify()`, state-preserving `Hot Reload .op`, and `.op` `semantics` -> `accesskit::TreeUpdate` projection.
6. **Liquid Glass**: 20 glass components (Button, Action Button, Tabs, Badge, Slide to Confirm, Card, Slider, Switch, Checkbox, Select, Button Group, Dropdown Menu, Popover, Menu, Search, Input, Dialog, Accordion, Toast, Sweep) on colourful stages, built with `jian-ui`'s `Styled::glass(GlassStyle)`: the backdrop is frosted and bent at the rim through `Painter::push_glass_layer`. Tabs, Switch, Checkbox, Slider, Accordion and Button respond to clicks. Snapshot it with `JIAN_GALLERY_SNAPSHOT=/tmp/glass.png cargo test -p jian-gallery --test glass_snapshot -- --ignored`.

## Runtime Controls

- **Theme Switcher**: `Dark`, `Light`, `HighContrastDark`, and `HighContrastLight` (WCAG AAA `>= 7:1` + `2px` focus rings).
- **Density Switcher**: `Compact`, `Default`, and `Touch` (`>= 44px` hit targets + `22px` canvas handles).
- **Cross-Platform Targets**: Desktop (`winit` + `wgpu` swapchain), `wasm32-unknown-unknown` library target, and `aarch64-unknown-linux-ohos` library target.

## Running & Testing

```bash
# Run desktop showcase window (pure-Rust wgpu)
cargo run -p jian-gallery

# Run headless TestAppContext + wgpu pixel-readback smoke suite
cargo test -p jian-gallery
cargo clippy --no-deps -p jian-gallery --all-targets -- -D warnings
cargo check --target wasm32-unknown-unknown -p jian-gallery --lib
cargo check --target aarch64-unknown-linux-ohos -p jian-gallery --lib
```
