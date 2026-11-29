//! Gallery 2.0 Tab 4 — Workspace Showcase (`jian-kit` components 18–22, 24, 25):
//! `SplitPane`, `DockArea`, `VirtualList` (100k rows), `VirtualTree`,
//! `ScrollArea`, `CanvasSurface`, and `TimelineView`.

use jian_kit::prelude::*;
use jian_ui::prelude::*;
use jian_ui::Painter;

/// Persistent state for Tab 4 (`Workspace`).
pub struct WorkspaceTabState {
    pub split: Entity<SplitPaneState>,
    pub dock: Entity<DockAreaState>,
    pub virtual_list: Entity<VirtualListState>,
    pub virtual_tree: Entity<VirtualTreeState>,
    pub scroll_area: Entity<ScrollAreaState>,
    pub canvas_surface: Entity<CanvasSurfaceState>,
    pub timeline: Entity<TimelineState>,
}

impl WorkspaceTabState {
    pub fn new(density: Density, cx: &mut App) -> Self {
        let split = cx.new_entity(|_| {
            SplitPaneState::new(SplitAxis::Horizontal, 320.0, 200.0, 320.0).with_max_first(520.0)
        });
        let dock = cx.new_entity(|_| {
            DockAreaState::new(vec![
                DockGroup::new(
                    "left-dock",
                    vec![
                        DockPanel::new("layers", "Layers", "Hierarchical artboard nodes"),
                        DockPanel::new("assets", "Assets", "Reusable components & tokens"),
                    ],
                ),
                DockGroup::new(
                    "right-dock",
                    vec![
                        DockPanel::new("inspector", "Inspector", "Layout, fill, stroke, effects"),
                        DockPanel::new("export", "Export", "PNG / WebP / SVG / krilla PDF"),
                    ],
                ),
            ])
        });
        let virtual_list = cx
            .new_entity(|_| VirtualListState::new(100_000, density.row_height()).with_overscan(2));
        let virtual_tree = cx.new_entity(|_| {
            let mut tree = VirtualTreeState::new(
                vec![TreeNode::branch(
                    "page-1",
                    "Page 1 — Dashboard",
                    vec![
                        TreeNode::branch(
                            "frame-header",
                            "Header Frame",
                            vec![
                                TreeNode::leaf("logo", "Logo Vector"),
                                TreeNode::leaf("nav-links", "Nav Links"),
                            ],
                        ),
                        TreeNode::leaf("hero-card", "Hero Card"),
                    ],
                )],
                density.row_height(),
            );
            tree.expand("page-1");
            tree.expand("frame-header");
            tree.select(Some("hero-card".to_owned()));
            tree
        });
        let scroll_area = cx.new_entity(|_| {
            ScrollAreaState::new(Point2D::new(260.0, 420.0), Point2D::new(260.0, 120.0))
        });
        let canvas_surface = cx.new_entity(|_| CanvasSurfaceState::new(density));
        let timeline = cx.new_entity(|_| {
            let mut tl = TimelineState::new(
                4_000.0,
                vec![
                    TimelineTrack::new(
                        "opacity",
                        "Hero Opacity",
                        vec![Keyframe::new(0.0, 0.0), Keyframe::new(1_200.0, 1.0)],
                    ),
                    TimelineTrack::new(
                        "offset-x",
                        "Card Slide X",
                        vec![Keyframe::new(400.0, -40.0), Keyframe::new(2_400.0, 0.0)],
                    ),
                ],
            );
            tl.set_playhead_ms(1_200.0);
            tl
        });
        Self {
            split,
            dock,
            virtual_list,
            virtual_tree,
            scroll_area,
            canvas_surface,
            timeline,
        }
    }
}

/// Render Tab 4 (`Workspace`): `SplitPane`, `DockArea`, `VirtualList`, `VirtualTree`,
/// `ScrollArea`, `CanvasSurface`, and `TimelineView`.
pub fn render_workspace_tab(state: &WorkspaceTabState, theme: Theme) -> Div {
    let left_pane = v_flex()
        .size_full()
        .p(10.0)
        .gap(10.0)
        .bg(theme.surface)
        .child(
            text("21. VirtualTree (Layer Hierarchy)")
                .size(13.0)
                .weight(700)
                .color(theme.text_primary),
        )
        .child(VirtualTree::new("kit-virtual-tree", state.virtual_tree.clone(), 132.0).theme(theme))
        .child(
            text("20. VirtualList (100,000 Rows, O(visible))")
                .size(13.0)
                .weight(700)
                .color(theme.text_primary),
        )
        .child(
            VirtualList::new(
                "kit-virtual-list",
                state.virtual_list.clone(),
                116.0,
                |idx, selected, th| {
                    h_flex()
                        .w_full()
                        .h(th.density.row_height())
                        .px(8.0)
                        .items_center()
                        .bg(if selected {
                            th.accent
                        } else if idx % 2 == 0 {
                            th.surface
                        } else {
                            th.surface_elevated
                        })
                        .child(
                            text(format!("Virtualized Layer Row #{idx:06}"))
                                .size(12.0)
                                .color(if selected {
                                    th.accent_foreground
                                } else {
                                    th.text_primary
                                }),
                        )
                        .into_any_element()
                },
            )
            .theme(theme),
        )
        .child(
            ScrollArea::new(
                "kit-scroll-area",
                state.scroll_area.clone(),
                v_flex().p(8.0).gap(4.0).child(
                    text("22. ScrollArea — clamped wheel/drag scrolling with thumb indicator.")
                        .size(12.0)
                        .color(theme.text_secondary),
                ),
            )
            .theme(theme),
        );

    let accent = theme.accent;
    let accent_fg = theme.accent_foreground;
    let right_pane = v_flex()
        .size_full()
        .p(10.0)
        .gap(10.0)
        .bg(theme.surface)
        .child(
            text("19. DockArea, 24. CanvasSurface & 25. TimelineView")
                .size(13.0)
                .weight(700)
                .color(theme.text_primary),
        )
        .child(DockArea::new("kit-dock-area", state.dock.clone()).theme(theme))
        .child(
            div().w_full().h(150.0).child(
                CanvasSurface::new(
                    "kit-canvas-surface",
                    state.canvas_surface.clone(),
                    move |painter: &mut dyn Painter, bounds: Rect, cs: &CanvasSurfaceState| {
                        let artboard = Rect::xywh(
                            bounds.origin.x + 28.0,
                            bounds.origin.y + 20.0,
                            (bounds.size.x - 56.0).max(40.0),
                            (bounds.size.y - 40.0).max(40.0),
                        );
                        painter.fill_round_rect(artboard, 8.0, accent);
                        // Draw selection corner handle scaled to `handle_hit_radius()` (22px Touch).
                        let handle_r = (cs.handle_hit_radius() * 0.35).clamp(4.0, 10.0);
                        let handle = Rect::xywh(
                            artboard.origin.x - handle_r * 0.5,
                            artboard.origin.y - handle_r * 0.5,
                            handle_r,
                            handle_r,
                        );
                        painter.fill_rect(handle, accent_fg);
                    },
                )
                .theme(theme),
            ),
        )
        .child(
            TimelineView::new("kit-timeline-view", state.timeline.clone())
                .height(112.0)
                .theme(theme),
        );

    v_flex()
        .id("stage-workspace")
        .w_full()
        .flex_1()
        .p(14.0)
        .child(
            SplitPane::new("kit-split-pane", state.split.clone(), left_pane, right_pane)
                .theme(theme),
        )
}
