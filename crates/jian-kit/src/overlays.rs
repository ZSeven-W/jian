//! Components 9–15: [`Popover`], [`DropdownMenu`], [`ContextMenu`], [`Dialog`],
//! [`Sheet`], [`Tooltip`], and [`Toast`] / [`ToastStack`].

use std::rc::Rc;

use jian_a11y::{
    A11yCollector, ElementBounds, ElementRole, ElementSemantics, LiveAnnounceQueue, LivePoliteness,
};
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

pub use crate::menus::{ContextMenu, DropdownMenu, MenuItem, MenuState};
use crate::theme::Theme;

type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Component 9: Portal popover with outside-click backdrop and `Escape` dismissal.
pub struct Popover {
    id: ElementId,
    open: bool,
    bounds: Rect,
    content: Option<AnyElement>,
    on_dismiss: Option<DismissFn>,
    theme: Theme,
}

impl Popover {
    pub fn new(
        id: impl Into<ElementId>,
        open: bool,
        bounds: Rect,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            open,
            bounds,
            content: Some(content.into_any_element()),
            on_dismiss: None,
            theme: Theme::default(),
        }
    }

    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.open {
            return div();
        }
        let (vw, vh) = window.viewport_size();
        let dismiss_bg = self.on_dismiss.clone();
        let dismiss_key = self.on_dismiss.clone();

        let backdrop = deferred(
            div()
                .id("popover-backdrop")
                .w(vw)
                .h(vh)
                .block_mouse()
                .on_click(move |_, win, app| {
                    if let Some(cb) = &dismiss_bg {
                        cb(win, app);
                    }
                })
                .on_key_down(move |ev, win, app| {
                    if ev.keystroke.key == "escape" {
                        if let Some(cb) = &dismiss_key {
                            cb(win, app);
                        }
                        true
                    } else {
                        false
                    }
                }),
        )
        .with_priority(40)
        .with_bounds(Rect::xywh(0.0, 0.0, vw, vh));

        let panel = deferred(
            v_flex()
                .id(self.id)
                .w(self.bounds.size.x)
                .h(self.bounds.size.y)
                .p(self.theme.density.padding_y())
                .bg(self.theme.surface_elevated)
                .border_1()
                .border_color(self.theme.border_strong)
                .rounded(self.theme.radius_md)
                .shadow_md()
                .block_mouse()
                .a11y_role(Role::Dialog)
                .when_some(self.content, |d, c| d.child(c)),
        )
        .with_priority(45)
        .with_bounds(self.bounds);

        div().child(backdrop).child(panel)
    }
}

impl IntoElement for Popover {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Component 12: Modal Dialog with scrim backdrop, focus trap, `A11yCollector` modal
/// focus-trap builder, and `Escape` dismiss.
pub struct Dialog {
    id: ElementId,
    open: bool,
    title: String,
    body: Option<AnyElement>,
    footer: Option<AnyElement>,
    width: f32,
    height: f32,
    focus_handle: FocusHandle,
    on_dismiss: Option<DismissFn>,
    theme: Theme,
}

impl Dialog {
    pub fn new(id: impl Into<ElementId>, open: bool, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            open,
            title: title.into(),
            body: None,
            footer: None,
            width: 420.0,
            height: 240.0,
            focus_handle: FocusHandle::new(),
            on_dismiss: None,
            theme: Theme::default(),
        }
    }

    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width.max(200.0);
        self.height = height.max(120.0);
        self
    }

    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = handle.clone();
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Register a modal-scoped dialog + action buttons into [`A11yCollector`] so
    /// screen-reader and `Tab` focus remain trapped inside the dialog.
    pub fn register_modal_a11y(
        collector: &mut A11yCollector,
        dialog_key: &str,
        title: &str,
        bounds: Rect,
        action_labels: &[(&str, Rect)],
    ) {
        let dialog_id = collector.push_node(
            None,
            ElementSemantics::new(dialog_key, ElementRole::Dialog)
                .with_bounds(ElementBounds::new(
                    f64::from(bounds.origin.x),
                    f64::from(bounds.origin.y),
                    f64::from(bounds.size.x),
                    f64::from(bounds.size.y),
                ))
                .with_label(title)
                .with_modal(true)
                .with_focusable(true),
        );
        for (idx, (label, rect)) in action_labels.iter().enumerate() {
            let child_key = format!("{dialog_key}:action:{idx}");
            collector.push_node(
                Some(dialog_id),
                ElementSemantics::new(&child_key, ElementRole::Button)
                    .with_bounds(ElementBounds::new(
                        f64::from(rect.origin.x),
                        f64::from(rect.origin.y),
                        f64::from(rect.size.x),
                        f64::from(rect.size.y),
                    ))
                    .with_label(*label)
                    .with_focusable(true),
            );
        }
    }
}

impl RenderOnce for Dialog {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.open {
            return div();
        }
        let (vw, vh) = window.viewport_size();
        let sa = window.display_metrics().effective_safe_area();
        let avail_w = (vw - sa.left - sa.right - 16.0).max(160.0);
        let avail_h = (vh - sa.top - sa.bottom - 16.0).max(120.0);
        let w = self.width.min(avail_w);
        let h = self.height.min(avail_h);
        let x = sa.left + ((vw - sa.left - sa.right - w) * 0.5).max(8.0);
        let y = sa.top + ((vh - sa.top - sa.bottom - h) * 0.5).max(8.0);
        let dismiss_bg = self.on_dismiss.clone();
        let dismiss_key = self.on_dismiss.clone();

        let backdrop = deferred(
            div()
                .id("dialog-backdrop")
                .w(vw)
                .h(vh)
                .bg(self.theme.overlay_backdrop)
                .block_mouse()
                .on_click(move |_, win, app| {
                    if let Some(cb) = &dismiss_bg {
                        cb(win, app);
                    }
                }),
        )
        .with_priority(70)
        .with_bounds(Rect::xywh(0.0, 0.0, vw, vh));

        let modal = deferred(
            v_flex()
                .id(self.id)
                .w(w)
                .h(h)
                .p(if self.title.is_empty() { 0.0 } else { 16.0 })
                .gap(if self.title.is_empty() { 0.0 } else { 12.0 })
                .bg(self.theme.surface_elevated)
                .border_1()
                .border_color(self.theme.border_strong)
                .rounded(self.theme.radius_lg)
                .shadow_md()
                .overflow_hidden()
                .block_mouse()
                .track_focus(&self.focus_handle)
                .focus_trap()
                .key_context("Dialog")
                .a11y_role(Role::Dialog)
                .a11y_label(if self.title.is_empty() {
                    "Dialog".to_string()
                } else {
                    self.title.clone()
                })
                .on_key_down(move |ev, win, app| {
                    if ev.keystroke.key == "escape" {
                        if let Some(cb) = &dismiss_key {
                            cb(win, app);
                        }
                        true
                    } else {
                        false
                    }
                })
                .when(!self.title.is_empty(), |d| {
                    d.child(
                        text(self.title)
                            .color(self.theme.text_primary)
                            .size(self.theme.density.font_size() + 3.0)
                            .weight(600),
                    )
                })
                .when_some(self.body, |d, b| {
                    d.child(
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(0.0)
                            .overflow_hidden()
                            .child(b),
                    )
                })
                .when_some(self.footer, |d, f| {
                    d.child(h_flex().justify_end().gap(8.0).child(f))
                }),
        )
        .with_priority(75)
        .with_bounds(Rect::xywh(x, y, w, h));

        div().child(backdrop).child(modal)
    }
}

impl IntoElement for Dialog {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Anchored edge for [`Sheet`] (Component 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetSide {
    Left,
    #[default]
    Right,
    Bottom,
}

/// Component 13: Slide-over side drawer or mobile bottom sheet rendered in a Portal.
pub struct Sheet {
    id: ElementId,
    open: bool,
    side: SheetSide,
    extent: f32,
    title: String,
    content: Option<AnyElement>,
    on_dismiss: Option<DismissFn>,
    theme: Theme,
}

impl Sheet {
    pub fn new(id: impl Into<ElementId>, open: bool, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            open,
            side: SheetSide::Right,
            extent: 320.0,
            title: title.into(),
            content: None,
            on_dismiss: None,
            theme: Theme::default(),
        }
    }

    pub fn side(mut self, side: SheetSide) -> Self {
        self.side = side;
        self
    }

    pub fn extent(mut self, extent: f32) -> Self {
        self.extent = extent.max(120.0);
        self
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.open {
            return div();
        }
        let (vw, vh) = window.viewport_size();
        let dm = window.display_metrics();
        let sa = dm.effective_safe_area();
        let (lead_occ, trail_occ) = dm.top_occlusion_insets(vw, 56.0);
        let (rect, pt, pr, pb, pl) = match self.side {
            SheetSide::Left => {
                let left_pad = sa.left.max(lead_occ).max(12.0);
                let w = (self.extent + (left_pad - 12.0).max(0.0)).min(vw);
                (
                    Rect::xywh(0.0, 0.0, w, vh),
                    sa.top.max(12.0),
                    12.0,
                    sa.bottom.max(12.0),
                    left_pad,
                )
            }
            SheetSide::Right => {
                let right_pad = sa.right.max(trail_occ).max(12.0);
                let w = (self.extent + (right_pad - 12.0).max(0.0)).min(vw);
                (
                    Rect::xywh((vw - w).max(0.0), 0.0, w, vh),
                    sa.top.max(12.0),
                    right_pad,
                    sa.bottom.max(12.0),
                    12.0,
                )
            }
            SheetSide::Bottom => {
                let bot_pad = sa.bottom.max(16.0);
                let h = (self.extent + (bot_pad - 16.0).max(0.0)).min(vh);
                (
                    Rect::xywh(0.0, (vh - h).max(0.0), vw, h),
                    16.0,
                    sa.right.max(16.0),
                    bot_pad,
                    sa.left.max(16.0),
                )
            }
        };
        let dismiss_bg = self.on_dismiss.clone();
        let dismiss_key = self.on_dismiss.clone();
        let has_title = !self.title.is_empty();
        let a11y_title = if has_title {
            self.title.clone()
        } else {
            "Sheet".to_string()
        };

        let backdrop = deferred(
            div()
                .id("sheet-backdrop")
                .w(vw)
                .h(vh)
                .bg(self.theme.overlay_backdrop)
                .block_mouse()
                .on_click(move |_, win, app| {
                    if let Some(cb) = &dismiss_bg {
                        cb(win, app);
                    }
                }),
        )
        .with_priority(60)
        .with_bounds(Rect::xywh(0.0, 0.0, vw, vh));

        let drawer = deferred(
            v_flex()
                .id(self.id)
                .w(rect.size.x)
                .h(rect.size.y)
                .pt(pt)
                .pr(pr)
                .pb(pb)
                .pl(pl)
                .gap(if has_title { 10.0 } else { 0.0 })
                .bg(self.theme.surface_elevated)
                .border_1()
                .border_color(self.theme.border_strong)
                .shadow_md()
                .overflow_hidden()
                .block_mouse()
                .a11y_role(Role::Dialog)
                .a11y_label(a11y_title)
                .on_key_down(move |ev, win, app| {
                    if ev.keystroke.key == "escape" {
                        if let Some(cb) = &dismiss_key {
                            cb(win, app);
                        }
                        true
                    } else {
                        false
                    }
                })
                .when(has_title, |d| {
                    d.child(
                        text(self.title)
                            .color(self.theme.text_primary)
                            .size(self.theme.density.font_size() + 2.0)
                            .weight(600),
                    )
                })
                .when_some(self.content, |d, c| {
                    d.child(
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(0.0)
                            .overflow_hidden()
                            .child(c),
                    )
                }),
        )
        .with_priority(65)
        .with_bounds(rect);

        div().child(backdrop).child(drawer)
    }
}

impl IntoElement for Sheet {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Component 14: High-priority Portal tooltip overlay (`Role::Tooltip`).
pub struct Tooltip {
    id: ElementId,
    visible: bool,
    message: String,
    anchor: Point2D,
    theme: Theme,
}

impl Tooltip {
    pub fn new(
        id: impl Into<ElementId>,
        visible: bool,
        message: impl Into<String>,
        anchor: Point2D,
    ) -> Self {
        Self {
            id: id.into(),
            visible,
            message: message.into(),
            anchor,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Tooltip {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.visible {
            return div();
        }
        let width = (self.message.chars().count() as f32 * 8.0 + 20.0).max(64.0);
        let height = 28.0;
        let tip = deferred(
            h_flex()
                .id(self.id)
                .w(width)
                .h(height)
                .px(8.0)
                .items_center()
                .bg(self.theme.surface_elevated)
                .border_1()
                .border_color(self.theme.border_strong)
                .rounded(self.theme.radius_sm)
                .shadow_md()
                .a11y_role(Role::Tooltip)
                .a11y_label(self.message.clone())
                .child(
                    text(self.message)
                        .color(self.theme.text_primary)
                        .size(self.theme.density.font_size() - 1.5),
                ),
        )
        .with_priority(100)
        .with_bounds(Rect::xywh(self.anchor.x, self.anchor.y, width, height));

        div().child(tip)
    }
}

impl IntoElement for Tooltip {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Semantic severity level for [`Toast`] / [`ToastStack`] (Component 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// One toast notification entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub id: u64,
    pub title: String,
    pub description: Option<String>,
    pub kind: ToastKind,
    pub assertive: bool,
}

/// Stateful notification queue for [`ToastStack`] integrating [`jian_a11y::LiveAnnounceQueue`].
#[derive(Debug, Default, Clone)]
pub struct ToastStackState {
    next_id: u64,
    items: Vec<Toast>,
    pending_announcements: Vec<(String, LivePoliteness)>,
}

impl ToastStackState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, title: impl Into<String>, kind: ToastKind) -> u64 {
        let title = title.into();
        let assertive = matches!(kind, ToastKind::Error);
        let id = self.next_id + 1;
        self.next_id = id;
        self.items.push(Toast {
            id,
            title: title.clone(),
            description: None,
            kind,
            assertive,
        });
        self.pending_announcements.push((
            title,
            if assertive {
                LivePoliteness::Assertive
            } else {
                LivePoliteness::Polite
            },
        ));
        id
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|t| t.id != id);
    }

    pub fn items(&self) -> &[Toast] {
        &self.items
    }

    pub fn drain_announcements_into(&mut self, queue: &mut LiveAnnounceQueue) {
        for (msg, politeness) in self.pending_announcements.drain(..) {
            match politeness {
                LivePoliteness::Polite => {
                    queue.announce_polite(msg);
                }
                LivePoliteness::Assertive => {
                    queue.announce_assertive(msg);
                }
            }
        }
    }
}

/// Component 15: Portal toast notification stack emitting polite/assertive live announcements.
pub struct ToastStack {
    state: Entity<ToastStackState>,
    theme: Theme,
}

impl ToastStack {
    pub fn new(state: Entity<ToastStackState>) -> Self {
        Self {
            state,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for ToastStack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let items = self.state.update(cx, |st, _| {
            st.drain_announcements_into(window.live_announcer_mut());
            st.items.clone()
        });
        if items.is_empty() {
            return div();
        }
        let (vw, vh) = window.viewport_size();
        let dm = window.display_metrics();
        let sa = dm.effective_safe_area();
        let (_, trail_occ) = dm.top_occlusion_insets(vw, 56.0);
        let right_margin = sa.right.max(trail_occ).max(16.0);
        let bottom_margin = sa.bottom.max(16.0);
        let stack_w = 300.0f32
            .min(vw - right_margin - sa.left.max(8.0))
            .max(160.0);
        let item_h = 48.0;
        let stack_h = items.len() as f32 * (item_h + 8.0);
        let mut stack = v_flex().id("toast-stack").w(stack_w).gap(8.0);
        for toast in items {
            let accent = match toast.kind {
                ToastKind::Info => self.theme.accent,
                ToastKind::Success => self.theme.success,
                ToastKind::Warning => self.theme.warning,
                ToastKind::Error => self.theme.destructive,
            };
            let st_dismiss = self.state.clone();
            let tid = toast.id;
            stack = stack.child(
                h_flex()
                    .id(("toast", tid as usize))
                    .w_full()
                    .h(item_h)
                    .px(12.0)
                    .items_center()
                    .justify_between()
                    .bg(self.theme.surface_elevated)
                    .border_1()
                    .border_color(accent)
                    .rounded(self.theme.radius_md)
                    .shadow_md()
                    .a11y_role(Role::Alert)
                    .a11y_label(toast.title.clone())
                    .child(
                        text(toast.title)
                            .color(self.theme.text_primary)
                            .size(self.theme.density.font_size()),
                    )
                    .child(
                        div()
                            .id(("toast-close", tid as usize))
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                st_dismiss.update(app, |s, scx| {
                                    s.dismiss(tid);
                                    scx.notify();
                                });
                            })
                            .child(text("×").color(self.theme.text_muted)),
                    ),
            );
        }

        let portal = deferred(stack).with_priority(90).with_bounds(Rect::xywh(
            (vw - stack_w - right_margin).max(8.0),
            (vh - stack_h - bottom_margin).max(8.0),
            stack_w,
            stack_h,
        ));
        div().child(portal)
    }
}

impl IntoElement for ToastStack {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

#[cfg(test)]
mod duo_overlay_tests {
    use super::*;
    use jian_ui::{DisplayMetrics, DisplaySafeArea, TestAppContext};

    struct DuoSheetHarness {
        dm: DisplayMetrics,
    }

    impl Render for DuoSheetHarness {
        fn render(&mut self, win: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            win.set_display_metrics(self.dm.clone());
            div().size_full().child(
                Sheet::new("duo-left-sheet", true, "")
                    .side(SheetSide::Left)
                    .extent(268.0)
                    .content(div().id("sheet-inner-body").size_full()),
            )
        }
    }

    #[test]
    fn left_sheet_respects_curved_bezel_insets() {
        let mut cx = TestAppContext::new(466.0, 678.0);
        let view = cx.app.new_entity(|_| DuoSheetHarness {
            dm: DisplayMetrics {
                safe_area: DisplaySafeArea::new(16.0, 0.0, 24.0, 0.0),
                corner_safe_area: DisplaySafeArea::new(16.0, 12.0, 24.0, 22.0),
                occlusion_rects: vec![],
                division_rects: vec![],
            },
        });
        let snap = cx.render_view(&view).expect("render duo sheet");
        let sheet_rect = snap.bounds("duo-left-sheet").expect("sheet bounds");
        let body_rect = snap.bounds("sheet-inner-body").expect("inner bounds");
        assert!(
            body_rect.origin.x >= 22.0 && body_rect.origin.x <= 24.0,
            "expected left inset >= 22.0 (+1px border), got {}",
            body_rect.origin.x
        );
        assert!(
            body_rect.origin.y >= 16.0 && body_rect.origin.y <= 18.0,
            "expected top inset >= 16.0 (+1px border), got {}",
            body_rect.origin.y
        );
        let bot_inset =
            (sheet_rect.origin.y + sheet_rect.size.y) - (body_rect.origin.y + body_rect.size.y);
        assert!(
            (24.0..=26.0).contains(&bot_inset),
            "expected bottom inset >= 24.0 (+1px border), got {bot_inset}"
        );
    }
}
