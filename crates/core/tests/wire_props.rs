use converge_core::clock::Timestamp;
use converge_core::delta::Digest;
use converge_core::lww_map::LwwMap;
use converge_core::wire::{decode_delta, decode_digest, encode_delta, encode_digest};
use proptest::prelude::*;

type Op = (String, Option<String>, u64, u32, u64);

fn ops() -> impl Strategy<Value = Vec<Op>> {
    prop::collection::vec(
        (
            ".{0,12}",
            prop::option::of(".{0,30}"),
            any::<u64>(),
            any::<u32>(),
            any::<u64>(),
        ),
        0..30,
    )
}

fn build(ops: &[Op]) -> LwwMap {
    let mut m = LwwMap::new();
    for (k, v, wall, counter, node) in ops {
        let ts = Timestamp { wall: *wall, counter: *counter, node: *node };
        match v {
            Some(v) => m.set(k, v, ts),
            None => m.delete(k, ts),
        }
    }
    m
}

proptest! {
    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = decode_delta(&bytes);
        let _ = decode_digest(&bytes);
    }

    #[test]
    fn delta_round_trips(x in ops()) {
        let delta = build(&x).delta_for(&Digest::new());
        let back = decode_delta(&encode_delta(&delta)).unwrap();
        prop_assert_eq!(delta, back);
    }

    #[test]
    fn digest_round_trips(x in ops()) {
        let d = build(&x).digest();
        let back = decode_digest(&encode_digest(&d)).unwrap();
        prop_assert_eq!(d, back);
    }

    #[test]
    fn one_corrupted_byte_never_panics(x in ops(), at in any::<usize>(), flip in 1u8..=255) {
        let mut bytes = encode_delta(&build(&x).delta_for(&Digest::new()));
        if !bytes.is_empty() {
            let i = at % bytes.len();
            bytes[i] ^= flip;
        }
        let _ = decode_delta(&bytes);
    }
}
