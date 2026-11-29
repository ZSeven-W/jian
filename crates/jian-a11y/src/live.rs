//! Polite and assertive live-region announcement queue.

use std::collections::VecDeque;

use accesskit::{Live, Node, NodeId, Role};

use crate::projection::{LIVE_ASSERTIVE_NODE_ID, LIVE_POLITE_NODE_ID};

/// Default maximum number of buffered live announcements before oldest entries
/// are evicted.
pub const DEFAULT_LIVE_QUEUE_CAPACITY: usize = 64;

/// Screen-reader announcement urgency.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LivePoliteness {
    /// Queued until the screen reader finishes its current utterance.
    Polite,
    /// Interrupts current speech immediately (alerts, errors).
    Assertive,
}

impl LivePoliteness {
    /// Convert to [`accesskit::Live`].
    pub const fn to_accesskit(self) -> Live {
        match self {
            Self::Polite => Live::Polite,
            Self::Assertive => Live::Assertive,
        }
    }

    /// ARIA `aria-live` attribute string for web hosts.
    pub const fn as_aria_str(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }
}

/// One queued screen-reader announcement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiveAnnouncement {
    pub id: u64,
    pub politeness: LivePoliteness,
    pub message: String,
}

/// Bounded FIFO queue of screen-reader live announcements.
#[derive(Clone, Debug)]
pub struct LiveAnnounceQueue {
    capacity: usize,
    next_id: u64,
    entries: VecDeque<LiveAnnouncement>,
    latest_polite: Option<String>,
    latest_assertive: Option<String>,
}

impl LiveAnnounceQueue {
    /// Create a queue with [`DEFAULT_LIVE_QUEUE_CAPACITY`].
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_LIVE_QUEUE_CAPACITY)
    }

    /// Create a queue with an explicit bounded capacity (minimum 1).
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            next_id: 1,
            entries: VecDeque::with_capacity(cap),
            latest_polite: None,
            latest_assertive: None,
        }
    }

    /// Enqueue a polite announcement (e.g. status toast, selection update).
    pub fn announce_polite(&mut self, message: impl Into<String>) -> Option<u64> {
        self.push(LivePoliteness::Polite, message.into())
    }

    /// Enqueue an assertive announcement (e.g. validation error, modal alert).
    pub fn announce_assertive(&mut self, message: impl Into<String>) -> Option<u64> {
        self.push(LivePoliteness::Assertive, message.into())
    }

    fn push(&mut self, politeness: LivePoliteness, message: String) -> Option<u64> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return None;
        }
        let normalized = trimmed.to_string();
        match politeness {
            LivePoliteness::Polite => self.latest_polite = Some(normalized.clone()),
            LivePoliteness::Assertive => self.latest_assertive = Some(normalized.clone()),
        }
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.entries.push_back(LiveAnnouncement {
            id,
            politeness,
            message: normalized,
        });
        Some(id)
    }

    /// Drain all pending announcements in FIFO order for platform dispatch.
    pub fn drain(&mut self) -> Vec<LiveAnnouncement> {
        self.entries.drain(..).collect()
    }

    /// Latest polite message recorded in this queue.
    pub fn latest_polite(&self) -> Option<&str> {
        self.latest_polite.as_deref()
    }

    /// Latest assertive message recorded in this queue.
    pub fn latest_assertive(&self) -> Option<&str> {
        self.latest_assertive.as_deref()
    }

    /// Number of queued announcements waiting to be drained.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no announcements are queued.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Clear queued and latest messages.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.latest_polite = None;
        self.latest_assertive = None;
    }

    /// Materialize polite/assertive live-region nodes under `root_children` so
    /// native AccessKit adapters announce updates automatically.
    pub fn attach_live_region_nodes(
        &self,
        root_children: &mut Vec<NodeId>,
        nodes: &mut Vec<(NodeId, Node)>,
    ) {
        if let Some(msg) = self.latest_polite.as_deref() {
            let mut node = Node::new(Role::Status);
            node.set_live(Live::Polite);
            node.set_live_atomic();
            node.set_label(msg);
            root_children.push(LIVE_POLITE_NODE_ID);
            nodes.push((LIVE_POLITE_NODE_ID, node));
        }
        if let Some(msg) = self.latest_assertive.as_deref() {
            let mut node = Node::new(Role::Alert);
            node.set_live(Live::Assertive);
            node.set_live_atomic();
            node.set_label(msg);
            root_children.push(LIVE_ASSERTIVE_NODE_ID);
            nodes.push((LIVE_ASSERTIVE_NODE_ID, node));
        }
    }
}

impl Default for LiveAnnounceQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_enforces_bound_and_materializes_live_nodes() {
        let mut queue = LiveAnnounceQueue::with_capacity(2);
        assert!(queue.announce_polite("   ").is_none());
        assert_eq!(queue.announce_polite("Saved"), Some(1));
        assert_eq!(queue.announce_assertive("Connection lost"), Some(2));
        assert_eq!(queue.announce_polite("Reconnected"), Some(3));
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.latest_polite(), Some("Reconnected"));
        assert_eq!(queue.latest_assertive(), Some("Connection lost"));

        let mut children = Vec::new();
        let mut nodes = Vec::new();
        queue.attach_live_region_nodes(&mut children, &mut nodes);
        assert_eq!(children, vec![LIVE_POLITE_NODE_ID, LIVE_ASSERTIVE_NODE_ID]);
        assert_eq!(nodes.len(), 2);

        let drained = queue.drain();
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].politeness, LivePoliteness::Assertive);
        assert_eq!(drained[1].message, "Reconnected");
        assert!(queue.is_empty());
    }
}
