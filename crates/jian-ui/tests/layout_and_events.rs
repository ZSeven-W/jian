//! Integration tests for 3-phase Taffy layout snapshots, reverse-paint-order Hitbox
//! hit-testing, `defer_draw` / `deferred()` Portal priority, `FocusHandle` `Tab`/`Shift-Tab`
//! traversal, declarative `actions!` + `KeyBinding`/`KeyContext` dispatch, and `accesskit`
//! `TreeUpdate` emission.

use std::cell::RefCell;
use std::rc::Rc;

use jian_ui::accesskit::Role;
use jian_ui::prelude::*;
use jian_ui::{actions, TestAppContext};

actions!(workspace, [Save, CloseTab, GlobalSearch]);

#[test]
fn three_phase_taffy_layout_snapshots_flex_and_grid() {
    struct LayoutView;

    impl Render for LayoutView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .id("root")
                .size_full()
                .p(16.0)
                .gap(12.0)
                .child(
                    h_flex()
                        .id("toolbar")
                        .w_full()
                        .h(48.0)
                        .gap(8.0)
                        .child(div().id("left-btn").w(100.0).h(48.0))
                        .child(div().id("spacer").flex_1().h(48.0))
                        .child(div().id("right-btn").w(80.0).h(48.0)),
                )
                .child(
                    div()
                        .id("grid-area")
                        .grid_cols(2)
                        .flex_1()
                        .w_full()
                        .gap(10.0)
                        .child(div().id("cell-0").h(100.0))
                        .child(div().id("cell-1").h(100.0)),
                )
        }
    }

    let mut cx = TestAppContext::new(400.0, 300.0);
    let view = cx.new_entity(|_| LayoutView);
    let snap = cx.render_view(&view).expect("layout render succeeds");

    let root = snap.bounds("root").expect("root bounds");
    assert_eq!(root, Rect::xywh(0.0, 0.0, 400.0, 300.0));

    let toolbar = snap.bounds("toolbar").expect("toolbar bounds");
    assert_eq!(toolbar, Rect::xywh(16.0, 16.0, 368.0, 48.0));

    let left = snap.bounds("left-btn").expect("left-btn bounds");
    let spacer = snap.bounds("spacer").expect("spacer bounds");
    let right = snap.bounds("right-btn").expect("right-btn bounds");
    assert_eq!(left, Rect::xywh(16.0, 16.0, 100.0, 48.0));
    assert_eq!(spacer, Rect::xywh(124.0, 16.0, 172.0, 48.0));
    assert_eq!(right, Rect::xywh(304.0, 16.0, 80.0, 48.0));

    let cell0 = snap.bounds("cell-0").expect("cell-0 bounds");
    let cell1 = snap.bounds("cell-1").expect("cell-1 bounds");
    assert!((cell0.size.x - 179.0).abs() < 0.5);
    assert!((cell1.size.x - 179.0).abs() < 0.5);
    assert!((cell1.origin.x - (cell0.origin.x + cell0.size.x + 10.0)).abs() < 0.5);
}

#[test]
fn portal_overlay_intercepts_clicks_over_lower_siblings() {
    struct PortalView {
        clicks: Rc<RefCell<Vec<&'static str>>>,
        portal_open: bool,
    }

    impl Render for PortalView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let clicks_base = Rc::clone(&self.clicks);
            let clicks_portal = Rc::clone(&self.clicks);
            let clicks_later = Rc::clone(&self.clicks);

            div()
                .size_full()
                .relative()
                // Portal declared FIRST in the tree, yet MUST hit-test ABOVE later base siblings!
                .when(self.portal_open, |root| {
                    root.child(
                        deferred(
                            div()
                                .id("portal-menu")
                                .w(120.0)
                                .h(80.0)
                                .bg(Color::rgb_u8(36, 40, 52))
                                .block_mouse()
                                .on_click(move |_, _, _| {
                                    clicks_portal.borrow_mut().push("portal");
                                }),
                        )
                        .with_priority(50)
                        .with_bounds(Rect::xywh(20.0, 20.0, 120.0, 80.0)),
                    )
                })
                // Base sibling declared AFTER the portal at the exact same screen region.
                .child(
                    div()
                        .id("under-button")
                        .absolute()
                        .left(10.0)
                        .top(10.0)
                        .w(200.0)
                        .h(120.0)
                        .bg(Color::rgb_u8(20, 90, 180))
                        .on_click(move |_, _, _| {
                            clicks_base.borrow_mut().push("base");
                        }),
                )
                .child(
                    div()
                        .id("overlapping-later-sibling")
                        .absolute()
                        .left(10.0)
                        .top(10.0)
                        .w(200.0)
                        .h(120.0)
                        .on_click(move |_, _, _| {
                            clicks_later.borrow_mut().push("later-sibling");
                        }),
                )
        }
    }

    let clicks = Rc::new(RefCell::new(Vec::new()));
    let mut cx = TestAppContext::new(300.0, 200.0);
    let view = cx.new_entity({
        let clicks = Rc::clone(&clicks);
        move |_| PortalView {
            clicks,
            portal_open: true,
        }
    });

    let snap = cx.render_view(&view).expect("render with portal");
    assert_eq!(snap.deferred_portal_count, 1);

    // Click inside portal overlap `(50, 50)`: Portal wins over later-painted base sibling!
    assert!(cx.click(50.0, 50.0));
    assert_eq!(*clicks.borrow(), vec!["portal"]);

    // Click outside portal `(170, 50)`: later-painted base sibling wins (reverse paint order)!
    assert!(cx.click(170.0, 50.0));
    assert_eq!(*clicks.borrow(), vec!["portal", "later-sibling"]);

    // Close portal -> clicking `(50, 50)` now hits `later-sibling`.
    cx.update_entity(&view, |v, cx| {
        v.portal_open = false;
        cx.notify();
    });
    cx.render_frame().expect("re-render without portal");
    assert!(cx.click(50.0, 50.0));
    assert_eq!(
        *clicks.borrow(),
        vec!["portal", "later-sibling", "later-sibling"]
    );
}

#[test]
fn focus_traversal_actions_key_context_and_a11y_tree() {
    struct FocusActionView {
        editor_focus: FocusHandle,
        sidebar_focus: FocusHandle,
        events: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Render for FocusActionView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let ev_global = Rc::clone(&self.events);
            let ev_editor_save = Rc::clone(&self.events);
            let ev_sidebar_close = Rc::clone(&self.events);

            h_flex()
                .id("workspace-root")
                .size_full()
                .key_context("Workspace")
                .on_action::<GlobalSearch>(move |_, _, _| {
                    ev_global.borrow_mut().push("global-search");
                    true
                })
                .child(
                    div()
                        .id("sidebar")
                        .w(120.0)
                        .h_full()
                        .track_focus(&self.sidebar_focus)
                        .key_context("Sidebar")
                        .a11y_role(Role::Navigation)
                        .a11y_label("Project Sidebar")
                        .on_action::<CloseTab>(move |_, _, _| {
                            ev_sidebar_close.borrow_mut().push("sidebar-close");
                            true
                        }),
                )
                .child(
                    div()
                        .id("editor")
                        .flex_1()
                        .h_full()
                        .track_focus(&self.editor_focus)
                        .key_context("Editor")
                        .a11y_role(Role::TextInput)
                        .a11y_label("Main Editor")
                        .on_action::<Save>(move |_, _, _| {
                            ev_editor_save.borrow_mut().push("editor-save");
                            true
                        }),
                )
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let mut cx = TestAppContext::new(600.0, 400.0);
    cx.bind_keys([
        KeyBinding::new("cmd-s", Save, Some("Editor")).unwrap(),
        KeyBinding::new("cmd-w", CloseTab, Some("Sidebar")).unwrap(),
        KeyBinding::new("cmd-k", GlobalSearch, Some("Workspace")).unwrap(),
    ]);

    let view = cx.new_entity(|ctx| FocusActionView {
        editor_focus: ctx.focus_handle(),
        sidebar_focus: ctx.focus_handle(),
        events: Rc::clone(&events),
    });
    let (sidebar_h, editor_h) =
        cx.read_entity(&view, |v| (v.sidebar_focus.clone(), v.editor_focus.clone()));

    let snap = cx.render_view(&view).expect("render focus view");

    // Verify accesskit TreeUpdate contains both labeled elements.
    let labels: Vec<&str> = snap
        .a11y_tree
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label())
        .collect();
    assert!(labels.contains(&"Project Sidebar"));
    assert!(labels.contains(&"Main Editor"));

    // Tab focuses sidebar first, then editor, Shift-Tab goes back to sidebar.
    assert!(cx.key_down("Tab", Modifiers::empty()));
    assert!(cx.window.is_focused(&sidebar_h));

    // In Sidebar context, cmd-s (Editor-only) does NOT fire, while cmd-w and cmd-k DO.
    assert!(!cx.key_down("s", Modifiers::META));
    assert!(cx.key_down("w", Modifiers::META));
    assert!(cx.key_down("k", Modifiers::META));

    // Tab to Editor -> cmd-s now resolves and fires Editor Save action!
    assert!(cx.key_down("Tab", Modifiers::empty()));
    assert!(cx.window.is_focused(&editor_h));
    assert!(cx.key_down("s", Modifiers::META));

    // Shift-Tab returns focus to Sidebar.
    assert!(cx.key_down("Tab", Modifiers::SHIFT));
    assert!(cx.window.is_focused(&sidebar_h));

    assert_eq!(
        *events.borrow(),
        vec!["sidebar-close", "global-search", "editor-save"]
    );
}
