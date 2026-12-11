use crate::clock::Timestamp;
use std::collections::BTreeMap;

/// One stored value. `value: None` is a tombstone (the key was deleted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub value: Option<String>,
    pub ts: Timestamp,
}

/// A last-writer-wins map. Newest timestamp wins, per key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LwwMap {
    pub(crate) entries: BTreeMap<String, Entry>,
}

impl LwwMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: &str, value: &str, ts: Timestamp) {
        self.apply(key, Some(value.to_string()), ts);
    }

    pub fn delete(&mut self, key: &str, ts: Timestamp) {
        self.apply(key, None, ts);
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).and_then(|e| e.value.as_deref())
    }

    /// Number of live (not deleted) keys.
    pub fn len(&self) -> usize {
        self.entries.values().filter(|e| e.value.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Merge another map into this one. Safe to call in any order,
    /// any number of times.
    pub fn merge(&mut self, other: &LwwMap) {
        for (key, entry) in &other.entries {
            self.apply(key, entry.value.clone(), entry.ts);
        }
    }

    pub(crate) fn apply(&mut self, key: &str, value: Option<String>, ts: Timestamp) {
        match self.entries.get(key) {
            Some(existing) if existing.ts >= ts => {} // we already have newer
            _ => {
                self.entries.insert(key.to_string(), Entry { value, ts });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;

    #[test]
    fn newer_write_wins() {
        let mut c = Clock::new(1);
        let mut m = LwwMap::new();
        m.set("name", "Ada", c.tick(100));
        m.set("name", "Ada O.", c.tick(200));
        assert_eq!(m.get("name"), Some("Ada O."));
    }

    #[test]
    fn older_write_is_ignored() {
        let mut c = Clock::new(1);
        let old = c.tick(100);
        let new = c.tick(200);
        let mut m = LwwMap::new();
        m.set("name", "new", new);
        m.set("name", "old", old); // arrives late
        assert_eq!(m.get("name"), Some("new"));
    }

    #[test]
    fn delete_hides_the_key() {
        let mut c = Clock::new(1);
        let mut m = LwwMap::new();
        m.set("a", "1", c.tick(100));
        m.delete("a", c.tick(200));
        assert_eq!(m.get("a"), None);
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn old_copy_cannot_resurrect_a_deleted_key() {
        let mut c1 = Clock::new(1);
        let mut c2 = Clock::new(2);
        let mut a = LwwMap::new();
        let mut b = LwwMap::new();
        let t = c1.tick(100);
        a.set("k", "v", t);
        b.set("k", "v", t);
        a.delete("k", c1.tick(200));
        b.merge(&a);
        a.merge(&b);
        assert_eq!(a.get("k"), None);
        assert_eq!(b.get("k"), None);
        let _ = c2.tick(1);
    }

    #[test]
    fn two_offline_devices_converge() {
        let mut c1 = Clock::new(1);
        let mut c2 = Clock::new(2);
        let mut a = LwwMap::new();
        let mut b = LwwMap::new();
        a.set("phone", "0801", c1.tick(100));
        b.set("phone", "0802", c2.tick(150));
        b.set("city", "Lagos", c2.tick(160));

        let mut a2 = a.clone();
        let mut b2 = b.clone();
        a2.merge(&b);
        b2.merge(&a);

        assert_eq!(a2, b2); // same result either way
        assert_eq!(a2.get("phone"), Some("0802"));
        assert_eq!(a2.get("city"), Some("Lagos"));
    }

    #[test]
    fn merging_twice_changes_nothing() {
        let mut c = Clock::new(1);
        let mut a = LwwMap::new();
        let mut b = LwwMap::new();
        b.set("x", "1", c.tick(100));
        a.merge(&b);
        let once = a.clone();
        a.merge(&b);
        assert_eq!(a, once);
    }
}
