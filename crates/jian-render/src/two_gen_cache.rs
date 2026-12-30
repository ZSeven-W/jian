//! Two-generation bounded cache for per-frame working sets.
//!
//! Render caches used to wipe themselves wholesale once they reached their
//! cap. When the per-frame working set (visible paragraphs, glyphs, icon
//! paths) is larger than the cap, that turns every frame into a full miss:
//! the cache fills, clears, refills and clears again before the frame ends.
//!
//! This cache keeps a `hot` generation that receives inserts and promoted
//! hits, and a `cold` generation holding the previous `hot`. When `hot`
//! reaches the cap it becomes `cold` and the old `cold` is dropped. An entry
//! used at least once per generation therefore survives indefinitely, and the
//! resident size never exceeds twice the cap.

use std::collections::HashMap;
use std::hash::Hash;

pub(crate) struct TwoGenCache<K, V> {
    hot: HashMap<K, V>,
    cold: HashMap<K, V>,
    cap: usize,
}

impl<K: Eq + Hash, V: Clone> TwoGenCache<K, V> {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            hot: HashMap::new(),
            cold: HashMap::new(),
            cap: cap.max(1),
        }
    }

    /// Look `key` up, promoting a cold hit into the hot generation.
    pub(crate) fn get(&mut self, key: &K) -> Option<V>
    where
        K: Clone,
    {
        if let Some(hit) = self.hot.get(key) {
            return Some(hit.clone());
        }
        let value = self.cold.remove(key)?;
        self.insert(key.clone(), value.clone());
        Some(value)
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        if self.hot.len() >= self.cap && !self.hot.contains_key(&key) {
            self.cold.clear();
            std::mem::swap(&mut self.hot, &mut self.cold);
        }
        self.hot.insert(key, value);
    }

    pub(crate) fn clear(&mut self) {
        self.hot.clear();
        self.cold.clear();
    }

    pub(crate) fn len(&self) -> usize {
        self.hot.len() + self.cold.len()
    }
}

#[cfg(test)]
mod tests {
    use super::TwoGenCache;

    #[test]
    fn working_set_at_cap_hits_every_pass() {
        let mut cache = TwoGenCache::new(100);
        for key in 0..100 {
            cache.insert(key, key);
        }
        for _ in 0..3 {
            for key in 0..100 {
                assert_eq!(cache.get(&key), Some(key));
            }
        }
    }

    #[test]
    fn working_set_above_cap_keeps_most_hits() {
        // 150 keys against a cap of 100: a wholesale-clear cache misses
        // every lookup on every pass; two generations keep most of them.
        let mut cache = TwoGenCache::new(100);
        let mut hits = 0;
        for _ in 0..10 {
            for key in 0..150 {
                if cache.get(&key).is_some() {
                    hits += 1;
                } else {
                    cache.insert(key, key);
                }
            }
        }
        assert!(hits >= 9 * 150 / 2, "hits = {hits}");
        assert!(cache.len() <= 200);
    }

    #[test]
    fn resident_size_is_bounded_by_two_generations() {
        let mut cache = TwoGenCache::new(10);
        for key in 0..1000 {
            cache.insert(key, ());
        }
        assert!(cache.len() <= 20);
    }
}
