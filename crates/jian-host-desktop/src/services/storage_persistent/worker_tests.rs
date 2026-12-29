use super::*;
use futures::executor::block_on;
use serde_json::json;
use std::time::{Duration, Instant};

fn unique_dir(label: &str) -> PathBuf {
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "jian-storage-worker-{label}-{}-{sequence}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn canceled_queued_write_is_skipped_before_commit_and_snapshot_is_a_boundary() {
    let dir = unique_dir("canceled");
    let lock = open_lock_file(&dir).unwrap();
    let worker = Worker {
        hooks: WorkerHooks::default(),
        entries: BTreeMap::new(),
        dir: dir.clone(),
        snapshot_path: dir.join(SNAPSHOT_FILE),
        limits: StorageLimits::default(),
        faults: StorageFaults::default(),
        _lock: lock,
    };
    let (sender, receiver) = sync_channel(8);
    let in_flight = Arc::new(AtomicBool::new(false));
    let worker_flag = in_flight.clone();
    let closed = Arc::new(AtomicBool::new(false));
    let worker_closed = closed.clone();
    let handle = std::thread::spawn(move || worker.run(receiver, worker_flag, worker_closed));

    let (canceled_tx, canceled_rx) = oneshot::channel();
    drop(canceled_rx);
    sender
        .send(Request::Set {
            key: "canceled".into(),
            value: json!("never"),
            reply: canceled_tx,
        })
        .unwrap();

    let (set_tx, set_rx) = oneshot::channel();
    sender
        .send(Request::Set {
            key: "kept".into(),
            value: json!(1),
            reply: set_tx,
        })
        .unwrap();
    block_on(set_rx).unwrap().unwrap();

    let (canceled_again_tx, canceled_again_rx) = oneshot::channel();
    drop(canceled_again_rx);
    sender
        .send(Request::Set {
            key: "kept".into(),
            value: json!("overwritten-by-canceled"),
            reply: canceled_again_tx,
        })
        .unwrap();

    let (snapshot_tx, snapshot_rx) = oneshot::channel();
    sender
        .send(Request::Snapshot { reply: snapshot_tx })
        .unwrap();
    let snapshot = block_on(snapshot_rx).unwrap().unwrap();
    assert_eq!(snapshot.entries.get("kept"), Some(&json!(1)));
    assert!(!snapshot.entries.contains_key("canceled"));

    let persisted = load_snapshot(&dir.join(SNAPSHOT_FILE), &StorageLimits::default()).unwrap();
    assert_eq!(persisted.get("kept"), Some(&json!(1)));
    assert!(!persisted.contains_key("canceled"));

    drop(sender);
    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn close_skips_a_dequeued_write_before_it_starts() {
    close_while_paused(false);
}

#[test]
fn close_does_not_wait_for_a_write_already_in_progress() {
    close_while_paused(true);
}

fn close_while_paused(during_write: bool) {
    use std::sync::{mpsc, Barrier};

    let dir = tempfile::tempdir().unwrap();
    let snapshot = dir.path().join(SNAPSHOT_FILE);
    let (paused_tx, paused_rx) = mpsc::channel();
    let resume = Arc::new(Barrier::new(2));
    let worker_resume = resume.clone();
    let pause = Box::new(move || {
        paused_tx.send(()).unwrap();
        worker_resume.wait();
    });
    let mut hooks = WorkerHooks::default();
    if during_write {
        hooks.during_write = Some(pause);
    } else {
        hooks.before_start = Some(pause);
    }
    let worker = Worker {
        hooks,
        entries: BTreeMap::new(),
        dir: dir.path().to_owned(),
        snapshot_path: snapshot.clone(),
        limits: StorageLimits::default(),
        faults: StorageFaults::default(),
        _lock: open_lock_file(dir.path()).unwrap(),
    };
    let (sender, receiver) = sync_channel(2);
    let in_flight = Arc::new(AtomicBool::new(false));
    let closed = Arc::new(AtomicBool::new(false));
    let worker_flag = in_flight.clone();
    let worker_closed = closed.clone();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        worker.run(receiver, worker_flag, worker_closed);
        done_tx.send(()).unwrap();
    });
    let storage = PersistentStorage {
        sender: Mutex::new(Some(sender)),
        join: Mutex::new(Some(handle)),
        in_flight,
        closed,
        partition_dir: dir.path().to_owned(),
    };
    let submit = |value: i32| {
        let (reply, result) = oneshot::channel();
        storage
            .submit(Request::Set {
                key: "answer".into(),
                value: json!(value),
                reply,
            })
            .unwrap();
        result
    };
    let first = submit(1);
    let timeout = Duration::from_secs(5);
    paused_rx.recv_timeout(timeout).unwrap();
    let queued = submit(2);
    let (closed_tx, closed_rx) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        storage.close();
        closed_tx.send(()).unwrap();
    });
    // The worker cannot finish until released. The timeout only bounds
    // a regression that joins the worker on the calling thread.
    let returned = closed_rx.recv_timeout(timeout);
    resume.wait();
    closer.join().unwrap();
    done_rx.recv_timeout(timeout).unwrap();
    returned.expect("close waited for the paused worker");
    assert!(block_on(queued).is_err());
    if during_write {
        block_on(first).unwrap().unwrap();
        let saved = load_snapshot(&snapshot, &StorageLimits::default()).unwrap();
        assert_eq!(saved.get("answer"), Some(&json!(1)));
    } else {
        assert!(block_on(first).is_err());
        assert!(!snapshot.exists());
    }
}

#[test]
fn drop_of_last_handle_does_not_block_while_worker_io_is_in_flight() {
    let dir = unique_dir("busy-drop");
    let lock = open_lock_file(&dir).unwrap();
    let (sender, receiver) = sync_channel(1);
    let worker_dir = dir.clone();
    let worker = std::thread::spawn(move || {
        let _receiver = receiver;
        let _lock = lock;
        let _ = worker_dir;
        std::thread::sleep(Duration::from_millis(150));
    });
    let storage = PersistentStorage {
        sender: Mutex::new(Some(sender)),
        join: Mutex::new(Some(worker)),
        in_flight: Arc::new(AtomicBool::new(true)),
        closed: Arc::new(AtomicBool::new(false)),
        partition_dir: dir.clone(),
    };
    let started = Instant::now();
    drop(storage);
    assert!(
        started.elapsed() < Duration::from_millis(75),
        "dropping the last handle must not wait for in-flight worker I/O"
    );
    std::thread::sleep(Duration::from_millis(200));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn completed_write_is_idle_when_the_caller_is_woken() {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::mpsc;
    use std::task::{Context, Wake, Waker};

    // Inspect the flag synchronously in the wake call. Checking it after
    // block_on returns would race with the worker's next instruction.
    struct ObserveReply {
        in_flight: Arc<AtomicBool>,
        observed: mpsc::Sender<bool>,
    }
    impl Wake for ObserveReply {
        fn wake(self: Arc<Self>) {
            let _ = self.observed.send(self.in_flight.load(Ordering::SeqCst));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.op");
    fs::write(&source, "{}").unwrap();
    let open = || PersistentStorage::open_in(dir.path(), StorageMode::Dev, &source, "app.wake");
    let (storage, _) = open().unwrap();
    let (observed, rx) = mpsc::channel();
    let waker = Waker::from(Arc::new(ObserveReply {
        in_flight: storage.in_flight.clone(),
        observed,
    }));
    let (reply, mut result) = oneshot::channel();
    assert!(Pin::new(&mut result)
        .poll(&mut Context::from_waker(&waker))
        .is_pending());
    storage
        .submit(Request::Set {
            key: "answer".into(),
            value: json!(42),
            reply,
        })
        .unwrap();
    let busy_at_reply = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    block_on(result).unwrap().unwrap();
    assert!(!busy_at_reply, "write was still marked in flight at reply");
    drop(storage);
    let (_reopened, snapshot) = open().unwrap();
    assert_eq!(snapshot.entries.get("answer"), Some(&json!(42)));
}

#[test]
fn explicit_close_releases_lock_even_when_other_handles_exist() {
    let root = unique_dir("explicit-close");
    let source = root.join("app.op");
    fs::write(&source, "{}").unwrap();
    let (storage, _snapshot) = PersistentStorage::open(PersistentStorageOptions {
        root: root.clone(),
        scope: StorageScope::new(StorageMode::Player, &source, "app.close").unwrap(),
        limits: StorageLimits::default(),
        faults: StorageFaults::default(),
        queue_capacity: 8,
    })
    .unwrap();
    let extra_handle = storage.clone();
    block_on(storage.set("answer", json!(42))).unwrap();
    storage.close();
    storage.close();
    assert!(
        block_on(storage.read_snapshot()).is_err(),
        "closed storage rejects new requests"
    );
    let (reopened, snapshot) = PersistentStorage::open(PersistentStorageOptions {
        root: root.clone(),
        scope: StorageScope::new(StorageMode::Player, &source, "app.close").unwrap(),
        limits: StorageLimits::default(),
        faults: StorageFaults::default(),
        queue_capacity: 8,
    })
    .expect("explicit close releases the partition lock while extra handles remain");
    assert_eq!(snapshot.entries.get("answer"), Some(&json!(42)));
    drop(extra_handle);
    drop(reopened);
    let _ = fs::remove_dir_all(&root);
}
