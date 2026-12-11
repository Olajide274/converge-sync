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

// ---------------------------------------------------------------------
// Bucketed digest: group keys into buckets, compare one fingerprint each.
// ---------------------------------------------------------------------

pub const BUCKETS: usize = 1024;

/// One fingerprint per bucket.
pub type Fingerprints = Vec<u64>;

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Which bucket a key lives in. Same answer on every device.
pub fn bucket_of(key: &str) -> usize {
    (mix(fnv(FNV_START, key.as_bytes())) % BUCKETS as u64) as usize
}

fn entry_hash(key: &str, ts: &Timestamp) -> u64 {
    let mut h = fnv(FNV_START, key.as_bytes());
    h = fnv(h, &ts.wall.to_le_bytes());
    h = fnv(h, &ts.counter.to_le_bytes());
    h = fnv(h, &ts.node.to_le_bytes());
    mix(h)
}

/// Bucket numbers whose fingerprints differ.
pub fn differing_buckets(mine: &Fingerprints, theirs: &Fingerprints) -> Vec<usize> {
    (0..BUCKETS).filter(|&i| mine[i] != theirs[i]).collect()
}

/// Rough wire size of a list of bucket numbers (2 bytes each).
pub fn ids_size(ids: &[usize]) -> usize {
    ids.len() * 2
}

impl LwwMap {
    /// One fingerprint per bucket. XOR makes the result independent of
    /// the order entries are visited in.
    pub fn fingerprints(&self) -> Fingerprints {
        let mut f = vec![0u64; BUCKETS];
        for (k, e) in &self.entries {
            f[bucket_of(k)] ^= entry_hash(k, &e.ts);
        }
        f
    }

    /// Key digest restricted to the given buckets.
    pub fn digest_for_buckets(&self, buckets: &[usize]) -> Digest {
        let mut want = vec![false; BUCKETS];
        for &b in buckets {
            want[b] = true;
        }
        self.entries
            .iter()
            .filter(|(k, _)| want[bucket_of(k)])
            .map(|(k, e)| (k.clone(), e.ts))
            .collect()
    }

    /// Like `delta_for`, but only looks inside the given buckets.
    pub fn delta_for_buckets(&self, theirs: &Digest, buckets: &[usize]) -> Delta {
        let mut want = vec![false; BUCKETS];
        for &b in buckets {
            want[b] = true;
        }
        self.entries
            .iter()
            .filter(|(k, _)| want[bucket_of(k)])
            .filter(|(k, e)| match theirs.get(*k) {
                Some(ts) => e.ts > *ts,
                None => true,
            })
            .map(|(k, e)| (k.clone(), e.clone()))
            .collect()
    }
}

#[cfg(test)]
mod bucket_tests {
    use super::*;
    use crate::clock::Clock;

    fn big_map(c: &mut Clock) -> LwwMap {
        let mut m = LwwMap::new();
        for i in 0..200 {
            m.set(&format!("customer_{}", i), "Ada, Lagos", c.tick(100 + i));
        }
        m
    }

    #[test]
    fn identical_maps_have_no_differing_buckets() {
        let mut c = Clock::new(1);
        let a = big_map(&mut c);
        let b = a.clone();
        assert!(differing_buckets(&a.fingerprints(), &b.fingerprints()).is_empty());
    }

    #[test]
    fn one_change_touches_one_bucket() {
        let mut c = Clock::new(1);
        let a = big_map(&mut c);
        let mut b = a.clone();
        b.set("customer_7", "changed", c.tick(900));
        let diff = differing_buckets(&a.fingerprints(), &b.fingerprints());
        assert_eq!(diff, vec![bucket_of("customer_7")]);
    }

    #[test]
    fn bucket_sync_matches_full_merge() {
        let mut c1 = Clock::new(1);
        let mut c2 = Clock::new(2);
        let mut a = big_map(&mut c1);
        let mut b = a.clone();
        a.set("only_a", "1", c1.tick(500));
        b.set("only_b", "2", c2.tick(600));
        b.delete("customer_3", c2.tick(700));
        b.set("customer_9", "newer", c2.tick(800));

        // a pulls from b using the 4-step exchange
        let ids = differing_buckets(&a.fingerprints(), &b.fingerprints());
        let digest = a.digest_for_buckets(&ids);
        let delta = b.delta_for_buckets(&digest, &ids);

        let mut via_buckets = a.clone();
        via_buckets.apply_delta(&delta);
        let mut via_merge = a.clone();
        via_merge.merge(&b);

        assert_eq!(via_buckets, via_merge);
    }
}
