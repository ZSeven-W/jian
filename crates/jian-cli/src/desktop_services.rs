//! Shared desktop service assembly for `jian dev` and `jian player`.
//!
//! Both commands install the same services before entering the event loop.

use jian_host_desktop::services::DesktopOpenUrl;
use jian_host_desktop::trust::{declared_capabilities, HostTrustPolicy};
use jian_host_desktop::DesktopHost;
use jian_ops_schema::document::PenDocument;
use std::rc::Rc;

/// Install the shared desktop diagnostics pipeline and host trust policy
/// without overwriting services explicitly injected by the caller.
pub fn attach_desktop_services(host: DesktopHost) -> DesktopHost {
    let mut host = host;
    host.runtime.enable_structured_action_diagnostics();
    if host.trust_policy.is_none() {
        if let Some(schema) = host
            .runtime
            .document
            .as_ref()
            .map(|document| document.schema.clone())
        {
            host.set_trust_policy(trusted_local_source_policy(&schema));
        }
    }
    if host.runtime.platform.is_placeholder() {
        host.runtime.platform = Rc::new(DesktopOpenUrl::system_with_trusted_input(
            host.trusted_input(),
        ));
    }
    host.with_desktop_diagnostics()
}

/// Trust policy for a document the user explicitly opened locally: its
/// initial declared capabilities are authorized; capabilities added by hot
/// reload remain denied until an explicit host grant.
pub fn trusted_local_source_policy(schema: &PenDocument) -> Rc<HostTrustPolicy> {
    Rc::new(HostTrustPolicy::trusted_local_source(
        declared_capabilities(schema),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_core::geometry::point;
    use jian_core::gesture::{PointerEvent, PointerPhase};

    fn host_with_failing_action() -> DesktopHost {
        let src = r#"{
          "version":"1.2","formatVersion":"1.2","id":"desktop.diag",
          "app":{"id":"desktop.diag","name":"Diag","version":"1.0","capabilities":[]},
          "children":[
            {"type":"rectangle","id":"save","x":0,"y":0,"width":100,"height":40,
             "events":{"onTap":[{"not_registered":null}]}}
          ]
        }"#;
        let schema: jian_ops_schema::document::PenDocument = serde_json::from_str(src).unwrap();
        let mut rt = jian_core::Runtime::new_from_document(schema).unwrap();
        rt.build_layout((200.0, 100.0)).unwrap();
        rt.rebuild_spatial();
        attach_desktop_services(DesktopHost::new(rt, "diag"))
    }

    #[test]
    fn desktop_services_avoid_raw_outcome_buildup_on_repeated_failures() {
        let mut host = host_with_failing_action();
        let mut emitted = 0usize;
        for index in 0..400u64 {
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                host.runtime
                    .dispatch_pointer(PointerEvent::simple(1, phase, point(10.0, 10.0)));
            }
            emitted += host.drain_desktop_diagnostics(index * 100).len();
            assert!(
                host.runtime.take_action_outcomes().is_empty(),
                "desktop CLI must not accumulate raw action outcomes"
            );
        }
        assert!(emitted > 0, "structured diagnostics remain visible");
    }
}
