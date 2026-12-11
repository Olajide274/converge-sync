# converge-sync
[![CI](https://github.com/Olajide274/converge-sync/actions/workflows/ci.yml/badge.svg)](https://github.com/Olajide274/converge-sync/actions)

Offline-first sync in Rust. Devices edit the same data with no connection, and when they reconnect they merge into the same result, with no conflicts and no central server.

## The problem

Field agents, shop tablets and phones often work for hours without signal. If two devices change the same record offline, a normal app either loses one edit or refuses to work. `converge-sync` uses a CRDT (conflict-free replicated data type) so every device can keep working and all of them end up identical after merging.

## Try it

```
cargo run -p converge-cli            # default seed 42
cargo run -p converge-cli -- 7       # any seed replays the exact same run
```

Example output:

```
5 nodes, 30% of messages dropped, clocks wrong by up to 5s

tick  50 | sent  250 | dropped   76 | live keys per node [7, 8, 9, 7, 8] | converged: false
tick 100 | sent  500 | dropped  161 | live keys per node [9, 9, 9, 9, 9] | converged: true
tick 150 | sent  750 | dropped  240 | live keys per node [8, 8, 8, 8, 8] | converged: false
tick 200 | sent 1000 | dropped  308 | live keys per node [7, 7, 7, 7, 7] | converged: false

network repaired, edits stopped...
all 5 nodes identical after 3 rounds
```

## Benchmark

~~~
cargo run --release -p converge-cli -- bench 42 500
cargo run --release -p converge-cli -- bench 42 5000
~~~

Same seed, same chaos, three sync strategies. 5 nodes, 200 random edits, 30% of messages dropped, device clocks wrong by up to 5 seconds, records of about 200 bytes. Sizes are real encoded bytes from the wire format in `converge-core`.

| Records | Strategy | Data sent | Messages | Rounds to converge after repair | vs full |
|---|---|---|---|---|---|
| 500 | Full state | 106,510 KB | 1,025 | 5 | 1x |
| 500 | Delta (key digest) | 4,997 KB | 1,732 | 4 | 21.3x less |
| 500 | Bucketed digest | 8,768 KB | 2,571 | 7 | 12.1x less |
| 5,000 | Full state | 1,087,757 KB | 1,025 | 5 | 1x |
| 5,000 | Delta (key digest) | 49,352 KB | 1,732 | 4 | 22.0x less |
| 5,000 | Bucketed digest | 9,232 KB | 2,666 | 9 | **117.8x less** |

The key digest grows with the record count, so delta's bandwidth grows with it. The bucketed digest sends 1,024 fixed-size fingerprints first and only looks inside buckets that differ, so its cost barely moves as data grows.

Tradeoffs: at 500 records plain delta wins, because the fixed fingerprint cost is larger than the key digest. Bucketed sync also uses a 4-step exchange, so it sends more messages and converges more slowly. It trades latency for bandwidth, and only pays off on larger data.

Limits, stated honestly: one seed per row, not an average over many seeds. Bucketing is one level, not a full Merkle tree. No compression yet. The crossover point between 500 and 5,000 records has not been measured.

## What is inside

- **converge-core**: a hybrid logical clock (orders edits even when device clocks are wrong), a last-writer-wins map with tombstones so deleted keys cannot come back, and the sync logic: key digests with deltas, and a bucketed digest (1,024 fingerprints) that skips every bucket that already matches.
- **converge-sim**: a seeded, deterministic network simulator that drops, delays and reorders messages and skews device clocks. Same seed, same run, so any failure can be replayed. It runs three sync strategies (full state, delta, bucketed) and counts the bytes each one sends.
- **converge-cli**: the chaos demo and the bandwidth benchmark.

## How it is tested

39 tests, all run by CI on Linux and Windows.

- Unit tests for the clock, the map, delta sync, the bucketed digest and the wire format. Two check that a delta or bucket sync gives exactly the same result as a full merge.
- Property tests (proptest) that check merging is order-independent, grouping-independent and idempotent on random data.
- Wire property tests: any valid message survives encode then decode unchanged, and random or corrupted bytes make the decoder return an error, never panic.
- Simulator tests: 100 seeds per sync mode with heavy message loss and skewed clocks must converge, the same seed must replay the same run, and delta and bucketed sync must really send fewer bytes.
- Crash tests: 50 seeds per sync mode where nodes randomly die and restart from old snapshots must still converge.

~~~
cargo test --workspace
~~~

See [DESIGN.md](DESIGN.md) for the decisions, tradeoffs and limits.

## Roadmap

Done: hybrid logical clock, LWW map with tombstones, property tests, seeded network simulator, delta sync, bucketed digest, binary wire format with real byte counts, wire property tests, crash and restart simulation, CI.

Next:

- Multi-level Merkle tree, so a sync can skip whole groups of buckets and need fewer round trips
- Compression, then re-run the benchmark and measure where bucketed sync starts beating plain delta
- Coverage-guided fuzzing and persisting the clock across restarts
- Relay server and mobile bindings
- A server-side ledger that accepts offline intents with idempotency keys (balances use append-only entries, not LWW)

## License

MIT
