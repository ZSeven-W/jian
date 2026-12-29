//! Snapshot encoding, validation and atomic replacement.

use super::{
    io_error, reject_symlink, StorageError, StorageLimits, Worker, SNAPSHOT_FILE, TEMP_COUNTER,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

const SNAPSHOT_VERSION: u32 = 1;

#[derive(Serialize)]
struct SnapshotFile<'a> {
    version: u32,
    entries: &'a BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct SnapshotFileOwned {
    entries: BTreeMap<String, Value>,
}

pub(super) fn load_snapshot(
    path: &Path,
    limits: &StorageLimits,
) -> Result<BTreeMap<String, Value>, StorageError> {
    reject_symlink(path, "snapshot file")?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(io_error("open snapshot", error)),
    };
    let metadata = file
        .metadata()
        .map_err(|error| io_error("stat snapshot", error))?;
    if metadata.len() > limits.max_partition_bytes as u64 {
        return Err(StorageError::LimitExceeded(
            "snapshot exceeds partition byte limit".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(limits.max_partition_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error("read snapshot", error))?;
    if bytes.len() > limits.max_partition_bytes {
        return Err(StorageError::LimitExceeded(
            "snapshot exceeds partition byte limit".into(),
        ));
    }
    let raw: Value = serde_json::from_slice(&bytes)
        .map_err(|_| StorageError::Corrupted("snapshot is not valid JSON".into()))?;
    let version = raw
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| StorageError::Corrupted("snapshot lacks a numeric version".into()))?;
    if version > SNAPSHOT_VERSION as u64 {
        return Err(StorageError::FutureVersion(version));
    }
    if version != SNAPSHOT_VERSION as u64 {
        return Err(StorageError::Corrupted(
            "unsupported snapshot version".into(),
        ));
    }
    let parsed: SnapshotFileOwned = serde_json::from_value(raw)
        .map_err(|_| StorageError::Corrupted("snapshot structure is invalid".into()))?;
    for key in parsed.entries.keys() {
        if key.len() > limits.max_key_bytes {
            return Err(StorageError::Corrupted(
                "snapshot contains an oversized key".into(),
            ));
        }
    }
    Ok(parsed.entries)
}

fn sync_parent_dir(dir: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    {
        let handle =
            File::open(dir).map_err(|error| io_error("open partition directory", error))?;
        handle
            .sync_all()
            .map_err(|error| io_error("sync partition directory", error))?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

impl Worker {
    pub(super) fn commit(
        &mut self,
        candidate: BTreeMap<String, Value>,
    ) -> Result<(), StorageError> {
        let bytes = serde_json::to_vec(&SnapshotFile {
            version: SNAPSHOT_VERSION,
            entries: &candidate,
        })
        .map_err(|_| StorageError::Io("serialize snapshot".into()))?;
        if bytes.len() > self.limits.max_partition_bytes {
            return Err(StorageError::LimitExceeded(
                "snapshot exceeds partition byte limit".into(),
            ));
        }
        reject_symlink(&self.snapshot_path, "snapshot file")?;
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = self.dir.join(format!(
            "{SNAPSHOT_FILE}.tmp.{}.{sequence}",
            std::process::id()
        ));
        reject_symlink(&temp_path, "temporary snapshot")?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|error| io_error("create temporary snapshot", error))?;
        #[cfg(test)]
        if let Some(pause) = self.hooks.during_write.take() {
            pause();
        }

        let write_result = (|| -> Result<(), StorageError> {
            if self.faults.fail_write {
                let partial = bytes.len() / 2;
                file.write_all(&bytes[..partial])
                    .map_err(|error| io_error("write temporary snapshot", error))?;
                return Err(StorageError::Io("injected write failure".into()));
            }
            file.write_all(&bytes)
                .map_err(|error| io_error("write temporary snapshot", error))?;
            file.flush()
                .map_err(|error| io_error("flush temporary snapshot", error))?;
            Ok(())
        })();
        if let Err(error) = write_result {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
        if self.faults.fail_sync_file {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(StorageError::Io("injected file sync failure".into()));
        }
        if let Err(error) = file.sync_all() {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(io_error("sync temporary snapshot", error));
        }
        drop(file);
        if self.faults.fail_replace {
            let _ = fs::remove_file(&temp_path);
            return Err(StorageError::Io("injected replace failure".into()));
        }
        if let Err(error) = fs::rename(&temp_path, &self.snapshot_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(io_error("replace snapshot", error));
        }
        let sync_result = if self.faults.fail_sync_parent {
            Err(StorageError::Io("injected parent sync failure".into()))
        } else {
            sync_parent_dir(&self.dir)
        };
        if let Err(error) = sync_result {
            let _ = error;
            return match load_snapshot(&self.snapshot_path, &self.limits) {
                Ok(committed) => {
                    self.entries = committed;
                    Err(StorageError::DurabilityUnconfirmed(
                        "snapshot replaced but durability is unconfirmed".into(),
                    ))
                }
                Err(load_error) => Err(load_error),
            };
        }
        self.entries = candidate;
        Ok(())
    }
}
