use converge_sim::network::{Mode, Sim};

fn main() {
    let arg = std::env::args().nth(1);
    if arg.as_deref() == Some("crossover") {
        crossover();
    } else if arg.as_deref() == Some("bench") {
        let seed = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(42);
        let keys = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(500);
        bench(seed, keys);
    } else {
        chaos(arg.and_then(|s| s.parse().ok()).unwrap_or(42));
    }
}

fn bench(seed: u64, keys: u64) {
    println!("converge-sync bandwidth benchmark");
    println!("seed: {}", seed);
    println!("5 nodes, {} records of ~200 bytes each, 200 edits, 30% of messages dropped\n", keys);

    let mut totals = Vec::new();
    for mode in [Mode::Full, Mode::Delta, Mode::Bucket] {
        let mut sim = Sim::with_mode(seed, 5, mode);
        sim.seed_data(keys, 200);
        for _ in 0..200 {
            sim.step(true);
        }
        match sim.heal(2000) {
            Some(rounds) => {
                println!(
                    "{:<8} sent {:>9.1} KB in {:>5} messages, converged {} rounds after repair",
                    format!("{:?}", mode),
                    sim.bytes as f64 / 1024.0,
                    sim.sent,
                    rounds
                );
                totals.push(sim.bytes as f64);
            }
            None => {
                println!("{:?} FAILED to converge (seed {})", mode, seed);
                std::process::exit(1);
            }
        }
    }
    println!("\ndelta  used {:.1}x less bandwidth than full", totals[0] / totals[1]);
    println!("bucket used {:.1}x less bandwidth than full", totals[0] / totals[2]);
}

fn chaos(seed: u64) {
    println!("converge-sync chaos demo");
    println!("seed: {}  (run again with the same seed to replay this exact run)\n", seed);

    let mut sim = Sim::new(seed, 5);
    println!("5 nodes, {}% of messages dropped, clocks wrong by up to 5s\n", sim.drop_percent);

    for tick in 1..=200 {
        sim.step(true);
        if tick % 50 == 0 {
            let sizes: Vec<usize> = sim.nodes.iter().map(|n| n.map.len()).collect();
            println!(
                "tick {:>3} | sent {:>4} | dropped {:>4} | live keys per node {:?} | converged: {}",
                tick, sim.sent, sim.dropped, sizes, sim.converged()
            );
        }
    }

    println!("\nnetwork repaired, edits stopped...");
    match sim.heal(1000) {
        Some(rounds) => {
            println!("all 5 nodes identical after {} rounds\n", rounds);
            println!("final data on every node:");
            for i in 0..10 {
                let key = format!("k{}", i);
                match sim.nodes[0].map.get(&key) {
                    Some(v) => println!("  {} = {}", key, v),
                    None => println!("  {} = (deleted or never set)", key),
                }
            }
        }
        None => {
            println!("FAILED to converge. Replay with: cargo run -p converge-cli -- {}", seed);
            std::process::exit(1);
        }
    }
}

fn crossover() {
    let seed = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(42);
    println!("converge-sync crossover: plain delta vs bucketed digest");
    println!("seed: {}, 5 nodes, ~200 byte records, 200 edits, 30% of messages dropped\n", seed);
    println!("{:>8} | {:>12} | {:>12} | winner", "records", "delta KB", "bucket KB");
    for keys in [500u64, 1000, 2000, 3000, 5000] {
        let mut kb = Vec::new();
        for mode in [Mode::Delta, Mode::Bucket] {
            let mut sim = Sim::with_mode(seed, 5, mode);
            sim.seed_data(keys, 200);
            for _ in 0..200 {
                sim.step(true);
            }
            if sim.heal(2000).is_none() {
                println!("{:?} FAILED to converge at {} records (seed {})", mode, keys, seed);
                std::process::exit(1);
            }
            kb.push(sim.bytes as f64 / 1024.0);
        }
        let winner = if kb[1] < kb[0] { "bucket" } else { "delta" };
        println!("{:>8} | {:>12.1} | {:>12.1} | {}", keys, kb[0], kb[1], winner);
    }
}
