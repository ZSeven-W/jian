//! 3-phase `Element` pipeline (`request_layout -> prepaint -> paint`), `Render`,
//! `RenderOnce`, `IntoElement`, `AnyElement`, and `TaffyLayoutTree`.

use std::borrow::Cow;
use std::fmt;

use jian_widgets::{Painter, Point2D, Rect};
use taffy::prelude::{AvailableSpace, NodeId, Size as TaffySize};

use crate::entity::{AnyView, App, Context, Entity};
use crate::error::{UiError, UiResult};
use crate::window::Window;

/// Stable identity key for interactive elements, layout snapshots, and a11y nodes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ElementId {
    Name(Cow<'static, str>),
    Integer(u64),
    NamedInteger(Cow<'static, str>, u64),
}

impl ElementId {
    pub fn name(name: impl Into<Cow<'static, str>>) -> Self {
        Self::Name(name.into())
    }

    pub fn stable_key(&self) -> String {
        match self {
            Self::Name(s) => s.to_string(),
            Self::Integer(n) => format!("#{n}"),
            Self::NamedInteger(s, n) => format!("{s}#{n}"),
        }
    }
}

impl From<&'static str> for ElementId {
    fn from(value: &'static str) -> Self {
        Self::Name(Cow::Borrowed(value))
    }
}

impl From<String> for ElementId {
    fn from(value: String) -> Self {
        Self::Name(Cow::Owned(value))
    }
}

impl From<u64> for ElementId {
    fn from(value: u64) -> Self {
        Self::Integer(value)
    }
}

impl From<usize> for ElementId {
    fn from(value: usize) -> Self {
        Self::Integer(value as u64)
    }
}

impl From<(&'static str, usize)> for ElementId {
    fn from((name, idx): (&'static str, usize)) -> Self {
        Self::NamedInteger(Cow::Borrowed(name), idx as u64)
    }
}

impl fmt::Display for ElementId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.stable_key())
    }
}

/// Opaque layout handle returned by [`Element::request_layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayoutId(pub(crate) NodeId);

/// Per-frame `taffy 0.5` layout tree owned by [`Window`].
pub struct TaffyLayoutTree {
    tree: taffy::TaffyTree<()>,
    slots: Vec<(NodeId, Vec<NodeId>)>,
    incremental: bool,
    rebuild: bool,
    cursor: usize,
    reused: usize,
}

impl Default for TaffyLayoutTree {
    fn default() -> Self {
        Self::new()
    }
}

impl TaffyLayoutTree {
    pub fn new() -> Self {
        Self {
            tree: taffy::TaffyTree::new(),
            slots: Vec::new(),
            incremental: false,
            rebuild: false,
            cursor: 0,
            reused: 0,
        }
    }

    pub fn clear(&mut self) {
        self.tree.clear();
        self.slots.clear();
        self.cursor = 0;
        self.reused = 0;
        self.rebuild = false;
    }

    pub(crate) fn set_incremental(&mut self, enabled: bool) {
        if self.incremental != enabled {
            self.clear();
            self.incremental = enabled;
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        if !self.incremental || self.rebuild || self.cursor != self.slots.len() {
            self.clear();
        }
        self.cursor = 0;
        self.reused = 0;
    }

    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.cursor, self.reused)
    }

    pub fn request_layout(&mut self, style: taffy::Style, children: &[LayoutId]) -> LayoutId {
        let child_ids = children.iter().map(|c| c.0);
        let slot = self.cursor;
        self.cursor += 1;
        // Layout requests are post-order. A changed edge retires the suffix.
        // Keep the prefix alive for this frame and compact on the next one.
        if let Some((id, previous)) = self.slots.get(slot) {
            if previous.iter().copied().eq(child_ids.clone()) {
                if self.tree.style(*id).is_ok_and(|s| s == &style) {
                    self.reused += 1;
                } else {
                    self.tree.set_style(*id, style).expect("live Taffy slot");
                }
                return LayoutId(*id);
            }
            self.slots.truncate(slot);
            self.rebuild = true;
        }
        let child_ids: Vec<NodeId> = child_ids.collect();
        let node = if child_ids.is_empty() {
            self.tree
                .new_leaf(style)
                .expect("taffy new_leaf allocation failed")
        } else {
            self.tree
                .new_with_children(style, &child_ids)
                .expect("taffy new_with_children allocation failed")
        };
        if self.incremental {
            self.slots.push((node, child_ids));
        }
        LayoutId(node)
    }

    pub fn compute_layout(&mut self, root: LayoutId, width: f32, height: f32) -> UiResult<()> {
        if self.incremental && self.tree.parent(root.0).is_some() {
            self.tree
                .mark_dirty(root.0)
                .map_err(|e| UiError::Layout(format!("{e:?}")))?;
            self.rebuild = true;
        }
        self.tree
            .compute_layout(
                root.0,
                TaffySize {
                    width: AvailableSpace::Definite(width.max(0.0)),
                    height: AvailableSpace::Definite(height.max(0.0)),
                },
            )
            .map_err(|e| UiError::Layout(format!("{e:?}")))
    }

    /// Resolve absolute screen-space bounds of `layout_id` given its parent's absolute origin.
    pub fn layout_bounds(&self, layout_id: LayoutId, parent_origin: Point2D) -> Rect {
        match self.tree.layout(layout_id.0) {
            Ok(layout) => Rect::xywh(
                parent_origin.x + layout.location.x,
                parent_origin.y + layout.location.y,
                layout.size.width,
                layout.size.height,
            ),
            Err(_) => Rect::ZERO,
        }
    }
}

/// Core 3-phase UI element lifecycle (`request_layout -> prepaint -> paint`).
pub trait Element: 'static {
    type RequestLayoutState: 'static;
    type PrepaintState: 'static;

    fn id(&self) -> Option<ElementId>;

    /// Phase 1: Register Taffy layout nodes for this element and its children.
    fn request_layout(
        &mut self,
        id: Option<&ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState);

    /// Phase 2: With final resolved `bounds`, register hitboxes, focus nodes,
    /// event/action handlers, deferred portals, and accessibility semantics.
    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState;

    /// Phase 3: Emit GPU draw commands through `jian_widgets::Painter`.
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    );
}

/// Stateful view trait implemented by entities stored in [`App`].
pub trait Render: Sized + 'static {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement;
}

/// Stateless, move-once component trait (zero entity allocation).
pub trait RenderOnce: Sized + 'static {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;
}

/// Conversion into a concrete or type-erased [`Element`].
pub trait IntoElement: Sized {
    type Element: Element;

    fn into_element(self) -> Self::Element;

    fn into_any_element(self) -> AnyElement {
        AnyElement::new(self.into_element())
    }
}

trait ElementObject {
    fn id(&self) -> Option<ElementId>;
    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId;
    fn prepaint(&mut self, bounds: Rect, window: &mut Window, cx: &mut App);
    fn paint(&mut self, bounds: Rect, window: &mut Window, cx: &mut App, painter: &mut dyn Painter);
}

struct DrawableElement<E: Element> {
    element: E,
    id: Option<ElementId>,
    request_layout_state: Option<E::RequestLayoutState>,
    prepaint_state: Option<E::PrepaintState>,
}

impl<E: Element> ElementObject for DrawableElement<E> {
    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        let (layout_id, state) = self.element.request_layout(self.id.as_ref(), window, cx);
        self.request_layout_state = Some(state);
        layout_id
    }

    fn prepaint(&mut self, bounds: Rect, window: &mut Window, cx: &mut App) {
        if let Some(id) = &self.id {
            window.record_element_bounds(id.clone(), bounds);
            window.element_path.push(id.clone());
        }
        let req = self
            .request_layout_state
            .as_mut()
            .expect("prepaint called before request_layout");
        let prepaint = self
            .element
            .prepaint(self.id.as_ref(), bounds, req, window, cx);
        if self.id.is_some() {
            window.element_path.pop();
        }
        self.prepaint_state = Some(prepaint);
    }

    fn paint(
        &mut self,
        bounds: Rect,
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let req = self
            .request_layout_state
            .as_mut()
            .expect("paint called before request_layout");
        let prepaint = self
            .prepaint_state
            .as_mut()
            .expect("paint called before prepaint");
        self.element
            .paint(self.id.as_ref(), bounds, req, prepaint, window, cx, painter);
    }
}

/// Type-erased [`Element`] supporting the complete 3-phase pipeline.
pub struct AnyElement {
    inner: Box<dyn ElementObject>,
}

impl AnyElement {
    pub fn new<E: Element>(element: E) -> Self {
        let id = element.id();
        Self {
            inner: Box::new(DrawableElement {
                element,
                id,
                request_layout_state: None,
                prepaint_state: None,
            }),
        }
    }

    pub fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    pub fn request_layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        self.inner.request_layout(window, cx)
    }

    pub fn prepaint(&mut self, bounds: Rect, window: &mut Window, cx: &mut App) {
        self.inner.prepaint(bounds, window, cx);
    }

    pub fn paint(
        &mut self,
        bounds: Rect,
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        self.inner.paint(bounds, window, cx, painter);
    }
}

impl Element for AnyElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(bounds, window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        self.inner.paint(bounds, window, cx, painter);
    }
}

impl IntoElement for AnyElement {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }

    fn into_any_element(self) -> AnyElement {
        self
    }
}

/// Zero-size placeholder element (used for `Option::None`).
pub struct Empty;

impl Element for Empty {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            display: taffy::Display::None,
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        _bounds: Rect,
        _request_layout: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        _bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
        _painter: &mut dyn Painter,
    ) {
    }
}

impl IntoElement for Empty {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<E: IntoElement> IntoElement for Option<E> {
    type Element = AnyElement;

    fn into_element(self) -> AnyElement {
        match self {
            Some(el) => el.into_any_element(),
            None => Empty.into_any_element(),
        }
    }
}

/// Adapter element that renders an [`AnyView`] inline as a child element.
pub struct ViewElement {
    view: AnyView,
}

impl Element for ViewElement {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<AnyElement>) {
        let mut child = self.view.render(window, cx);
        let layout_id = child.request_layout(window, cx);
        (layout_id, Some(child))
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = request_layout.as_mut() {
            child.prepaint(bounds, window, cx);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Option<AnyElement>,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        if let Some(child) = request_layout.as_mut() {
            child.paint(bounds, window, cx, painter);
        }
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement;

    fn into_element(self) -> ViewElement {
        ViewElement { view: self }
    }
}

impl<V: Render + 'static> IntoElement for Entity<V> {
    type Element = ViewElement;

    fn into_element(self) -> ViewElement {
        ViewElement {
            view: AnyView::new(self),
        }
    }
}

/// Adapter element for [`RenderOnce`] stateless components.
pub struct Component<C: RenderOnce> {
    component: Option<C>,
}

impl<C: RenderOnce> Component<C> {
    pub fn new(component: C) -> Self {
        Self {
            component: Some(component),
        }
    }
}

impl<C: RenderOnce> Element for Component<C> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<AnyElement>) {
        let mut child = self
            .component
            .take()
            .expect("RenderOnce component rendered twice")
            .render(window, cx)
            .into_any_element();
        let layout_id = child.request_layout(window, cx);
        (layout_id, Some(child))
    }

    fn prepaint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = request_layout.as_mut() {
            child.prepaint(bounds, window, cx);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        request_layout: &mut Option<AnyElement>,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        if let Some(child) = request_layout.as_mut() {
            child.paint(bounds, window, cx, painter);
        }
    }
}
