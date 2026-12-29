//! Desktop persistent-storage session metadata and runtime installation.

use crate::services::storage_persistent::{
    default_storage_root, PersistentStorage, PersistentStorageHandle, PersistentStorageOptions,
    StorageError, StorageFaults, StorageLimits, StorageMode, StorageScope, StorageSnapshot,
};
use jian_core::Runtime;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
pub struct DesktopStorageSession {
    pub mode: StorageMode,
    pub source: PathBuf,
    pub root: PathBuf,
    pub app_id: String,
    pub backend: Option<Arc<PersistentStorage>>,
}

impl DesktopStorageSession {
    pub fn metadata(mode: StorageMode, source: PathBuf, root: PathBuf) -> Self {
        let source = std::fs::canonicalize(&source).unwrap_or(source);
        Self {
            mode,
            source,
            root,
            app_id: String::new(),
            backend: None,
        }
    }

    pub fn open(
        mode: StorageMode,
        source: impl AsRef<std::path::Path>,
        app_id: &str,
        root: Option<PathBuf>,
    ) -> Result<(Self, StorageSnapshot), StorageError> {
        let scope = StorageScope::new(mode, source.as_ref(), app_id)?;
        let root = match root {
            Some(root) => root,
            None => default_storage_root()?,
        };
        let canonical_source = scope.source().to_path_buf();
        let (backend, snapshot) = PersistentStorage::open(PersistentStorageOptions {
            root: root.clone(),
            scope,
            limits: StorageLimits::default(),
            faults: StorageFaults::default(),
            queue_capacity: 64,
        })?;
        Ok((
            Self {
                mode,
                source: canonical_source,
                root,
                app_id: app_id.to_owned(),
                backend: Some(backend),
            },
            snapshot,
        ))
    }

    pub fn reopen(&self, app_id: &str) -> Result<(Self, StorageSnapshot), StorageError> {
        Self::open(self.mode, &self.source, app_id, Some(self.root.clone()))
    }

    pub fn is_active(&self) -> bool {
        self.backend
            .as_ref()
            .is_some_and(|backend| !backend.is_closed())
    }

    pub fn attach_runtime(&self, runtime: &mut Runtime) {
        if let Some(backend) = self.backend.as_ref() {
            runtime.storage = Rc::new(PersistentStorageHandle(backend.clone()));
            runtime.set_full_storage_mirror(true);
        }
    }

    pub fn seed_snapshot(runtime: &mut Runtime, snapshot: &StorageSnapshot) {
        runtime.state.replace_storage(&snapshot.entries);
    }

    /// Stop accepting/committing queued requests and release the partition
    /// lock. Safe to call through a shared handle even if temporary clones
    /// still exist; clears the active app id so a later grant binds anew.
    pub fn close_backend(&mut self) {
        if let Some(backend) = self.backend.take() {
            backend.close();
        }
        self.app_id.clear();
    }
}
