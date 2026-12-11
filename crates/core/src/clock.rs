use std::cmp::Ordering;

/// A timestamp that orders edits across devices, even when clocks disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Timestamp {
    pub wall: u64,    // milliseconds
    pub counter: u32, // breaks ties within the same millisecond
    pub node: u64,    // which device made this
}

impl Ord for Timestamp {
    fn cmp(&self, other: &Self) -> Ordering {
        self.wall
            .cmp(&other.wall)
            .then(self.counter.cmp(&other.counter))
            .then(self.node.cmp(&other.node))
    }
}

impl PartialOrd for Timestamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A hybrid logical clock. Time is passed in, so tests (and the
/// simulator later) can control it exactly.
pub struct Clock {
    node: u64,
    last: Timestamp,
}

impl Clock {
    pub fn new(node: u64) -> Self {
        Clock {
            node,
            last: Timestamp { wall: 0, counter: 0, node },
        }
    }

    /// Call this when this device makes a local edit.
    pub fn tick(&mut self, now_ms: u64) -> Timestamp {
        if now_ms > self.last.wall {
            self.last = Timestamp { wall: now_ms, counter: 0, node: self.node };
        } else {
            self.last.counter += 1;
        }
        self.last
    }

    /// Call this when a timestamp arrives from another device.
    pub fn receive(&mut self, now_ms: u64, remote: Timestamp) -> Timestamp {
        let wall = now_ms.max(self.last.wall).max(remote.wall);
        let counter = if wall == self.last.wall && wall == remote.wall {
            self.last.counter.max(remote.counter) + 1
        } else if wall == self.last.wall {
            self.last.counter + 1
        } else if wall == remote.wall {
            remote.counter + 1
        } else {
            0
        };
        self.last = Timestamp { wall, counter, node: self.node };
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_moves_forward() {
        let mut c = Clock::new(1);
        let a = c.tick(100);
        let b = c.tick(200);
        assert!(b > a);
    }

    #[test]
    fn same_millisecond_still_increases() {
        let mut c = Clock::new(1);
        let a = c.tick(100);
        let b = c.tick(100);
        assert!(b > a);
    }

    #[test]
    fn clock_going_backwards_is_ignored() {
        let mut c = Clock::new(1);
        let a = c.tick(500);
        let b = c.tick(100); // device clock jumped back
        assert!(b > a);
    }

    #[test]
    fn receiving_a_future_timestamp_moves_us_past_it() {
        let mut a = Clock::new(1);
        let mut b = Clock::new(2);
        let from_a = a.tick(9_000); // A's clock is far ahead
        let next_b = b.receive(100, from_a);
        assert!(next_b > from_a);
    }

    #[test]
    fn different_nodes_never_tie() {
        let mut a = Clock::new(1);
        let mut b = Clock::new(2);
        let ta = a.tick(100);
        let tb = b.tick(100);
        assert_ne!(ta, tb);
    }
}
