//! Components 16–19: [`Tabs`], [`Accordion`], [`SplitPane`], and [`DockArea`].

use std::collections::HashSet;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::error::{KitError, KitResult};
use crate::theme::Theme;

/// Single tab definition for [`Tabs`] (Component 16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabItem {
    pub id: String,
    pub label: String,
}

impl TabItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
        }
    }
}

/// Reactive state for [`Tabs`] supporting arrow-key navigation.
#[derive(Debug, Clone)]
pub struct TabsState {
    items: Vec<TabItem>,
    active_index: usize,
    focus_handle: FocusHandle,
}

impl TabsState {
    pub fn new(items: Vec<TabItem>) -> Self {
        Self {
            items,
            active_index: 0,
            focus_handle: FocusHandle::new(),
        }
    }

    pub fn items(&self) -> &[TabItem] {
        &self.items
    }

    pub fn active_index(&self) -> usize {
        self.active_index
    }

    pub fn active_id(&self) -> Option<&str> {
        self.items.get(self.active_index).map(|t| t.id.as_str())
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    pub fn select(&mut self, index: usize) -> KitResult<()> {
        if index >= self.items.len() {
            return Err(KitError::IndexOutOfBounds {
                index,
                len: self.items.len(),
            });
        }
        self.active_index = index;
        Ok(())
    }

    pub fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.active_index = (self.active_index + 1) % self.items.len();
        }
    }

    pub fn select_prev(&mut self) {
        if !self.items.is_empty() {
            self.active_index = if self.active_index == 0 {
                self.items.len() - 1
            } else {
                self.active_index - 1
            };
        }
    }
}

/// Component 16: Accessible Tab bar + active TabPanel (`Role::TabList` / `Role::Tab` / `Role::TabPanel`).
pub struct Tabs {
    id: ElementId,
    state: Entity<TabsState>,
    panel: Option<AnyElement>,
    theme: Theme,
}

impl Tabs {
    pub fn new(id: impl Into<ElementId>, state: Entity<TabsState>) -> Self {
        Self {
            id: id.into(),
            state,
            panel: None,
            theme: Theme::default(),
        }
    }

    pub fn panel(mut self, panel: impl IntoElement) -> Self {
        self.panel = Some(panel.into_any_element());
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Tabs {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let tab_h = self.theme.density.control_height();
        let st_key = self.state.clone();

        let mut bar = h_flex()
            .id(self.id)
            .w_full()
            .gap(4.0)
            .p(4.0)
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .track_focus(snap.focus_handle())
            .key_context("Tabs")
            .a11y_role(Role::TabList)
            .on_key_down(move |ev, _, app| {
                st_key.update(app, |s, scx| match ev.keystroke.key.as_str() {
                    "arrowright" => {
                        s.select_next();
                        scx.notify();
                        true
                    }
                    "arrowleft" => {
                        s.select_prev();
                        scx.notify();
                        true
                    }
                    "home" => {
                        let _ = s.select(0);
                        scx.notify();
                        true
                    }
                    "end" => {
                        if let Some(last) = s.items.len().checked_sub(1) {
                            let _ = s.select(last);
                            scx.notify();
                        }
                        true
                    }
                    _ => false,
                })
            });

        for (idx, item) in snap.items.iter().enumerate() {
            let active = idx == snap.active_index;
            let st_click = self.state.clone();
            let focus_h = snap.focus_handle().clone();
            bar = bar.child(
                h_flex()
                    .id(("tab", idx))
                    .h(tab_h)
                    .px(self.theme.density.padding_x())
                    .items_center()
                    .justify_center()
                    .rounded(self.theme.radius_sm)
                    .cursor_pointer()
                    .a11y_role(Role::Tab)
                    .a11y_label(item.label.clone())
                    .when(active, |d| d.bg(self.theme.accent))
                    .when(!active, |d| {
                        let hover = self.theme.surface_hover;
                        d.hover(move |s| s.bg(hover))
                    })
                    .on_click(move |_, win, app| {
                        win.focus(&focus_h);
                        st_click.update(app, |s, scx| {
                            let _ = s.select(idx);
                            scx.notify();
                        });
                    })
                    .child(
                        text(item.label.clone())
                            .color(if active {
                                self.theme.accent_foreground
                            } else {
                                self.theme.text_primary
                            })
                            .size(self.theme.density.font_size()),
                    ),
            );
        }

        let has_panel = self.panel.is_some();
        v_flex()
            .w_full()
            .when(has_panel, |d| d.flex_1())
            .gap(self.theme.density.gap())
            .child(bar)
            .when_some(self.panel, |d, p| {
                d.child(div().w_full().flex_1().a11y_role(Role::TabPanel).child(p))
            })
    }
}

impl IntoElement for Tabs {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Section entry for [`Accordion`] (Component 17).
#[derive(Debug, Clone)]
pub struct AccordionSection {
    pub id: String,
    pub title: String,
    pub body: String,
}

impl AccordionSection {
    pub fn new(id: impl Into<String>, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: body.into(),
        }
    }
}

/// Reactive state for [`Accordion`] supporting single or multi-expand mode.
#[derive(Debug, Clone)]
pub struct AccordionState {
    sections: Vec<AccordionSection>,
    expanded: HashSet<String>,
    allow_multiple: bool,
}

impl AccordionState {
    pub fn new(sections: Vec<AccordionSection>, allow_multiple: bool) -> Self {
        Self {
            sections,
            expanded: HashSet::new(),
            allow_multiple,
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    pub fn toggle(&mut self, id: &str) {
        if self.expanded.contains(id) {
            self.expanded.remove(id);
        } else {
            if !self.allow_multiple {
                self.expanded.clear();
            }
            self.expanded.insert(id.to_string());
        }
    }

    pub fn sections(&self) -> &[AccordionSection] {
        &self.sections
    }
}

/// Component 17: Collapsible Accordion with accessible headers and single/multi-open state.
pub struct Accordion {
    id: ElementId,
    state: Entity<AccordionState>,
    theme: Theme,
}

impl Accordion {
    pub fn new(id: impl Into<ElementId>, state: Entity<AccordionState>) -> Self {
        Self {
            id: id.into(),
            state,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for Accordion {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let mut list = v_flex().id(self.id).w_full().gap(4.0);

        for (idx, sec) in snap.sections.iter().enumerate() {
            let open = snap.is_expanded(&sec.id);
            let sec_id = sec.id.clone();
            let st_click = self.state.clone();
            let header = h_flex()
                .id(("accordion-hdr", idx))
                .w_full()
                .h(self.theme.density.control_height())
                .px(self.theme.density.padding_x())
                .items_center()
                .justify_between()
                .bg(self.theme.surface)
                .border_1()
                .border_color(self.theme.border)
                .rounded(self.theme.radius_md)
                .cursor_pointer()
                .a11y_role(Role::Button)
                .a11y_label(sec.title.clone())
                .on_click(move |_, _, app| {
                    st_click.update(app, |s, scx| {
                        s.toggle(&sec_id);
                        scx.notify();
                    });
                })
                .child(
                    text(sec.title.clone())
                        .color(self.theme.text_primary)
                        .size(self.theme.density.font_size())
                        .weight(500),
                )
                .child(
                    text(if open { "▾" } else { "▸" })
                        .color(self.theme.text_muted)
                        .size(self.theme.density.font_size()),
                );

            let mut item = v_flex().w_full().child(header);
            if open {
                item = item.child(
                    div()
                        .w_full()
                        .p(self.theme.density.padding_y())
                        .bg(self.theme.surface_elevated)
                        .rounded(self.theme.radius_sm)
                        .child(
                            text(sec.body.clone())
                                .color(self.theme.text_secondary)
                                .size(self.theme.density.font_size()),
                        ),
                );
            }
            list = list.child(item);
        }
        list
    }
}

impl IntoElement for Accordion {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Split orientation for [`SplitPane`] (Component 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitAxis {
    #[default]
    Horizontal,
    Vertical,
}

/// Reactive state for [`SplitPane`] enforcing min/max pane sizes.
#[derive(Debug, Clone)]
pub struct SplitPaneState {
    pub axis: SplitAxis,
    pub first_extent: f32,
    pub min_first: f32,
    pub max_first: f32,
    pub min_second: f32,
    drag_origin: Option<(f32, f32)>,
}

impl SplitPaneState {
    pub fn new(axis: SplitAxis, initial_first: f32, min_first: f32, min_second: f32) -> Self {
        Self {
            axis,
            first_extent: initial_first.max(min_first),
            min_first: min_first.max(0.0),
            max_first: f32::INFINITY,
            min_second: min_second.max(0.0),
            drag_origin: None,
        }
    }

    pub fn with_max_first(mut self, max_first: f32) -> Self {
        self.max_first = max_first.max(self.min_first);
        self
    }

    /// Apply a divider drag delta in pixels within `total_extent`, clamped to min/max bounds.
    pub fn drag_by(&mut self, delta_px: f32, total_extent: f32) {
        let max_allowed = (total_extent - self.min_second)
            .min(self.max_first)
            .max(self.min_first);
        self.first_extent = (self.first_extent + delta_px).clamp(self.min_first, max_allowed);
    }

    pub fn begin_drag(&mut self, coord: f32) {
        self.drag_origin = Some((coord, self.first_extent));
    }

    pub fn update_drag(&mut self, coord: f32, total_extent: f32) -> bool {
        let Some((origin, start_extent)) = self.drag_origin else {
            return false;
        };
        let max_allowed = (total_extent - self.min_second)
            .min(self.max_first)
            .max(self.min_first);
        self.first_extent = (start_extent + (coord - origin)).clamp(self.min_first, max_allowed);
        true
    }

    pub fn end_drag(&mut self) {
        self.drag_origin = None;
    }
}

/// Component 18: Draggable horizontal or vertical split pane with clamped divider.
pub struct SplitPane {
    id: ElementId,
    state: Entity<SplitPaneState>,
    first: AnyElement,
    second: AnyElement,
    theme: Theme,
}

impl SplitPane {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<SplitPaneState>,
        first: impl IntoElement,
        second: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            first: first.into_any_element(),
            second: second.into_any_element(),
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for SplitPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let (vw, vh) = window.viewport_size();
        let total = match snap.axis {
            SplitAxis::Horizontal => vw,
            SplitAxis::Vertical => vh,
        };
        let st_down = self.state.clone();
        let st_move = self.state.clone();
        let st_up = self.state.clone();
        let axis = snap.axis;

        let divider = div()
            .id("split-divider")
            .bg(self.theme.border)
            .when(axis == SplitAxis::Horizontal, |d| {
                d.w(4.0).h_full().cursor(CursorStyle::EwResize)
            })
            .when(axis == SplitAxis::Vertical, |d| {
                d.h(4.0).w_full().cursor(CursorStyle::NsResize)
            })
            .on_mouse_down(move |ev, _, app| {
                let c = if axis == SplitAxis::Horizontal {
                    ev.position.x
                } else {
                    ev.position.y
                };
                st_down.update(app, |s, _| s.begin_drag(c));
                true
            })
            .on_mouse_move(move |ev, _, app| {
                let c = if axis == SplitAxis::Horizontal {
                    ev.position.x
                } else {
                    ev.position.y
                };
                st_move.update(app, |s, scx| {
                    if s.update_drag(c, total) {
                        scx.notify();
                        true
                    } else {
                        false
                    }
                })
            })
            .on_mouse_up(move |_, _, app| {
                st_up.update(app, |s, _| s.end_drag());
                true
            });

        let first_box = match axis {
            SplitAxis::Horizontal => div()
                .w(snap.first_extent)
                .h_full()
                .flex_shrink_0()
                .child(self.first),
            SplitAxis::Vertical => div()
                .h(snap.first_extent)
                .w_full()
                .flex_shrink_0()
                .child(self.first),
        };
        let second_box = div().flex_1().size_full().child(self.second);

        let root = match axis {
            SplitAxis::Horizontal => h_flex(),
            SplitAxis::Vertical => v_flex(),
        };
        root.id(self.id)
            .size_full()
            .child(first_box)
            .child(divider)
            .child(second_box)
    }
}

impl IntoElement for SplitPane {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Dockable panel descriptor inside [`DockArea`] (Component 19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockPanel {
    pub id: String,
    pub title: String,
    pub summary: String,
}

impl DockPanel {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            summary: summary.into(),
        }
    }
}

/// One tabbed panel group inside [`DockArea`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockGroup {
    pub id: String,
    pub panels: Vec<DockPanel>,
    pub active_index: usize,
}

impl DockGroup {
    pub fn new(id: impl Into<String>, panels: Vec<DockPanel>) -> Self {
        Self {
            id: id.into(),
            panels,
            active_index: 0,
        }
    }

    pub fn active_panel(&self) -> Option<&DockPanel> {
        self.panels.get(self.active_index)
    }
}

/// Reactive state for [`DockArea`] supporting tabbed groups and panel drag/rearrangement.
#[derive(Debug, Clone)]
pub struct DockAreaState {
    groups: Vec<DockGroup>,
}

impl DockAreaState {
    pub fn new(groups: Vec<DockGroup>) -> Self {
        Self { groups }
    }

    pub fn groups(&self) -> &[DockGroup] {
        &self.groups
    }

    pub fn activate(&mut self, group_id: &str, panel_index: usize) -> KitResult<()> {
        let group = self
            .groups
            .iter_mut()
            .find(|g| g.id == group_id)
            .ok_or_else(|| KitError::UnknownDockTarget {
                id: group_id.to_string(),
            })?;
        if panel_index >= group.panels.len() {
            return Err(KitError::IndexOutOfBounds {
                index: panel_index,
                len: group.panels.len(),
            });
        }
        group.active_index = panel_index;
        Ok(())
    }

    /// Move a panel across groups or reorder within its current group.
    pub fn move_panel(
        &mut self,
        panel_id: &str,
        target_group_id: &str,
        insert_index: usize,
    ) -> KitResult<()> {
        let mut extracted: Option<DockPanel> = None;
        for group in &mut self.groups {
            if let Some(pos) = group.panels.iter().position(|p| p.id == panel_id) {
                extracted = Some(group.panels.remove(pos));
                if group.active_index >= group.panels.len() && !group.panels.is_empty() {
                    group.active_index = group.panels.len() - 1;
                }
                break;
            }
        }
        let panel = extracted.ok_or_else(|| KitError::UnknownDockTarget {
            id: panel_id.to_string(),
        })?;
        let target = self
            .groups
            .iter_mut()
            .find(|g| g.id == target_group_id)
            .ok_or_else(|| KitError::UnknownDockTarget {
                id: target_group_id.to_string(),
            })?;
        let idx = insert_index.min(target.panels.len());
        target.panels.insert(idx, panel);
        target.active_index = idx;
        Ok(())
    }
}

/// Component 19: Tabbed multi-group dockable workspace area.
pub struct DockArea {
    id: ElementId,
    state: Entity<DockAreaState>,
    theme: Theme,
}

impl DockArea {
    pub fn new(id: impl Into<ElementId>, state: Entity<DockAreaState>) -> Self {
        Self {
            id: id.into(),
            state,
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for DockArea {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let mut container = h_flex().id(self.id).size_full().gap(6.0);

        for group in snap.groups {
            let mut header = h_flex()
                .w_full()
                .h(self.theme.density.control_height_sm())
                .gap(4.0)
                .px(6.0)
                .items_center()
                .bg(self.theme.surface)
                .border_1()
                .border_color(self.theme.border);

            for (idx, panel) in group.panels.iter().enumerate() {
                let active = idx == group.active_index;
                let st = self.state.clone();
                let gid = group.id.clone();
                header = header.child(
                    h_flex()
                        .id(format!("dock-tab-{}-{}", group.id, panel.id))
                        .px(8.0)
                        .h(self.theme.density.control_height_sm() - 4.0)
                        .items_center()
                        .rounded(self.theme.radius_sm)
                        .cursor_pointer()
                        .a11y_role(Role::Tab)
                        .a11y_label(panel.title.clone())
                        .when(active, |d| d.bg(self.theme.accent))
                        .on_click(move |_, _, app| {
                            st.update(app, |s, scx| {
                                let _ = s.activate(&gid, idx);
                                scx.notify();
                            });
                        })
                        .child(
                            text(panel.title.clone())
                                .color(if active {
                                    self.theme.accent_foreground
                                } else {
                                    self.theme.text_primary
                                })
                                .size(self.theme.density.font_size() - 1.0),
                        ),
                );
            }

            let body_text = group
                .active_panel()
                .map_or_else(|| "Empty Dock".to_string(), |p| p.summary.clone());

            container = container.child(
                v_flex()
                    .id(format!("dock-group-{}", group.id))
                    .flex_1()
                    .h_full()
                    .bg(self.theme.surface_elevated)
                    .border_1()
                    .border_color(self.theme.border)
                    .rounded(self.theme.radius_md)
                    .child(header)
                    .child(
                        div().flex_1().p(10.0).child(
                            text(body_text)
                                .color(self.theme.text_secondary)
                                .size(self.theme.density.font_size()),
                        ),
                    ),
            );
        }
        container
    }
}

impl IntoElement for DockArea {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}
