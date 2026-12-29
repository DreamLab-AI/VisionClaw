//! Time of the shuffles at the size of the real graph, on an invented one.
//!
//! `cargo test --release --test shuffle_cost -- --ignored --nocapture`, with
//! `RAYON_NUM_THREADS` to limit the threads.

use std::collections::HashSet;
use std::time::Instant;

use coanalysis::seeds::Seeds;
use coanalysis::shuffle::{joint_classes, run, Edge, Graph, Plan, Shuffle, CHECKPOINTS};
use rand::Rng;

const PAGES: u32 = 9_900;
const EDGES: usize = 101_000;

/// Classes of falling size: class `i` is about `ratio` times class `i − 1`.
fn uneven_classes(count: i32, ratio: f64, purpose: &str) -> Vec<u32> {
    let mut rng = Seeds::default().generator(purpose);
    let total: f64 = (0..count).map(|i| ratio.powi(i)).sum();
    (0..PAGES)
        .map(|_| {
            let mut left = rng.gen::<f64>() * total;
            (0..count - 1)
                .position(|i| {
                    left -= ratio.powi(i);
                    left < 0.0
                })
                .unwrap_or(count as usize - 1) as u32
        })
        .collect()
}

/// Ends drawn in proportion to a heavy-tailed popularity, no pair twice.
fn heavy_tailed_graph() -> Graph {
    let mut rng = Seeds::default().generator("test/cost/graph");
    let mut total = 0.0;
    let cumulative: Vec<f64> = (0..PAGES)
        .map(|_| {
            total += rng.gen_range(0.016_f64..1.0).powf(-0.9);
            total
        })
        .collect();
    let mut seen = HashSet::new();
    let mut edges = Vec::with_capacity(EDGES);
    while edges.len() < EDGES {
        let [a, b] = [(); 2].map(|()| {
            let at = rng.gen::<f64>() * total;
            cumulative.partition_point(|&c| c <= at) as u32
        });
        if a != b && seen.insert([a.min(b), a.max(b)]) {
            edges.push(Edge {
                ends: [a, b],
                record: edges.len() as u32,
            });
        }
    }
    Graph::try_new(PAGES as usize, edges).unwrap()
}

#[test]
#[ignore = "minutes of processor time; run it in release mode"]
fn four_shuffles_at_full_size() {
    let graph = heavy_tailed_graph();
    let mut degrees = graph.degrees();
    degrees.sort_unstable();
    println!(
        "degree: median {}, largest {}",
        degrees[degrees.len() / 2],
        degrees[degrees.len() - 1]
    );
    let domain = uneven_classes(10, 0.75, "test/cost/domain");
    let tool = uneven_classes(12, 0.6, "test/cost/tool");
    let both = joint_classes(&domain, &tool).unwrap();
    let seeds = Seeds::default();
    let plan = Plan::default();
    let threads = rayon::current_num_threads();
    let start = Instant::now();
    for (name, classes) in [
        ("S1", &vec![0; PAGES as usize]),
        ("S2", &domain),
        ("S3", &tool),
        ("S4", &both),
    ] {
        let shuffle = Shuffle::try_new(&graph, classes).unwrap();
        let alone = Instant::now();
        let mut chain = shuffle.chain(seeds.generator("test/cost/alone"));
        chain.advance(CHECKPOINTS[2] * EDGES as u64);
        let alone = alone.elapsed().as_secs_f64();
        let all = Instant::now();
        let found = run(&graph, classes, &tool, name, &seeds, &plan).unwrap();
        let all = all.elapsed().as_secs_f64();
        println!(
            "{name}: one chain alone {alone:.2} s; {} chains on {threads} threads {all:.1} s, \
             {:.2} thread-seconds each; {:?}, extended {}; acceptance {:.3}",
            plan.chains,
            all * threads as f64 / plan.chains as f64,
            found.mixing(),
            found.extended(),
            found.chains[0].checkpoints[2].tally.acceptance(),
        );
        for s in &found.tests[0].statistics {
            println!(
                "    {:?}: {:.6}, then {:.6}, deviation {:.6}",
                s.statistic, s.earlier_mean, s.later_mean, s.later_deviation
            );
        }
    }
    println!("total {:.1} s", start.elapsed().as_secs_f64());
}
