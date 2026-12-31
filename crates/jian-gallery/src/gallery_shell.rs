//! Gallery 2.0 GPUI-style root shell (`jian-ui` + all 25 `jian-kit` components
//! + live embedded `OpDslView`).
//!
//! Provides top-level navigation across the 5 showcase tabs (`Controls`,
//! `Forms`, `Overlays`, `Workspace`, `OpDsl`), interactive `jian_kit::ThemeMode`
//! switching (`Dark`, `Light`, `HighContrastDark`, `HighContrastLight` WCAG AAA
//! `>= 7:1` + `2px` focus rings), `jian_kit::Density` switching (`Compact`,
//! `Default`, `Touch` `>= 44px` hit targets + `22px` canvas handles), and a live
//! `.op` runtime running side-by-side with Rust `jian-kit` controls.

use jian_a11y::accesskit::Role;
use jian_kit::prelude::*;
use jian_ui::prelude::*;
use jian_ui::UiResult;

use crate::op_demo::{build_gallery_op_view, GALLERY_OP_DEMO_V1, GALLERY_OP_DEMO_V2};
use crate::tab_controls::{controls_layout, ControlsTabState};
use crate::tab_forms::{forms_layout, FormsTabState};
use crate::tab_glass::{render_glass_tab, GlassTabState};
use crate::tab_overlays::{render_overlays_tab, OverlayActions, OverlaysTabState};
use crate::tab_workspace::{render_workspace_tab, WorkspaceTabState};

/// Top-level showcase tabs in Gallery 2.0.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum GalleryTab {
    #[default]
    Controls,
    Forms,
    Overlays,
    Workspace,
    OpDsl,
    LiquidGlass,
}

impl GalleryTab {
    pub const ALL: [Self; 6] = [
        Self::Controls,
        Self::Forms,
        Self::Overlays,
        Self::Workspace,
        Self::OpDsl,
        Self::LiquidGlass,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Controls => "tab-controls",
            Self::Forms => "tab-forms",
            Self::Overlays => "tab-overlays",
            Self::Workspace => "tab-workspace",
            Self::OpDsl => "tab-op-dsl",
            Self::LiquidGlass => "tab-liquid-glass",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Controls => "Controls",
            Self::Forms => "Forms & Design",
            Self::Overlays => "Overlays & Portals",
            Self::Workspace => "Workspace",
            Self::OpDsl => "Live .op DSL",
            Self::LiquidGlass => "Liquid Glass",
        }
    }
}

/// Visual theme modes selectable in Gallery 2.0's header switcher.
pub const GALLERY_THEME_MODES: [(ThemeMode, &str, &str); 4] = [
    (ThemeMode::Dark, "theme-dark", "Dark"),
    (ThemeMode::Light, "theme-light", "Light"),
    (ThemeMode::HighContrastDark, "theme-hc-dark", "HC Dark"),
    (ThemeMode::HighContrastLight, "theme-hc-light", "HC Light"),
];

/// Density presets selectable in Gallery 2.0's header switcher.
pub const GALLERY_DENSITIES: [(Density, &str, &str); 3] = [
    (Density::Compact, "density-compact", "Compact"),
    (Density::Default, "density-default", "Default"),
    (Density::Touch, "density-touch", "Touch (44px)"),
];

/// Root GPUI-style Gallery 2.0 application view hosting all 25 `jian-kit`
/// components and a live embedded [`OpDslView`].
pub struct Gallery2App {
    pub active_tab: GalleryTab,
    pub body_scroll: f32,
    pub theme_mode: ThemeMode,
    pub density: Density,
    pub controls: ControlsTabState,
    pub forms: FormsTabState,
    pub overlays: OverlaysTabState,
    pub workspace: WorkspaceTabState,
    pub glass: GlassTabState,
    pub op_view: Entity<OpDslView>,
    pub op_is_v2: bool,
    pub op_notify_count: usize,
    focus_handle: FocusHandle,
}

impl Gallery2App {
    /// Create a new Gallery 2.0 root entity with all 25 `jian-kit` component
    /// states and an embedded live [`OpDslView`].
    pub fn new(cx: &mut Context<Self>) -> UiResult<Self> {
        let density = Density::Default;
        let op_view_inner = build_gallery_op_view()?;
        let op_view = cx.new_entity(|_| op_view_inner);
        cx.observe(&op_view, |this, _observed, this_cx| {
            this.op_notify_count += 1;
            this_cx.notify();
        })
        .detach();

        let controls = ControlsTabState::new(cx.app_mut());
        let forms = FormsTabState::new(cx.app_mut());
        let overlays = OverlaysTabState::new(cx.app_mut());
        let workspace = WorkspaceTabState::new(density, cx.app_mut());

        Ok(Self {
            active_tab: GalleryTab::Controls,
            body_scroll: 0.,
            theme_mode: ThemeMode::Dark,
            density,
            controls,
            forms,
            overlays,
            workspace,
            glass: GlassTabState::default(),
            op_view,
            op_is_v2: false,
            op_notify_count: 0,
            focus_handle: FocusHandle::new(),
        })
    }

    /// Resolve the active [`jian_kit::Theme`] for the current mode and density.
    pub const fn theme(&self) -> Theme {
        Theme::new(self.theme_mode, self.density)
    }

    pub fn set_tab(&mut self, tab: GalleryTab, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.body_scroll = 0.;
            cx.notify();
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        if self.theme_mode != mode {
            self.theme_mode = mode;
            cx.notify();
        }
    }

    pub fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density != density {
            self.density = density;
            let cs = self.workspace.canvas_surface.clone();
            cx.update_entity(&cs, |state, scx| {
                state.density = density;
                scx.notify();
            });
            cx.notify();
        }
    }

    /// Hot-reload the embedded `.op` document between V1 and V2 while
    /// preserving live `$app.taps` inside `jian_core::StateGraph`.
    pub fn toggle_op_hot_reload(&mut self, cx: &mut Context<Self>) -> UiResult<()> {
        let next_v2 = !self.op_is_v2;
        let src = if next_v2 {
            GALLERY_OP_DEMO_V2
        } else {
            GALLERY_OP_DEMO_V1
        };
        let op_view = self.op_view.clone();
        cx.update_entity(&op_view, |view, vcx| view.hot_reload_str(src, vcx))?;
        self.op_is_v2 = next_v2;
        cx.notify();
        Ok(())
    }

    /// Read the current `$app.taps` value from the embedded `.op` runtime.
    pub fn op_taps(&self, app: &App) -> f64 {
        self.op_view
            .read(app)
            .runtime()
            .state
            .app_snapshot()
            .get("taps")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    }

    fn render_header(&self, width: f32, theme: Theme, cx: &mut Context<Self>) -> Div {
        let stacked = width < 760.;
        let wrap_tabs = width < 960.;
        let columns = if width < 600. { 2 } else { 3 };
        let theme_columns = if width < 440. && theme.density == Density::Touch {
            2
        } else {
            4
        };
        let gap = theme.density.gap();
        let entity = cx.entity();

        let mut theme_row = h_flex().gap(6.0).items_center();
        for (mode, id, label) in GALLERY_THEME_MODES {
            let active = self.theme_mode == mode;
            let entity = entity.clone();
            theme_row = theme_row.child(
                Button::new(id, label)
                    .variant(if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    })
                    .size(ButtonSize::Sm)
                    .theme(theme)
                    .on_click(move |_, app| {
                        entity.update(app, |this, tcx| this.set_theme_mode(mode, tcx));
                    }),
            );
        }

        let mut density_row = h_flex().gap(6.0).items_center();
        for (density, id, label) in GALLERY_DENSITIES {
            let active = self.density == density;
            let entity = entity.clone();
            density_row = density_row.child(
                Button::new(id, label)
                    .variant(if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Outline
                    })
                    .size(ButtonSize::Sm)
                    .theme(theme)
                    .on_click(move |_, app| {
                        entity.update(app, |this, tcx| this.set_density(density, tcx));
                    }),
            );
        }

        let mut tab_bar = h_flex()
            .id("gallery-tab-bar")
            .when(wrap_tabs, |bar| bar.w_full().grid_cols(columns))
            .gap(if stacked { 6. } else { gap })
            .items_center()
            .a11y_role(Role::TabList)
            .a11y_label("Gallery 2.0 Showcase Tabs");
        for tab in GalleryTab::ALL {
            let active = self.active_tab == tab;
            let entity = entity.clone();
            tab_bar = tab_bar.child(
                div()
                    .id(tab.id())
                    .agent(AgentHint::Action(tab.id(), tab.label()))
                    .h(theme.density.control_height())
                    .px(if stacked {
                        4.
                    } else {
                        theme.density.padding_x()
                    })
                    .rounded(theme.radius_md)
                    .items_center()
                    .justify_center()
                    .bg(if active {
                        theme.accent
                    } else {
                        theme.surface_elevated
                    })
                    .border_width(if active { theme.focus_ring_width } else { 1.0 })
                    .border_color(if active {
                        theme.focus_ring
                    } else {
                        theme.border
                    })
                    .a11y_role(Role::Tab)
                    .a11y_label(tab.label())
                    .on_click(move |_, _w, app| {
                        entity.update(app, |this, tcx| this.set_tab(tab, tcx));
                    })
                    .child(
                        text(tab.label())
                            .size(if stacked {
                                theme.density.font_size().min(14.)
                            } else {
                                theme.density.font_size()
                            })
                            .weight(if active { 600 } else { 500 })
                            .color(if active {
                                theme.accent_foreground
                            } else {
                                theme.text_primary
                            }),
                    ),
            );
        }

        // Keep the controls reachable even when the two switchers can no
        // longer share one row. The desktop layout retains its natural sizes.
        let switches = if stacked {
            v_flex()
                .w_full()
                .gap(6.)
                .child(theme_row.w_full().grid_cols(theme_columns))
                .child(density_row.w_full().grid_cols(3))
        } else {
            h_flex().gap(10.).child(theme_row).child(density_row)
        };

        v_flex()
            .id("gallery-header")
            .w_full()
            .flex_shrink_0()
            .p(12.0)
            .gap(gap)
            .bg(theme.surface)
            .border_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(gap)
                    .when(!stacked, |row| {
                        row.child(
                            text("Jian Gallery 2.0 — 25 jian-kit Components + Live OpDslView")
                                .size(15.0)
                                .weight(700)
                                .color(theme.text_primary),
                        )
                    })
                    .child(switches),
            )
            .child(tab_bar)
    }

    fn render_op_dsl_tab(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        let version_label = if self.op_is_v2 {
            "Hot-Reloaded V2"
        } else {
            "Initial V1"
        };

        h_flex()
            .id("stage-op-dsl")
            .w_full()
            .flex_1()
            .gap(16.0)
            .p(16.0)
            .child(
                v_flex()
                    .id("op-dsl-host-controls")
                    .w(290.0)
                    .p(16.0)
                    .gap(12.0)
                    .rounded(theme.radius_lg)
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        text("Rust jian-kit Host Controls")
                            .size(15.0)
                            .weight(700)
                            .color(theme.text_primary),
                    )
                    .child(
                        text(format!("Active .op bundle: {version_label}"))
                            .size(13.0)
                            .color(theme.text_secondary),
                    )
                    .child(
                        text(format!(
                            "Bridged cx.notify() count: {}",
                            self.op_notify_count
                        ))
                        .size(13.0)
                        .color(theme.text_primary),
                    )
                    .child(
                        Button::new("btn-hot-reload-op", "Hot Reload .op (Keep $app.taps)")
                            .primary()
                            .theme(theme)
                            .on_click(move |_, app| {
                                entity.update(app, |this, tcx| {
                                    let _ = this.toggle_op_hot_reload(tcx);
                                });
                            }),
                    ),
            )
            .child(
                v_flex()
                    .id("op-dsl-embed-frame")
                    .flex_1()
                    .p(12.0)
                    .rounded(theme.radius_lg)
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(self.op_view.clone()),
            )
    }
}

impl Render for Gallery2App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_hc = matches!(
            self.theme_mode,
            ThemeMode::HighContrastDark | ThemeMode::HighContrastLight
        );
        window.a11y_preferences_mut().prefers_high_contrast = is_hc;
        let theme = self.theme();
        let host = cx.entity();

        let width = window.viewport_size().0;
        let narrow = width < 760.;
        let body = match self.active_tab {
            GalleryTab::Controls => controls_layout(
                host,
                &self.controls,
                theme,
                narrow,
                |this: &mut Self, tcx| {
                    this.controls.primary_clicks += 1;
                    tcx.notify();
                },
                |this: &mut Self, tcx| {
                    this.controls.icon_clicks += 1;
                    tcx.notify();
                },
            ),
            GalleryTab::Forms => forms_layout(&self.forms, theme, narrow.then_some(width)),
            GalleryTab::Overlays => render_overlays_tab(
                &self.overlays,
                OverlayActions {
                    host,
                    toggle_popover: |this: &mut Self, tcx| {
                        this.overlays.popover_open = !this.overlays.popover_open;
                        tcx.notify();
                    },
                    close_popover: |this: &mut Self, tcx| {
                        this.overlays.popover_open = false;
                        tcx.notify();
                    },
                    toggle_dialog: |this: &mut Self, tcx| {
                        this.overlays.dialog_open = !this.overlays.dialog_open;
                        tcx.notify();
                    },
                    close_dialog: |this: &mut Self, tcx| {
                        this.overlays.dialog_open = false;
                        tcx.notify();
                    },
                    toggle_sheet: |this: &mut Self, tcx| {
                        this.overlays.sheet_open = !this.overlays.sheet_open;
                        tcx.notify();
                    },
                    close_sheet: |this: &mut Self, tcx| {
                        this.overlays.sheet_open = false;
                        tcx.notify();
                    },
                    toggle_tooltip: |this: &mut Self, tcx| {
                        this.overlays.tooltip_visible = !this.overlays.tooltip_visible;
                        tcx.notify();
                    },
                    record_menu: |this: &mut Self, item_id, tcx| {
                        this.overlays.last_menu_action = Some(item_id);
                        tcx.notify();
                    },
                },
                theme,
                window,
                cx.app_mut(),
            ),
            GalleryTab::Workspace => render_workspace_tab(&self.workspace, theme),
            GalleryTab::OpDsl => self.render_op_dsl_tab(theme, cx),
            GalleryTab::LiquidGlass => render_glass_tab(host, &self.glass, theme),
        };

        let body = if narrow && matches!(self.active_tab, GalleryTab::Controls | GalleryTab::Forms)
        {
            let entity = cx.entity();
            v_flex().w_full().min_h(0.).flex_1().child(
                jian_kit::VScroll::new("gallery-scroll", self.body_scroll, body)
                    .theme(theme)
                    .on_scroll(move |dy, max, _, app| {
                        entity.update(app, |s, cx| {
                            s.body_scroll = (s.body_scroll - dy).clamp(0., max);
                            cx.notify();
                        })
                    }),
            )
        } else {
            body
        };
        v_flex()
            .id("gallery2-root")
            .size_full()
            .bg(theme.background)
            .track_focus(&self.focus_handle)
            .a11y_role(Role::Region)
            .a11y_label("Jian Gallery 2.0")
            .child(self.render_header(window.viewport_size().0, theme, cx))
            .child(body)
    }
}
