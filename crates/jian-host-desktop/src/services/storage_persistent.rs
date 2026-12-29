//! Durable, application-scoped desktop storage backend.
//!
//! A partition is identified by the desktop mode (dev/player), the
//! canonicalized document source path, and the document's `app.id`. It is
//! stored as a bounded single-file JSON snapshot guarded by an OS file lock
//! and written through a background worker thread with atomic replace.

use async_trait::async_trait;
use futures::channel::oneshot;
use jian_core::action::services::{ServiceError, StorageBackend};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

mod snapshot;
use snapshot::load_snapshot;

const SNAPSHOT_FILE: &str = "snapshot.json";
const LOCK_FILE: &str = "storage.lock";
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Which desktop entry owns this partition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageMode {
    Dev,
    Player,
}

impl StorageMode {
    fn as_str(self) -> &'static str {
        match self {
            StorageMode::Dev => "dev",
            StorageMode::Player => "player",
        }
    }
}

/// Explicit storage identity. A blank `app.id` is rejected rather than
/// falling back to a shared default directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageScope {
    mode: StorageMode,
    source: PathBuf,
    app_id: String,
    digest: String,
}

impl StorageScope {
    pub fn new(
        mode: StorageMode,
        source: impl AsRef<Path>,
        app_id: &str,
    ) -> Result<Self, StorageError> {
        if app_id.trim().is_empty() {
            return Err(StorageError::InvalidScope(
                "storage requires a non-empty app.id".into(),
            ));
        }
        let canonical = fs::canonicalize(source.as_ref()).map_err(|error| {
            StorageError::InvalidScope(format!(
                "cannot normalize document source ({})",
                error.kind()
            ))
        })?;
        let digest = partition_digest(mode, &canonical, app_id);
        Ok(Self {
            mode,
            source: canonical,
            app_id: app_id.to_owned(),
            digest,
        })
    }

    pub fn mode(&self) -> StorageMode {
        self.mode
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }
}

fn partition_digest(mode: StorageMode, canonical_source: &Path, app_id: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"jian-storage-partition-v1\0");
    hasher.update(mode.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(&path_identity_bytes(canonical_source));
    hasher.update(b"\0");
    hasher.update(app_id.as_bytes());
    hasher.finalize().to_hex().to_string()
}

#[cfg(unix)]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn path_identity_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().as_bytes().to_vec()
}

/// Centralized adjustable storage limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageLimits {
    pub max_partition_bytes: usize,
    pub max_key_bytes: usize,
}

impl Default for StorageLimits {
    fn default() -> Self {
        Self {
            max_partition_bytes: 4 * 1024 * 1024,
            max_key_bytes: 256,
        }
    }
}

/// Failure injection points used by deterministic tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StorageFaults {
    pub fail_write: bool,
    pub fail_sync_file: bool,
    pub fail_replace: bool,
    pub fail_sync_parent: bool,
}

/// Configuration for opening a partition. `root` is the user data root
/// (for example Application Support in production or a temp dir in tests).
#[derive(Debug, Clone)]
pub struct PersistentStorageOptions {
    pub root: PathBuf,
    pub scope: StorageScope,
    pub limits: StorageLimits,
    pub faults: StorageFaults,
    pub queue_capacity: usize,
}

/// The confirmed snapshot returned when a partition is opened.
#[derive(Debug, Clone)]
pub struct StorageSnapshot {
    pub entries: BTreeMap<String, Value>,
    pub read_at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    Busy,
    Io(String),
    LimitExceeded(String),
    Corrupted(String),
    FutureVersion(u64),
    InvalidScope(String),
    InvalidKey(String),
    Unavailable(String),
    DurabilityUnconfirmed(String),
}

impl StorageError {
    pub fn code(&self) -> &'static str {
        match self {
            StorageError::Busy => "storage_busy",
            StorageError::Io(_) => "storage_io",
            StorageError::LimitExceeded(_) => "storage_limit",
            StorageError::Corrupted(_) => "storage_corrupted",
            StorageError::FutureVersion(_) => "storage_future_version",
            StorageError::InvalidScope(_) => "storage_invalid_scope",
            StorageError::InvalidKey(_) => "storage_invalid_key",
            StorageError::Unavailable(_) => "storage_unavailable",
            StorageError::DurabilityUnconfirmed(_) => "storage_unconfirmed",
        }
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::Busy => write!(formatter, "storage_busy"),
            StorageError::Io(detail)
            | StorageError::LimitExceeded(detail)
            | StorageError::Corrupted(detail)
            | StorageError::InvalidScope(detail)
            | StorageError::InvalidKey(detail)
            | StorageError::Unavailable(detail)
            | StorageError::DurabilityUnconfirmed(detail) => {
                write!(formatter, "{}: {detail}", self.code())
            }
            StorageError::FutureVersion(version) => {
                write!(formatter, "storage_future_version: {version}")
            }
        }
    }
}

impl std::error::Error for StorageError {}

impl From<StorageError> for ServiceError {
    fn from(error: StorageError) -> Self {
        ServiceError(error.to_string())
    }
}

fn io_error(operation: &str, error: io::Error) -> StorageError {
    StorageError::Io(format!("{operation}: {}", error.kind()))
}

/// Platform default user data root. Callers must only invoke this after
/// storage capability authorization.
pub fn default_storage_root() -> Result<PathBuf, StorageError> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| StorageError::Unavailable("HOME is not set".into()))?;
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support"));
    }
    #[cfg(windows)]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .ok_or_else(|| StorageError::Unavailable("LOCALAPPDATA is not set".into()))?;
        return Ok(PathBuf::from(base));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg));
        }
        let home = std::env::var_os("HOME")
            .ok_or_else(|| StorageError::Unavailable("HOME is not set".into()))?;
        return Ok(PathBuf::from(home).join(".local").join("share"));
    }
    #[allow(unreachable_code)]
    Err(StorageError::Unavailable(
        "no user data directory on this platform".into(),
    ))
}

pub fn partition_dir_for(root: &Path, scope: &StorageScope) -> PathBuf {
    root.join("Jian")
        .join("storage")
        .join("v1")
        .join(scope.mode.as_str())
        .join(scope.digest())
}

fn reject_symlink(path: &Path, label: &str) -> Result<(), StorageError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(StorageError::Unavailable(
            format!("{label} symlink rejected"),
        )),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_error("inspect path", error)),
    }
}

fn ensure_partition_dir(dir: &Path) -> Result<(), StorageError> {
    if let Ok(metadata) = fs::symlink_metadata(dir) {
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(StorageError::Unavailable(
                "partition path is not a plain directory".into(),
            ));
        }
    } else {
        fs::create_dir_all(dir).map_err(|error| io_error("create partition", error))?;
    }
    reject_symlink(dir, "partition")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|error| io_error("set partition permissions", error))?;
    }
    Ok(())
}

fn open_lock_file(dir: &Path) -> Result<File, StorageError> {
    let path = dir.join(LOCK_FILE);
    reject_symlink(&path, "lock file")?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|error| io_error("open lock file", error))?;
    reject_symlink(&path, "lock file")?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(StorageError::Busy),
        Err(std::fs::TryLockError::Error(error)) => Err(io_error("lock partition", error)),
    }
}

#[cfg(test)]
#[derive(Default)]
struct WorkerHooks {
    before_start: Option<Box<dyn FnOnce() + Send>>,
    during_write: Option<Box<dyn FnOnce() + Send>>,
}

struct Worker {
    #[cfg(test)]
    hooks: WorkerHooks,
    entries: BTreeMap<String, Value>,
    dir: PathBuf,
    snapshot_path: PathBuf,
    limits: StorageLimits,
    faults: StorageFaults,
    _lock: File,
}

enum Request {
    Get {
        key: String,
        reply: oneshot::Sender<Result<Option<Value>, StorageError>>,
    },
    Set {
        key: String,
        value: Value,
        reply: oneshot::Sender<Result<(), StorageError>>,
    },
    Delete {
        key: String,
        reply: oneshot::Sender<Result<(), StorageError>>,
    },
    Clear {
        reply: oneshot::Sender<Result<(), StorageError>>,
    },
    Keys {
        reply: oneshot::Sender<Result<Vec<String>, StorageError>>,
    },
    Snapshot {
        reply: oneshot::Sender<Result<StorageSnapshot, StorageError>>,
    },
}

impl Request {
    /// A queued job whose caller future/oneshot receiver has been dropped was
    /// never started and must not mutate the partition.
    fn is_canceled(&self) -> bool {
        match self {
            Request::Get { reply, .. } => reply.is_canceled(),
            Request::Set { reply, .. } => reply.is_canceled(),
            Request::Delete { reply, .. } => reply.is_canceled(),
            Request::Clear { reply } => reply.is_canceled(),
            Request::Keys { reply } => reply.is_canceled(),
            Request::Snapshot { reply } => reply.is_canceled(),
        }
    }
}

impl Worker {
    fn check_key(&self, key: &str) -> Result<(), StorageError> {
        if key.len() > self.limits.max_key_bytes {
            return Err(StorageError::InvalidKey(format!(
                "key exceeds {} bytes",
                self.limits.max_key_bytes
            )));
        }
        Ok(())
    }

    fn handle(&mut self, request: Request, in_flight: &AtomicBool) {
        // Sending the reply can wake a caller that immediately closes and
        // reopens the partition. Publish idle first so close() joins the
        // worker and releases the lock once the I/O has finished.
        fn finish<T>(in_flight: &AtomicBool, reply: oneshot::Sender<T>, result: T) {
            in_flight.store(false, Ordering::SeqCst);
            let _ = reply.send(result);
        }

        match request {
            Request::Get { key, reply } => {
                let result = self
                    .check_key(&key)
                    .map(|()| self.entries.get(&key).cloned());
                finish(in_flight, reply, result);
            }
            Request::Set { key, value, reply } => {
                let result = if let Err(error) = self.check_key(&key) {
                    Err(error)
                } else {
                    let mut candidate = self.entries.clone();
                    candidate.insert(key, value);
                    self.commit(candidate)
                };
                finish(in_flight, reply, result);
            }
            Request::Delete { key, reply } => {
                let result = if let Err(error) = self.check_key(&key) {
                    Err(error)
                } else if !self.entries.contains_key(&key) {
                    Ok(())
                } else {
                    let mut candidate = self.entries.clone();
                    candidate.remove(&key);
                    self.commit(candidate)
                };
                finish(in_flight, reply, result);
            }
            Request::Clear { reply } => {
                let result = if self.entries.is_empty() {
                    Ok(())
                } else {
                    self.commit(BTreeMap::new())
                };
                finish(in_flight, reply, result);
            }
            Request::Keys { reply } => {
                finish(in_flight, reply, Ok(self.entries.keys().cloned().collect()));
            }
            Request::Snapshot { reply } => {
                let snapshot = StorageSnapshot {
                    entries: self.entries.clone(),
                    read_at: SystemTime::now(),
                };
                finish(in_flight, reply, Ok(snapshot));
            }
        }
    }

    fn run(
        mut self,
        receiver: std::sync::mpsc::Receiver<Request>,
        in_flight: Arc<AtomicBool>,
        closed: Arc<AtomicBool>,
    ) {
        while let Ok(request) = receiver.recv() {
            // Publish the claim before checking revocation. With close()'s
            // matching SeqCst operations, either we see closed or close()
            // sees an active worker and avoids joining it during I/O.
            in_flight.store(true, Ordering::SeqCst);
            #[cfg(test)]
            if let Some(pause) = self.hooks.before_start.take() {
                pause();
            }
            if closed.load(Ordering::SeqCst) || request.is_canceled() {
                in_flight.store(false, Ordering::SeqCst);
                continue;
            }
            self.handle(request, &in_flight);
        }
    }
}

/// Handle to a durable partition. All operations are serialized on a
/// background worker thread and reply only after a confirmed commit.
pub struct PersistentStorage {
    sender: Mutex<Option<SyncSender<Request>>>,
    join: Mutex<Option<JoinHandle<()>>>,
    in_flight: Arc<AtomicBool>,
    closed: Arc<AtomicBool>,
    partition_dir: PathBuf,
}

impl PersistentStorage {
    pub fn open(
        options: PersistentStorageOptions,
    ) -> Result<(Arc<Self>, StorageSnapshot), StorageError> {
        let dir = partition_dir_for(&options.root, &options.scope);
        ensure_partition_dir(&dir)?;
        let lock = open_lock_file(&dir)?;
        let snapshot_path = dir.join(SNAPSHOT_FILE);
        let entries = load_snapshot(&snapshot_path, &options.limits)?;
        let snapshot = StorageSnapshot {
            entries: entries.clone(),
            read_at: SystemTime::now(),
        };
        let capacity = options.queue_capacity.max(1);
        let (sender, receiver) = sync_channel(capacity);
        let worker = Worker {
            #[cfg(test)]
            hooks: WorkerHooks::default(),
            entries,
            dir: dir.clone(),
            snapshot_path,
            limits: options.limits,
            faults: options.faults,
            _lock: lock,
        };
        let in_flight = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let worker_in_flight = in_flight.clone();
        let worker_closed = closed.clone();
        let join = std::thread::Builder::new()
            .name("jian-desktop-storage".into())
            .spawn(move || worker.run(receiver, worker_in_flight, worker_closed))
            .map_err(|error| io_error("spawn storage worker", error))?;
        Ok((
            Arc::new(Self {
                sender: Mutex::new(Some(sender)),
                join: Mutex::new(Some(join)),
                in_flight,
                closed,
                partition_dir: dir,
            }),
            snapshot,
        ))
    }

    pub fn open_in(
        root: &Path,
        mode: StorageMode,
        source: impl AsRef<Path>,
        app_id: &str,
    ) -> Result<(Arc<Self>, StorageSnapshot), StorageError> {
        let scope = StorageScope::new(mode, source, app_id)?;
        Self::open(PersistentStorageOptions {
            root: root.to_path_buf(),
            scope,
            limits: StorageLimits::default(),
            faults: StorageFaults::default(),
            queue_capacity: 64,
        })
    }

    pub fn partition_dir(&self) -> &Path {
        &self.partition_dir
    }

    fn submit(&self, request: Request) -> Result<(), StorageError> {
        let guard = self.sender.lock().expect("storage sender lock");
        let sender = guard
            .as_ref()
            .ok_or_else(|| StorageError::Unavailable("storage is closed".into()))?;
        match sender.try_send(request) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(StorageError::Busy),
            Err(TrySendError::Disconnected(_)) => {
                Err(StorageError::Unavailable("storage worker stopped".into()))
            }
        }
    }

    async fn request<T, F>(&self, build: F) -> Result<T, StorageError>
    where
        F: FnOnce(oneshot::Sender<Result<T, StorageError>>) -> Request,
    {
        let (sender, receiver) = oneshot::channel();
        self.submit(build(sender))?;
        let result = receiver
            .await
            .map_err(|_| StorageError::Unavailable("storage worker dropped request".into()))?;
        if self.is_closed() {
            return Err(StorageError::Unavailable("storage is closed".into()));
        }
        result
    }

    /// Read a freshly confirmed snapshot from the worker.
    ///
    /// The single FIFO worker makes this a boundary request: all mutating
    /// requests accepted before this call have either been confirmed,
    /// committed-with-unconfirmed-durability, or skipped (canceled before
    /// start) before the snapshot reply is produced.
    pub async fn read_snapshot(&self) -> Result<StorageSnapshot, StorageError> {
        self.request(|reply| Request::Snapshot { reply }).await
    }
}

impl PersistentStorage {
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Stop accepting and committing queued requests, skip any queued jobs
    /// that have not started, and release the partition lock. Safe to call
    /// through an `Arc` while other handles still exist (for example when the
    /// host revokes storage while startup objects keep a temporary clone).
    ///
    /// Idle workers are joined so the lock is released before this returns.
    /// If file I/O is already in flight, the worker is detached instead of
    /// blocking the UI thread; it finishes that one operation and releases
    /// the lock on exit.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(mut sender) = self.sender.lock() {
            let _ = sender.take();
        }
        let handle = self.join.lock().ok().and_then(|mut guard| guard.take());
        if let Some(handle) = handle {
            // A custom waker can drop the last handle inline during send.
            if self.in_flight.load(Ordering::SeqCst)
                || handle.thread().id() == std::thread::current().id()
            {
                drop(handle);
            } else {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for PersistentStorage {
    fn drop(&mut self) {
        self.close();
    }
}

#[async_trait(?Send)]
impl StorageBackend for PersistentStorage {
    fn is_closed(&self) -> bool {
        PersistentStorage::is_closed(self)
    }

    async fn snapshot(&self) -> Result<BTreeMap<String, Value>, ServiceError> {
        Ok(self.read_snapshot().await?.entries)
    }

    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError> {
        let key = key.to_owned();
        self.request(|reply| Request::Get { key, reply })
            .await
            .map_err(ServiceError::from)
    }

    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError> {
        let key = key.to_owned();
        self.request(|reply| Request::Set { key, value, reply })
            .await
            .map_err(ServiceError::from)
    }

    async fn delete(&self, key: &str) -> Result<(), ServiceError> {
        let key = key.to_owned();
        self.request(|reply| Request::Delete { key, reply })
            .await
            .map_err(ServiceError::from)
    }

    async fn clear(&self) -> Result<(), ServiceError> {
        self.request(|reply| Request::Clear { reply })
            .await
            .map_err(ServiceError::from)
    }

    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        self.request(|reply| Request::Keys { reply })
            .await
            .map_err(ServiceError::from)
    }
}

/// Shared handle wrapper so the runtime can hold the persistent backend
/// without cloning the worker or duplicating the partition lock.
#[derive(Clone)]
pub struct PersistentStorageHandle(pub Arc<PersistentStorage>);

#[async_trait(?Send)]
impl StorageBackend for PersistentStorageHandle {
    fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    async fn snapshot(&self) -> Result<BTreeMap<String, Value>, ServiceError> {
        self.0.snapshot().await
    }

    async fn get(&self, key: &str) -> Result<Option<Value>, ServiceError> {
        self.0.get(key).await
    }
    async fn set(&self, key: &str, value: Value) -> Result<(), ServiceError> {
        self.0.set(key, value).await
    }
    async fn delete(&self, key: &str) -> Result<(), ServiceError> {
        self.0.delete(key).await
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        self.0.clear().await
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        self.0.keys().await
    }
}

/// Explicit unavailable backend used after startup open failures. The
/// original error stays diagnosable while unrelated document features run.
pub struct UnavailableStorage {
    message: String,
}

impl UnavailableStorage {
    pub fn new(error: impl Into<String>) -> Self {
        Self {
            message: error.into(),
        }
    }
}

#[async_trait(?Send)]
impl StorageBackend for UnavailableStorage {
    async fn get(&self, _: &str) -> Result<Option<Value>, ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn set(&self, _: &str, _: Value) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn delete(&self, _: &str) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn clear(&self) -> Result<(), ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
    async fn keys(&self) -> Result<Vec<String>, ServiceError> {
        Err(ServiceError(self.message.clone()))
    }
}

#[cfg(test)]
mod worker_tests;
