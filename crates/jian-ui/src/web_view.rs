//! Embedded, host-owned browsers. A headless frame describes native placements
//! without starting a browser, fetching any URLs or executing page scripts.
use crate::{
    App, Element, ElementId, HitboxBehavior, IntoElement, LayoutId, Painter, Rect, Style, Styled,
    Window,
};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebContent {
    /// Local markup. The Harmony host blocks file, network and script access.
    Html(Arc<str>),
    /// The host must explicitly opt into network access and enforce HTTPS.
    Https(Arc<str>),
}

/// Coordinates are logical window units. Crop to `clip` without changing the
/// page's layout width. IDs must be unique among the window's live browsers.
#[derive(Clone, Debug, PartialEq)]
pub struct WebViewPlacement {
    pub id: Arc<str>,
    pub content: WebContent,
    pub bounds: Rect,
    pub clip: Rect,
}

impl Window {
    /// Reconcile host overlays after each frame. Remove absent IDs and retain
    /// controllers across position-only changes. An empty slice hides all views.
    pub fn web_views(&self) -> &[WebViewPlacement] {
        &self.web_views
    }
}

/// Reserve a keyed, styled rectangle for an OS web view. Requires a host
/// implementing [Window::web_views]. The browser is above the native canvas.
///
/// ```
/// use jian_ui::prelude::*;
/// let help = web_view("help", WebContent::Html("<h1>Help</h1>".into())).h(160.);
/// ```
pub fn web_view(id: impl Into<Arc<str>>, content: WebContent) -> WebView {
    WebView {
        id: id.into(),
        content,
        style: Style::default(),
    }
    .size_full()
}

pub struct WebView {
    id: Arc<str>,
    content: WebContent,
    style: Style,
}

impl Styled for WebView {
    fn style(&mut self) -> &mut Style {
        &mut self.style
    }
}

impl IntoElement for WebView {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for WebView {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.to_string().into())
    }

    fn request_layout(
        &mut self,
        _: Option<&ElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        (window.request_layout(self.style.to_taffy_style(), &[]), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        if self.id.is_empty() || window.web_views.iter().any(|view| view.id == self.id) {
            return;
        }
        window.push_clip_rect(window.viewport_bounds());
        let clip = window
            .insert_hitbox(bounds, HitboxBehavior::BlockMouse, None, id.cloned())
            .bounds;
        window.pop_clip_rect();
        if clip.size.x > 0. && clip.size.y > 0. {
            window.web_views.push(WebViewPlacement {
                id: self.id.clone(),
                content: self.content.clone(),
                bounds,
                clip,
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&ElementId>,
        _: Rect,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
        _: &mut dyn Painter,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{div, Context, Render, TestAppContext};

    struct Page(bool);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut root = div().size_full();
            if self.0 {
                root = root.child(
                    div().w(120.).h(100.).overflow_hidden().child(
                        web_view("help", WebContent::Html("hello".into()))
                            .w(180.)
                            .h(80.)
                            .flex_shrink_0(),
                    ),
                );
            }
            root
        }
    }

    #[test]
    fn web_view_keeps_layout_within_a_clipped_parent_and_unmounts() {
        let mut cx = TestAppContext::new(400., 250.);
        let page = cx.new_entity(|_| Page(true));
        cx.mount_root_view(&page);
        for _ in 0..2 {
            let frame = cx.render_frame().unwrap();
            let [view] = cx.window.web_views() else {
                panic!("expected one browser")
            };
            assert_eq!(frame.bounds("help"), Some(view.bounds));
            assert_eq!(view.bounds.size.x, 180.);
            assert_eq!(view.clip.size.x, 120.);
            assert_eq!(view.clip.size.y, 80.);
        }
        cx.update_entity(&page, |page, cx| {
            page.0 = false;
            cx.notify();
        });
        cx.render_frame().unwrap();
        assert!(cx.window.web_views().is_empty());
    }
}
