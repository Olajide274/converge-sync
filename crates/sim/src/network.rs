use crate::rng::Rng;
use converge_core::clock::Clock;
use converge_core::delta::{
    differing_buckets, Delta, Digest, Fingerprints,
};
use converge_core::lww_map::LwwMap;
use converge_core::wire::{encode_delta, encode_digest, encode_fingerprints, encode_ids};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Every message carries the whole map.
    Full,
    /// Send a digest of every key, get back only what is missing.
    Delta,
    /// Compare bucket fingerprints first, then only look inside differing buckets.
    Bucket,
}

pub struct Node {
    pub clock: Clock,
    pub map: LwwMap,
}

enum Payload {
    Full(LwwMap),
    Digest { from: usize, digest: Digest },
    Delta(Delta),
    Buckets { from: usize, fps: Fingerprints },
    Differ { from: usize, ids: Vec<usize> },
    BucketDigest { from: usize, ids: Vec<usize>, digest: Digest },
}

struct Message {
    deliver_at: u64,
    to: usize,
    payload: Payload,
}

pub struct Sim {
    pub nodes: Vec<Node>,
    skew: Vec<u64>,
    rng: Rng,
    inflight: Vec<Message>,
    pub now: u64,
    pub drop_percent: u64,
    pub max_delay: u64,
    pub sent: u64,
    pub dropped: u64,
    pub bytes: u64,
    pub mode: Mode,
    key_space: u64,
    value_len: usize,
}

impl Sim {
    pub fn new(seed: u64, node_count: usize) -> Self {
        Self::with_mode(seed, node_count, Mode::Full)
    }

    pub fn with_mode(seed: u64, node_count: usize, mode: Mode) -> Self {
        let mut rng = Rng::new(seed);
        let skew = (0..node_count).map(|_| rng.below(5000)).collect();
        let nodes = (0..node_count)
            .map(|i| Node {
                clock: Clock::new(i as u64),
                map: LwwMap::new(),
            })
            .collect();
        Sim {
            nodes,
            skew,
            rng,
            inflight: Vec::new(),
            now: 0,
            drop_percent: 30,
            max_delay: 8,
            sent: 0,
            dropped: 0,
            bytes: 0,
            mode,
            key_space: 10,
            value_len: 0,
        }
    }

    /// Start every node with the same `keys` records of `value_len` bytes.
    pub fn seed_data(&mut self, keys: u64, value_len: usize) {
        self.key_space = keys;
        self.value_len = value_len;
        let pad = "x".repeat(value_len);
        for k in 0..keys {
            let ts = self.nodes[0].clock.tick(0);
            self.nodes[0]
                .map
                .set(&format!("k{}", k), &format!("seed-{}", pad), ts);
        }
        let base = self.nodes[0].map.clone();
        for node in self.nodes.iter_mut().skip(1) {
            node.map = base.clone();
        }
    }

    fn send(&mut self, to: usize, payload: Payload, size: usize) {
        self.sent += 1;
        self.bytes += size as u64;
        if self.rng.chance(self.drop_percent) {
            self.dropped += 1;
            return;
        }
        let delay = 1 + self.rng.below(self.max_delay);
        self.inflight.push(Message {
            deliver_at: self.now + delay,
            to,
            payload,
        });
    }

    /// Advance one tick: maybe edit, gossip, then deliver due messages.
    pub fn step(&mut self, edit: bool) {
        let n = self.nodes.len();

        if edit {
            let i = self.rng.below(n as u64) as usize;
            let key = format!("k{}", self.rng.below(self.key_space));
            let local_ms = self.now * 10 + self.skew[i];
            let ts = self.nodes[i].clock.tick(local_ms);
            if self.rng.chance(10) {
                self.nodes[i].map.delete(&key, ts);
            } else {
                let mut value = format!("v{}", self.rng.below(1000));
                value.push_str(&"x".repeat(self.value_len));
                self.nodes[i].map.set(&key, &value, ts);
            }
        }

        // Every node talks to one random other node.
        for i in 0..n {
            let to = (i + 1 + self.rng.below(n as u64 - 1) as usize) % n;
            match self.mode {
                Mode::Full => {
                    let state = self.nodes[i].map.clone();
                    let size = encode_delta(&state.delta_for(&Digest::new())).len();
                    self.send(to, Payload::Full(state), size);
                }
                Mode::Delta => {
                    let digest = self.nodes[i].map.digest();
                    let size = encode_digest(&digest).len();
                    self.send(to, Payload::Digest { from: i, digest }, size);
                }
                Mode::Bucket => {
                    let fps = self.nodes[i].map.fingerprints();
                    let size = encode_fingerprints(&fps).len();
                    self.send(to, Payload::Buckets { from: i, fps }, size);
                }
            }
        }

        self.now += 1;
        let now = self.now;
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.inflight)
            .into_iter()
            .partition(|m| m.deliver_at <= now);
        self.inflight = later;

        for m in due {
            match m.payload {
                Payload::Full(state) => self.nodes[m.to].map.merge(&state),
                Payload::Digest { from, digest } => {
                    let delta = self.nodes[m.to].map.delta_for(&digest);
                    if !delta.is_empty() {
                        let size = encode_delta(&delta).len();
                        self.send(from, Payload::Delta(delta), size);
                    }
                }
                Payload::Delta(delta) => self.nodes[m.to].map.apply_delta(&delta),
                Payload::Buckets { from, fps } => {
                    let mine = self.nodes[m.to].map.fingerprints();
                    let ids = differing_buckets(&mine, &fps);
                    if !ids.is_empty() {
                        let size = encode_ids(&ids).len();
                        self.send(from, Payload::Differ { from: m.to, ids }, size);
                    }
                }
                Payload::Differ { from, ids } => {
                    let digest = self.nodes[m.to].map.digest_for_buckets(&ids);
                    let size = encode_ids(&ids).len() + encode_digest(&digest).len();
                    self.send(from, Payload::BucketDigest { from: m.to, ids, digest }, size);
                }
                Payload::BucketDigest { from, ids, digest } => {
                    let delta = self.nodes[m.to].map.delta_for_buckets(&digest, &ids);
                    if !delta.is_empty() {
                        let size = encode_delta(&delta).len();
                        self.send(from, Payload::Delta(delta), size);
                    }
                }
            }
        }
    }

    pub fn converged(&self) -> bool {
        self.nodes.windows(2).all(|w| w[0].map == w[1].map)
    }

    /// Fix the network, stop editing, and count rounds until all nodes agree.
    pub fn heal(&mut self, max_rounds: u64) -> Option<u64> {
        self.drop_percent = 0;
        self.max_delay = 1;
        for round in 0..max_rounds {
            if self.converged() {
                return Some(round);
            }
            self.step(false);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_mode(seed: u64, mode: Mode, keys: u64, value_len: usize) -> Sim {
        let mut s = Sim::with_mode(seed, 5, mode);
        if keys > 10 {
            s.seed_data(keys, value_len);
        }
        for _ in 0..200 {
            s.step(true);
        }
        s.heal(1000).expect("nodes never converged");
        s
    }

    fn run(seed: u64) -> Sim {
        run_mode(seed, Mode::Full, 10, 0)
    }

    #[test]
    fn same_seed_gives_same_result() {
        let a = run(42);
        let b = run(42);
        assert_eq!(a.nodes[0].map, b.nodes[0].map);
        assert_eq!(a.sent, b.sent);
        assert_eq!(a.dropped, b.dropped);
    }

    #[test]
    fn many_seeds_all_converge() {
        for seed in 0..100 {
            run(seed);
        }
    }

    #[test]
    fn delta_mode_converges_on_many_seeds() {
        for seed in 0..100 {
            run_mode(seed, Mode::Delta, 10, 0);
        }
    }

    #[test]
    fn bucket_mode_converges_on_many_seeds() {
        for seed in 0..100 {
            run_mode(seed, Mode::Bucket, 10, 0);
        }
    }

    #[test]
    fn delta_mode_sends_far_fewer_bytes() {
        let full = run_mode(42, Mode::Full, 200, 100);
        let delta = run_mode(42, Mode::Delta, 200, 100);
        assert!(delta.bytes * 2 < full.bytes, "full {} delta {}", full.bytes, delta.bytes);
    }

    #[test]
    fn bucket_mode_beats_delta_on_large_data() {
        let delta = run_mode(42, Mode::Delta, 2000, 50);
        let bucket = run_mode(42, Mode::Bucket, 2000, 50);
        assert!(bucket.bytes < delta.bytes, "delta {} bucket {}", delta.bytes, bucket.bytes);
    }
}
