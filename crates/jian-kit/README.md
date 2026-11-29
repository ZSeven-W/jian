# `jian-kit`

Pure-Rust, zero-Skia component library providing **25 core GPUI/`gpui-component`-style UI components** on top of [`jian-ui`](../jian-ui/README.md), `jian-a11y`, and `jian-text`. Compiles cleanly for desktop, `wasm32-unknown-unknown`, and `aarch64-unknown-linux-ohos`.

## Theme, Density & Accessibility

- **`Theme` & `ThemeMode`**: `Light`, `Dark`, `HighContrastLight`, and `HighContrastDark`.
  - Both High-Contrast modes are verified against WCAG 2.1 AAA (`>= 7.0:1` contrast via `jian_a11y::meets_wcag_aaa`) and upgrade focus rings to `2.0px` (`HIGH_CONTRAST_FOCUS_RING_PX`).
  - `Theme::for_preferences(mode, density, &prefs)` automatically respects `A11yPreferences::prefers_high_contrast`.
- **`Density::{Compact, Default, Touch}`**:
  - `Compact` (`26px` controls): dense IDE / inspector panels.
  - `Default` (`34px` controls): standard desktop/web apps.
  - `Touch` (`>= 44px` minimum hit targets, `22px` canvas handle radius): mobile, tablet, and HarmonyOS touch ergonomics.

## All 25 Core Components

| # | Component | Highlights |
|---|-----------|------------|
| 1 | `Button` | 5 variants (`Primary`, `Secondary`, `Ghost`, `Destructive`, `Outline`), 3 sizes, disabled/loading, `Enter`/`Space` activation, `Role::Button` |
| 2 | `IconButton` | Explicit accessible label, `>= 44×44px` hit target under `Density::Touch` |
| 3 | `Input` | Single-line UTF-16 cursor & selection (surrogate-pair safe), placeholder, `Role::TextInput` |
| 4 | `TextArea` | Multi-line soft-wrap & wheel scrolling, `Role::MultilineTextInput` |
| 5 | `ScrubInput` | Horizontal drag-scrub (Shift = fine), direct text entry, unit suffix, min/max clamp, arrow-key step |
| 6 | `ColorPicker` | HSV/RGB/Hex (`#RGB`/`#RGBA`/`#RRGGBB`/`#RRGGBBAA`), alpha, clickable swatches, `Role::ColorWell` |
| 7 | `Select` | Portal dropdown, keyboard `ArrowUp`/`ArrowDown`/`Enter`/`Escape`, `Role::ComboBox` |
| 8 | `Combobox` | Live case-insensitive filtering + Portal dropdown + keyboard commit |
| 9 | `Popover` | `deferred()` Portal with outside-click backdrop & `Escape` dismissal |
| 10 | `DropdownMenu` | Keyboard nav skipping separators/disabled items, shortcut hints, checkmarks |
| 11 | `ContextMenu` | Pointer-anchored Portal menu sharing `MenuState` |
| 12 | `Dialog` | Modal scrim, `focus_trap()`, `Escape` dismiss, `Dialog::register_modal_a11y` (`A11yCollector` modal scope) |
| 13 | `Sheet` | `SheetSide::{Left, Right, Bottom}` slide-over drawer / mobile bottom sheet |
| 14 | `Tooltip` | Priority-100 Portal overlay with `Role::Tooltip` |
| 15 | `Toast` / `ToastStack` | Stacked Portal alerts draining polite/assertive messages into `LiveAnnounceQueue` |
| 16 | `Tabs` | `Role::TabList`/`Role::Tab`/`Role::TabPanel` with `ArrowLeft`/`ArrowRight`/`Home`/`End` |
| 17 | `Accordion` | Single- or multi-expand collapsible sections |
| 18 | `SplitPane` | Draggable horizontal/vertical divider clamped to min/max constraints |
| 19 | `DockArea` | Tabbed multi-group panels with `move_panel` cross-group rearrangement |
| 20 | `VirtualList` | O(visible) windowed rendering tested at `120,000+` rows |
| 21 | `VirtualTree` | O(visible) windowed hierarchical tree with expand/collapse & selection |
| 22 | `ScrollArea` | Clamped 2D wheel scroll container with proportional scrollbar thumb |
| 23 | `Markdown` | Zero-dep parser & renderer for headings, ordered/unordered lists, fenced code blocks, `**bold**`, and `` `code` `` |
| 24 | `CanvasSurface` | Custom GPU `Painter` callback with zoom/pan transforms and `22px` touch handle radius hook |
| 25 | `TimelineView` | Keyframe tracks, ruler, GPU-painted playhead scrub, zoom, and pan |

## Additional Atomic Primitives (`extra_controls` / `extra_chrome`)

| Primitive | Role & Highlights |
|-----------|-------------------|
| `Switch` | `Role::Switch`, animated-ready track/thumb, keyboard `Enter`/`Space`, `Density::Touch` `>= 44px` |
| `Checkbox` | `Role::CheckBox`, checked/unchecked/indeterminate states, `Density::Touch` `>= 44px` |
| `RadioGroup` | `Role::RadioGroup`/`Role::RadioButton`, horizontal or vertical mutually-exclusive options |
| `Slider` | `Role::Slider`, clamped min/max/step horizontal track, pointer click & arrow-key stepping |
| `SegmentedControl` | `Role::RadioGroup`/`Role::RadioButton`, segmented pill toggle bar |
| `Badge` | `Role::Status`, 6 semantic variants (`Default`, `Accent`, `Success`, `Warning`, `Destructive`, `Outline`) |
| `Toolbar` | `Role::Toolbar`, horizontal/vertical action container with density spacing |
| `StatusBar` | `Role::Status`, leading/trailing status chrome bar |
| `Avatar` | `Role::Image`, circular initials/glyph badge |
| `Progress` | `Role::ProgressIndicator`, determinate (`0.0..=1.0`) or indeterminate progress bar |
| `Separator` | `Role::Splitter`, horizontal or vertical hairline divider |

## Direct `Painter` Bridge (`paint_bridge`)

- `paint_element_into(painter, bounds, &theme, element)` — runs the full 3-phase `jian-ui` Taffy `request_layout -> prepaint -> paint` pipeline directly into an active `&mut dyn jian_widgets::Painter` at `bounds.origin` without resetting the caller's frame.
- `paint_element_with_app(...)` & `paint_view_into(...)` — stateful variants reusing the host's `jian_ui::App` for `Entity<T>`-backed components and `Render` views.

## Verification

```bash
cargo test -p jian-kit
cargo clippy --no-deps -p jian-kit --all-targets -- -D warnings
cargo clippy --no-deps --target wasm32-unknown-unknown -p jian-kit -- -D warnings
cargo check --target aarch64-unknown-linux-ohos -p jian-kit
```
