//! `DesktopHost` — the composition root for a windowed Jian app.
//!
//! Owns the `Runtime`, pure-Rust `wgpu` / `jian-text` presentation state, and
//! window configuration. Constructing a `DesktopHost` stays pure (no display
//! opened until [`DesktopHost::run`] is invoked).

use jian_core::geometry::{size, Size};
use jian_core::spatial::NodeBBox;
use jian_core::startup::StartupReport;
use jian_core::Runtime;
use jian_ops_schema::document::PenDocument;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Instant;

#[cfg(feature = "mcp")]
use jian_action_surface::mcp::Drain as McpDrain;
#[cfg(feature = "mcp")]
use jian_action_surface::{ActionAuditLog, ActionSurface, BuildSalt};

/// Channel that delivers new `.op` schemas to a running host (`jian dev`).
pub type ReloadRx = Receiver<PenDocument>;

/// Outcome the run loop observes after a menu handler fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOutcome {
    Quit,
    Handled,
    Unknown,
}

/// Host-installed menu callback.
pub type MenuHandler = Box<dyn FnMut(&str, &mut Runtime) -> MenuOutcome>;

/// Shutdown callback fired once just before the event loop exits.
pub type ShutdownHook = Box<dyn FnOnce(&mut Runtime)>;

/// Pre-paint hook fired once per `RedrawRequested` before the frame paints.
pub type FrameHook = Box<dyn FnMut(&mut Runtime)>;

/// Helper: a [`MenuHandler`] that handles `app.quit` and delegates the rest.
pub fn quit_aware_menu_handler<F>(mut user: F) -> MenuHandler
where
    F: FnMut(&str, &mut Runtime) -> MenuOutcome + 'static,
{
    Box::new(move |id: &str, runtime: &mut Runtime| match id {
        "app.quit" => MenuOutcome::Quit,
        _ => user(id, runtime),
    })
}

pub struct DesktopHost {
    pub runtime: Runtime,
    pub confirm_overlay: crate::confirm_overlay::ConfirmOverlay,
    /// Generation of the renderer image cache, bumped on GPU context-loss recovery.
    pub backend_generation: u64,
    pub config: HostConfig,
    pub reload_rx: Option<ReloadRx>,
    pub menu_handler: Option<MenuHandler>,
    pub frame_hook: Option<FrameHook>,
    pub shutdown_hook: Option<ShutdownHook>,
    pub updater: Option<Box<dyn crate::updater::Updater>>,
    #[cfg(feature = "mcp")]
    pub mcp_drain: Option<McpDrain>,
    #[cfg(feature = "mcp")]
    pub mcp_surface: Option<ActionSurface>,
    #[cfg(feature = "mcp")]
    pub mcp_salt: BuildSalt,
    #[cfg(feature = "mcp")]
    pub mcp_surface_generation: u64,
    #[cfg(feature = "mcp")]
    pub mcp_audit: Option<Rc<ActionAuditLog>>,
    #[cfg(feature = "prod-asp")]
    pub asp_drain: Option<jian_asp::bridge::AspDrain>,
    #[cfg(feature = "prod-asp")]
    pub asp_session: Option<jian_asp::session::Session>,
    #[cfg(feature = "prod-asp")]
    pub asp_session_start: Option<Instant>,
    pub startup_report: StartupReport,
    pub pending_hidden_bboxes: Option<Vec<NodeBBox>>,
    pub launch_epoch: Instant,
    pub desktop_diagnostics: Option<crate::diagnostics::DesktopDiagnostics>,
    pub trust_policy: Option<Rc<crate::trust::HostTrustPolicy>>,
    pub trusted_input: crate::trusted_input::TrustedInputManager,
    pub pending_deeplinks: Option<
        std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<crate::deeplink::JianUrl>>>,
    >,
}

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub title: String,
    pub initial_size: Size,
    pub menu: Option<crate::menus::MenuSpec>,
    pub icon: Option<crate::app_icon::AppIcon>,
    pub fullscreen: bool,
    pub dpi_override: Option<f64>,
    pub debug_overlay: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            title: "Jian".to_owned(),
            initial_size: size(800.0, 600.0),
            menu: None,
            icon: None,
            fullscreen: false,
            dpi_override: None,
            debug_overlay: false,
        }
    }
}

impl DesktopHost {
    #[allow(unused_mut)]
    pub fn new(mut runtime: Runtime, title: impl Into<String>) -> Self {
        runtime.enable_standalone_scroll();
        runtime.set_standalone_reduce_motion(crate::reduced_motion::system_reduced_motion());
        let confirm_overlay = crate::confirm_overlay::ConfirmOverlay::default();
        #[cfg(feature = "feedback")]
        {
            let feedback = std::rc::Rc::new(crate::services::DesktopFeedback::with_overlay(
                confirm_overlay.clone(),
            ));
            runtime.feedback = feedback.clone();
            runtime.async_feedback = feedback;
        }
        Self {
            runtime,
            confirm_overlay,
            backend_generation: 0,
            config: HostConfig {
                title: title.into(),
                ..HostConfig::default()
            },
            reload_rx: None,
            menu_handler: None,
            frame_hook: None,
            shutdown_hook: None,
            updater: None,
            #[cfg(feature = "mcp")]
            mcp_drain: None,
            #[cfg(feature = "mcp")]
            mcp_surface: None,
            #[cfg(feature = "mcp")]
            mcp_salt: [0u8; 16],
            #[cfg(feature = "mcp")]
            mcp_surface_generation: 0,
            #[cfg(feature = "mcp")]
            mcp_audit: None,
            #[cfg(feature = "prod-asp")]
            asp_drain: None,
            #[cfg(feature = "prod-asp")]
            asp_session: None,
            #[cfg(feature = "prod-asp")]
            asp_session_start: None,
            startup_report: StartupReport::default(),
            pending_hidden_bboxes: None,
            launch_epoch: Instant::now(),
            desktop_diagnostics: None,
            trust_policy: None,
            trusted_input: crate::trusted_input::TrustedInputManager::default(),
            pending_deeplinks: None,
        }
    }

    #[allow(unused_mut)]
    pub fn with_config(mut runtime: Runtime, config: HostConfig) -> Self {
        runtime.enable_standalone_scroll();
        runtime.set_standalone_reduce_motion(crate::reduced_motion::system_reduced_motion());
        let confirm_overlay = crate::confirm_overlay::ConfirmOverlay::default();
        #[cfg(feature = "feedback")]
        {
            let feedback = std::rc::Rc::new(crate::services::DesktopFeedback::with_overlay(
                confirm_overlay.clone(),
            ));
            runtime.feedback = feedback.clone();
            runtime.async_feedback = feedback;
        }
        Self {
            runtime,
            confirm_overlay,
            backend_generation: 0,
            config,
            reload_rx: None,
            menu_handler: None,
            frame_hook: None,
            shutdown_hook: None,
            updater: None,
            #[cfg(feature = "mcp")]
            mcp_drain: None,
            #[cfg(feature = "mcp")]
            mcp_surface: None,
            #[cfg(feature = "mcp")]
            mcp_salt: [0u8; 16],
            #[cfg(feature = "mcp")]
            mcp_surface_generation: 0,
            #[cfg(feature = "mcp")]
            mcp_audit: None,
            #[cfg(feature = "prod-asp")]
            asp_drain: None,
            #[cfg(feature = "prod-asp")]
            asp_session: None,
            #[cfg(feature = "prod-asp")]
            asp_session_start: None,
            startup_report: StartupReport::default(),
            pending_hidden_bboxes: None,
            launch_epoch: Instant::now(),
            desktop_diagnostics: None,
            trust_policy: None,
            trusted_input: crate::trusted_input::TrustedInputManager::default(),
            pending_deeplinks: None,
        }
    }

    pub fn with_startup_report(mut self, report: StartupReport) -> Self {
        self.startup_report = report;
        self
    }

    /// Bump the backend generation after a GPU context-loss recovery so
    /// `Runtime::prepare_frame` re-registers every live image.
    pub(crate) fn recreate_backend_after_context_loss(&mut self) {
        self.backend_generation = self.backend_generation.wrapping_add(1);
    }

    pub fn with_pending_hidden_bboxes(mut self, bboxes: Vec<NodeBBox>) -> Self {
        self.pending_hidden_bboxes = Some(bboxes);
        self
    }

    pub fn with_launch_epoch(mut self, epoch: Instant) -> Self {
        self.launch_epoch = epoch;
        self
    }

    pub fn with_menu_handler(mut self, handler: MenuHandler) -> Self {
        self.menu_handler = Some(handler);
        self
    }

    pub fn with_frame_hook(mut self, hook: FrameHook) -> Self {
        self.frame_hook = Some(hook);
        self
    }

    pub fn with_shutdown_hook(mut self, hook: ShutdownHook) -> Self {
        self.shutdown_hook = Some(hook);
        self
    }

    pub fn with_deeplink_queue(
        mut self,
        queue: std::rc::Rc<
            std::cell::RefCell<std::collections::VecDeque<crate::deeplink::JianUrl>>,
        >,
    ) -> Self {
        self.pending_deeplinks = Some(queue);
        self
    }

    pub fn with_updater(mut self, updater: Box<dyn crate::updater::Updater>) -> Self {
        self.updater = Some(updater);
        self
    }

    /// Enable rate-limited, payload-safe consumption of runtime diagnostics
    /// in the desktop event loop. Callers normally also enable action
    /// reporting on the runtime (the shared CLI service assembly does both).
    pub fn with_desktop_diagnostics(mut self) -> Self {
        self.desktop_diagnostics = Some(crate::diagnostics::DesktopDiagnostics::new());
        self
    }

    pub fn desktop_diagnostics_enabled(&self) -> bool {
        self.desktop_diagnostics.is_some()
    }

    /// Drain pending runtime diagnostics for host display.
    pub fn drain_desktop_diagnostics(&mut self, now_ms: u64) -> Vec<String> {
        let Some(state) = self.desktop_diagnostics.as_mut() else {
            return Vec::new();
        };
        state.drain(&mut self.runtime, now_ms)
    }

    /// Install the host trust allowlist and compose it with the runtime's
    /// document-declared capability gate.
    pub fn set_trust_policy(&mut self, policy: Rc<crate::trust::HostTrustPolicy>) {
        let trust: Rc<dyn jian_core::capability::CapabilityTrust> = policy.clone();
        self.runtime.set_capability_trust(trust);
        self.trust_policy = Some(policy);
    }

    pub fn trust_policy(&self) -> Option<Rc<crate::trust::HostTrustPolicy>> {
        self.trust_policy.clone()
    }

    /// Explicit host/user grant for capabilities; subsequent reloads keep
    /// these authorized without implicitly granting anything else.
    pub fn authorize_capabilities(
        &self,
        capabilities: impl IntoIterator<Item = jian_core::capability::Capability>,
    ) {
        if let Some(policy) = self.trust_policy.as_ref() {
            policy.authorize(capabilities);
        }
    }

    /// Human-readable warning for capabilities declared by a reloaded
    /// document but denied by the host trust policy.
    pub fn trust_denied_warning(
        &self,
        schema: &jian_ops_schema::document::PenDocument,
    ) -> Option<String> {
        let policy = self.trust_policy.as_ref()?;
        let denied = policy.denied_for_schema(schema);
        if denied.is_empty() {
            return None;
        }
        let names: Vec<&str> = denied
            .iter()
            .map(|capability| crate::trust::capability_name(*capability))
            .collect();
        Some(format!(
            "host trust policy denied capabilities: {}",
            names.join(", ")
        ))
    }

    /// Shared trusted-input grant manager used by the run loop and desktop
    /// clipboard/open-url services.
    pub fn trusted_input(&self) -> crate::trusted_input::TrustedInputManager {
        self.trusted_input.clone()
    }

    /// Certify a meaningful native input point and arm one fresh activation
    /// grant for the next synchronous action chain.
    pub fn certify_user_input(
        &mut self,
        kind: crate::trusted_input::TrustedInputKind,
        now_ms: u64,
    ) {
        self.runtime.note_time(now_ms);
        let generation = self.runtime.document_generation();
        let id = self.trusted_input.issue_for_input(kind, generation, now_ms);
        self.runtime.set_activation(Some(id));
    }

    /// Drop any unused interaction grant and pending runtime activation.
    pub fn invalidate_trusted_input(&mut self) {
        self.trusted_input.invalidate_all();
        self.runtime.set_activation(None);
    }

    /// Open a `.op` file from disk, replacing the active document while
    /// preserving existing `$state.*` / `$vars.*` values.
    pub fn open_file(
        &mut self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<std::path::PathBuf, String> {
        let path = path.as_ref();
        let src =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path.display(), e))?;
        let schema = jian_ops_schema::load_str(&src)
            .map_err(|e| format!("parse {}: {}", path.display(), e))?
            .value;

        let prev_schema = self.runtime.document.as_ref().map(|d| d.schema.clone());
        let viewport = self.runtime.viewport.size;
        let viewport_pair = (viewport.width, viewport.height);

        self.runtime
            .replace_document(schema)
            .map_err(|e| format!("apply {}: {:?}", path.display(), e))?;
        if let Err(e) = self.runtime.build_layout(viewport_pair) {
            match prev_schema {
                Some(prev) => {
                    let _ = self.runtime.replace_document(prev);
                    let _ = self.runtime.build_layout(viewport_pair);
                    self.runtime.rebuild_spatial();
                }
                None => {
                    self.runtime.document = None;
                }
            }
            return Err(format!("layout {}: {:?}", path.display(), e));
        }
        self.runtime.rebuild_spatial();
        self.invalidate_trusted_input();
        Ok(path.to_path_buf())
    }

    pub fn with_reloader(mut self, rx: ReloadRx) -> Self {
        self.reload_rx = Some(rx);
        self
    }

    #[cfg(feature = "mcp")]
    pub fn with_mcp(mut self, drain: McpDrain, salt: BuildSalt) -> Self {
        let audit = Rc::new(ActionAuditLog::new(256));
        let active_page = self.runtime.active_page_key().to_owned();
        let surface = self.runtime.document.as_ref().map(|doc| {
            ActionSurface::from_document_for_page(&doc.schema, &active_page, &salt)
                .with_audit(audit.clone())
                .with_session_id("mcp")
        });
        self.mcp_drain = Some(drain);
        self.mcp_surface = surface;
        self.mcp_salt = salt;
        self.mcp_surface_generation = self.runtime.action_surface_generation();
        self.mcp_audit = Some(audit);
        self
    }

    #[cfg(feature = "mcp")]
    pub(crate) fn refresh_mcp_surface_if_needed(&mut self) {
        let generation = self.runtime.action_surface_generation();
        if generation == self.mcp_surface_generation || self.mcp_drain.is_none() {
            return;
        }
        let active_page = self.runtime.active_page_key().to_owned();
        if let Some(document) = self.runtime.document.as_ref() {
            match self.mcp_surface.as_mut() {
                Some(surface) => {
                    surface.refresh_for_page(&document.schema, &active_page, &self.mcp_salt)
                }
                None => {
                    let mut surface = ActionSurface::from_document_for_page(
                        &document.schema,
                        &active_page,
                        &self.mcp_salt,
                    )
                    .with_session_id("mcp");
                    if let Some(audit) = self.mcp_audit.as_ref() {
                        surface = surface.with_audit(audit.clone());
                    }
                    self.mcp_surface = Some(surface);
                }
            }
        }
        self.mcp_surface_generation = generation;
    }

    #[cfg(feature = "prod-asp")]
    pub fn with_asp(
        mut self,
        drain: jian_asp::bridge::AspDrain,
        permission: jian_asp::session::Permission,
        client: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        self.asp_drain = Some(drain);
        self.asp_session = Some(jian_asp::session::Session::new(
            permission,
            client.into(),
            version.into(),
        ));
        self.asp_session_start = Some(Instant::now());
        self
    }

    pub fn with_default_menu(mut self) -> Self {
        let title = self.config.title.clone();
        self.config.menu = Some(crate::menus::MenuSpec::default_app_spec(&title));
        self
    }

    pub fn with_icon(mut self, icon: Option<crate::app_icon::AppIcon>) -> Self {
        self.config.icon = icon;
        self
    }

    pub fn fullscreen(mut self, on: bool) -> Self {
        self.config.fullscreen = on;
        self
    }

    /// Install pure-Rust `jian_text::JianMeasure` (`parley` + `fontique`) as
    /// the runtime's text-measure backend.
    pub fn with_jian_measure(mut self) -> Self {
        self.install_jian_measure();
        self
    }

    /// In-place sibling of [`Self::with_jian_measure`].
    pub fn install_jian_measure(&mut self) {
        let backend = std::rc::Rc::new(jian_text::JianMeasure::new());
        self.runtime.layout.set_backend(backend);
    }

    pub fn title(&self) -> &str {
        &self.config.title
    }

    pub fn initial_size(&self) -> Size {
        self.config.initial_size
    }
}
