//! Hot-reload, MCP, ASP prod-mode, and native menu drain helpers for `RunApp`.

use crate::run::{logical_size_f32, RunApp};
#[cfg(feature = "menus")]
use winit::event_loop::ActiveEventLoop;

impl RunApp {
    /// Swap the runtime's document for `schema` and rebuild the layout
    /// + spatial index against the current logical surface size.
    pub(crate) fn apply_reload(
        &mut self,
        schema: jian_ops_schema::document::PenDocument,
    ) -> Result<(), String> {
        let logical = logical_size_f32(
            winit::dpi::PhysicalSize::new(self.last_size.0, self.last_size.1),
            self.scale_factor,
        );
        self.host
            .runtime
            .set_viewport_size_without_relayout(logical);
        self.host.replace_document_with_desktop_storage(schema)?;
        self.host.invalidate_trusted_input();
        self.host.runtime.rebuild_spatial();
        // Only clear stale dialog/effect state after the candidate document
        // and layout are accepted; a failed reload keeps the old overlay.
        self.host.dismiss_feedback_for_close();
        #[cfg(feature = "mcp")]
        {
            let host = &mut self.host;
            if host.mcp_drain.is_some() {
                let active_page = host.runtime.active_page_key().to_owned();
                if let Some(doc) = host.runtime.document.as_ref() {
                    match host.mcp_surface.as_mut() {
                        Some(surface) => {
                            surface.refresh_for_page(&doc.schema, &active_page, &host.mcp_salt);
                        }
                        None => {
                            let mut surface =
                                jian_action_surface::ActionSurface::from_document_for_page(
                                    &doc.schema,
                                    &active_page,
                                    &host.mcp_salt,
                                )
                                .with_session_id("mcp");
                            if let Some(audit) = host.mcp_audit.as_ref() {
                                surface = surface.with_audit(audit.clone());
                            }
                            host.mcp_surface = Some(surface);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn has_mcp_drain(&self) -> bool {
        #[cfg(feature = "mcp")]
        {
            self.host.mcp_drain.is_some()
        }
        #[cfg(not(feature = "mcp"))]
        {
            false
        }
    }

    pub(crate) fn has_asp_drain(&self) -> bool {
        #[cfg(feature = "prod-asp")]
        {
            self.host.asp_drain.is_some()
        }
        #[cfg(not(feature = "prod-asp"))]
        {
            false
        }
    }

    /// Plan 18 ASP prod mode: drain pending agent dispatches from the listener bridge.
    #[cfg(feature = "prod-asp")]
    pub(crate) fn drain_asp_requests(&mut self) -> bool {
        use jian_asp::bridge::DispatchResponse;
        use jian_asp::verb_impls::{dispatch_with_mode, Mode};

        let Some(drain) = self.host.asp_drain.as_ref() else {
            return false;
        };
        let Some(mut session) = self.host.asp_session.take() else {
            return false;
        };

        let mut state_changed = false;
        while let Some(req) = drain.try_recv() {
            let (payload, control) =
                dispatch_with_mode(&req.verb, &mut self.host.runtime, &mut session, Mode::Prod);
            let writes_state = payload.ok
                && !matches!(
                    payload.verb,
                    "list_actions" | "handshake" | "exit" | "audit"
                );
            if writes_state {
                state_changed = true;
            }
            let _ = req.reply.send(DispatchResponse { payload, control });
        }
        self.host.asp_session = Some(session);
        state_changed
    }

    /// Drain `muda::MenuEvent::receiver()` once per `about_to_wait`.
    #[cfg(feature = "menus")]
    pub(crate) fn drain_menu_events(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let rx = muda::MenuEvent::receiver();
        let mut state_changed = false;
        let mut requested_quit = false;
        while let Ok(event) = rx.try_recv() {
            let id = event.id().as_ref().to_owned();
            let outcome = match self.host.menu_handler.as_mut() {
                Some(handler) => handler(&id, &mut self.host.runtime),
                None => {
                    eprintln!(
                        "jian-host-desktop: menu item `{}` fired with no handler installed",
                        id
                    );
                    crate::host::MenuOutcome::Unknown
                }
            };
            match outcome {
                crate::host::MenuOutcome::Quit => requested_quit = true,
                crate::host::MenuOutcome::Handled => state_changed = true,
                crate::host::MenuOutcome::Unknown => {
                    eprintln!(
                        "jian-host-desktop: menu item `{}` fired but the handler returned Unknown",
                        id
                    );
                }
            }
        }
        if requested_quit {
            event_loop.exit();
        }
        state_changed
    }

    /// Drain the MCP bridge once per `about_to_wait`.
    #[cfg(feature = "mcp")]
    pub(crate) fn drain_mcp_requests(&mut self) -> bool {
        use jian_action_surface::mcp::Request;
        use jian_action_surface::{ClosureGate, RuntimeDispatcher};
        use jian_core::action_surface::RuntimeStateGate;
        self.host.refresh_mcp_surface_if_needed();
        let mut executed = false;
        let Some(drain) = self.host.mcp_drain.as_mut() else {
            return false;
        };
        let pending: Vec<Request> = drain.drain();
        for req in pending {
            if !req.worker_listening() {
                continue;
            }
            match req {
                Request::List { opts, reply } => {
                    let Some(surface) = self.host.mcp_surface.as_ref() else {
                        continue;
                    };
                    let response = match self.host.runtime.document.as_ref() {
                        Some(doc) => {
                            let gate = RuntimeStateGate::new_with_page(
                                doc,
                                &self.host.runtime.state,
                                self.host.runtime.expr_cache.clone(),
                                self.host.runtime.active_page_key(),
                            );
                            surface.list_with_gate(opts, &gate)
                        }
                        None => surface.list(opts),
                    };
                    let _ = reply.send(response);
                }
                Request::Execute {
                    name,
                    params,
                    reply,
                } => {
                    let Some(surface) = self.host.mcp_surface.as_mut() else {
                        continue;
                    };
                    let allowed = {
                        let runtime = &self.host.runtime;
                        match runtime.document.as_ref() {
                            Some(doc) => {
                                let gate = RuntimeStateGate::new_with_page(
                                    doc,
                                    &runtime.state,
                                    runtime.expr_cache.clone(),
                                    runtime.active_page_key(),
                                );
                                surface
                                    .find_action(&name)
                                    .map(|a| gate.allows(&a.source_node_id))
                                    .unwrap_or(true)
                            }
                            None => true,
                        }
                    };
                    let gate = ClosureGate(move |_id: &str| allowed);
                    let mut dispatcher = RuntimeDispatcher::new(&mut self.host.runtime);
                    let outcome =
                        surface.execute_with_gate(&name, params.as_ref(), &mut dispatcher, &gate);
                    if matches!(outcome, jian_action_surface::ExecuteOutcome::Ok) {
                        executed = true;
                    }
                    let _ = reply.send(outcome);
                }
            }
        }
        executed
    }
}
