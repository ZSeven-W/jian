//! A 3D scene as an ordinary Jian layout child. Layout, decoration, clipping
//! and pointer routing remain under the same window as the surrounding UI.
use crate::{
    div, App, Div, Element, ElementId, HitboxBehavior, IntoElement, LayoutId, Painter, Rect, Style,
    Styled, Window,
};
use jian_widgets::scene3d::{Hit3d, Scene3d};
use std::{rc::Rc, sync::Arc};

type PickListener = Rc<dyn Fn(Hit3d, &mut Window, &mut App)>;

/// Build a styled viewport from a scene or a shared immutable scene snapshot.
/// Defaults to the available width and height. The wgpu host composites
/// it in paint order, so a button painted on top can receive clicks first.
///
/// ```
/// use jian_ui::{prelude::*, scene3d::*};
///
/// let mut scene = Scene3d::default();
/// scene.objects.push(Object3d::cuboid(42, Vec3::ZERO, Vec3::ONE, Color::RED));
/// let view = viewport_3d(scene).w(320.).h(240.).on_pick(|hit, _, _| {
///     println!("Picked object {} at {:?}", hit.id, hit.position);
/// });
/// ```
pub fn viewport_3d(scene: impl Into<Arc<Scene3d>>) -> Viewport3d {
    Viewport3d {
        container: div().size_full(),
        content: Content {
            scene: scene.into(),
            on_pick: None,
        },
    }
}

pub struct Viewport3d {
    container: Div,
    content: Content,
}

impl Viewport3d {
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.container = self.container.id(id);
        self
    }

    /// Use a parallel projection with this vertical extent in scene units.
    /// For a 1:1 view pass the viewport height in logical pixels. Both
    /// painting and hit testing share this camera, without mutating siblings.
    pub fn orthographic_height(mut self, height: f32) -> Self {
        Arc::make_mut(&mut self.content.scene)
            .camera
            .orthographic_height = Some(height);
        self
    }

    /// Runs for the nearest visible triangle on a click. Empty space is ignored.
    pub fn on_pick(mut self, listener: impl Fn(Hit3d, &mut Window, &mut App) + 'static) -> Self {
        self.content.on_pick = Some(Rc::new(listener));
        self
    }
}

impl Styled for Viewport3d {
    fn style(&mut self) -> &mut Style {
        self.container.style()
    }
}

impl IntoElement for Viewport3d {
    type Element = Div;
    fn into_element(self) -> Div {
        self.container.child(self.content)
    }
}

struct Content {
    scene: Arc<Scene3d>,
    on_pick: Option<PickListener>,
}

impl IntoElement for Content {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Content {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&ElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.),
                height: taffy::Dimension::Percent(1.),
            },
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&ElementId>,
        bounds: Rect,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(listener) = self.on_pick.clone() {
            let scene = self.scene.clone();
            let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal, None, None);
            window.on_hitbox_click(
                &hitbox,
                Rc::new(move |ev, win, app| {
                    if let Some(hit) = scene.pick(bounds, ev.position) {
                        listener(hit, win, app);
                    }
                }),
            );
        }
    }

    fn paint(
        &mut self,
        _: Option<&ElementId>,
        bounds: Rect,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
        painter: &mut dyn Painter,
    ) {
        painter.draw_scene_3d(bounds, self.scene.clone());
    }
}

#[cfg(test)]
mod projection_tests {
    use super::*;
    use jian_widgets::scene3d::Vec3;
    #[test]
    fn orthographic_view_does_not_modify_shared_scene() {
        let original = Arc::new(Scene3d::default());
        let viewport = viewport_3d(original.clone()).orthographic_height(362.);
        let camera = viewport.content.scene.camera;
        assert_eq!(original.camera.orthographic_height, None);
        for z in [-30., 0., 1.] {
            let p = camera
                .project(Rect::xywh(0., 0., 362., 362.), Vec3::new(55., 17., z))
                .unwrap();
            assert!((p.x - 236.).abs() < 0.001 && (p.y - 164.).abs() < 0.001);
        }
    }
}
