//! Gallery 2.0 Tab 3 — Overlays & Portals (`jian-kit` components 9–15):
//! `Popover`, `DropdownMenu`, `ContextMenu`, `Dialog`, `Sheet`, `Tooltip`, and
//! `Toast` / `ToastStack`.

use jian_kit::prelude::*;
use jian_ui::prelude::*;

/// Persistent state for Tab 3 (`Overlays & Portals`).
pub struct OverlaysTabState {
    pub popover_open: bool,
    pub dialog_open: bool,
    pub sheet_open: bool,
    pub tooltip_visible: bool,
    pub last_menu_action: Option<String>,
    pub dropdown_menu: Entity<MenuState>,
    pub context_menu: Entity<MenuState>,
    pub toasts: Entity<ToastStackState>,
    pub dialog_focus: FocusHandle,
}

impl OverlaysTabState {
    pub fn new(cx: &mut App) -> Self {
        let dropdown_menu = cx.new_entity(|_| {
            MenuState::new(vec![
                MenuItem::action("export-png", "Export PNG").with_shortcut("Cmd+E"),
                MenuItem::action("export-pdf", "Export Vector PDF").with_shortcut("Cmd+Shift+E"),
                MenuItem::Separator,
                MenuItem::action("snap-grid", "Snap to Pixel Grid").with_checked(true),
            ])
        });
        let context_menu = cx.new_entity(|_| {
            MenuState::new(vec![
                MenuItem::action("duplicate", "Duplicate Layer").with_shortcut("Cmd+D"),
                MenuItem::action("group", "Group Selection").with_shortcut("Cmd+G"),
                MenuItem::Separator,
                MenuItem::action("delete", "Delete").with_shortcut("Del"),
            ])
        });
        let toasts = cx.new_entity(|_| {
            let mut stack = ToastStackState::new();
            stack.push("Gallery 2.0 Pure-Rust wgpu Ready", ToastKind::Success);
            stack
        });
        Self {
            popover_open: false,
            dialog_open: false,
            sheet_open: false,
            tooltip_visible: true,
            last_menu_action: None,
            dropdown_menu,
            context_menu,
            toasts,
            dialog_focus: FocusHandle::new(),
        }
    }
}

/// Callbacks bridging Tab 3 overlay triggers back to the root Gallery 2.0 entity.
#[derive(Clone)]
pub struct OverlayActions<V: 'static> {
    pub host: Entity<V>,
    pub toggle_popover: fn(&mut V, &mut Context<V>),
    pub close_popover: fn(&mut V, &mut Context<V>),
    pub toggle_dialog: fn(&mut V, &mut Context<V>),
    pub close_dialog: fn(&mut V, &mut Context<V>),
    pub toggle_sheet: fn(&mut V, &mut Context<V>),
    pub close_sheet: fn(&mut V, &mut Context<V>),
    pub toggle_tooltip: fn(&mut V, &mut Context<V>),
    pub record_menu: fn(&mut V, String, &mut Context<V>),
}

/// Render Tab 3 (`Overlays`): `Popover`, `DropdownMenu`, `ContextMenu`, `Dialog`, `Sheet`,
/// `Tooltip`, and `ToastStack`.
pub fn render_overlays_tab<V: 'static>(
    state: &OverlaysTabState,
    actions: OverlayActions<V>,
    theme: Theme,
    window: &mut Window,
    app: &mut App,
) -> Div {
    let gap = theme.density.gap();

    // Drain any queued toast announcements into `Window`'s `LiveAnnounceQueue`.
    state.toasts.update(app, |stack, _| {
        stack.drain_announcements_into(window.live_announcer_mut());
    });

    let h_pop = actions.host.clone();
    let fn_pop = actions.toggle_popover;
    let h_pop_close = actions.host.clone();
    let fn_pop_close = actions.close_popover;

    let h_dlg = actions.host.clone();
    let fn_dlg = actions.toggle_dialog;
    let h_dlg_close = actions.host.clone();
    let fn_dlg_close = actions.close_dialog;
    let h_dlg_ok = actions.host.clone();
    let fn_dlg_ok = actions.close_dialog;

    let h_sheet = actions.host.clone();
    let fn_sheet = actions.toggle_sheet;
    let h_sheet_close = actions.host.clone();
    let fn_sheet_close = actions.close_sheet;

    let h_tip = actions.host.clone();
    let fn_tip = actions.toggle_tooltip;

    let dd_open = state.dropdown_menu.clone();
    let ctx_open = state.context_menu.clone();
    let toast_push = state.toasts.clone();

    let h_dd_sel = actions.host.clone();
    let fn_dd_sel = actions.record_menu;
    let h_ctx_sel = actions.host.clone();
    let fn_ctx_sel = actions.record_menu;

    let last_action = state.last_menu_action.as_deref().unwrap_or("none");

    let trigger_bar = h_flex()
        .flex_wrap()
        .gap(gap)
        .items_center()
        .child(
            Button::new("kit-trigger-popover", "9. Toggle Popover")
                .primary()
                .theme(theme)
                .on_click(move |_, app| {
                    h_pop.update(app, fn_pop);
                }),
        )
        .child(
            Button::new("kit-trigger-dropdown", "10. Open DropdownMenu")
                .secondary()
                .theme(theme)
                .on_click(move |_, app| {
                    dd_open.update(app, |m, cx| {
                        m.open_at(Point2D::new(220.0, 240.0));
                        cx.notify();
                    });
                }),
        )
        .child(
            Button::new("kit-trigger-context", "11. Open ContextMenu")
                .outline()
                .theme(theme)
                .on_click(move |_, app| {
                    ctx_open.update(app, |m, cx| {
                        m.open_at(Point2D::new(450.0, 240.0));
                        cx.notify();
                    });
                }),
        )
        .child(
            Button::new("kit-trigger-dialog", "12. Open Dialog")
                .primary()
                .theme(theme)
                .on_click(move |_, app| {
                    h_dlg.update(app, fn_dlg);
                }),
        )
        .child(
            Button::new("kit-trigger-sheet", "13. Open Sheet")
                .secondary()
                .theme(theme)
                .on_click(move |_, app| {
                    h_sheet.update(app, fn_sheet);
                }),
        )
        .child(
            Button::new("kit-trigger-tooltip", "14. Toggle Tooltip")
                .ghost()
                .theme(theme)
                .on_click(move |_, app| {
                    h_tip.update(app, fn_tip);
                }),
        )
        .child(
            Button::new("kit-trigger-toast", "15. Push Toast")
                .outline()
                .theme(theme)
                .on_click(move |_, app| {
                    toast_push.update(app, |stack, cx| {
                        stack.push("Saved checkpoint to local document", ToastKind::Info);
                        cx.notify();
                    });
                }),
        );

    v_flex()
        .id("stage-overlays")
        .w_full()
        .flex_1()
        .p(14.0)
        .gap(14.0)
        .child(
            v_flex()
                .w_full()
                .p(14.0)
                .gap(10.0)
                .rounded(theme.radius_lg)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(
                    text(format!(
                        "9–15. Portals, Menus, Modal Dialog, Sheet, Tooltip & Toasts (last menu: {last_action})"
                    ))
                    .size(14.0)
                    .weight(700)
                    .color(theme.text_primary),
                )
                .child(trigger_bar),
        )
        .child(
            Popover::new(
                "kit-popover",
                state.popover_open,
                Rect::xywh(36.0, 240.0, 240.0, 110.0),
                v_flex()
                    .gap(6.0)
                    .child(
                        text("Portal Popover")
                            .size(13.0)
                            .weight(600)
                            .color(theme.text_primary),
                    )
                    .child(
                        text("Rendered via defer_draw above the base tree.")
                            .size(12.0)
                            .color(theme.text_secondary),
                    ),
            )
            .theme(theme)
            .on_dismiss(move |_, app| {
                h_pop_close.update(app, fn_pop_close);
            }),
        )
        .child(
            DropdownMenu::new("kit-dropdown-menu", state.dropdown_menu.clone())
                .width(220.0)
                .theme(theme)
                .on_select(move |item_id, _, app| {
                    let owned = item_id.to_owned();
                    h_dd_sel.update(app, move |this, cx| fn_dd_sel(this, owned, cx));
                }),
        )
        .child(
            ContextMenu::new("kit-context-menu", state.context_menu.clone())
                .theme(theme)
                .on_select(move |item_id, _, app| {
                    let owned = item_id.to_owned();
                    h_ctx_sel.update(app, move |this, cx| fn_ctx_sel(this, owned, cx));
                }),
        )
        .child(
            Dialog::new("kit-modal-dialog", state.dialog_open, "Confirm Pure-Rust Export")
                .size(420.0, 210.0)
                .focus_handle(&state.dialog_focus)
                .theme(theme)
                .body(
                    text("Modal focus-trap scopes keyboard Tab & Escape inside this dialog.")
                        .size(13.0)
                        .color(theme.text_secondary),
                )
                .footer(
                    Button::new("kit-dialog-confirm", "Confirm")
                        .primary()
                        .theme(theme)
                        .on_click(move |_, app| {
                            h_dlg_ok.update(app, fn_dlg_ok);
                        }),
                )
                .on_dismiss(move |_, app| {
                    h_dlg_close.update(app, fn_dlg_close);
                }),
        )
        .child(
            Sheet::new("kit-drawer-sheet", state.sheet_open, "Inspector Drawer")
                .side(SheetSide::Right)
                .extent(300.0)
                .theme(theme)
                .content(
                    text("Slide-over Sheet drawer (supports Left, Right, and mobile Bottom).")
                        .size(13.0)
                        .color(theme.text_secondary),
                )
                .on_dismiss(move |_, app| {
                    h_sheet_close.update(app, fn_sheet_close);
                }),
        )
        .child(
            Tooltip::new(
                "kit-tooltip",
                state.tooltip_visible,
                "Pure-Rust Portal Tooltip",
                Point2D::new(660.0, 224.0),
            )
            .theme(theme),
        )
        .child(ToastStack::new(state.toasts.clone()).theme(theme))
}
