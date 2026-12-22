//! The children of a container, shared between copies of the tree.
//!
//! Undo history, layout and caches all keep copies of the document. With the
//! child lists shared, copying a node costs one reference count however large
//! its subtree is, and editing a copy duplicates only the lists on the path
//! down to the edited node.

use super::PenNode;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// Reads like a slice. The first mutable access to a list that is still
/// shared copies that list, so walk a tree mutably only where it is going to
/// change.
#[derive(Clone, Default)]
pub struct NodeList(Arc<Vec<PenNode>>);

impl NodeList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether both are the same list in memory, which implies equality.
    pub fn is_shared_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn as_slice(&self) -> &[PenNode] {
        &self.0
    }

    pub fn as_vec(&self) -> &Vec<PenNode> {
        &self.0
    }

    /// Access for adding, removing and reordering nodes.
    pub fn to_mut(&mut self) -> &mut Vec<PenNode> {
        Arc::make_mut(&mut self.0)
    }

    pub fn into_vec(self) -> Vec<PenNode> {
        Arc::unwrap_or_clone(self.0)
    }
}

impl Deref for NodeList {
    type Target = [PenNode];
    fn deref(&self) -> &[PenNode] {
        &self.0
    }
}

impl DerefMut for NodeList {
    fn deref_mut(&mut self) -> &mut [PenNode] {
        self.to_mut()
    }
}

impl PartialEq for NodeList {
    fn eq(&self, other: &Self) -> bool {
        self.is_shared_with(other) || self.0 == other.0
    }
}

impl PartialEq<Vec<PenNode>> for NodeList {
    fn eq(&self, other: &Vec<PenNode>) -> bool {
        *self.0 == *other
    }
}

impl std::fmt::Debug for NodeList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<Vec<PenNode>> for NodeList {
    fn from(nodes: Vec<PenNode>) -> Self {
        Self(Arc::new(nodes))
    }
}

impl From<NodeList> for Vec<PenNode> {
    fn from(list: NodeList) -> Self {
        list.into_vec()
    }
}

impl FromIterator<PenNode> for NodeList {
    fn from_iter<I: IntoIterator<Item = PenNode>>(nodes: I) -> Self {
        Vec::from_iter(nodes).into()
    }
}

impl IntoIterator for NodeList {
    type Item = PenNode;
    type IntoIter = std::vec::IntoIter<PenNode>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'a> IntoIterator for &'a NodeList {
    type Item = &'a PenNode;
    type IntoIter = std::slice::Iter<'a, PenNode>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut NodeList {
    type Item = &'a mut PenNode;
    type IntoIter = std::slice::IterMut<'a, PenNode>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl Serialize for NodeList {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for NodeList {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> PenNode {
        serde_json::from_str(
            r#"{"type":"frame","id":"root","children":[
                {"type":"group","id":"a","children":[{"type":"line","id":"leaf"}]},
                {"type":"group","id":"b","children":[{"type":"line","id":"other"}]}]}"#,
        )
        .unwrap()
    }

    fn list(node: &mut PenNode) -> &mut NodeList {
        match node {
            PenNode::Frame(node) => node.children.as_mut().unwrap(),
            PenNode::Group(node) => node.children.as_mut().unwrap(),
            _ => unreachable!(),
        }
    }

    #[test]
    fn an_edit_copies_only_the_lists_above_it() {
        let mut before = tree();
        let mut after = before.clone();
        assert!(list(&mut before).is_shared_with(list(&mut after)));

        list(&mut list(&mut after)[0]).to_mut().clear();
        assert_eq!(before, tree());
        assert_ne!(before, after);
        let (before, after) = (list(&mut before), list(&mut after));
        assert!(!before.is_shared_with(after));
        // Compared through shared borrows: indexing mutably would copy.
        let lists = |list: &NodeList, index: usize| match &list[index] {
            PenNode::Group(node) => node.children.clone().unwrap(),
            _ => unreachable!(),
        };
        assert!(!lists(before, 0).is_shared_with(&lists(after, 0)));
        assert!(lists(before, 1).is_shared_with(&lists(after, 1)));
    }

    #[test]
    fn taking_a_shared_list_leaves_the_other_copy_alone() {
        let mut before = tree();
        let after = before.clone();
        let taken = list(&mut before).clone().into_vec();
        assert_eq!(taken.len(), 2);
        assert_eq!(before, after);
        assert_eq!(
            serde_json::to_string(&before).unwrap(),
            serde_json::to_string(&after).unwrap()
        );
    }
}
