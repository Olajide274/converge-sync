use crate::rng::Rng;
use converge_core::clock::Clock;
use converge_core::lww_map::LwwMap;

pub struct Node {
    pub clock: Clock,
    pub map: LwwMap,
}

struct Message {
    deliver_at: u64,
    to: usize,
    state: LwwMap,
}

pub struct Sim {
    pub nodes: Vec<Node>,
    skew: Vec<u64>, // each device's clock is wrong by this many ms
    rng: Rng,
    inflight: Vec<Message>,
    pub now: u64,
    pub drop_percent: u64,
    pub max_delay: u64,
    pub sent: u64,
    pub dropped: u64,
}

impl Sim {
    pub fn new(seed: u64, node_count: usize) -> Self {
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
        }
    }

    /// Advance one tick: maybe edit, gossip, then deliver due messages.
    pub fn step(&mut self, edit: bool) {
        let n = self.nodes.len();

        if edit {
            let i = self.rng.below(n as u64) as usize;
            let key = format!("k{}", self.rng.below(10));
            let local_ms = self.now * 10 + self.skew[i];
            let ts = self.nodes[i].clock.tick(local_ms);
            if self.rng.chance(10) {
                self.nodes[i].map.delete(&key, ts);
            } else {
                let value = format!("v{}", self.rng.below(1000));
                self.nodes[i].map.set(&key, &value, ts);
            }
        }

        // Every node sends its state to one random other node.
        for i in 0..n {
            let to = (i + 1 + self.rng.below(n as u64 - 1) as usize) % n;
            self.sent += 1;
            if self.rng.chance(self.drop_percent) {
                self.dropped += 1;
                continue;
            }
            let delay = 1 + self.rng.below(self.max_delay);
            self.inflight.push(Message {
                deliver_at: self.now + delay,
                to,
                state: self.nodes[i].map.clone(),
            });
        }

        self.now += 1;
        let now = self.now;
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.inflight)
            .into_iter()
            .partition(|m| m.deliver_at <= now);
        self.inflight = later;
        for m in due {
            self.nodes[m.to].map.merge(&m.state);
        }
    }

    pub fn converged(&self) -> bool {
        self.nodes.windows(2).all(|w| w[0].map == w[1].map)
    }

    /// Fix the network, stop editing, and see how many rounds it takes
    /// for every node to agree. Returns None if they never do.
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

    fn run(seed: u64) -> Sim {
        let mut s = Sim::new(seed, 5);
        for _ in 0..200 {
            s.step(true);
        }
        s.heal(1000).expect("nodes never converged");
        s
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
}
