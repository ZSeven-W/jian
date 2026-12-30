//! Components 20–22: [`VirtualList`], [`VirtualTree`], and [`ScrollArea`].

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

use crate::theme::Theme;
mod rows;
use rows::{RowWindow, TreeIndex};

/// O(visible) windowed scroll & selection state for [`VirtualList`] (Component 20).
#[derive(Debug, Clone)]
pub struct VirtualListState {
    pub item_count: usize,
    pub item_height: f32,
    pub scroll_y: f32,
    pub overscan: usize,
    pub selected_index: Option<usize>,
}

impl VirtualListState {
    pub fn new(item_count: usize, item_height: f32) -> Self {
        Self {
            item_count,
            item_height: item_height.max(1.0),
            scroll_y: 0.0,
            overscan: 2,
            selected_index: None,
        }
    }

    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    pub fn total_content_height(&self) -> f32 {
        self.item_count as f32 * self.item_height
    }

    pub fn scroll_by(&mut self, delta_y: f32, viewport_height: f32) {
        let max_scroll = (self.total_content_height() - viewport_height).max(0.0);
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
    }

    pub fn scroll_to_index(&mut self, index: usize, viewport_height: f32) {
        let target = index.min(self.item_count.saturating_sub(1)) as f32 * self.item_height;
        let max_scroll = (self.total_content_height() - viewport_height).max(0.0);
        self.scroll_y = target.clamp(0.0, max_scroll);
    }

    /// Compute the exact O(visible) index range rendered for `viewport_height`.
    pub fn visible_range(&self, viewport_height: f32) -> Range<usize> {
        self.rows(viewport_height).range
    }

    fn rows(&self, height: f32) -> RowWindow {
        RowWindow::new(
            self.item_count,
            self.item_height,
            self.scroll_y,
            height,
            self.overscan,
        )
    }
}

type Prefetch = Rc<dyn Fn(Range<usize>, &mut App)>;
type ItemBuilderFn = Rc<dyn Fn(usize, bool, &Theme) -> AnyElement>;

/// Component 20: O(visible) virtualized list scaling smoothly to 100,000+ rows.
pub struct VirtualList {
    id: ElementId,
    state: Entity<VirtualListState>,
    viewport_height: f32,
    render_item: ItemBuilderFn,
    prefetch: Option<Prefetch>,
    theme: Theme,
}

impl VirtualList {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<VirtualListState>,
        viewport_height: f32,
        render_item: impl Fn(usize, bool, &Theme) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            viewport_height: viewport_height.max(16.0),
            render_item: Rc::new(render_item),
            prefetch: None,
            theme: Theme::default(),
        }
    }

    /// Queue data for the next viewport in the scroll direction. Keep the
    /// callback non-blocking. The range excludes already mounted rows.
    pub fn on_prefetch(mut self, callback: impl Fn(Range<usize>, &mut App) + 'static) -> Self {
        self.prefetch = Some(Rc::new(callback));
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for VirtualList {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let rows = snap.rows(self.viewport_height);
        let prefetch = self.prefetch;
        let st_wheel = self.state.clone();
        let vh = self.viewport_height;

        let mut list = v_flex()
            .id(self.id)
            .w_full()
            .h(vh)
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .overflow_hidden()
            .a11y_role(Role::List)
            .on_scroll_wheel(move |ev, _, app| {
                let (moved, next) = st_wheel.update(app, |s, scx| {
                    let old = s.scroll_y;
                    let previous = s.visible_range(vh);
                    s.scroll_by(-ev.delta_y, vh);
                    if old == s.scroll_y {
                        return (false, 0..0);
                    }
                    scx.notify();
                    let rows = s.rows(vh);
                    let next = if prefetch.is_some() && previous != rows.range {
                        rows.ahead(s.scroll_y > old)
                    } else {
                        0..0
                    };
                    (true, next)
                });
                if let Some(cb) = &prefetch {
                    if !next.is_empty() {
                        cb(next, app);
                    }
                }
                moved
            });

        for idx in rows.range.clone() {
            let selected = snap.selected_index == Some(idx);
            let st_click = self.state.clone();
            let row_child = (self.render_item)(idx, selected, &self.theme);
            list = list.child(
                h_flex()
                    .id(("vlist-row", idx))
                    .absolute()
                    .top(rows.top(idx))
                    .left(0.)
                    .w_full()
                    .h(snap.item_height)
                    .items_center()
                    .cursor_pointer()
                    .a11y_role(Role::ListItem)
                    .when(selected, |d| d.bg(self.theme.surface_hover))
                    .on_click(move |_, _, app| {
                        st_click.update(app, |s, scx| {
                            s.selected_index = Some(idx);
                            scx.notify();
                        });
                    })
                    .child(row_child),
            );
        }
        list
    }
}

impl IntoElement for VirtualList {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Tree node descriptor for [`VirtualTree`] (Component 21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub id: String,
    pub label: String,
    pub children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn leaf(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            children: Vec::new(),
        }
    }

    pub fn branch(
        id: impl Into<String>,
        label: impl Into<String>,
        children: Vec<TreeNode>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            children,
        }
    }
}

/// Flattened visible row produced by [`VirtualTreeState::flattened_visible`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatTreeRow {
    pub id: String,
    pub label: String,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
}

/// Reactive expand/collapse, selection, and O(visible) windowing state for [`VirtualTree`].
#[derive(Debug, Clone)]
pub struct VirtualTreeState {
    roots: Vec<TreeNode>,
    index: std::cell::OnceCell<TreeIndex>,
    expanded: HashSet<String>,
    selected_id: Option<String>,
    pub row_height: f32,
    pub scroll_y: f32,
    pub overscan: usize,
}

impl VirtualTreeState {
    pub fn new(roots: Vec<TreeNode>, row_height: f32) -> Self {
        Self {
            roots,
            index: Default::default(),
            expanded: HashSet::new(),
            selected_id: None,
            row_height: row_height.max(16.0),
            scroll_y: 0.0,
            overscan: 2,
        }
    }

    pub fn expand(&mut self, id: impl Into<String>) {
        self.index.take();
        self.expanded.insert(id.into());
    }

    pub fn collapse(&mut self, id: &str) {
        self.index.take();
        self.expanded.remove(id);
    }

    pub fn toggle_expand(&mut self, id: &str) {
        self.index.take();
        if self.expanded.contains(id) {
            self.expanded.remove(id);
        } else {
            self.expanded.insert(id.to_string());
        }
    }

    pub fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    pub fn select(&mut self, id: Option<String>) {
        self.selected_id = id;
    }

    pub fn flattened_visible(&self) -> Vec<FlatTreeRow> {
        self.index().rows(self, 0..self.index().len)
    }

    pub fn scroll_by(&mut self, delta_y: f32, viewport_height: f32) {
        let total = self.index().len as f32 * self.row_height;
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, (total - viewport_height).max(0.0));
    }

    fn index(&self) -> &TreeIndex {
        self.index.get_or_init(|| TreeIndex::build(self))
    }

    fn rows(&self, height: f32) -> RowWindow {
        RowWindow::new(
            self.index().len,
            self.row_height,
            self.scroll_y,
            height,
            self.overscan,
        )
    }

    pub fn visible_slice(&self, viewport_height: f32) -> (Vec<FlatTreeRow>, usize) {
        let rows = self.rows(viewport_height);
        (self.index().rows(self, rows.range), self.index().len)
    }
}

/// Component 21: O(visible) virtualized layer/outline tree with expand/collapse and selection.
pub struct VirtualTree {
    id: ElementId,
    state: Entity<VirtualTreeState>,
    viewport_height: f32,
    theme: Theme,
}

impl VirtualTree {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<VirtualTreeState>,
        viewport_height: f32,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            viewport_height: viewport_height.max(24.0),
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for VirtualTree {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx);
        let positions = snap.rows(self.viewport_height);
        let rows = snap.index().rows(snap, positions.range.clone());
        let st_wheel = self.state.clone();
        let vh = self.viewport_height;

        let mut container = v_flex()
            .id(self.id)
            .w_full()
            .h(vh)
            .bg(self.theme.surface)
            .border_1()
            .border_color(self.theme.border)
            .rounded(self.theme.radius_md)
            .overflow_hidden()
            .a11y_role(Role::Tree)
            .on_scroll_wheel(move |ev, _, app| {
                st_wheel.update(app, |s, scx| {
                    let old = s.scroll_y;
                    s.scroll_by(-ev.delta_y, vh);
                    if old == s.scroll_y {
                        return false;
                    }
                    scx.notify();
                    true
                })
            });

        for (idx, row) in positions.range.clone().zip(rows) {
            let is_sel = snap.selected_id.as_deref() == Some(row.id.as_str());
            let indent = (row.depth as f32) * 16.0 + 8.0;
            let toggle_id = row.id.clone();
            let select_id = row.id.clone();
            let st_toggle = self.state.clone();
            let st_select = self.state.clone();
            let glyph = if !row.has_children {
                "·"
            } else if row.expanded {
                "▾"
            } else {
                "▸"
            };

            container = container.child(
                h_flex()
                    .id(format!("vtree-{}", row.id))
                    .absolute()
                    .top(positions.top(idx))
                    .left(0.)
                    .w_full()
                    .h(snap.row_height)
                    .pl(indent)
                    .pr(8.0)
                    .gap(6.0)
                    .items_center()
                    .cursor_pointer()
                    .a11y_role(Role::TreeItem)
                    .a11y_label(row.label.clone())
                    .when(is_sel, |d| d.bg(self.theme.surface_hover))
                    .on_click(move |_, _, app| {
                        st_select.update(app, |s, scx| {
                            s.select(Some(select_id.clone()));
                            scx.notify();
                        });
                    })
                    .child(
                        div()
                            .id(format!("vtree-exp-{}", row.id))
                            .w(16.0)
                            .cursor_pointer()
                            .on_click(move |_, _, app| {
                                st_toggle.update(app, |s, scx| {
                                    s.toggle_expand(&toggle_id);
                                    s.scroll_by(0., vh);
                                    scx.notify();
                                });
                            })
                            .child(text(glyph).color(self.theme.text_muted)),
                    )
                    .child(
                        text(row.label)
                            .color(self.theme.text_primary)
                            .size(self.theme.density.font_size()),
                    ),
            );
        }
        container
    }
}

impl IntoElement for VirtualTree {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

/// Clamped 2D scroll offset & scrollbar thumb geometry for [`ScrollArea`] (Component 22).
#[derive(Debug, Clone)]
pub struct ScrollAreaState {
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub content_size: Point2D,
    pub viewport_size: Point2D,
}

impl ScrollAreaState {
    pub fn new(content_size: Point2D, viewport_size: Point2D) -> Self {
        Self {
            scroll_x: 0.0,
            scroll_y: 0.0,
            content_size,
            viewport_size,
        }
    }

    pub fn max_scroll(&self) -> Point2D {
        Point2D::new(
            (self.content_size.x - self.viewport_size.x).max(0.0),
            (self.content_size.y - self.viewport_size.y).max(0.0),
        )
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        let max = self.max_scroll();
        self.scroll_x = (self.scroll_x + dx).clamp(0.0, max.x);
        self.scroll_y = (self.scroll_y + dy).clamp(0.0, max.y);
    }

    /// Compute proportional vertical scrollbar thumb `(top_px, height_px)` when overflowing.
    pub fn vertical_thumb(&self) -> Option<(f32, f32)> {
        if self.content_size.y <= self.viewport_size.y || self.viewport_size.y <= 0.0 {
            return None;
        }
        let ratio = (self.viewport_size.y / self.content_size.y).clamp(0.08, 1.0);
        let thumb_h = (self.viewport_size.y * ratio).max(20.0);
        let track = (self.viewport_size.y - thumb_h).max(0.0);
        let progress = self.scroll_y / self.max_scroll().y.max(1.0);
        Some((track * progress, thumb_h))
    }
}

/// Component 22: Smooth clipped scroll container with clamped wheel scrolling & scrollbar thumb.
pub struct ScrollArea {
    id: ElementId,
    state: Entity<ScrollAreaState>,
    child: AnyElement,
    theme: Theme,
}

impl ScrollArea {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<ScrollAreaState>,
        child: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            child: child.into_any_element(),
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let snap = self.state.read(cx).clone();
        let st_wheel = self.state.clone();
        let thumb = snap.vertical_thumb();

        div()
            .id(self.id)
            .relative()
            .w(snap.viewport_size.x)
            .h(snap.viewport_size.y)
            .overflow_hidden()
            .a11y_role(Role::ScrollView)
            .on_scroll_wheel(move |ev, _, app| {
                st_wheel.update(app, |s, scx| {
                    s.scroll_by(-ev.delta_x, -ev.delta_y);
                    scx.notify();
                });
                true
            })
            .child(
                div()
                    .absolute()
                    .left(-snap.scroll_x)
                    .top(-snap.scroll_y)
                    .w(snap.content_size.x)
                    .h(snap.content_size.y)
                    .child(self.child),
            )
            .when_some(thumb, |d, (top, height)| {
                d.child(
                    div()
                        .id("scrollarea-vthumb")
                        .absolute()
                        .right(2.0)
                        .top(top)
                        .w(6.0)
                        .h(height)
                        .rounded(3.0)
                        .bg(self.theme.border_strong),
                )
            })
    }
}

impl IntoElement for ScrollArea {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

type VScrollCallback = Rc<dyn Fn(f32, f32, &mut Window, &mut App)>;

/// Unconstrained vertical scroll viewport: lays out children at true natural content height
/// via an absolutely-positioned inner wrapper so tall cards and lists are never flex-squashed.
pub struct VScroll {
    id: ElementId,
    scroll_y: f32,
    child: AnyElement,
    on_scroll: Option<VScrollCallback>,
    bg: Option<Color>,
    theme: Theme,
}

impl VScroll {
    pub fn new(id: impl Into<ElementId>, scroll_y: f32, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            scroll_y: scroll_y.max(0.0),
            child: child.into_any_element(),
            on_scroll: None,
            bg: None,
            theme: Theme::default(),
        }
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Callback invoked with `(delta_y, live_max_scroll, window, app)`.
    pub fn on_scroll(mut self, f: impl Fn(f32, f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_scroll = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for VScroll {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let vp_id = self.id.clone();
        let inner_id = ElementId::from(format!("{}-inner", vp_id.stable_key()));
        let vp_h = window
            .element_bounds(&vp_id)
            .map(|r| r.size.y)
            .unwrap_or(0.0);
        let content_h = window
            .element_bounds(&inner_id)
            .map(|r| r.size.y)
            .unwrap_or(0.0);
        let max_scroll = if vp_h > 0.0 && content_h > 0.0 {
            (content_h - vp_h).max(0.0)
        } else {
            f32::MAX
        };
        let clamped_y = self.scroll_y.clamp(0.0, max_scroll);
        let thumb = if vp_h > 0.0 && content_h > vp_h + 1.0 {
            let ratio = (vp_h / content_h).clamp(0.08, 1.0);
            let thumb_h = (vp_h * ratio).max(20.0);
            let track = (vp_h - thumb_h).max(0.0);
            let progress = clamped_y / (content_h - vp_h).max(1.0);
            Some((track * progress, thumb_h))
        } else {
            None
        };

        let vp_cb = vp_id.clone();
        let in_cb = inner_id.clone();
        let thumb_id = ElementId::from(format!("{}-vthumb", vp_id.stable_key()));

        div()
            .id(vp_id)
            .relative()
            .size_full()
            .overflow_hidden()
            .when_some(self.bg, |d, c| d.bg(c))
            .a11y_role(Role::ScrollView)
            .when_some(self.on_scroll, |d, cb| {
                d.on_scroll_wheel(move |ev, win, app| {
                    let vh = win.element_bounds(&vp_cb).map(|r| r.size.y).unwrap_or(0.0);
                    let ch = win.element_bounds(&in_cb).map(|r| r.size.y).unwrap_or(0.0);
                    let live_max = if vh > 0.0 && ch > 0.0 {
                        (ch - vh).max(0.0)
                    } else {
                        2400.0
                    };
                    cb(ev.delta_y, live_max, win, app);
                    true
                })
            })
            .child(
                div()
                    .id(inner_id)
                    .absolute()
                    .top(-clamped_y)
                    .left(0.0)
                    .w_full()
                    .child(self.child),
            )
            .when_some(thumb, |d, (top, height)| {
                d.child(
                    div()
                        .id(thumb_id)
                        .absolute()
                        .right(3.0)
                        .top(top)
                        .w(5.0)
                        .h(height)
                        .rounded(2.5)
                        .bg(self.theme.border_strong),
                )
            })
    }
}

impl IntoElement for VScroll {
    type Element = Component<Self>;

    fn into_element(self) -> Component<Self> {
        Component::new(self)
    }
}

#[cfg(test)]
mod vscroll_tests {
    use super::*;
    use jian_ui::TestAppContext;

    struct TallCardHarness {
        scroll_y: f32,
    }

    impl Render for TallCardHarness {
        fn render(&mut self, _win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let e = cx.entity();
            div().w(400.0).h(240.0).child(
                VScroll::new(
                    "vs-test",
                    self.scroll_y,
                    v_flex().id("vs-tall-card").w_full().h(600.0),
                )
                .on_scroll(move |dy, max_s, _, app| {
                    e.update(app, |this, tcx| {
                        this.scroll_y = (this.scroll_y - dy).clamp(0.0, max_s);
                        tcx.notify();
                    });
                }),
            )
        }
    }

    #[test]
    fn vscroll_preserves_unconstrained_content_height_and_clamps_scroll() {
        let mut cx = TestAppContext::new(400.0, 240.0);
        let view = cx.app.new_entity(|_| TallCardHarness { scroll_y: 0.0 });
        let snap1 = cx.render_view(&view).expect("render vscroll");
        let card = snap1.bounds("vs-tall-card").expect("tall card bounds");
        assert!(
            (card.size.y - 600.0).abs() < 0.5,
            "expected unconstrained height 600.0, got {}",
            card.size.y
        );
        cx.scroll(100.0, 100.0, 0.0, -900.0);
        assert!(
            (view.read(&cx.app).scroll_y - 360.0).abs() < 0.5,
            "expected clamped scroll 360.0, got {}",
            view.read(&cx.app).scroll_y
        );
    }
}
