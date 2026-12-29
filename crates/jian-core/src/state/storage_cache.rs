use crate::signal::{scheduler::Scheduler, Signal};
use crate::value::RuntimeValue;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone)]
pub enum StorageEntryState {
    Unhydrated,
    Hydrating { gen: u64 },
    Present(Signal<RuntimeValue>),
    Missing,
    Failed,
}

#[derive(Clone)]
pub struct StorageEntry {
    pub state: StorageEntryState,
    pub gen: u64,
}

/// Outcome of completing an in-flight storage read.
#[derive(Debug, Clone, PartialEq)]
pub enum StorageReadOutcome {
    AppliedValue(Value),
    AppliedMissing,
    AppliedFailed,
    Ignored,
}

impl StorageReadOutcome {
    pub fn is_applied(&self) -> bool {
        !matches!(self, StorageReadOutcome::Ignored)
    }
}

pub struct StorageCache {
    entries: RefCell<BTreeMap<String, StorageEntry>>,
    requests: RefCell<Vec<(String, u64)>>,
    pub scope_version: Signal<u64>,
    scheduler: Rc<Scheduler>,
    next_gen: Cell<u64>,
    failures: Cell<u64>,
}

impl StorageCache {
    pub fn new(scheduler: Rc<Scheduler>) -> Self {
        Self {
            entries: RefCell::new(BTreeMap::new()),
            requests: RefCell::new(Vec::new()),
            scope_version: Signal::new(0, scheduler.clone()),
            scheduler,
            next_gen: Cell::new(0),
            failures: Cell::new(0),
        }
    }

    fn next_gen(&self) -> u64 {
        let next = self.next_gen.get().wrapping_add(1).max(1);
        self.next_gen.set(next);
        next
    }

    fn bump_scope(&self) {
        self.scope_version
            .update(|version| *version = version.wrapping_add(1));
    }

    /// Read a key, subscribing the active effect to the storage revision even
    /// when the key is absent or still hydrating so a first-frame null refreshes.
    pub fn read(&self, key: &str) -> RuntimeValue {
        let _ = self.scope_version.get();
        let mut entries = self.entries.borrow_mut();
        let entry = entries
            .entry(key.to_owned())
            .or_insert_with(|| StorageEntry {
                state: StorageEntryState::Unhydrated,
                gen: 0,
            });
        if entry.gen == 0 {
            entry.gen = self.next_gen();
        }
        match &entry.state {
            StorageEntryState::Present(signal) => signal.get(),
            StorageEntryState::Unhydrated => {
                let gen = entry.gen;
                entry.state = StorageEntryState::Hydrating { gen };
                self.requests.borrow_mut().push((key.to_owned(), gen));
                RuntimeValue::null()
            }
            StorageEntryState::Hydrating { .. }
            | StorageEntryState::Missing
            | StorageEntryState::Failed => RuntimeValue::null(),
        }
    }

    pub fn take_requests(&self) -> Vec<(String, u64)> {
        std::mem::take(&mut *self.requests.borrow_mut())
    }

    pub fn is_hydrating(&self, key: &str) -> bool {
        self.entries
            .borrow()
            .get(key)
            .is_some_and(|entry| matches!(entry.state, StorageEntryState::Hydrating { .. }))
    }

    pub fn is_missing(&self, key: &str) -> bool {
        self.entries
            .borrow()
            .get(key)
            .is_some_and(|entry| matches!(entry.state, StorageEntryState::Missing))
    }

    pub fn is_failed(&self, key: &str) -> bool {
        self.entries
            .borrow()
            .get(key)
            .is_some_and(|entry| matches!(entry.state, StorageEntryState::Failed))
    }

    /// Complete an in-flight read. Stale request generations are rejected so
    /// delete/clear/recreate/reload can never resurrect old values.
    pub fn complete(
        &self,
        key: &str,
        gen: u64,
        value: Result<Option<Value>, String>,
    ) -> StorageReadOutcome {
        let mut entries = self.entries.borrow_mut();
        let Some(entry) = entries.get_mut(key) else {
            return StorageReadOutcome::Ignored;
        };
        if entry.gen != gen
            || !matches!(entry.state, StorageEntryState::Hydrating { gen: active } if active == gen)
        {
            return StorageReadOutcome::Ignored;
        }
        match value {
            Ok(Some(value)) => {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Present(Signal::new(
                    RuntimeValue(value.clone()),
                    self.scheduler.clone(),
                ));
                drop(entries);
                self.bump_scope();
                StorageReadOutcome::AppliedValue(value)
            }
            Ok(None) => {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Missing;
                drop(entries);
                self.bump_scope();
                StorageReadOutcome::AppliedMissing
            }
            Err(_) => {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Failed;
                drop(entries);
                self.failures.set(self.failures.get().saturating_add(1));
                self.bump_scope();
                StorageReadOutcome::AppliedFailed
            }
        }
    }

    /// Capability-denied hydration is a failure state without a backend-retry
    /// failure notification (the pump emits its own denied diagnostic).
    pub fn complete_denied(&self, key: &str, gen: u64) -> StorageReadOutcome {
        let mut entries = self.entries.borrow_mut();
        let Some(entry) = entries.get_mut(key) else {
            return StorageReadOutcome::Ignored;
        };
        if entry.gen != gen
            || !matches!(entry.state, StorageEntryState::Hydrating { gen: active } if active == gen)
        {
            return StorageReadOutcome::Ignored;
        }
        entry.gen = self.next_gen();
        entry.state = StorageEntryState::Failed;
        drop(entries);
        self.bump_scope();
        StorageReadOutcome::AppliedFailed
    }

    pub fn take_failure_notifications(&self) -> u64 {
        let count = self.failures.get();
        self.failures.set(0);
        count
    }

    pub fn set_local(&self, key: &str, value: Value) {
        let mut entries = self.entries.borrow_mut();
        let gen = self.next_gen();
        if let Some(entry) = entries.get_mut(key) {
            entry.gen = gen;
            match &entry.state {
                StorageEntryState::Present(signal) => {
                    signal.set(RuntimeValue(value));
                }
                _ => {
                    entry.state = StorageEntryState::Present(Signal::new(
                        RuntimeValue(value),
                        self.scheduler.clone(),
                    ));
                }
            }
        } else {
            entries.insert(
                key.to_owned(),
                StorageEntry {
                    state: StorageEntryState::Present(Signal::new(
                        RuntimeValue(value),
                        self.scheduler.clone(),
                    )),
                    gen,
                },
            );
        }
        drop(entries);
        self.bump_scope();
    }

    /// Replace the cache contents with exactly `values`, removing keys outside
    /// the snapshot and invalidating every in-flight read.
    pub fn replace_all(&self, values: &BTreeMap<String, Value>) {
        let mut entries = self.entries.borrow_mut();
        let mut old_signals = Vec::new();
        for (key, entry) in entries.iter_mut() {
            entry.gen = self.next_gen();
            if let Some(value) = values.get(key) {
                match &entry.state {
                    StorageEntryState::Present(signal) => {
                        signal.set(RuntimeValue(value.clone()));
                    }
                    _ => {
                        entry.state = StorageEntryState::Present(Signal::new(
                            RuntimeValue(value.clone()),
                            self.scheduler.clone(),
                        ));
                    }
                }
            } else {
                let previous = std::mem::replace(&mut entry.state, StorageEntryState::Missing);
                if let StorageEntryState::Present(signal) = previous {
                    old_signals.push(signal);
                }
            }
        }
        for (key, value) in values {
            if !entries.contains_key(key) {
                entries.insert(
                    key.clone(),
                    StorageEntry {
                        state: StorageEntryState::Present(Signal::new(
                            RuntimeValue(value.clone()),
                            self.scheduler.clone(),
                        )),
                        gen: self.next_gen(),
                    },
                );
            }
        }
        drop(entries);
        for signal in old_signals {
            signal.set(RuntimeValue::null());
        }
        self.bump_scope();
    }

    pub fn snapshot(&self) -> Value {
        let _ = self.scope_version.get();
        let map = self
            .entries
            .borrow()
            .iter()
            .filter_map(|(key, entry)| match &entry.state {
                StorageEntryState::Present(signal) => Some((key.clone(), signal.get().0)),
                _ => None,
            })
            .collect();
        Value::Object(map)
    }

    pub fn purge(&self) {
        self.entries.borrow_mut().clear();
        self.requests.borrow_mut().clear();
        self.failures.set(0);
        self.bump_scope();
    }

    /// Cancellation compensation for hydration tasks. Entries whose request
    /// future was dropped must be readable again on the next evaluation.
    pub fn cancel_hydrations(&self) {
        let mut entries = self.entries.borrow_mut();
        for entry in entries.values_mut() {
            if matches!(entry.state, StorageEntryState::Hydrating { .. }) {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Unhydrated;
            }
        }
        self.requests.borrow_mut().clear();
    }

    /// Re-open recovery: failed keys become readable again and retry on the
    /// next evaluation, while present/missing knowledge is preserved.
    pub fn reset_failures(&self) {
        let mut changed = false;
        let mut entries = self.entries.borrow_mut();
        for entry in entries.values_mut() {
            if matches!(entry.state, StorageEntryState::Failed) {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Unhydrated;
                changed = true;
            }
        }
        drop(entries);
        if changed {
            self.bump_scope();
        }
    }

    /// Explicitly retry a failed (or known-missing) key.
    pub fn retry(&self, key: &str) {
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get_mut(key) {
            if matches!(
                entry.state,
                StorageEntryState::Failed | StorageEntryState::Missing
            ) {
                entry.gen = self.next_gen();
                entry.state = StorageEntryState::Unhydrated;
                drop(entries);
                self.bump_scope();
            }
        }
    }

    pub fn remove(&self, key: &str) {
        let mut entries = self.entries.borrow_mut();
        let gen = self.next_gen();
        let old_signal = if let Some(entry) = entries.get_mut(key) {
            entry.gen = gen;
            let previous = std::mem::replace(&mut entry.state, StorageEntryState::Missing);
            match previous {
                StorageEntryState::Present(signal) => Some(signal),
                _ => None,
            }
        } else {
            entries.insert(
                key.to_owned(),
                StorageEntry {
                    state: StorageEntryState::Missing,
                    gen,
                },
            );
            None
        };
        drop(entries);
        if let Some(signal) = old_signal {
            signal.set(RuntimeValue::null());
        }
        self.bump_scope();
    }

    pub fn clear_present(&self) {
        let mut entries = self.entries.borrow_mut();
        let mut old_signals = Vec::new();
        for entry in entries.values_mut() {
            entry.gen = self.next_gen();
            let previous = std::mem::replace(&mut entry.state, StorageEntryState::Missing);
            if let StorageEntryState::Present(signal) = previous {
                old_signals.push(signal);
            }
        }
        drop(entries);
        for signal in old_signals {
            signal.set(RuntimeValue::null());
        }
        self.bump_scope();
    }
}
