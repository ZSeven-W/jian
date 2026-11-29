//! Integration tests for Components 9–25 (`Popover`, `DropdownMenu`, `ContextMenu`,
//! `Dialog`, `Sheet`, `Tooltip`, `ToastStack`, `Tabs`, `Accordion`, `SplitPane`,
//! `DockArea`, `VirtualList` 100k+, `VirtualTree`, `ScrollArea`, `Markdown`,
//! `CanvasSurface`, `TimelineView`) + headless `wgpu` pixel readback.

use jian_a11y::{A11yCollector, ElementBounds, LivePoliteness};
use jian_kit::prelude::*;
use jian_kit::{parse_markdown, InlineSpan, MarkdownBlock};
use jian_ui::prelude::*;
use jian_ui::TestAppContext;

#[test]
fn overlays_portals_dialog_focus_trap_menu_and_toast_live_announcer() {
    struct OverlayView {
        popover_open: bool,
        dialog_open: bool,
        sheet_open: bool,
        menu: Entity<MenuState>,
        toasts: Entity<ToastStackState>,
        dialog_focus: FocusHandle,
        theme: Theme,
    }

    impl Render for OverlayView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak_pop = cx.weak_entity();
            let weak_dlg = cx.weak_entity();
            let weak_sheet = cx.weak_entity();

            div()
                .size_full()
                .bg(self.theme.background)
                .child(
                    Popover::new(
                        "demo-popover",
                        self.popover_open,
                        Rect::xywh(20.0, 20.0, 180.0, 90.0),
                        text("Popover Body"),
                    )
                    .theme(self.theme)
                    .on_dismiss(move |_, app| {
                        let _ = weak_pop.update(app, |v, vcx| {
                            v.popover_open = false;
                            vcx.notify();
                        });
                    }),
                )
                .child(DropdownMenu::new("demo-menu", self.menu.clone()).theme(self.theme))
                .child(
                    Dialog::new("demo-dialog", self.dialog_open, "Confirm Export")
                        .theme(self.theme)
                        .focus_handle(&self.dialog_focus)
                        .body(text("Export 10 frames as PNG?"))
                        .on_dismiss(move |_, app| {
                            let _ = weak_dlg.update(app, |v, vcx| {
                                v.dialog_open = false;
                                vcx.notify();
                            });
                        }),
                )
                .child(
                    Sheet::new("demo-sheet", self.sheet_open, "Inspector Drawer")
                        .side(SheetSide::Bottom)
                        .theme(self.theme)
                        .content(text("Mobile bottom sheet"))
                        .on_dismiss(move |_, app| {
                            let _ = weak_sheet.update(app, |v, vcx| {
                                v.sheet_open = false;
                                vcx.notify();
                            });
                        }),
                )
                .child(Tooltip::new(
                    "demo-tip",
                    true,
                    "Save (Cmd+S)",
                    Point2D::new(40.0, 10.0),
                ))
                .child(ToastStack::new(self.toasts.clone()).theme(self.theme))
        }
    }

    let mut cx = TestAppContext::new(640.0, 480.0);
    let menu = cx.new_entity(|_| {
        let mut m = MenuState::new(vec![
            MenuItem::action("copy", "Copy").with_shortcut("Cmd+C"),
            MenuItem::Separator,
            MenuItem::action("disabled", "Disabled").with_disabled(true),
            MenuItem::action("paste", "Paste").with_checked(true),
        ]);
        m.open_at(Point2D::new(30.0, 30.0));
        m
    });
    let toasts = cx.new_entity(|_| {
        let mut t = ToastStackState::new();
        t.push("Exported cleanly", ToastKind::Success);
        t.push("Disk full", ToastKind::Error);
        t
    });

    let view = cx.new_entity(|ctx| OverlayView {
        popover_open: true,
        dialog_open: true,
        sheet_open: true,
        menu: menu.clone(),
        toasts: toasts.clone(),
        dialog_focus: ctx.focus_handle(),
        theme: Theme::dark(Density::Default),
    });

    let snap = cx.render_view(&view).expect("render overlays");
    assert!(snap.deferred_portal_count >= 5);

    // ToastStack drained polite & assertive live announcements into Window::live_announcer().
    let announcements = cx.window.live_announcer_mut().drain();
    assert_eq!(announcements.len(), 2);
    assert_eq!(announcements[0].politeness, LivePoliteness::Polite);
    assert_eq!(announcements[1].politeness, LivePoliteness::Assertive);

    // Menu keyboard navigation skips Separator & disabled item -> activates "paste".
    let menu_focus = cx.read_entity(&menu, |m| m.focus_handle().clone());
    cx.window.focus(&menu_focus);
    cx.key_down("ArrowDown", Modifiers::empty());
    cx.key_down("Enter", Modifiers::empty());
    assert_eq!(
        cx.read_entity(&menu, |m| m.last_activated.clone()),
        Some("paste".to_string())
    );

    // Escape closes focused Dialog.
    let dlg_focus = cx.read_entity(&view, |v| v.dialog_focus.clone());
    cx.window.focus(&dlg_focus);
    cx.key_down("Escape", Modifiers::empty());
    assert!(!cx.read_entity(&view, |v| v.dialog_open));

    // Dialog::register_modal_a11y scopes A11yCollector focusable order inside the modal!
    let mut collector = A11yCollector::new();
    collector.begin_frame(
        ElementBounds::new(0.0, 0.0, 640.0, 480.0),
        Some("Test Window"),
    );
    Dialog::register_modal_a11y(
        &mut collector,
        "confirm-modal",
        "Confirm Export",
        Rect::xywh(100.0, 100.0, 400.0, 220.0),
        &[
            ("Cancel", Rect::xywh(240.0, 260.0, 80.0, 32.0)),
            ("Export", Rect::xywh(330.0, 260.0, 80.0, 32.0)),
        ],
    );
    assert!(collector.active_modal().is_some());
    assert_eq!(collector.focusable_order().len(), 3);
}

#[test]
fn navigation_virtualized_100k_markdown_canvas_and_timeline() {
    // 1. Tabs, Accordion, SplitPane, DockArea
    let mut tabs = TabsState::new(vec![
        TabItem::new("layers", "Layers"),
        TabItem::new("assets", "Assets"),
        TabItem::new("design", "Design"),
    ]);
    tabs.select_next();
    assert_eq!(tabs.active_id(), Some("assets"));
    tabs.select_prev();
    assert_eq!(tabs.active_id(), Some("layers"));

    let mut acc = AccordionState::new(
        vec![
            AccordionSection::new("fill", "Fill", "Solid #3880F6"),
            AccordionSection::new("stroke", "Stroke", "1px Inside"),
        ],
        false,
    );
    acc.toggle("fill");
    assert!(acc.is_expanded("fill"));
    acc.toggle("stroke");
    assert!(!acc.is_expanded("fill"));
    assert!(acc.is_expanded("stroke"));

    let mut split =
        SplitPaneState::new(SplitAxis::Horizontal, 240.0, 160.0, 200.0).with_max_first(400.0);
    split.drag_by(500.0, 800.0);
    assert_eq!(split.first_extent, 400.0);
    split.drag_by(-900.0, 800.0);
    assert_eq!(split.first_extent, 160.0);

    let mut dock = DockAreaState::new(vec![
        DockGroup::new(
            "left",
            vec![DockPanel::new("layers", "Layers", "Layer Tree")],
        ),
        DockGroup::new(
            "right",
            vec![DockPanel::new("props", "Inspector", "Properties")],
        ),
    ]);
    dock.move_panel("layers", "right", 1)
        .expect("move panel across groups");
    assert_eq!(dock.groups()[0].panels.len(), 0);
    assert_eq!(dock.groups()[1].panels.len(), 2);
    assert_eq!(dock.groups()[1].active_panel().unwrap().id, "layers");

    // 2. VirtualList & VirtualTree O(visible) scaling to 100,000+ rows!
    let mut vlist = VirtualListState::new(120_000, 28.0);
    let r0 = vlist.visible_range(280.0);
    assert!(
        r0.len() <= 14,
        "expected O(visible) slice, got {}",
        r0.len()
    );
    vlist.scroll_to_index(50_000, 280.0);
    let r_mid = vlist.visible_range(280.0);
    assert!(r_mid.start >= 49_998 && r_mid.len() <= 16);

    let big_roots: Vec<TreeNode> = (0..10_000)
        .map(|i| {
            TreeNode::branch(
                format!("n-{i}"),
                format!("Layer {i}"),
                vec![TreeNode::leaf(format!("c-{i}"), "Child")],
            )
        })
        .collect();
    let mut vtree = VirtualTreeState::new(big_roots, 24.0);
    vtree.expand("n-0");
    let (slice, total_visible) = vtree.visible_slice(240.0);
    assert_eq!(total_visible, 10_001);
    assert!(slice.len() <= 14);
    assert_eq!(slice[1].depth, 1);

    // 3. ScrollArea clamping + vertical thumb
    let mut scroll = ScrollAreaState::new(Point2D::new(400.0, 1200.0), Point2D::new(400.0, 300.0));
    scroll.scroll_by(0.0, 5000.0);
    assert_eq!(scroll.scroll_y, 900.0);
    assert!(scroll.vertical_thumb().is_some());

    // 4. Markdown parser (headings, lists, code block, bold & inline code)
    let md =
        "# Title\n\nHello **world** with `jian-kit`!\n\n- Item one\n\n```rust\nlet x = 1;\n```\n";
    let blocks = parse_markdown(md);
    assert_eq!(blocks.len(), 4);
    assert!(matches!(
        &blocks[0],
        MarkdownBlock::Heading { level: 1, .. }
    ));
    assert_eq!(
        blocks[1],
        MarkdownBlock::Paragraph(vec![
            InlineSpan::Plain("Hello ".into()),
            InlineSpan::Bold("world".into()),
            InlineSpan::Plain(" with ".into()),
            InlineSpan::Code("jian-kit".into()),
            InlineSpan::Plain("!".into()),
        ])
    );
    assert!(matches!(&blocks[2], MarkdownBlock::ListItem { .. }));
    assert!(
        matches!(&blocks[3], MarkdownBlock::CodeBlock { language: Some(l), .. } if l == "rust")
    );

    // 5. CanvasSurface zoom/pan & 22px touch handle hook
    let mut canvas = CanvasSurfaceState::new(Density::Touch);
    assert_eq!(canvas.handle_hit_radius(), 22.0);
    canvas.zoom_around(2.0, Point2D::new(100.0, 50.0));
    assert_eq!(canvas.zoom, 2.0);
    let w = canvas.screen_to_world(Point2D::new(100.0, 50.0));
    assert!((w.x - 100.0).abs() < 1e-3 && (w.y - 50.0).abs() < 1e-3);

    // 6. TimelineView playhead scrub + zoom + pan
    let mut tl = TimelineState::new(
        5000.0,
        vec![TimelineTrack::new(
            "opacity",
            "Opacity",
            vec![Keyframe::new(0.0, 0.0), Keyframe::new(1000.0, 1.0)],
        )],
    );
    tl.scrub_to_x(120.0); // 120 px/sec -> 1000 ms
    assert!((tl.playhead_ms - 1000.0).abs() < 1e-3);
    tl.zoom_by(2.0);
    assert_eq!(tl.px_per_sec, 240.0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn headless_wgpu_renders_jian_kit_dashboard_with_canvas_and_timeline() {
    struct DashboardView {
        tabs: Entity<TabsState>,
        canvas: Entity<CanvasSurfaceState>,
        timeline: Entity<TimelineState>,
        theme: Theme,
    }

    impl Render for DashboardView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let theme = self.theme;
            v_flex()
                .size_full()
                .p(8.0)
                .gap(8.0)
                .bg(theme.background)
                .child(
                    Tabs::new("dash-tabs", self.tabs.clone())
                        .theme(theme)
                        .panel(
                            CanvasSurface::new(
                                "dash-canvas",
                                self.canvas.clone(),
                                move |p, bounds, _| {
                                    p.fill_round_rect(
                                        Rect::xywh(
                                            bounds.origin.x + 16.0,
                                            bounds.origin.y + 16.0,
                                            120.0,
                                            60.0,
                                        ),
                                        8.0,
                                        Color::rgb_u8(42, 188, 120),
                                    );
                                },
                            )
                            .theme(theme),
                        ),
                )
                .child(
                    TimelineView::new("dash-timeline", self.timeline.clone())
                        .height(90.0)
                        .theme(theme),
                )
        }
    }

    let mut cx = TestAppContext::new(360.0, 280.0);
    let tabs = cx.new_entity(|_| TabsState::new(vec![TabItem::new("canvas", "Canvas")]));
    let canvas = cx.new_entity(|_| CanvasSurfaceState::new(Density::Default));
    let timeline = cx.new_entity(|_| {
        TimelineState::new(
            2000.0,
            vec![TimelineTrack::new(
                "x",
                "X",
                vec![Keyframe::new(500.0, 10.0)],
            )],
        )
    });
    let view = cx.new_entity(move |_| DashboardView {
        tabs,
        canvas,
        timeline,
        theme: Theme::dark(Density::Default),
    });
    cx.mount_root_view(&view);

    let (snap, frame) = cx
        .render_wgpu_rgba8(Color::rgb_u8(18, 20, 26))
        .expect("headless wgpu jian-kit dashboard render succeeds");
    assert_eq!(frame.width, 360);
    assert_eq!(frame.height, 280);

    // Sample inside the green CanvasSurface vector card!
    let canvas_bounds = snap.bounds("dash-canvas").expect("dash-canvas bounds");
    let px = frame.pixel(
        (canvas_bounds.origin.x + 50.0) as u32,
        (canvas_bounds.origin.y + 40.0) as u32,
    );
    assert!(
        px[1] > 150 && px[0] < 90,
        "expected green CanvasSurface pixel, got {px:?}"
    );
}
