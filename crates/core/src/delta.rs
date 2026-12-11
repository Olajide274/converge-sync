use crate::clock::Timestamp;
use crate::lww_map::{Entry, LwwMap};
use std::collections::BTreeMap;

/// A summary of what a node has: key -> version. No values.
pub type Digest = BTreeMap<String, Timestamp>;

/// Only the entries the other side is missing or has older.
pub type Delta = Vec<(String, Entry)>;

// Rough wire size: key bytes + value bytes + 20 bytes for a timestamp.
const TS_BYTES: usize = 20;

pub fn digest_size(d: &Digest) -> usize {
    d.keys().map(|k| k.len() + TS_BYTES).sum()
}

pub fn delta_size(d: &Delta) -> usize {
    d.iter()
        .map(|(k, e)| k.len() + e.value.as_ref().map_or(0, |v| v.len()) + TS_BYTES)
        .sum()
}

impl LwwMap {
    /// A small summary of this map to send to another node.
    pub fn digest(&self) -> Digest {
        self.entries.iter().map(|(k, e)| (k.clone(), e.ts)).collect()
    }

    /// Everything we have that `theirs` is missing or has older.
    pub fn delta_for(&self, theirs: &Digest) -> Delta {
        self.entries
            .iter()
            .filter(|(k, e)| match theirs.get(*k) {
                Some(ts) => e.ts > *ts,
                None => true,
            })
            .map(|(k, e)| (k.clone(), e.clone()))
            .collect()
    }

    /// Apply a delta. Safe in any order, any number of times.
    pub fn apply_delta(&mut self, delta: &Delta) {
        for (k, e) in delta {
            self.apply(k, e.value.clone(), e.ts);
        }
    }

    /// Rough size of sending the whole map.
    pub fn full_size(&self) -> usize {
        self.entries
            .iter()
            .map(|(k, e)| k.len() + e.value.as_ref().map_or(0, |v| v.len()) + TS_BYTES)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Clock;

    fn big_map(c: &mut Clock) -> LwwMap {
        let mut m = LwwMap::new();
        for i in 0..100 {
            m.set(&format!("customer_{}", i), "Ada, Lagos", c.tick(100 + i));
        }
        m
    }

    #[test]
    fn delta_has_only_what_changed() {
        let mut c = Clock::new(1);
        let mut a = big_map(&mut c);
        let b = a.clone();
        a.set("customer_5", "Ada, Abuja", c.tick(500));
        let delta = a.delta_for(&b.digest());
        assert_eq!(delta.len(), 1);
    }

    #[test]
    fn delta_sync_matches_full_merge() {
        let mut c1 = Clock::new(1);
        let mut c2 = Clock::new(2);
        let mut a = big_map(&mut c1);
        let mut b = a.clone();
        a.set("x", "from a", c1.tick(500));
        b.set("y", "from b", c2.tick(400));
        b.delete("customer_3", c2.tick(450));

        let mut via_delta = b.clone();
        via_delta.apply_delta(&a.delta_for(&b.digest()));

        let mut via_merge = b.clone();
        via_merge.merge(&a);

        assert_eq!(via_delta, via_merge);
    }

    #[test]
    fn delta_is_much_smaller_than_full_state() {
        let mut c = Clock::new(1);
        let mut a = big_map(&mut c);
        let b = a.clone();
        a.set("customer_9", "new", c.tick(500));
        let digest = b.digest();
        let delta = a.delta_for(&digest);
        let sent = digest_size(&digest) + delta_size(&delta);
        assert!(sent < a.full_size());
    }
}
