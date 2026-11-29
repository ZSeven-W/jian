//! Components 10 & 11: [`DropdownMenu`] and [`ContextMenu`].

use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::theme::Theme;

/// Entry in [`DropdownMenu`] (Component 10) or [`ContextMenu`] (Component 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Action {
        id: String,
        label: String,
        shortcut: Option<String>,
        checked: bool,
        disabled: bool,
    },
    Separator,
}

impl MenuItem {
    pub fn action(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::Action {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            checked: false,
            disabled: false,
        }
    }

    pub fn with_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        if let Self::Action { shortcut: s, .. } = &mut self {
            *s = Some(shortcut.into());
        }
        self
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        if let Self::Action { checked: c, .. } = &mut self {
            *c = checked;
        }
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        if let Self::Action { disabled: d, .. } = &mut self {
            *d = disabled;
        }
        self
    }
}

/// Keyboard & selection state for [`DropdownMenu`] and [`ContextMenu`].
#[derive(Debug, Clone)]
pub struct MenuState {
    pub open: bool,
    pub anchor: Point2D,
    pub items: Vec<MenuItem>,
    pub highlighted: usize,
    pub last_activated: Option<String>,
    focus_handle: FocusHandle,
}

impl MenuState {
    pub fn new(items: Vec<MenuItem>) -> Self {
        Self {
            open: false,
            anchor: Point2D::ZERO,
            items,
            highlighted: 0,
            last_activated: None,
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn open_at(&mut self, anchor: Point2D) {
        self.anchor = anchor;
        self.open = true;
        self.highlighted = self.first_enabled_index().unwrap_or(0);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    fn first_enabled_index(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            matches!(
                item,
                MenuItem::Action {
                    disabled: false,
                    ..
                }
            )
        })
    }

    pub fn move_next(&mut self) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        for step in 1..=len {
            let idx = (self.highlighted + step) % len;
            if matches!(
                self.items[idx],
                MenuItem::Action {
                    disabled: false,
                    ..
                }
            ) {
                self.highlighted = idx;
                return;
            }
        }
    }

    pub fn move_prev(&mut self) {
        let len = self.items.len();
        if len == 0 {
            return;
        }
        for step in 1..=len {
            let idx = (self.highlighted + len - step) % len;
            if matches!(
                self.items[idx],
                MenuItem::Action {
                    disabled: false,
                    ..
                }
            ) {
                self.highlighted = idx;
                return;
            }
        }
    }

    pub fn activate(&mut self, index: usize) -> Option<String> {
        if let Some(MenuItem::Action {
            id,
            disabled: false,
            ..
        }) = self.items.get(index)
        {
            let chosen = id.clone();
            self.last_activated = Some(chosen.clone());
            self.open = false;
            Some(chosen)
        } else {
            None
        }
    }
}

type MenuSelectFn = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Component 10: Keyboard-navigable Portal dropdown menu with shortcuts, separators, and checkmarks.
pub struct DropdownMenu {
    id: ElementId,
    state: Entity<MenuState>,
    width: f32,
    on_select: Option<MenuSelectFn>,
    theme: Theme,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>, state: Entity<MenuState>) -> Self {
        Self {
            id: id.into(),
            state,
            width: 200.0,
            on_select: None,
            theme: Theme::default(),
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(120.0);
        self
    }

    pub fn on_select(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        render_menu_portal(
            self.id,
            self.state,
            self.width,
            self.on_select,
            self.theme,
            window,
            cx,
        )
    }
}

impl IntoElement for DropdownMenu {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Component 11: Pointer-anchored ContextMenu sharing [`MenuState`] and Portal priority.
pub struct ContextMenu {
    id: ElementId,
    state: Entity<MenuState>,
    width: f32,
    on_select: Option<MenuSelectFn>,
    theme: Theme,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, state: Entity<MenuState>) -> Self {
        Self {
            id: id.into(),
            state,
            width: 210.0,
            on_select: None,
            theme: Theme::default(),
        }
    }

    pub fn on_select(mut self, f: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        render_menu_portal(
            self.id,
            self.state,
            self.width,
            self.on_select,
            self.theme,
            window,
            cx,
        )
    }
}

impl IntoElement for ContextMenu {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

fn render_menu_portal(
    id: ElementId,
    state: Entity<MenuState>,
    width: f32,
    on_select: Option<MenuSelectFn>,
    theme: Theme,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let snap = state.read(cx).clone();
    if !snap.open {
        return div();
    }
    let row_h = theme.density.row_height();
    let total_h: f32 = snap
        .items
        .iter()
        .map(|it| match it {
            MenuItem::Action { .. } => row_h,
            MenuItem::Separator => 9.0,
        })
        .sum::<f32>()
        + 12.0;

    let (vw, vh) = window.viewport_size();
    let st_dismiss = state.clone();
    let st_key = state.clone();
    let cb_key = on_select.clone();

    let mut list = v_flex()
        .id(id)
        .w(width)
        .h(total_h)
        .p(6.0)
        .bg(theme.surface_elevated)
        .border_1()
        .border_color(theme.border_strong)
        .rounded(theme.radius_md)
        .shadow_md()
        .block_mouse()
        .track_focus(snap.focus_handle())
        .key_context("Menu")
        .a11y_role(Role::Menu)
        .on_key_down(move |ev, win, app| match ev.keystroke.key.as_str() {
            "arrowdown" => {
                st_key.update(app, |s, scx| {
                    s.move_next();
                    scx.notify();
                });
                true
            }
            "arrowup" => {
                st_key.update(app, |s, scx| {
                    s.move_prev();
                    scx.notify();
                });
                true
            }
            "enter" => {
                let chosen = st_key.update(app, |s, scx| {
                    let out = s.activate(s.highlighted);
                    scx.notify();
                    out
                });
                if let (Some(chosen_id), Some(cb)) = (chosen, &cb_key) {
                    cb(&chosen_id, win, app);
                }
                true
            }
            "escape" => {
                st_key.update(app, |s, scx| {
                    s.close();
                    scx.notify();
                });
                true
            }
            _ => false,
        });

    for (idx, item) in snap.items.iter().enumerate() {
        match item {
            MenuItem::Separator => {
                list = list.child(div().w_full().h(1.0).my(4.0).bg(theme.border));
            }
            MenuItem::Action {
                id: _item_id,
                label,
                shortcut,
                checked,
                disabled,
            } => {
                let is_hi = idx == snap.highlighted;
                let prefix = if *checked { "✓ " } else { "  " };
                let st_click = state.clone();
                let cb_click = on_select.clone();
                let disabled = *disabled;
                let mut row = h_flex()
                    .id(("menu-item", idx))
                    .w_full()
                    .h(row_h)
                    .px(8.0)
                    .items_center()
                    .justify_between()
                    .rounded(theme.radius_sm)
                    .a11y_role(Role::MenuItem)
                    .a11y_label(label.clone())
                    .a11y_disabled(disabled)
                    .when(is_hi && !disabled, |d| d.bg(theme.surface_hover))
                    .when(disabled, |d| {
                        d.opacity(0.45).cursor(CursorStyle::NotAllowed)
                    })
                    .when(!disabled, |d| {
                        d.cursor_pointer().on_click(move |_, win, app| {
                            let chosen = st_click.update(app, |s, scx| {
                                let out = s.activate(idx);
                                scx.notify();
                                out
                            });
                            if let (Some(cid), Some(cb)) = (chosen, &cb_click) {
                                cb(&cid, win, app);
                            }
                        })
                    })
                    .child(
                        text(format!("{prefix}{label}"))
                            .color(theme.text_primary)
                            .size(theme.density.font_size()),
                    );
                if let Some(sc) = shortcut {
                    row = row.child(
                        text(sc.clone())
                            .color(theme.text_muted)
                            .size(theme.density.font_size() - 1.5),
                    );
                }
                list = list.child(row);
            }
        }
    }

    let backdrop = deferred(
        div()
            .id("menu-backdrop")
            .w(vw)
            .h(vh)
            .block_mouse()
            .on_click(move |_, _, app| {
                st_dismiss.update(app, |s, scx| {
                    s.close();
                    scx.notify();
                });
            }),
    )
    .with_priority(50)
    .with_bounds(Rect::xywh(0.0, 0.0, vw, vh));

    let menu_portal = deferred(list).with_priority(55).with_bounds(Rect::xywh(
        snap.anchor.x,
        snap.anchor.y,
        width,
        total_h,
    ));

    div().child(backdrop).child(menu_portal)
}
