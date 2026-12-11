# Design notes

What I built, why, and what I rejected. Numbers come from the benchmark in the README.

## Goal

Devices edit the same data offline and end up identical after they reconnect, with no central server deciding who wins. The test of success: under heavy message loss and wrong device clocks, every node converges.

## Decisions

**State-based CRDT with a last-writer-wins map.** Each key stores a value and a timestamp, and merging keeps the newest per key. Merge is order-independent, grouping-independent and idempotent, which the property tests check on random data. I chose it because it is simple enough to prove correct. Cost: when two devices edit the same key, one edit is silently dropped.

**Hybrid logical clock instead of device time.** Phones have wrong clocks. A timestamp is (wall time, counter, node id). The counter orders edits in the same millisecond, the node id breaks every remaining tie, and receiving a remote timestamp moves the local clock forward so time never goes backwards. Time is passed in as an argument, so tests and the simulator control it exactly.

**Tombstones for deletes.** A delete is stored as a value of None with a timestamp. Without it, an old copy of the key on another device would bring the key back. Cost: tombstones are never cleaned up yet, so storage only grows.

**Digest, then delta.** A node sends a list of (key, version) with no values. The receiver replies with only the entries that are newer or missing. A test checks that delta sync gives the same result as a full merge. Measured with real encoded bytes: 22.0x less bandwidth than full-state sync at 5,000 records.

**Bucketed digest.** The key digest grows with the record count, so delta sends more as the data grows. Keys are hashed into 1,024 buckets, and each bucket gets one 64-bit fingerprint (XOR of its entry hashes, so visiting order does not matter). Nodes exchange fingerprints first, then compare keys only inside buckets that differ. A test checks that this gives the same result as a full merge, and another checks that one changed key touches exactly one bucket. Measured at 5,000 records with real bytes: 117.8x less bandwidth than full-state sync, against 22.0x for the plain key digest. At 500 records the plain key digest wins (4,997 KB vs 8,768 KB), because the fixed fingerprints cost more than a small key digest. Cost: a 4-step exchange, so more messages (2,666 vs 1,732) and slower convergence after repair (9 rounds vs 4). It trades latency for bandwidth.

**Binary wire format.** Messages are encoded by hand with no dependencies: numbers are varints (7 bits per byte), strings are a length then UTF-8, and a timestamp is three varints. The decoder never trusts its input. Truncated, garbage or trailing bytes return an error instead of panicking, and a test cuts a valid message at every possible length to check this. Moving the benchmark from estimated sizes to real encoded bytes changed the result: the plain key digest got much smaller (22.0x less than full state, not the 9.2x I first estimated), because varints make timestamps cheap. The bucketed digest's fingerprints are random hashes and do not shrink, so at 500 records plain delta now beats it.

**Crash and restart testing.** A wrapper around the simulator randomly crashes nodes (2% per node per tick). A crashed node comes back with its last snapshot, saved every 10 ticks through the real wire format, and a fresh clock. Tests run 50 seeds in each sync mode and require every node to converge. This proves that nodes still end up identical after restarts, not that no data is lost: an edit that a node never gossiped before crashing is gone for good.

**Deterministic simulator.** A seeded random generator decides drops, delays, reordering and clock errors. The same seed gives the same run, so any failure can be replayed exactly. I wrote the generator myself (splitmix64) to avoid a dependency and keep runs identical across platforms.

## Rejected

- **Device wall clocks alone:** one slow phone would make its edits lose forever.
- **Vector clocks:** they detect concurrent edits precisely but grow with the number of devices. Too heavy for the first version.
- **Operation-based CRDTs:** they send less per edit but need reliable, exactly-once delivery, which is the thing this project assumes we do not have.
- **A central server that decides:** it defeats the offline-first goal.
- **Obfuscation to prevent reverse engineering:** it does not work. Correctness and tests are the protection that matters.

## Limits (not hidden)

- LWW loses one of two concurrent edits to the same key. It must not be used for money. Balances need append-only entries, which merge as a set union.
- The bucketed digest is one level, not a full Merkle tree, and the fingerprints are a fixed size, so tiny maps pay that cost for little gain. I have not measured below 500 records. The hash is not cryptographic, so a fingerprint collision could hide a difference until the next edit in that bucket.
- The benchmark uses one seed per row and no compression. The crossover between plain delta and the bucketed digest (somewhere between 500 and 5,000 records) is not measured.
- Tombstones are never garbage collected.
- Crashes lose unsynced edits. A restarted node resets its clock to zero, which is safe in the simulator because time only moves forward. A real device would have to persist its clock or wait out old timestamps.
- Decoder robustness is tested with random and corrupted bytes using proptest, not with a coverage-guided fuzzer.

## What I would do next

1. A multi-level Merkle tree, so a sync can skip whole groups of buckets and need fewer round trips.
2. Compression, then re-run the benchmark, average over many seeds and measure the delta vs bucket crossover.
3. Coverage-guided fuzzing (cargo fuzz, on Linux or WSL2) and persisting the clock across restarts.
4. A relay server, then a server-side ledger that accepts offline intents with idempotency keys.
