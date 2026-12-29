//! Host trust policy for document-declared capabilities.
//!
//! A document declaration is necessary but not sufficient: external hosts
//! can authorize only the capabilities explicitly granted by the user or
//! by a trusted local-source decision. Hot reload can declare new
//! capabilities, but they remain denied until explicitly authorized.

use jian_core::capability::{from_schema_capability, Capability, CapabilityTrust};
use jian_ops_schema::document::PenDocument;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
struct Listeners {
    stores: Vec<Weak<crate::services::PersistentStorage>>,
    wake: Vec<Weak<dyn Fn() + Send + Sync>>,
}

pub fn declared_capabilities(schema: &PenDocument) -> HashSet<Capability> {
    schema
        .app
        .as_ref()
        .and_then(|app| app.capabilities.as_ref())
        .map(|caps| caps.iter().copied().map(from_schema_capability).collect())
        .unwrap_or_default()
}

pub fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::Storage => "storage",
        Capability::Network => "network",
        Capability::Camera => "camera",
        Capability::Microphone => "microphone",
        Capability::Location => "location",
        Capability::Notifications => "notifications",
        Capability::Clipboard => "clipboard",
        Capability::Biometric => "biometric",
        Capability::FileSystem => "file_system",
        Capability::Haptic => "haptic",
        #[cfg(feature = "dev-asp")]
        Capability::Automation(_) => "automation",
    }
}

#[derive(Default, Clone)]
pub struct HostTrustPolicy {
    authorized: Arc<Mutex<HashSet<Capability>>>,
    listeners: Arc<Mutex<Listeners>>,
}

impl HostTrustPolicy {
    /// User explicitly opened this local document: its initial declared
    /// capabilities are authorized, and nothing added later is implied.
    pub fn trusted_local_source(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        Self {
            authorized: Arc::new(Mutex::new(capabilities.into_iter().collect())),
            ..Self::default()
        }
    }

    pub fn untrusted() -> Self {
        Self::default()
    }

    pub fn authorizes(&self, capability: Capability) -> bool {
        self.authorized
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(&capability)
    }

    pub fn authorize(&self, capabilities: impl IntoIterator<Item = Capability>) {
        self.authorized
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .extend(capabilities);
    }

    pub fn revoke(&self, capability: Capability) {
        let mut authorized = self.authorized.lock().unwrap_or_else(|e| e.into_inner());
        authorized.remove(&capability);
        if capability != Capability::Storage {
            return;
        }
        let mut listeners = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
        let stores = std::mem::take(&mut listeners.stores);
        let wake: Vec<_> = listeners.wake.iter().filter_map(Weak::upgrade).collect();
        drop(listeners);
        drop(authorized);
        for store in stores.into_iter().filter_map(|store| store.upgrade()) {
            store.close();
        }
        for notify in wake {
            notify();
        }
    }

    pub(crate) fn track_storage(&self, storage: &Arc<crate::services::PersistentStorage>) {
        let authorized = self.authorized.lock().unwrap_or_else(|e| e.into_inner());
        if !authorized.contains(&Capability::Storage) {
            drop(authorized);
            storage.close();
            return;
        }
        let mut listeners = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
        listeners.stores.retain(|store| store.strong_count() != 0);
        listeners.stores.push(Arc::downgrade(storage));
    }

    pub(crate) fn wake_on_revoke(&self, notify: &Arc<dyn Fn() + Send + Sync>) {
        let mut listeners = self.listeners.lock().unwrap_or_else(|e| e.into_inner());
        listeners.wake.retain(|wake| wake.strong_count() != 0);
        listeners.wake.push(Arc::downgrade(notify));
    }

    /// Capabilities declared by `schema` that this policy still denies.
    pub fn denied_for_schema(&self, schema: &PenDocument) -> Vec<Capability> {
        let mut denied: Vec<_> = declared_capabilities(schema)
            .into_iter()
            .filter(|capability| !self.authorizes(*capability))
            .collect();
        denied.sort_by_key(|capability| capability_name(*capability));
        denied
    }
}

impl CapabilityTrust for HostTrustPolicy {
    fn is_capability_authorized(&self, capability: Capability) -> bool {
        self.authorizes(capability)
    }
}
