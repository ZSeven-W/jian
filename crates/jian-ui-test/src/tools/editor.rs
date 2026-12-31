//! A small native design editor exercising real Jian Kit controls and history.
use jian_kit::{Button, ButtonVariant, Input, InputState, Theme};
use jian_ui::accesskit::Role;
use jian_ui::prelude::*;

#[derive(Clone)]
struct Layer {
    name: String,
    offset: Point2D,
    deleted: bool,
}

pub struct Editor {
    pub theme: Theme,
    field: Entity<InputState>,
    layer: Layer,
    undo: Vec<Layer>,
    tool: &'static str,
    modal: bool,
    drag: Option<(Point2D, Point2D)>,
    tip: bool,
    tip_timer: Option<u64>,
    zoom: i32,
}

impl Editor {
    pub fn new(cx: &mut Context<Self>, theme: Theme, name: &str) -> Self {
        Self {
            theme,
            field: cx.new_entity(|_| InputState::new(name)),
            layer: Layer {
                name: name.into(),
                offset: Point2D::ZERO,
                deleted: false,
            },
            undo: Vec::new(),
            tool: "select",
            modal: false,
            drag: None,
            tip: false,
            tip_timer: None,
            zoom: 100,
        }
    }
    fn act(&mut self, op: &'static str, cx: &mut Context<Self>) {
        if self.modal && !matches!(op, "confirm" | "cancel") {
            return;
        }
        match op {
            "select" | "move" => self.tool = op,
            "rename" if !self.layer.deleted => {
                let name = cx.read_entity(&self.field).value().trim().to_owned();
                if !name.is_empty() && name != self.layer.name {
                    self.undo.push(self.layer.clone());
                    self.layer.name = name;
                }
            }
            "delete" if !self.layer.deleted => self.modal = true,
            "cancel" => self.modal = false,
            "confirm" if self.modal => {
                self.undo.push(self.layer.clone());
                self.layer.deleted = true;
                self.modal = false;
            }
            "undo" => {
                if let Some(layer) = self.undo.pop() {
                    self.layer = layer;
                    cx.update_entity(&self.field, |f, c| {
                        f.set_value(&self.layer.name);
                        c.notify();
                    });
                }
            }
            _ => {}
        }
        cx.notify();
    }
    fn button(&self, id: &'static str, label: &str, cx: &Context<Self>) -> Button {
        let entity = cx.entity();
        Button::new(id, label)
            .agent(match id {
                "move" => AgentHint::Action("tool.move", "Switch to the move tool"),
                "select" => AgentHint::Action("tool.select", "Switch to the selection tool"),
                "rename" => AgentHint::Action("layer.rename", "Apply the draft layer name"),
                "delete" => AgentHint::Action(
                    "layer.review_delete",
                    "Open the confirmation dialog without deleting",
                ),
                "cancel" => AgentHint::Action("layer.cancel_delete", "Close the deletion dialog"),
                "undo" => AgentHint::Action("layer.undo", "Undo the last layer edit"),
                _ => AgentHint::Private,
            })
            .theme(self.theme)
            .variant(if self.tool == id || id == "confirm" {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Outline
            })
            .disabled(
                (id == "undo" && self.undo.is_empty())
                    || (self.layer.deleted && matches!(id, "rename" | "delete")),
            )
            .on_click(move |w, app| {
                w.blur();
                entity.update(app, |s, c| s.act(id, c));
            })
    }
}

fn status(id: &'static str, label: &str, value: &str, t: Theme) -> Div {
    div()
        .id(id)
        .agent(AgentHint::PublicStatus(id))
        .a11y_role(Role::Status)
        .a11y_label(label)
        .a11y_value(value)
        .child(
            text(format!("{label}  {value}"))
                .measured()
                .size(t.density.font_size())
                .color(t.text_secondary),
        )
}

impl Render for Editor {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let (w, h) = win.viewport_size();
        let down = cx.entity();
        let up = cx.entity();
        let motion = cx.entity();
        let wheel = cx.entity();
        let hover = cx.entity();
        let mut canvas = div()
            .id("canvas")
            .w_full()
            .flex_1()
            .relative()
            .overflow_hidden()
            .a11y_role(Role::Region)
            .a11y_label("Artboard")
            .bg(t.surface)
            .rounded(t.radius_md)
            .on_mouse_down(move |ev, _, app| {
                down.update(app, |s, _| {
                    if s.modal || s.layer.deleted || s.tool != "move" {
                        return false;
                    }
                    s.drag = Some((ev.position, s.layer.offset));
                    s.undo.push(s.layer.clone());
                    true
                })
            })
            .on_mouse_move(move |ev, _, app| {
                motion.update(app, |s, c| {
                    if let Some((start, offset)) = s.drag {
                        s.layer.offset = offset + ev.position - start;
                        c.notify();
                        true
                    } else {
                        false
                    }
                })
            })
            .on_mouse_up(move |_, _, app| up.update(app, |s, _| s.drag.take().is_some()))
            .on_scroll_wheel(move |ev, _, app| {
                wheel.update(app, |s, c| {
                    s.zoom = (s.zoom + ev.delta_y.round() as i32).clamp(25, 300);
                    c.notify();
                    true
                })
            });
        let pos = self.layer.offset;
        if !self.layer.deleted {
            let size = 120. * self.zoom as f32 / 100.;
            canvas = canvas.child(
                div()
                    .id("shape")
                    .absolute()
                    .left(36. + pos.x)
                    .top(36. + pos.y)
                    .w(size)
                    .h(size * 0.7)
                    .rounded(t.radius_lg)
                    .bg(t.accent)
                    .items_center()
                    .justify_center()
                    .a11y_role(Role::Image)
                    .a11y_label("Layer")
                    .a11y_value(&self.layer.name)
                    .child(text(self.layer.name.clone()).color(t.accent_foreground)),
            );
        }
        let hint = div()
            .id("hint")
            .p(8.)
            .bg(t.surface_elevated)
            .rounded(t.radius_sm)
            .child(text("ⓘ").color(t.text_primary))
            .on_mouse_move(move |_, win, app| {
                let entity = hover.clone();
                hover.update(app, |s, _| {
                    if let Some(timer) = s.tip_timer.take() {
                        win.cancel_scheduled(timer);
                    }
                    s.tip_timer =
                        Some(
                            win.schedule_after(250, "editor-tooltip", move |window, app| {
                                if window.is_element_hovered(&ElementId::from("hint")) {
                                    entity.update(app, |s, c| {
                                        s.tip = true;
                                        s.tip_timer = None;
                                        c.notify();
                                    });
                                }
                            }),
                        );
                });
                true
            });
        let mut root = v_flex()
            .id("editor")
            .size_full()
            .bg(t.background)
            .p(16.)
            .gap(t.density.gap())
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .child(
                        text("Jian  /  Layers")
                            .color(t.text_primary)
                            .weight(700)
                            .size(18.),
                    )
                    .child(hint),
            )
            .child(
                h_flex()
                    .gap(6.)
                    .flex_wrap()
                    .id("tools")
                    .child(self.button("select", "Select", cx))
                    .child(self.button("move", "Move", cx))
                    .child(self.button("undo", "Undo", cx))
                    .child(self.button("delete", "Delete", cx)),
            )
            .child(
                Input::new("layer-name", self.field.clone())
                    .agent(AgentHint::Input(
                        "layer.name",
                        "Focus or insert text into the draft name",
                    ))
                    .label("Layer name")
                    .disabled(self.layer.deleted)
                    .theme(t),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(12.)
                    .child(self.button("rename", "Rename", cx))
                    .child(status("current-tool", "Tool", self.tool, t)),
            )
            .child(canvas)
            .child(
                h_flex()
                    .gap(16.)
                    .child(status(
                        "position",
                        "Position",
                        &format!("{:.0},{:.0}", pos.x, pos.y),
                        t,
                    ))
                    .child(status("zoom", "Zoom", &format!("{}%", self.zoom), t)),
            );
        if self.tip && win.is_element_hovered(&ElementId::from("hint")) {
            root = root.child(
                deferred(
                    div()
                        .id("tip")
                        .w(228.)
                        .h(36.)
                        .bg(t.surface_elevated)
                        .a11y_role(Role::Tooltip)
                        .a11y_label("Drag with Move")
                        .child(text("Drag with Move").color(t.text_primary)),
                )
                .with_bounds(Rect::xywh((w - 252.).max(0.), 52., 228., 36.))
                .with_priority(3),
            );
        }
        if self.modal {
            let dialog = v_flex()
                .w(300f32.min(w))
                .p(18.)
                .gap(14.)
                .rounded(t.radius_lg)
                .bg(t.surface)
                .id("confirmation")
                .a11y_role(Role::Dialog)
                .a11y_label("Delete layer?")
                .child(text("Delete layer?").color(t.text_primary).weight(700))
                .child(
                    h_flex()
                        .gap(10.)
                        .child(self.button("cancel", "Cancel", cx))
                        .child(self.button("confirm", "Confirm", cx)),
                );
            root = root.child(
                deferred(
                    div()
                        .id("backdrop")
                        .size_full()
                        .block_mouse()
                        .bg(t.overlay_backdrop)
                        .items_center()
                        .justify_center()
                        .child(dialog),
                )
                .with_priority(10)
                .with_bounds(Rect::xywh(0., 0., w, h)),
            );
        }
        root
    }
}
