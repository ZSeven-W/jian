//! Cancellation token — clone-shared boolean flag consumed by long-running
//! actions (fetch, delay, ws loops) so that unmounting a node / aborting a
//! chain stops them promptly.

use crate::state::{StateGraph, StatePath};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Default)]
pub struct CancellationToken {
    flag: Rc<Cell<bool>>,
    next_compensation: Rc<Cell<u64>>,
    compensations: Rc<RefCell<BTreeMap<u64, StateCompensation>>>,
}

#[derive(Clone)]
struct StateCompensation {
    path: StatePath,
    page_id: Option<String>,
    node_id: Option<String>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.flag.set(true)
    }
    pub fn is_cancelled(&self) -> bool {
        self.flag.get()
    }

    pub(crate) fn register_false_write(
        &self,
        path: StatePath,
        page_id: Option<String>,
        node_id: Option<String>,
    ) -> u64 {
        let id = self.next_compensation.get().wrapping_add(1).max(1);
        self.next_compensation.set(id);
        self.compensations.borrow_mut().insert(
            id,
            StateCompensation {
                path,
                page_id,
                node_id,
            },
        );
        id
    }

    pub(crate) fn unregister_compensation(&self, id: u64) {
        self.compensations.borrow_mut().remove(&id);
    }

    pub(crate) fn preview_compensations(&self, state: &StateGraph) {
        for compensation in self.compensations.borrow().values() {
            compensation.apply(state);
        }
    }
}

impl StateCompensation {
    fn apply(&self, state: &StateGraph) {
        let _ = state.write_path(
            &self.path,
            Value::Bool(false),
            self.page_id.as_deref(),
            self.node_id.as_deref(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_shares_flag() {
        let a = CancellationToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }

    #[test]
    fn nested_compensation_clears_loading_and_keeps_siblings() {
        let state = StateGraph::new(std::rc::Rc::new(crate::signal::scheduler::Scheduler::new()));
        state.app_set(
            "flags",
            serde_json::json!({"loading": true, "other": "keep"}),
        );
        let token = CancellationToken::new();
        let path = StatePath::parse("$app.flags.loading").unwrap();
        token.register_false_write(path, None, None);
        token.preview_compensations(&state);
        assert_eq!(
            state.app_get("flags").unwrap().0,
            serde_json::json!({"loading": false, "other": "keep"})
        );
    }
}
