//! Gallery 2.0 Tab 1 — Controls Showcase (`jian-kit` components 1, 2, 16, 17, 23):
//! `Button`, `IconButton`, `Tabs`, `Accordion`, and `Markdown`.

use jian_kit::prelude::*;
use jian_ui::prelude::*;

const GALLERY_MARKDOWN: &str = "\
# Jian Kit Markdown
Built on pure-Rust **jian-ui** with `taffy 0.5` layout and `wgpu` rendering.

- Zero Skia, zero C/C++ bindings
- WCAG AAA high-contrast palettes and `2px` focus rings
- Touch-first `44px` hit targets on mobile & HarmonyOS

```rust
let btn = Button::new(\"save\", \"Save\").primary();
```";

/// Persistent state for Tab 1 (`Controls`).
pub struct ControlsTabState {
    pub primary_clicks: usize,
    pub icon_clicks: usize,
    pub inner_tabs: Entity<TabsState>,
    pub accordion: Entity<AccordionState>,
}

impl ControlsTabState {
    pub fn new(cx: &mut App) -> Self {
        let inner_tabs = cx.new_entity(|_| {
            TabsState::new(vec![
                TabItem::new("overview", "Overview"),
                TabItem::new("tokens", "Tokens"),
                TabItem::new("a11y", "Accessibility"),
            ])
        });
        let accordion = cx.new_entity(|_| {
            let mut state = AccordionState::new(
                vec![
                    AccordionSection::new(
                        "pipeline",
                        "3-Phase Element Pipeline",
                        "request_layout -> prepaint -> paint via Taffy 0.5 and wgpu.",
                    ),
                    AccordionSection::new(
                        "reactive",
                        "Single Reactive Boundary",
                        "Rust UI uses Entity<T> + cx.notify(); .op uses Signal<T>.",
                    ),
                ],
                true,
            );
            state.toggle("pipeline");
            state
        });
        Self {
            primary_clicks: 0,
            icon_clicks: 0,
            inner_tabs,
            accordion,
        }
    }
}

/// Render Tab 1 (`Controls`): `Button`, `IconButton`, `Tabs`, `Accordion`, `Markdown`.
pub fn render_controls_tab<V: 'static>(
    host: Entity<V>,
    state: &ControlsTabState,
    theme: Theme,
    on_primary_click: impl Fn(&mut V, &mut Context<V>) + Clone + 'static,
    on_icon_click: impl Fn(&mut V, &mut Context<V>) + Clone + 'static,
) -> Div {
    controls_layout(host, state, theme, false, on_primary_click, on_icon_click)
}

pub(crate) fn controls_layout<V: 'static>(
    host: Entity<V>,
    state: &ControlsTabState,
    theme: Theme,
    narrow: bool,
    on_primary_click: impl Fn(&mut V, &mut Context<V>) + Clone + 'static,
    on_icon_click: impl Fn(&mut V, &mut Context<V>) + Clone + 'static,
) -> Div {
    let gap = theme.density.gap();

    let h_primary = host.clone();
    let cb_primary = on_primary_click.clone();
    let h_icon = host.clone();
    let cb_icon = on_icon_click.clone();

    let buttons_card = v_flex()
        .id("card-controls-buttons")
        .w_full()
        .p(14.0)
        .gap(gap)
        .rounded(theme.radius_lg)
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            text(format!(
                "1. Button & 2. IconButton (clicks: {}, icons: {})",
                state.primary_clicks, state.icon_clicks
            ))
            .size(14.0)
            .weight(700)
            .color(theme.text_primary),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap(gap)
                .items_center()
                .child(
                    Button::new("kit-btn-primary", "Primary")
                        .primary()
                        .theme(theme)
                        .on_click(move |_, app| {
                            let cb = cb_primary.clone();
                            h_primary.update(app, move |this, cx| cb(this, cx));
                        }),
                )
                .child(
                    Button::new("kit-btn-secondary", "Secondary")
                        .secondary()
                        .theme(theme),
                )
                .child(
                    Button::new("kit-btn-outline", "Outline")
                        .outline()
                        .theme(theme),
                )
                .child(Button::new("kit-btn-ghost", "Ghost").ghost().theme(theme))
                .child(
                    Button::new("kit-btn-destructive", "Delete")
                        .destructive()
                        .size(ButtonSize::Sm)
                        .theme(theme),
                )
                .child(
                    Button::new("kit-btn-loading", "Saving")
                        .primary()
                        .size(ButtonSize::Lg)
                        .loading(true)
                        .theme(theme),
                )
                .child(
                    Button::new("kit-btn-disabled", "Disabled")
                        .secondary()
                        .disabled(true)
                        .theme(theme),
                )
                .child(
                    IconButton::new("kit-icon-add", "+", "Add Layer")
                        .variant(ButtonVariant::Primary)
                        .theme(theme)
                        .on_click(move |_, app| {
                            let cb = cb_icon.clone();
                            h_icon.update(app, move |this, cx| cb(this, cx));
                        }),
                )
                .child(
                    IconButton::new("kit-icon-settings", "*", "Open Settings")
                        .variant(ButtonVariant::Outline)
                        .theme(theme),
                ),
        );

    let active_panel = v_flex()
        .p(10.0)
        .rounded(theme.radius_md)
        .bg(theme.surface_elevated)
        .child(
            text("16. Tabs panel content — keyboard ArrowLeft/ArrowRight & click enabled.")
                .size(theme.density.font_size())
                .color(theme.text_secondary),
        );

    let nav_and_md = h_flex()
        .when(narrow, |d| d.flex_col())
        .w_full()
        .gap(14.0)
        .child(
            v_flex()
                .when(!narrow, |d| d.flex_1())
                .when(narrow, |d| d.w_full().min_w(0.).overflow_hidden())
                .p(14.0)
                .gap(12.0)
                .rounded(theme.radius_lg)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(
                    text("16. Tabs & 17. Accordion")
                        .size(14.0)
                        .weight(700)
                        .color(theme.text_primary),
                )
                .child(
                    Tabs::new("kit-inner-tabs", state.inner_tabs.clone())
                        .panel(active_panel)
                        .theme(theme),
                )
                .child(Accordion::new("kit-accordion", state.accordion.clone()).theme(theme)),
        )
        .child(
            v_flex()
                .when(!narrow, |d| d.flex_1())
                .when(narrow, |d| d.w_full().min_w(0.).overflow_hidden())
                .p(14.0)
                .gap(8.0)
                .rounded(theme.radius_lg)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(
                    text("23. Markdown")
                        .size(14.0)
                        .weight(700)
                        .color(theme.text_primary),
                )
                .id("markdown-card")
                .child(Markdown::new("kit-markdown", GALLERY_MARKDOWN).theme(theme)),
        );

    v_flex()
        .id("stage-controls")
        .w_full()
        .when(!narrow, |d| d.flex_1())
        .p(14.0)
        .gap(14.0)
        .child(buttons_card)
        .child(nav_and_md)
}
