//! Components 24 & 25: [`CanvasSurface`] and [`TimelineView`].

use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{A11yNodeSpec, HitboxBehavior, LayoutId, Painter};

use crate::theme::{Density, Theme};

/// Camera transform & touch handle sizing state for [`CanvasSurface`] (Component 24).
#[derive(Debug, Clone)]
pub struct CanvasSurfaceState {
    pub pan: Point2D,
    pub zoom: f32,
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub density: Density,
    drag_anchor: Option<(Point2D, Point2D)>,
}

impl Default for CanvasSurfaceState {
    fn default() -> Self {
        Self::new(Density::Default)
    }
}

impl CanvasSurfaceState {
    pub fn new(density: Density) -> Self {
        Self {
            pan: Point2D::ZERO,
            zoom: 1.0,
            min_zoom: 0.05,
            max_zoom: 64.0,
            density,
            drag_anchor: None,
        }
    }

    /// Selection/transform handle hit radius (`22px` on `Density::Touch`, `8px` on desktop).
    pub fn handle_hit_radius(&self) -> f32 {
        self.density.canvas_handle_radius()
    }

    pub fn screen_to_world(&self, local_screen: Point2D) -> Point2D {
        Point2D::new(
            (local_screen.x - self.pan.x) / self.zoom,
            (local_screen.y - self.pan.y) / self.zoom,
        )
    }

    pub fn world_to_screen(&self, world: Point2D) -> Point2D {
        Point2D::new(
            world.x * self.zoom + self.pan.x,
            world.y * self.zoom + self.pan.y,
        )
    }

    pub fn pan_by(&mut self, delta: Point2D) {
        self.pan += delta;
    }

    /// Zoom around a local screen anchor point so the world point under the cursor stays fixed.
    pub fn zoom_around(&mut self, factor: f32, local_anchor: Point2D) {
        let world_before = self.screen_to_world(local_anchor);
        self.zoom = (self.zoom * factor).clamp(self.min_zoom, self.max_zoom);
        let screen_after = self.world_to_screen(world_before);
        self.pan += local_anchor - screen_after;
    }

    pub fn begin_pan(&mut self, pos: Point2D) {
        self.drag_anchor = Some((pos, self.pan));
    }

    pub fn update_pan(&mut self, pos: Point2D) -> bool {
        let Some((origin, start_pan)) = self.drag_anchor else {
            return false;
        };
        self.pan = start_pan + (pos - origin);
        true
    }

    pub fn end_pan(&mut self) {
        self.drag_anchor = None;
    }
}

type CanvasPaintFn = Rc<dyn Fn(&mut dyn Painter, Rect, &CanvasSurfaceState)>;

/// Component 24: Host vector/design canvas surface with custom GPU paint callback,
/// pan/zoom transforms, and `22px` touch handle radius hook.
pub struct CanvasSurface {
    id: ElementId,
    state: Entity<CanvasSurfaceState>,
    paint_cb: CanvasPaintFn,
    theme: Theme,
}

impl CanvasSurface {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<CanvasSurfaceState>,
        paint_cb: impl Fn(&mut dyn Painter, Rect, &CanvasSurfaceState) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            paint_cb: Rc::new(paint_cb),
            theme: Theme::default(),
        }
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl Element for CanvasSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Percent(1.0),
            },
            flex_grow: 1.0,
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        let hb = window.insert_hitbox(
            bounds,
            HitboxBehavior::Normal,
            Some(CursorStyle::Grab),
            id.cloned(),
        );
        let origin = bounds.origin;
        let st_wheel = self.state.clone();
        window.on_hitbox_scroll(
            &hb,
            Rc::new(move |ev, _, app| {
                let local = ev.position - origin;
                st_wheel.update(app, |s, scx| {
                    if ev.modifiers.contains(Modifiers::CONTROL)
                        || ev.modifiers.contains(Modifiers::META)
                    {
                        let factor = if ev.delta_y >= 0.0 { 1.1 } else { 1.0 / 1.1 };
                        s.zoom_around(factor, local);
                    } else {
                        s.pan_by(Point2D::new(ev.delta_x, ev.delta_y));
                    }
                    scx.notify();
                });
                true
            }),
        );

        let st_down = self.state.clone();
        window.on_hitbox_mouse_down(
            &hb,
            Rc::new(move |ev, _, app| {
                st_down.update(app, |s, _| s.begin_pan(ev.position));
                true
            }),
        );
        let st_move = self.state.clone();
        window.on_hitbox_mouse_move(
            &hb,
            Rc::new(move |ev, _, app| {
                st_move.update(app, |s, scx| {
                    if s.update_pan(ev.position) {
                        scx.notify();
                        true
                    } else {
                        false
                    }
                })
            }),
        );
        let st_up = self.state.clone();
        window.on_hitbox_mouse_up(
            &hb,
            Rc::new(move |_, _, app| {
                st_up.update(app, |s, _| s.end_pan());
                true
            }),
        );

        window.register_a11y_node(A11yNodeSpec {
            stable_key: self.id.stable_key(),
            role: Role::Canvas,
            label: Some("Design Canvas Surface".to_string()),
            value: None,
            bounds,
            focusable: true,
            disabled: false,
            focus_id: None,
        });
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let snap = self.state.read(cx).clone();
        painter.save();
        painter.clip_rect(bounds);
        painter.fill_rect(bounds, self.theme.background);
        (self.paint_cb)(painter, bounds, &snap);
        painter.restore();
    }
}

impl IntoElement for CanvasSurface {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// One keyframe marker along a [`TimelineTrack`] (Component 25).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe {
    pub time_ms: f64,
    pub value: f64,
}

impl Keyframe {
    pub const fn new(time_ms: f64, value: f64) -> Self {
        Self { time_ms, value }
    }
}

/// One animation property track inside [`TimelineView`].
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineTrack {
    pub id: String,
    pub label: String,
    pub keyframes: Vec<Keyframe>,
}

impl TimelineTrack {
    pub fn new(id: impl Into<String>, label: impl Into<String>, keyframes: Vec<Keyframe>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keyframes,
        }
    }
}

/// Reactive playback, scrub, pan, and zoom state for [`TimelineView`] (Component 25).
#[derive(Debug, Clone)]
pub struct TimelineState {
    pub tracks: Vec<TimelineTrack>,
    pub playhead_ms: f64,
    pub duration_ms: f64,
    /// Horizontal scale in logical pixels per second.
    pub px_per_sec: f64,
    /// Leftmost visible timestamp in milliseconds.
    pub pan_ms: f64,
    scrubbing: bool,
}

impl TimelineState {
    pub fn new(duration_ms: f64, tracks: Vec<TimelineTrack>) -> Self {
        Self {
            tracks,
            playhead_ms: 0.0,
            duration_ms: duration_ms.max(1.0),
            px_per_sec: 120.0,
            pan_ms: 0.0,
            scrubbing: false,
        }
    }

    pub fn ms_to_x(&self, time_ms: f64) -> f32 {
        (((time_ms - self.pan_ms) / 1000.0) * self.px_per_sec) as f32
    }

    pub fn x_to_ms(&self, local_x: f32) -> f64 {
        let raw = self.pan_ms + (f64::from(local_x) / self.px_per_sec) * 1000.0;
        raw.clamp(0.0, self.duration_ms)
    }

    pub fn set_playhead_ms(&mut self, ms: f64) {
        self.playhead_ms = ms.clamp(0.0, self.duration_ms);
    }

    pub fn scrub_to_x(&mut self, local_x: f32) {
        self.playhead_ms = self.x_to_ms(local_x);
    }

    pub fn zoom_by(&mut self, factor: f64) {
        self.px_per_sec = (self.px_per_sec * factor).clamp(20.0, 2000.0);
    }

    pub fn pan_by_ms(&mut self, delta_ms: f64) {
        self.pan_ms = (self.pan_ms + delta_ms).clamp(0.0, self.duration_ms);
    }
}

/// Component 25: Keyframe animation timeline with ruler, tracks, playhead scrub, zoom & pan.
pub struct TimelineView {
    id: ElementId,
    state: Entity<TimelineState>,
    height: f32,
    theme: Theme,
}

impl TimelineView {
    pub fn new(id: impl Into<ElementId>, state: Entity<TimelineState>) -> Self {
        Self {
            id: id.into(),
            state,
            height: 160.0,
            theme: Theme::default(),
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height.max(80.0);
        self
    }

    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }
}

impl Element for TimelineView {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn request_layout(
        &mut self,
        _id: Option<&ElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Length(self.height),
            },
            ..Default::default()
        };
        (window.request_layout(style, &[]), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        let label_col_w = 110.0f32;
        let track_origin_x = bounds.origin.x + label_col_w;
        let hb = window.insert_hitbox(
            bounds,
            HitboxBehavior::Normal,
            Some(CursorStyle::EwResize),
            id.cloned(),
        );

        let st_down = self.state.clone();
        window.on_hitbox_mouse_down(
            &hb,
            Rc::new(move |ev, _, app| {
                let local_x = (ev.position.x - track_origin_x).max(0.0);
                st_down.update(app, |s, scx| {
                    s.scrubbing = true;
                    s.scrub_to_x(local_x);
                    scx.notify();
                });
                true
            }),
        );

        let st_move = self.state.clone();
        window.on_hitbox_mouse_move(
            &hb,
            Rc::new(move |ev, _, app| {
                let local_x = (ev.position.x - track_origin_x).max(0.0);
                st_move.update(app, |s, scx| {
                    if s.scrubbing {
                        s.scrub_to_x(local_x);
                        scx.notify();
                        true
                    } else {
                        false
                    }
                })
            }),
        );

        let st_up = self.state.clone();
        window.on_hitbox_mouse_up(
            &hb,
            Rc::new(move |_, _, app| {
                st_up.update(app, |s, _| s.scrubbing = false);
                true
            }),
        );

        let st_wheel = self.state.clone();
        window.on_hitbox_scroll(
            &hb,
            Rc::new(move |ev, _, app| {
                st_wheel.update(app, |s, scx| {
                    if ev.modifiers.contains(Modifiers::CONTROL)
                        || ev.modifiers.contains(Modifiers::META)
                    {
                        s.zoom_by(if ev.delta_y >= 0.0 { 1.15 } else { 1.0 / 1.15 });
                    } else {
                        s.pan_by_ms(f64::from(-ev.delta_x) * 8.0);
                    }
                    scx.notify();
                });
                true
            }),
        );

        window.register_a11y_node(A11yNodeSpec {
            stable_key: self.id.stable_key(),
            role: Role::Slider,
            label: Some("Animation Timeline".to_string()),
            value: None,
            bounds,
            focusable: true,
            disabled: false,
            focus_id: None,
        });
    }

    fn paint(
        &mut self,
        _id: Option<&ElementId>,
        bounds: Rect,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        cx: &mut App,
        painter: &mut dyn Painter,
    ) {
        let snap = self.state.read(cx).clone();
        let label_col_w = 110.0f32;
        let ruler_h = 24.0f32;
        let track_h = 28.0f32;

        painter.save();
        painter.clip_rect(bounds);
        painter.fill_round_rect(bounds, self.theme.radius_md, self.theme.surface);
        painter.stroke_round_rect(bounds, self.theme.radius_md, self.theme.border, 1.0);

        // Ruler bar
        let ruler = Rect::xywh(bounds.origin.x, bounds.origin.y, bounds.size.x, ruler_h);
        painter.fill_rect(ruler, self.theme.surface_elevated);

        // Tracks and keyframe markers
        for (idx, track) in snap.tracks.iter().enumerate() {
            let y = bounds.origin.y + ruler_h + idx as f32 * track_h;
            if y > bounds.origin.y + bounds.size.y {
                break;
            }
            if idx % 2 == 1 {
                painter.fill_rect(
                    Rect::xywh(bounds.origin.x, y, bounds.size.x, track_h),
                    self.theme.surface_elevated,
                );
            }
            let track_x0 = bounds.origin.x + label_col_w;
            for kf in &track.keyframes {
                let kx = track_x0 + snap.ms_to_x(kf.time_ms);
                if kx >= track_x0 && kx <= bounds.origin.x + bounds.size.x {
                    painter.fill_round_rect(
                        Rect::xywh(kx - 4.0, y + track_h * 0.5 - 4.0, 8.0, 8.0),
                        2.0,
                        self.theme.accent,
                    );
                }
            }
        }

        // Playhead vertical line
        let px = bounds.origin.x + label_col_w + snap.ms_to_x(snap.playhead_ms);
        if px >= bounds.origin.x + label_col_w && px <= bounds.origin.x + bounds.size.x {
            painter.stroke_line(
                Point2D::new(px, bounds.origin.y),
                Point2D::new(px, bounds.origin.y + bounds.size.y),
                self.theme.destructive,
                2.0,
            );
        }

        painter.restore();
    }
}

impl IntoElement for TimelineView {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}
