//! Section 14, "Determinism": the same bytes for any number of threads.

use coanalysis::seeds::{ChaCha20Rng, Seeds, BOOTSTRAP};
use coanalysis::shuffle::{self, Edge, Graph};
use coanalysis::stats::{self, Item, Kind, Measure, Method, Sample, Score};
use rand::Rng;
use serde::Serialize;

const PAGES: u32 = 200;

fn bytes<T: Serialize + Send>(threads: usize, work: impl Fn() -> T + Sync) -> Vec<u8> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    serde_json::to_vec(&pool.install(&work)).unwrap()
}

fn same_for_any_threads<T: Serialize + Send>(work: impl Fn() -> T + Sync) {
    let one = bytes(1, &work);
    assert!(one.len() > 1_000, "there is something to compare");
    for threads in [2, 7, 40] {
        assert!(bytes(threads, &work) == one, "{threads} threads differ");
    }
}

fn random_pair(rng: &mut ChaCha20Rng) -> [u32; 2] {
    loop {
        let [a, b] = [rng.gen_range(0..PAGES), rng.gen_range(0..PAGES)];
        if a != b {
            return [a, b];
        }
    }
}

#[test]
fn bootstrap_does_not_depend_on_threads() {
    let mut rng = Seeds::default().generator("test/determinism");
    let items: Vec<Item> = (0..600)
        .map(|i| Item {
            pages: random_pair(&mut rng),
            kind: if i % 2 == 0 {
                Kind::Linked
            } else {
                Kind::Unlinked
            },
        })
        .collect();
    let methods = ["NL", "SN", "KW"]
        .map(|name| Method {
            name: name.into(),
            scores: (0..600)
                .map(|_| Score::round(rng.gen_range(0..90) as f64 / 7.0).unwrap())
                .collect(),
        })
        .to_vec();
    let sample = Sample::try_new(PAGES as usize, items, methods).unwrap();
    let plan = stats::Plan {
        replicates: 499,
        measures: vec![Measure::Auc, Measure::TopShare(50)],
    };
    same_for_any_threads(|| {
        sample
            .bootstrap(&Seeds::default(), BOOTSTRAP, &plan)
            .unwrap()
    });
}

#[test]
fn shuffles_do_not_depend_on_threads() {
    let mut rng = Seeds::default().generator("test/determinism/graph");
    let mut edges: Vec<Edge> = Vec::new();
    while edges.len() < 300 {
        let [a, b] = random_pair(&mut rng);
        if edges.iter().all(|e| e.ends != [a, b] && e.ends != [b, a]) {
            edges.push(Edge {
                ends: [a, b],
                record: edges.len() as u32,
            });
        }
    }
    let graph = Graph::try_new(PAGES as usize, edges).unwrap();
    let domain: Vec<u32> = (0..PAGES).map(|p| p % 4).collect();
    let tool: Vec<u32> = (0..PAGES).map(|p| p % 7 / 2).collect();
    // The second plan cannot pass, so its chains are paused and resumed.
    for tolerance in [shuffle::TOLERANCE, 0.0] {
        let plan = shuffle::Plan {
            chains: 45,
            tolerance,
            ..shuffle::Plan::default()
        };
        same_for_any_threads(|| {
            shuffle::run(&graph, &domain, &tool, "S2", &Seeds::default(), &plan).unwrap()
        });
    }
}
