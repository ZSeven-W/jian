//! A per-window, explicitly pumped clock. No background thread or process-wide test state.
use super::{App, Window};
use crate::UiError;
use std::collections::BTreeMap;

type Callback = Box<dyn FnOnce(&mut Window, &mut App)>;

#[derive(Default)]
pub(super) struct Timeline {
    now: Option<u64>,
    activity: u64,
    serial: u64,
    pending: BTreeMap<(u64, u64), (String, Callback)>,
}

impl Window {
    /// Start a virtual timeline once. Replaying another plan on this window keeps its time.
    pub fn use_virtual_time(&mut self) {
        self.timeline.now.get_or_insert(0);
    }

    pub fn virtual_time_ms(&self) -> Option<u64> {
        self.timeline.now
    }

    /// Schedule host work on the test clock in deadline and then insertion order.
    pub fn schedule_after(
        &mut self,
        delay_ms: u64,
        name: impl Into<String>,
        run: impl FnOnce(&mut Window, &mut App) + 'static,
    ) -> u64 {
        self.use_virtual_time();
        let t = &mut self.timeline;
        t.serial += 1;
        let at = t.now.unwrap_or_default().saturating_add(delay_ms);
        t.pending
            .insert((at, t.serial), (name.into(), Box::new(run)));
        t.serial
    }

    pub fn cancel_scheduled(&mut self, handle: u64) {
        self.timeline.pending.retain(|&(_, id), _| id != handle);
    }

    pub fn pending_work(&self) -> Vec<(u64, String)> {
        self.timeline
            .pending
            .iter()
            .map(|(&(at, _), (name, _))| (at, name.clone()))
            .collect()
    }

    /// Advance without sleeping. Each callback observes its own deadline, including
    /// callbacks scheduled recursively during the same advance.
    pub fn advance_time(&mut self, delta_ms: u64, app: &mut App) -> Result<(), UiError> {
        self.use_virtual_time();
        let end = self
            .timeline
            .now
            .unwrap()
            .checked_add(delta_ms)
            .ok_or_else(|| UiError::Layout("virtual clock overflow".into()))?;
        let mut budget = 10_000;
        while let Some((&(at, _), _)) = self.timeline.pending.first_key_value() {
            if at > end {
                break;
            }
            if budget == 0 {
                return Err(UiError::Layout(
                    "virtual timer loop exceeded 10000 callbacks".into(),
                ));
            }
            budget -= 1;
            self.timeline.now = Some(at);
            let (_, (_, run)) = self.timeline.pending.pop_first().unwrap();
            run(self, app);
            app.flush_effects();
        }
        self.timeline.now = Some(end);
        Ok(())
    }

    pub(crate) fn reset_window_caret(&mut self) {
        if let Some(t) = self.timeline.now {
            self.timeline.activity = t;
        } else {
            crate::caret::reset_caret_blink();
        }
    }

    pub fn caret_visible(&self) -> bool {
        self.timeline
            .now
            .map_or_else(crate::caret_blink_visible, |now| {
                (now.saturating_sub(self.timeline.activity) / crate::CARET_BLINK_INTERVAL_MS)
                    .is_multiple_of(2)
            })
    }
}
