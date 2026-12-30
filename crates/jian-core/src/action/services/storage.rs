use super::ServiceError;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::BTreeMap;

#[async_trait(?Send)]
pub trait StorageBackend {
    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError>;
    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError>;
    async fn delete(&self, key: &str) -> Result<(), ServiceError>;
    async fn clear(&self) -> Result<(), ServiceError>;
    async fn keys(&self) -> Result<Vec<String>, ServiceError>;

    /// Backends with a serial worker should read all entries in one request.
    async fn snapshot(&self) -> Result<BTreeMap<String, Value>, ServiceError> {
        let mut entries = BTreeMap::new();
        for key in self.keys().await? {
            if let Some(value) = self.get(&key).await? {
                entries.insert(key, value);
            }
        }
        Ok(entries)
    }

    fn is_closed(&self) -> bool {
        false
    }
}

/// A later commit may have reached the mirror while this read was pending.
/// Retry at the new revision instead of replacing a newer value with stale data.
pub(crate) async fn read_all_entries(
    backend: &dyn StorageBackend,
    state: &crate::state::StateGraph,
) -> Result<BTreeMap<String, Value>, ServiceError> {
    loop {
        let revision = state.storage_cache.scope_version.get();
        let entries = backend.snapshot().await?;
        if backend.is_closed() {
            return Err(ServiceError("storage_unavailable: storage closed".into()));
        }
        if revision == state.storage_cache.scope_version.get() {
            return Ok(entries);
        }
    }
}
