//! Shared desktop service assembly for `jian dev` and `jian player`.
//!
//! Both commands install the same services before entering the event loop.

use jian_core::Runtime;
use jian_host_desktop::services::{
    default_storage_root, DesktopClipboard, DesktopImageResolver, DesktopNetworkClient,
    DesktopOpenUrl, StorageError, StorageMode, StorageSnapshot, UnavailableStorage,
};
use jian_host_desktop::trust::{declared_capabilities, HostTrustPolicy};
use jian_host_desktop::DesktopHost;
use jian_host_desktop::DesktopStorageSession;
use jian_ops_schema::document::PenDocument;
use std::path::Path;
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
    let trust_policy = host.trust_policy.clone();
    if host.runtime.network.is_placeholder() {
        host.runtime.network = Rc::new(match trust_policy.as_ref() {
            Some(policy) => DesktopNetworkClient::with_trust_policy(policy.as_ref()),
            None => DesktopNetworkClient::new(),
        });
    }
    if host.runtime.image_resolver.is_placeholder() {
        host.runtime.image_resolver = Rc::new(match trust_policy.as_ref() {
            Some(policy) => DesktopImageResolver::with_trust_policy(policy.as_ref()),
            None => DesktopImageResolver::new(),
        });
    }
    if host.runtime.clipboard.is_placeholder() {
        match DesktopClipboard::new_with_trusted_input(host.trusted_input()) {
            Ok(clipboard) => host.runtime.clipboard = Rc::new(clipboard),
            Err(error) => eprintln!("jian: clipboard initialization failed: {error}"),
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

/// Shared final assembly for `jian dev` and `jian player`: transfer the
/// initial storage session (including metadata for documents that did not
/// declare storage) into the host, then install the shared services.
pub fn finalize_desktop_services(
    host: DesktopHost,
    initial: Option<InitialDesktopStorage>,
) -> DesktopHost {
    let mut host = attach_desktop_services(host);
    if let Some(initial) = initial {
        host.associate_storage_session(initial.session);
    }
    host
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_core::geometry::point;
    use jian_core::gesture::{PointerEvent, PointerPhase};
    use jian_host_desktop::services::clipboard::ClipboardBackend;
    use jian_host_desktop::trusted_input::TrustedInputKind;
    use std::cell::RefCell;

    struct RecordingClipboard {
        writes: Rc<RefCell<usize>>,
    }

    impl ClipboardBackend for RecordingClipboard {
        fn read_text(&mut self) -> Result<String, String> {
            Ok("clip".into())
        }
        fn write_text(&mut self, _text: &str) -> Result<(), String> {
            *self.writes.borrow_mut() += 1;
            Ok(())
        }
    }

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

    #[test]
    fn sensitive_services_require_fresh_input_and_delayed_grant_expires() {
        let schema: jian_ops_schema::document::PenDocument =
            serde_json::from_str(
                r#"{
                  "version":"1.2","formatVersion":"1.2","id":"intent.demo",
                  "app":{"id":"intent.demo","name":"Intent","version":"1","capabilities":["clipboard","network"]},
                  "state":{
                    "copied":{"type":"bool","default":false},
                    "opened":{"type":"bool","default":false},
                    "delay_opened":{"type":"bool","default":false},
                    "short_delay_opened":{"type":"bool","default":false}
                  },
                  "children":[
                    {"type":"rectangle","id":"copy","x":0,"y":0,"width":100,"height":40,
                     "events":{"onTap":[
                       {"copy":{"text":"'hello'"}},
                       {"set":{"$app.copied":"true"}}
                     ]}},
                    {"type":"rectangle","id":"open","x":100,"y":0,"width":100,"height":40,
                     "events":{"onTap":[
                       {"open_url":{"url":"'https://example.test/'"}},
                       {"set":{"$app.opened":"true"}}
                     ]}},
                    {"type":"rectangle","id":"delay","x":200,"y":0,"width":100,"height":40,
                     "events":{"onTap":[
                       {"delay":{"ms":60000}},
                       {"open_url":{"url":"'https://example.test/'"}},
                       {"set":{"$app.delay_opened":"true"}}
                     ]}},
                    {"type":"rectangle","id":"short_delay","x":300,"y":0,"width":100,"height":40,
                     "events":{"onTap":[
                       {"delay":{"ms":1000}},
                       {"open_url":{"url":"'https://example.test/'"}},
                       {"set":{"$app.short_delay_opened":"true"}}
                     ]}}
                  ]
                }"#,
            )
            .unwrap();
        let mut rt = jian_core::Runtime::new_from_document(schema).unwrap();
        rt.build_layout((400.0, 100.0)).unwrap();
        rt.rebuild_spatial();
        let mut host = DesktopHost::new(rt, "intent");
        let writes = Rc::new(RefCell::new(0usize));
        let write_log = writes.clone();
        let trusted = host.trusted_input();
        let clipboard = DesktopClipboard::with_trusted_input(
            move || {
                Ok(Box::new(RecordingClipboard {
                    writes: write_log.clone(),
                }) as Box<dyn ClipboardBackend>)
            },
            trusted.clone(),
        );
        let opener_calls = Rc::new(RefCell::new(0usize));
        let opener_log = opener_calls.clone();
        let platform = DesktopOpenUrl::with_trusted_input(
            move |_| {
                *opener_log.borrow_mut() += 1;
                Ok(())
            },
            trusted,
        );
        host.runtime.clipboard = Rc::new(clipboard);
        host.runtime.platform = Rc::new(platform);
        let mut host = attach_desktop_services(host);

        let tap_at = |host: &mut DesktopHost, x: f32, now: u64| {
            host.certify_user_input(TrustedInputKind::MousePress, now);
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                host.runtime.dispatch_pointer(PointerEvent::simple_at(
                    1,
                    phase,
                    point(x, 20.0),
                    now,
                ));
            }
            host.runtime.pump(now);
        };

        // No activation: neither sensitive service may run or fall back.
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            host.runtime
                .dispatch_pointer(PointerEvent::simple_at(1, phase, point(50.0, 20.0), 10));
        }
        host.runtime.pump(10);
        assert_eq!(*writes.borrow(), 0);
        assert_eq!(
            host.runtime
                .state
                .app_get("copied")
                .and_then(|v| v.as_bool()),
            Some(false)
        );

        // Normal click grants one copy; replay cannot run a second action.
        tap_at(&mut host, 50.0, 100);
        assert_eq!(*writes.borrow(), 1);
        assert_eq!(
            host.runtime
                .state
                .app_get("copied")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            host.runtime.dispatch_pointer(PointerEvent::simple_at(
                1,
                phase,
                point(50.0, 20.0),
                120,
            ));
        }
        host.runtime.pump(120);
        assert_eq!(
            *writes.borrow(),
            1,
            "replayed grant must not touch clipboard"
        );

        // Normal click opens URL once; a later click without fresh grant is rejected
        // and must not set the success marker.
        tap_at(&mut host, 150.0, 200);
        assert_eq!(*opener_calls.borrow(), 1);
        assert_eq!(
            host.runtime
                .state
                .app_get("opened")
                .and_then(|v| v.as_bool()),
            Some(true)
        );
        host.runtime
            .state
            .app_set("opened", serde_json::json!(false));
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            host.runtime.dispatch_pointer(PointerEvent::simple_at(
                1,
                phase,
                point(150.0, 20.0),
                220,
            ));
        }
        host.runtime.pump(220);
        assert_eq!(*opener_calls.borrow(), 1);
        assert_eq!(
            host.runtime
                .state
                .app_get("opened")
                .and_then(|v| v.as_bool()),
            Some(false),
            "rejected open_url must not execute the success marker"
        );

        // A delayed chain using a 60s-old grant is rejected after expiry.
        tap_at(&mut host, 250.0, 1_000);
        host.runtime.pump(61_001);
        assert_eq!(*opener_calls.borrow(), 1);
        assert_eq!(
            host.runtime
                .state
                .app_get("delay_opened")
                .and_then(|v| v.as_bool()),
            Some(false)
        );

        // A 1s async delay is still below the 5s host TTL but must not carry
        // the interaction grant into the delayed chain.
        tap_at(&mut host, 350.0, 62_000);
        host.runtime.pump(63_000);
        assert_eq!(*opener_calls.borrow(), 1);
        assert_eq!(
            host.runtime
                .state
                .app_get("short_delay_opened")
                .and_then(|v| v.as_bool()),
            Some(false),
            "short async delay must not authorize open_url"
        );
    }
}

pub struct InitialDesktopStorage {
    pub session: DesktopStorageSession,
    pub snapshot: Option<StorageSnapshot>,
    pub error: Option<StorageError>,
    pub missing_id: bool,
    pub declared: bool,
}

/// Resolve and, only when the document declares storage and has a non-empty
/// app.id, open the durable partition. Other cases never touch disk.
#[allow(dead_code)]
pub fn prepare_initial_storage(
    source: &Path,
    mode: StorageMode,
    schema: &PenDocument,
) -> Option<InitialDesktopStorage> {
    let root = match default_storage_root() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("jian: storage unavailable: {error}");
            return None;
        }
    };
    Some(prepare_initial_storage_in(source, mode, schema, root))
}

/// Production entry for a user-opened local source with the host trust
/// policy checked before creating any partition directory.
pub fn prepare_initial_storage_with_trust(
    source: &Path,
    mode: StorageMode,
    schema: &PenDocument,
    policy: &HostTrustPolicy,
) -> Option<InitialDesktopStorage> {
    let root = match default_storage_root() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("jian: storage unavailable: {error}");
            return None;
        }
    };
    Some(prepare_initial_storage_in_with_trust(
        source,
        mode,
        schema,
        root,
        Some(policy),
    ))
}

/// Testable form of [`prepare_initial_storage`] with an explicit data root.
/// Always returns metadata so documents without storage can still grant it
/// later without losing the source/mode identity.
pub fn prepare_initial_storage_in(
    source: &Path,
    mode: StorageMode,
    schema: &PenDocument,
    root: std::path::PathBuf,
) -> InitialDesktopStorage {
    prepare_initial_storage_in_with_trust(source, mode, schema, root, None)
}

pub fn prepare_initial_storage_in_with_trust(
    source: &Path,
    mode: StorageMode,
    schema: &PenDocument,
    root: std::path::PathBuf,
    policy: Option<&HostTrustPolicy>,
) -> InitialDesktopStorage {
    let declared = schema
        .app
        .as_ref()
        .and_then(|app| app.capabilities.as_ref())
        .is_some_and(|caps| caps.contains(&jian_ops_schema::app::Capability::Storage));
    let app_id = schema
        .app
        .as_ref()
        .map(|app| app.id.trim().to_owned())
        .unwrap_or_default();
    let canonical = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let metadata = DesktopStorageSession::metadata(mode, canonical, root);
    if !declared {
        return InitialDesktopStorage {
            session: metadata,
            snapshot: None,
            error: None,
            missing_id: false,
            declared: false,
        };
    }
    if app_id.is_empty() {
        return InitialDesktopStorage {
            session: metadata,
            snapshot: None,
            error: None,
            missing_id: true,
            declared: true,
        };
    }
    if policy.is_some_and(|policy| !policy.authorizes(jian_core::capability::Capability::Storage)) {
        return InitialDesktopStorage {
            session: metadata,
            snapshot: None,
            error: Some(StorageError::Unavailable(
                "host trust policy did not authorize capability 'storage'".into(),
            )),
            missing_id: false,
            declared: true,
        };
    }
    match DesktopStorageSession::open(mode, &metadata.source, &app_id, Some(metadata.root.clone()))
    {
        Ok((session, snapshot)) => InitialDesktopStorage {
            session,
            snapshot: Some(snapshot),
            error: None,
            missing_id: false,
            declared: true,
        },
        Err(error) => InitialDesktopStorage {
            session: metadata,
            snapshot: None,
            error: Some(error),
            missing_id: false,
            declared: true,
        },
    }
}

/// Attach an initial storage session to a runtime before first layout.
pub fn install_initial_storage(runtime: &mut Runtime, initial: Option<&InitialDesktopStorage>) {
    let Some(initial) = initial else {
        return;
    };
    if initial.session.is_active() {
        initial.session.attach_runtime(runtime);
        if let Some(snapshot) = initial.snapshot.as_ref() {
            DesktopStorageSession::seed_snapshot(runtime, snapshot);
        }
    }
    if let Some(error) = initial.error.as_ref() {
        runtime.push_load_warning(format!("storage unavailable: {error}"));
        eprintln!("jian: storage unavailable: {error}");
        runtime.storage = Rc::new(UnavailableStorage::new(error.to_string()));
    }
    if initial.missing_id {
        runtime.push_load_warning("storage disabled: storage requires a non-empty app.id");
        eprintln!("jian: storage disabled: storage requires a non-empty app.id");
    }
}

#[cfg(test)]
mod storage_assembly_tests {
    use super::*;
    use jian_core::action::services::StorageBackend;
    use jian_core::action::{default_registry, execute_list_async};
    use jian_core::expression::Expression;
    use serde_json::json;

    fn doc(capabilities: &[&str], app_id: &str) -> PenDocument {
        serde_json::from_value(json!({
            "version":"1.2","formatVersion":"1.2","id":"assembly.demo",
            "responsive":false,
            "app":{
                "id":app_id,"name":"Assembly","version":"1",
                "capabilities":capabilities
            },
            "state":{"saved":{"type":"bool","default":false}},
            "children":[{
                "type":"rectangle","id":"btn","x":0,"y":0,"width":100,"height":40,
                "events":{"onTap":[]}
            }]
        }))
        .unwrap()
    }

    fn host_from_initial(
        schema: &PenDocument,
        initial: Option<InitialDesktopStorage>,
    ) -> DesktopHost {
        let mut rt =
            Runtime::new_from_document_with_viewport(schema.clone(), (320.0, 240.0)).unwrap();
        install_initial_storage(&mut rt, initial.as_ref());
        rt.build_layout((320.0, 240.0)).unwrap();
        rt.rebuild_spatial();
        finalize_desktop_services(DesktopHost::new(rt, "assembly"), initial)
    }

    fn run_set(host: &DesktopHost, list: serde_json::Value) {
        let reg = default_registry();
        let registry = reg.borrow();
        let ctx = host.runtime.make_action_ctx();
        let out = futures::executor::block_on(execute_list_async(&registry, &list, &ctx));
        assert!(out.result.is_ok(), "{:?}", out.result);
    }

    fn eval_storage(host: &DesktopHost, key: &str) -> serde_json::Value {
        Expression::compile(&format!("$storage.{key}"))
            .unwrap()
            .eval(&host.runtime.state, None, None)
            .0
             .0
    }

    #[test]
    fn production_assembly_saves_in_process_a_and_seeds_process_b_first_frame() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        let source = temp.path().join("app.op");
        std::fs::write(&source, "{}").unwrap();
        for mode in [StorageMode::Dev, StorageMode::Player] {
            let schema = doc(&["storage"], "app.persist");
            let initial = prepare_initial_storage_in(&source, mode, &schema, root.clone());
            assert!(initial.session.is_active());
            let host = host_from_initial(&schema, Some(initial));
            assert!(host.desktop_storage_active());
            run_set(&host, json!([{"storage_set": {"answer": "42"}}]));
            assert_eq!(eval_storage(&host, "answer"), json!(42));
            drop(host);

            let initial_b = prepare_initial_storage_in(&source, mode, &schema, root.clone());
            assert_eq!(
                initial_b
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.entries.get("answer")),
                Some(&json!(42))
            );
            let mut rt =
                Runtime::new_from_document_with_viewport(schema.clone(), (320.0, 240.0)).unwrap();
            install_initial_storage(&mut rt, Some(&initial_b));
            assert_eq!(
                Expression::compile("$storage.answer")
                    .unwrap()
                    .eval(&rt.state, None, None)
                    .0
                     .0,
                json!(42),
                "process B must see persisted storage before first layout ({mode:?})"
            );
            rt.build_layout((320.0, 240.0)).unwrap();
            assert_eq!(
                Expression::compile("$storage.answer")
                    .unwrap()
                    .eval(&rt.state, None, None)
                    .0
                     .0,
                json!(42)
            );
        }
    }

    #[test]
    fn production_assembly_grants_blank_id_and_revokes_across_ids() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        let source = temp.path().join("app.op");
        std::fs::write(&source, "{}").unwrap();

        // Seed partition A outside the host (process A style).
        let (mut seed, _) =
            DesktopStorageSession::open(StorageMode::Dev, &source, "app.a", Some(root.clone()))
                .unwrap();
        let backend = seed.backend.as_ref().unwrap().clone();
        futures::executor::block_on(backend.set("answer", json!(42))).unwrap();
        drop(backend);
        seed.close_backend();

        // Start without permission; metadata is still retained by finalize.
        let no_permission = doc(&[], "app.a");
        let initial =
            prepare_initial_storage_in(&source, StorageMode::Dev, &no_permission, root.clone());
        assert!(!initial.declared);
        let mut host = host_from_initial(&no_permission, Some(initial));
        assert!(!host.desktop_storage_active());

        // Explicit host grant opens A and sees its data; reload alone did not.
        assert!(host.reload_document(doc(&["storage"], "app.a")).is_ok());
        assert!(
            !host.desktop_storage_active(),
            "hot-reload added capability stays denied until explicit authorization"
        );
        host.authorize_capabilities([jian_core::capability::Capability::Storage]);
        host.reload_document(doc(&["storage"], "app.a")).unwrap();
        assert!(host.desktop_storage_active());
        assert_eq!(eval_storage(&host, "answer"), json!(42));

        // Keep an external Arc clone alive to prove revoke still closes/releases.
        let leaked = host
            .storage_session
            .as_ref()
            .and_then(|session| session.backend.clone());
        assert!(leaked.is_some());
        host.reload_document(no_permission.clone()).unwrap();
        assert!(!host.desktop_storage_active());
        assert!(host.runtime.state.storage_snapshot().is_empty());
        let external =
            DesktopStorageSession::open(StorageMode::Dev, &source, "app.a", Some(root.clone()))
                .expect("revoke must release the lock even with an extra Arc clone");
        drop(external);
        drop(leaked);

        // Regrant same A restores data; blank id disables and releases; regrant restores.
        host.reload_document(doc(&["storage"], "app.a")).unwrap();
        assert_eq!(eval_storage(&host, "answer"), json!(42));
        host.reload_document(doc(&["storage"], "")).unwrap();
        assert!(!host.desktop_storage_active());
        assert!(host
            .runtime
            .load_warnings()
            .iter()
            .any(|warning| warning.contains("storage disabled")));
        let external =
            DesktopStorageSession::open(StorageMode::Dev, &source, "app.a", Some(root.clone()))
                .unwrap();
        drop(external);
        host.reload_document(doc(&["storage"], "app.a")).unwrap();
        assert_eq!(eval_storage(&host, "answer"), json!(42));

        // Revoke then switch to B: B gets its own empty partition, never A's data.
        host.reload_document(no_permission).unwrap();
        host.reload_document(doc(&["storage"], "app.b")).unwrap();
        assert!(host.desktop_storage_active());
        assert!(host.runtime.state.storage_snapshot().is_empty());
        drop(host);
        let (reopened_a, snapshot_a) =
            DesktopStorageSession::open(StorageMode::Dev, &source, "app.a", Some(root.clone()))
                .unwrap();
        assert_eq!(snapshot_a.entries.get("answer"), Some(&json!(42)));
        drop(reopened_a);
    }

    #[test]
    fn storage_trust_denial_touches_no_disk_and_requires_explicit_grant() {
        use jian_core::capability::Capability;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        let source = temp.path().join("app.op");
        std::fs::write(&source, "{}").unwrap();

        let storage_doc = doc(&["storage"], "app.trusted");
        let untrusted = HostTrustPolicy::untrusted();
        let denied = prepare_initial_storage_in_with_trust(
            &source,
            StorageMode::Dev,
            &storage_doc,
            root.clone(),
            Some(&untrusted),
        );
        assert!(!denied.session.is_active());
        assert!(denied.snapshot.is_none());
        assert!(
            denied
                .error
                .as_ref()
                .is_some_and(|error| error.to_string().contains("host trust policy")),
            "{:?}",
            denied.error
        );
        assert!(
            !root.join("Jian").exists(),
            "denied initial storage must not create a partition directory"
        );

        let no_storage = doc(&[], "app.trusted");
        let initial =
            prepare_initial_storage_in(&source, StorageMode::Dev, &no_storage, root.clone());
        let mut host = host_from_initial(&no_storage, Some(initial));
        assert!(!host.desktop_storage_active());
        host.reload_document(storage_doc.clone()).unwrap();
        assert!(
            !host.desktop_storage_active(),
            "hot-reload added storage capability must stay denied"
        );
        assert!(host.runtime.state.storage_snapshot().is_empty());
        assert!(host
            .runtime
            .load_warnings()
            .iter()
            .any(|warning| warning.contains("host trust policy") && warning.contains("storage")));
        assert!(
            !root.join("Jian").exists(),
            "reload-denied storage must not create a partition directory"
        );

        host.authorize_capabilities([Capability::Storage]);
        host.reload_document(storage_doc).unwrap();
        assert!(host.desktop_storage_active());
        assert!(root.join("Jian").exists());
    }

    #[test]
    fn production_pack_aot_bootstrap_reads_process_a_storage_on_first_layout() {
        use jian_core::startup::{
            BootstrapSource, HostAgnosticBootstrap, StartupConfig, StartupDriver, StartupReport,
            StartupStage,
        };

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        let raw = temp.path().join("app.op");
        let source_doc = json!({
            "version":"1.2","formatVersion":"1.2","id":"pack.storage",
            "app":{"id":"pack.storage","name":"Pack","version":"1","capabilities":["storage"]},
            "state":{},
            "children":[{
                "type":"rectangle","id":"card","x":0,"y":0,"width":10,"height":40,
                "bindings":{"width":"$storage.answer == null ? 10 : 100"},
                "events":{"onTap":[]}
            }]
        })
        .to_string();
        std::fs::write(&raw, source_doc).unwrap();
        let pack = temp.path().join("app.op.pack");
        let exit_code = crate::commands::pack::run(crate::PackArgs {
            input: raw,
            output: pack.clone(),
            target: crate::PackTarget::Pack,
            harmony_host: None,
            wasm: None,
            appid: None,
            include_fonts: false,
            include_images: false,
            aot: true,
            aot_viewport: "320x240".into(),
        })
        .unwrap();
        assert_eq!(exit_code, std::process::ExitCode::SUCCESS);
        let contents = crate::pack_reader::read_op_pack(&pack).unwrap();
        assert!(contents.initial_layout.is_some(), "pack carries AOT layout");
        assert!(
            contents.expressions.is_some(),
            "pack carries AOT expressions"
        );

        // Process A saves through production assembly keyed by the pack path.
        let schema_a = contents.schema.clone();
        let policy_a = trusted_local_source_policy(&schema_a);
        let initial_a = prepare_initial_storage_in_with_trust(
            &pack,
            StorageMode::Player,
            &schema_a,
            root.clone(),
            Some(policy_a.as_ref()),
        );
        assert!(initial_a.session.is_active());
        let host_a = host_from_initial(&schema_a, Some(initial_a));
        run_set(&host_a, json!([{"storage_set": {"answer": "42"}}]));
        assert_eq!(eval_storage(&host_a, "answer"), json!(42));
        drop(host_a);

        // Process B: pack reader + AOT bootstrap; storage-declared docs skip
        // baked layout so the seeded value is visible to the first layout.
        let contents_b = crate::pack_reader::read_op_pack(&pack).unwrap();
        let schema_b = contents_b.schema.clone();
        let policy_b = trusted_local_source_policy(&schema_b);
        let initial_b = prepare_initial_storage_in_with_trust(
            &pack,
            StorageMode::Player,
            &schema_b,
            root.clone(),
            Some(policy_b.as_ref()),
        );
        assert!(
            root.join("Jian/storage/v1/player").exists(),
            "pack/AOT test must use the temporary storage root"
        );
        assert_eq!(
            initial_b
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.entries.get("answer")),
            Some(&json!(42))
        );
        let initial_b = Some(initial_b);
        type RuntimeInit = Box<dyn FnOnce(&mut Runtime)>;
        let mut driver = StartupDriver::new();
        let runtime_init: Option<RuntimeInit> = Some(Box::new(move |rt| {
            install_initial_storage(rt, initial_b.as_ref());
        }));
        let _handles = HostAgnosticBootstrap::install_data_path_with_aot_full_and_init(
            &mut driver,
            BootstrapSource::Schema(Box::new(schema_b)),
            (320.0, 240.0),
            None,
            contents_b.expressions,
            runtime_init,
        );
        let stage = futures::executor::block_on(driver.run_stage(
            StartupStage::DataPath,
            &StartupReport::default(),
            StartupConfig::default(),
        ))
        .unwrap();
        assert!(!stage.phases.is_empty());
        let rt = _handles.take_runtime().expect("runtime produced");
        assert_eq!(rt.state.storage_snapshot().get("answer"), Some(&json!(42)));
        assert_eq!(
            Expression::compile("$storage.answer")
                .unwrap()
                .eval(&rt.state, None, None)
                .0
                 .0,
            json!(42),
            "pack/AOT bootstrap must expose process A storage on the first frame"
        );
    }

    #[test]
    fn storage_survives_genuine_subprocess_restart_with_production_assembly() {
        if std::env::var("JIAN_STORAGE_SUBPROC_MODE").is_ok() {
            return;
        }
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let source = temp.path().join("app.op");
        std::fs::write(&source, "{}").unwrap();
        let child = "desktop_services::storage_assembly_tests::storage_subprocess_child";
        for storage_mode in ["dev", "player"] {
            for role in ["writer", "reader"] {
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", child, "--nocapture"])
                    .env(
                        "JIAN_STORAGE_SUBPROC_MODE",
                        format!("{role}:{storage_mode}"),
                    )
                    .env("JIAN_STORAGE_SUBPROC_SOURCE", &source)
                    .env("HOME", &home)
                    .env("XDG_DATA_HOME", home.join("xdg"))
                    .env("LOCALAPPDATA", home.join("local"))
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "child {role}:{storage_mode} failed: stdout={} stderr={}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }
        assert!(
            home.join("Library/Application Support/Jian/storage/v1")
                .exists()
                || home.join("xdg/Jian/storage/v1").exists()
                || home.join("local/Jian/storage/v1").exists(),
            "production storage root was not created under the child HOME"
        );
    }

    #[test]
    fn storage_subprocess_child() {
        let Ok(spec) = std::env::var("JIAN_STORAGE_SUBPROC_MODE") else {
            return;
        };
        let (role, mode) = spec.split_once(':').expect("role:mode");
        let source =
            std::path::PathBuf::from(std::env::var("JIAN_STORAGE_SUBPROC_SOURCE").expect("source"));
        let storage_mode = match mode {
            "dev" => StorageMode::Dev,
            "player" => StorageMode::Player,
            other => panic!("unknown storage mode {other}"),
        };
        let schema = doc(&["storage"], "app.subproc");
        let policy = trusted_local_source_policy(&schema);
        let initial = prepare_initial_storage_with_trust(&source, storage_mode, &schema, &policy)
            .expect("storage metadata");
        assert!(initial.session.is_active(), "child session active");
        match role {
            "writer" => {
                let host = host_from_initial(&schema, Some(initial));
                run_set(&host, json!([{"storage_set": {"answer": "42"}}]));
                assert_eq!(eval_storage(&host, "answer"), json!(42));
                drop(host);
            }
            "reader" => {
                assert_eq!(
                    initial
                        .snapshot
                        .as_ref()
                        .and_then(|snapshot| snapshot.entries.get("answer")),
                    Some(&json!(42))
                );
                let mut rt =
                    Runtime::new_from_document_with_viewport(schema.clone(), (320.0, 240.0))
                        .unwrap();
                install_initial_storage(&mut rt, Some(&initial));
                assert_eq!(
                    Expression::compile("$storage.answer")
                        .unwrap()
                        .eval(&rt.state, None, None)
                        .0
                         .0,
                    json!(42),
                    "first-frame runtime state must read process A storage"
                );
                rt.build_layout((320.0, 240.0)).unwrap();
                rt.rebuild_spatial();
                let host =
                    finalize_desktop_services(DesktopHost::new(rt, "assembly"), Some(initial));
                assert_eq!(eval_storage(&host, "answer"), json!(42));
                drop(host);
            }
            other => panic!("unknown role {other}"),
        }
    }
}
