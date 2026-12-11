use crate::network::Sim;
use crate::rng::Rng;
use converge_core::clock::Clock;
use converge_core::delta::Digest;
use converge_core::lww_map::LwwMap;
use converge_core::wire::{decode_delta, encode_delta};

/// Wraps a Sim and randomly crashes nodes. A crashed node comes back with
/// its last saved snapshot and a fresh clock, losing everything since.
pub struct CrashSim {
    pub sim: Sim,
    rng: Rng,
    saved: Vec<Vec<u8>>,
    ticks: u64,
    pub crash_percent: u64,
    pub snapshot_every: u64,
    pub crashes: u64,
}

fn snapshot(map: &LwwMap) -> Vec<u8> {
    encode_delta(&map.delta_for(&Digest::new()))
}

impl CrashSim {
    pub fn new(sim: Sim, seed: u64) -> Self {
        let saved = sim.nodes.iter().map(|n| snapshot(&n.map)).collect();
        CrashSim {
            sim,
            rng: Rng::new(seed ^ 0xC4A5_11ED),
            saved,
            ticks: 0,
            crash_percent: 2,
            snapshot_every: 10,
            crashes: 0,
        }
    }

    pub fn step(&mut self, edit: bool) {
        self.sim.step(edit);
        self.ticks += 1;

        for i in 0..self.sim.nodes.len() {
            if self.rng.chance(self.crash_percent) {
                let delta = decode_delta(&self.saved[i]).expect("own snapshot must decode");
                let mut map = LwwMap::new();
                map.apply_delta(&delta);
                self.sim.nodes[i].map = map;
                self.sim.nodes[i].clock = Clock::new(i as u64);
                self.crashes += 1;
            }
        }

        if self.ticks % self.snapshot_every == 0 {
            for i in 0..self.sim.nodes.len() {
                self.saved[i] = snapshot(&self.sim.nodes[i].map);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Mode;

    fn run(seed: u64, mode: Mode) -> CrashSim {
        let mut c = CrashSim::new(Sim::with_mode(seed, 5, mode), seed);
        for _ in 0..300 {
            c.step(true);
        }
        c.sim.heal(2000).expect("nodes never converged after crashes");
        c
    }

    #[test]
    fn crashes_really_happen() {
        let c = run(42, Mode::Full);
        assert!(c.crashes > 0);
    }

    #[test]
    fn converges_despite_crashes_in_every_mode() {
        for mode in [Mode::Full, Mode::Delta, Mode::Bucket] {
            for seed in 0..50 {
                run(seed, mode);
            }
        }
    }
}
