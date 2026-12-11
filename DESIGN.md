# Design notes

What I built, why, and what I rejected. Numbers come from the benchmark in the README.

## Goal

Devices edit the same data offline and end up identical after they reconnect, with no central server deciding who wins. The test of success: under heavy message loss and wrong device clocks, every node converges.

## Decisions

**State-based CRDT with a last-writer-wins map.** Each key stores a value and a timestamp, and merging keeps the newest per key. Merge is order-independent, grouping-independent and idempotent, which the property tests check on random data. I chose it because it is simple enough to prove correct. Cost: when two devices edit the same key, one edit is silently dropped.

**Hybrid logical clock instead of device time.** Phones have wrong clocks. A timestamp is (wall time, counter, node id). The counter orders edits in the same millisecond, the node id breaks every remaining tie, and receiving a remote timestamp moves the local clock forward so time never goes backwards. Time is passed in as an argument, so tests and the simulator control it exactly.

**Tombstones for deletes.** A delete is stored as a value of None with a timestamp. Without it, an old copy of the key on another device would bring the key back. Cost: tombstones are never cleaned up yet, so storage only grows.

**Digest, then delta.** A node sends a list of (key, version) with no values. The receiver replies with only the entries that are newer or missing. A test checks that delta sync gives the same result as a full merge. Measured: 8.9x less bandwidth than full-state sync on the benchmark seed.

**Deterministic simulator.** A seeded random generator decides drops, delays, reordering and clock errors. The same seed gives the same run, so any failure can be replayed exactly. I wrote the generator myself (splitmix64) to avoid a dependency and keep runs identical across platforms.

## Rejected

- **Device wall clocks alone:** one slow phone would make its edits lose forever.
- **Vector clocks:** they detect concurrent edits precisely but grow with the number of devices. Too heavy for the first version.
- **Operation-based CRDTs:** they send less per edit but need reliable, exactly-once delivery, which is the thing this project assumes we do not have.
- **A central server that decides:** it defeats the offline-first goal.
- **Obfuscation to prevent reverse engineering:** it does not work. Correctness and tests are the protection that matters.

## Limits (not hidden)

- LWW loses one of two concurrent edits to the same key. It must not be used for money. Balances need append-only entries, which merge as a set union.
- The digest lists every key, so delta savings shrink as the record count grows.
- Message sizes in the benchmark are estimated, not a real wire format.
- Tombstones are never garbage collected.
- The simulator drops and delays messages but does not model device crashes yet.

## What I would do next

1. Merkle-tree digest, so nodes skip whole groups of keys that already match.
2. A real wire format and compression, then re-run the benchmark with true byte counts.
3. Crash and restart simulation, and fuzzing of the merge logic.
4. A relay server, then a server-side ledger that accepts offline intents with idempotency keys.
