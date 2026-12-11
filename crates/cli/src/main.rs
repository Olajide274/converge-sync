use converge_sim::network::Sim;

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);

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
