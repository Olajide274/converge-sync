use converge_core::clock::Timestamp;
use converge_core::lww_map::LwwMap;
use proptest::prelude::*;

// (key, value or delete, wall time, node)
type Op = (u8, Option<u8>, u64, u64);

// Builds a map from random operations. The counter is made unique per
// operation, because a real device never reuses a timestamp.
fn build(ops: &[Op], offset: u32) -> LwwMap {
    let mut m = LwwMap::new();
    for (i, (k, v, wall, node)) in ops.iter().enumerate() {
        let ts = Timestamp {
            wall: *wall,
            counter: offset + i as u32,
            node: *node,
        };
        let key = format!("k{}", k);
        match v {
            Some(v) => m.set(&key, &v.to_string(), ts),
            None => m.delete(&key, ts),
        }
    }
    m
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    prop::collection::vec(
        (0u8..5, prop::option::of(0u8..10), 0u64..50, 0u64..3),
        0..20,
    )
}

proptest! {
    #[test]
    fn merge_order_does_not_matter(x in ops(), y in ops()) {
        let a = build(&x, 0);
        let b = build(&y, 1000);
        let mut ab = a.clone();
        ab.merge(&b);
        let mut ba = b.clone();
        ba.merge(&a);
        prop_assert_eq!(ab, ba);
    }

    #[test]
    fn merge_grouping_does_not_matter(x in ops(), y in ops(), z in ops()) {
        let a = build(&x, 0);
        let b = build(&y, 1000);
        let c = build(&z, 2000);

        let mut left = a.clone();
        left.merge(&b);
        left.merge(&c);

        let mut bc = b.clone();
        bc.merge(&c);
        let mut right = a.clone();
        right.merge(&bc);

        prop_assert_eq!(left, right);
    }

    #[test]
    fn merging_twice_changes_nothing(x in ops(), y in ops()) {
        let a = build(&x, 0);
        let b = build(&y, 1000);
        let mut once = a.clone();
        once.merge(&b);
        let mut twice = once.clone();
        twice.merge(&b);
        prop_assert_eq!(once, twice);
    }
}
