//! Section 14, "Shuffles": every simple graph on 6 pages.
//!
//! A graph is a 15-bit mask over the unordered pairs. Graphs with the same
//! *kept counts* (each page's number of neighbours in each class) form a
//! family; the chain must reach all of a family, uniformly, and never leave it.

use std::collections::BTreeMap;

use rayon::prelude::*;

use super::*;
use crate::seeds::Seeds;

const PAGES: usize = 6;
const GRAPHS: u32 = 1 << 15;
const CLASSES: [(&str, [u32; PAGES]); 3] = [
    ("6", [0; PAGES]),
    ("3+3", [0, 0, 0, 1, 1, 1]),
    ("2+4", [0, 0, 1, 1, 1, 1]),
];

fn pairs() -> impl Iterator<Item = [u32; 2]> {
    (0..PAGES as u32).flat_map(|b| (0..b).map(move |a| [a, b]))
}

fn mask(edges: &[Edge]) -> u32 {
    let bit = |[a, b]: [u32; 2]| a.min(b) + a.max(b) * (a.max(b) - 1) / 2;
    edges.iter().map(|edge| 1 << bit(edge.ends)).sum()
}

fn graph(mask: u32) -> Graph {
    let edges = pairs()
        .enumerate()
        .filter(|(bit, _)| mask >> bit & 1 == 1)
        .map(|(bit, ends)| Edge {
            ends,
            record: bit as u32,
        })
        .collect();
    Graph::try_new(PAGES, edges).unwrap()
}

/// Each page's number of neighbours in each of two classes.
fn kept(edges: &[Edge], classes: &[u32]) -> Vec<[u32; 2]> {
    let mut counts = vec![[0; 2]; classes.len()];
    for &Edge { ends: [a, b], .. } in edges {
        counts[a as usize][classes[b as usize] as usize] += 1;
        counts[b as usize][classes[a as usize] as usize] += 1;
    }
    counts
}

fn families(classes: &[u32; PAGES]) -> Vec<Vec<u32>> {
    let mut families: BTreeMap<_, Vec<u32>> = BTreeMap::new();
    for m in 1..GRAPHS {
        families
            .entry(kept(graph(m).edges(), classes))
            .or_default()
            .push(m);
    }
    families.into_values().collect()
}

/// For every one of the 32,767 graphs, follow every draw a step can make. The
/// chance of going from one graph to another must equal the chance of coming
/// back, which makes the uniform distribution stationary, and each family must
/// be connected. With rejected steps that proves the limit is uniform.
#[test]
fn every_family_is_connected_and_transitions_are_symmetric() {
    for (name, classes) in CLASSES {
        // Draws leading from one graph to another, by size of the group drawn
        // from; each has probability 1 / (2|E| · size).
        let moves: Vec<BTreeMap<(u32, u32), u32>> = (0..GRAPHS)
            .into_par_iter()
            .map(|m| {
                let mut found = BTreeMap::new();
                if m == 0 {
                    return found;
                }
                let g = graph(m);
                let shuffle = Shuffle::try_new(&g, &classes).unwrap();
                let before = kept(g.edges(), &classes);
                let fresh = shuffle.chain(Seeds::default().generator("unused"));
                for first in 0..shuffle.groups.len() as u32 {
                    let (start, length) = shuffle.groups[first as usize];
                    for i in start..start + length {
                        let mut chain = fresh.clone();
                        let step = chain.swap(first, shuffle.slots[i as usize]);
                        let to = mask(chain.edges());
                        assert_eq!(step == Step::Accepted, to != m);
                        assert_ne!(step, Step::Rejected(Rejection::SameProposals));
                        if to != m {
                            assert_eq!(kept(chain.edges(), &classes), before);
                            *found.entry((to, length)).or_insert(0) += 1;
                        }
                    }
                }
                found
            })
            .collect();
        for (from, found) in moves.iter().enumerate() {
            for (&(to, length), count) in found {
                let back = moves[to as usize].get(&(from as u32, length));
                assert_eq!(back, Some(count), "classes {name}: {from} to {to}");
            }
        }
        let families = families(&classes);
        for family in &families {
            let mut reached = vec![family[0]];
            let mut next = 0;
            while next < reached.len() {
                for &(to, _) in moves[reached[next] as usize].keys() {
                    if !reached.contains(&to) {
                        reached.push(to);
                    }
                }
                next += 1;
            }
            reached.sort_unstable();
            assert_eq!(&reached, family, "classes {name}");
        }
        println!("classes {name}: {} families", families.len());
    }
}

/// Upper tail of the chi-squared distribution, `Q(df/2, x/2)`, by the series
/// or the continued fraction for the incomplete gamma function.
fn chi_squared_tail(x: f64, df: u32) -> f64 {
    let (a, x) = (f64::from(df) / 2.0, x / 2.0);
    // ln Γ(a) by recurrence from Γ(1) or Γ(½).
    let mut ln_gamma = if df.is_multiple_of(2) {
        0.0
    } else {
        std::f64::consts::PI.sqrt().ln()
    };
    let mut z = if df.is_multiple_of(2) { 1.0 } else { 0.5 };
    while z < a {
        ln_gamma += f64::ln(z);
        z += 1.0;
    }
    let front = (a * x.ln() - x - ln_gamma).exp();
    if x < a + 1.0 {
        let (mut term, mut sum) = (1.0 / a, 1.0 / a);
        for n in 1..10_000 {
            term *= x / (a + f64::from(n));
            sum += term;
        }
        1.0 - front * sum
    } else {
        let mut fraction = 0.0;
        for n in (1..10_000).rev() {
            let n = f64::from(n);
            fraction = n * (n - a) / (x + 2.0 * n + 1.0 - a - fraction);
        }
        front / (x + 1.0 - a - fraction)
    }
}

#[test]
fn chi_squared_tail_matches_tables() {
    for (x, df, p) in [
        (3.841_459, 1, 0.05),
        (18.307_038, 10, 0.05),
        (24.995_790, 15, 0.05),
        (29.588_298, 10, 0.001),
        (111.055_1, 69, 0.001),
        (4.865_182, 10, 0.9),
    ] {
        let found = chi_squared_tail(x, df);
        assert!((found - p).abs() < 1e-6, "Q({x}; {df}) = {found}");
    }
}

/// Independent chains, started from one graph of the family, end on each graph
/// equally often.
#[test]
fn chains_end_uniformly_over_a_family() {
    for (name, classes) in CLASSES {
        let mut families = families(&classes);
        // The three largest families, those hardest to cover.
        families.sort_by_key(|family| std::cmp::Reverse(family.len()));
        for (rank, family) in families.iter().take(3).enumerate() {
            let start = graph(family[0]);
            let shuffle = Shuffle::try_new(&start, &classes).unwrap();
            let chains = 200 * family.len() as u64;
            let purpose = format!("test/uniform/{name}/{rank}");
            let ends: Vec<u32> = (0..chains)
                .into_par_iter()
                .map(|r| {
                    let mut chain = shuffle.chain(Seeds::default().indexed(&purpose, r));
                    chain.advance(50 * start.edges().len() as u64);
                    mask(chain.edges())
                })
                .collect();
            let mut counts: BTreeMap<u32, u32> = family.iter().map(|&m| (m, 0)).collect();
            for end in ends {
                *counts.get_mut(&end).expect("chains stay in the family") += 1;
            }
            assert!(counts.values().all(|&c| c > 0), "every graph is reached");
            let expected = 200.0;
            let x: f64 = counts
                .values()
                .map(|&c| (f64::from(c) - expected).powi(2) / expected)
                .sum();
            let p = chi_squared_tail(x, family.len() as u32 - 1);
            println!(
                "classes {name}, {} graphs, {chains} chains: chi-squared {x:.1}, p = {p:.3}",
                family.len()
            );
            assert!(p > 0.001, "classes {name}: p = {p}");
        }
    }
}

/// One long chain per class vector on a graph large enough to have every kind
/// of step, checked after each accepted one.
#[test]
fn kept_counts_and_records_are_exact_after_every_accepted_step() {
    for (name, classes) in CLASSES {
        // A six-cycle with two chords.
        let ends = [
            [0, 1],
            [2, 1],
            [2, 3],
            [4, 3],
            [4, 5],
            [0, 5],
            [0, 3],
            [1, 4],
        ];
        let edges: Vec<Edge> = (100..)
            .zip(ends)
            .map(|(record, ends)| Edge { ends, record })
            .collect();
        let start = Graph::try_new(PAGES, edges).unwrap();
        let shuffle = Shuffle::try_new(&start, &classes).unwrap();
        let mut chain = shuffle.chain(Seeds::default().generator("test/kept"));
        let class_of = |edge: &Edge| edge.ends.map(|page| classes[page as usize]);
        let steps = 20_000;
        for _ in 0..steps {
            let before = chain.edges().to_vec();
            if chain.step() != Step::Accepted {
                assert_eq!(chain.edges(), before);
                continue;
            }
            let now = chain.edges();
            assert!(Graph::try_new(PAGES, now.to_vec()).is_ok(), "simple graph");
            assert_eq!(kept(now, &classes), kept(start.edges(), &classes));
            assert_eq!(now.iter().zip(&before).filter(|(x, y)| x != y).count(), 2);
            for (edge, original) in now.iter().zip(start.edges()) {
                assert_eq!(edge.record, original.record);
                assert_eq!(class_of(edge), class_of(original));
            }
            for [a, b] in pairs() {
                let edge = now.iter().any(|e| e.ends == [a, b] || e.ends == [b, a]);
                assert_eq!(chain.present.contains(a, b), edge);
            }
        }
        let tally = chain.tally();
        assert_eq!(tally.steps(), steps);
        assert!(tally.accepted > 0 && tally.same_edge > 0 && tally.pair_exists > 0);
        println!("classes {name}: {tally:?}");
    }
}

/// `(a, b) = (0, 1)` and `(c, d) = (3, 2)`, drawn as slots 0 and 3.
#[test]
fn records_keep_their_direction() {
    let edges = vec![
        Edge {
            ends: [0, 1],
            record: 7,
        },
        Edge {
            ends: [2, 3],
            record: 8,
        },
    ];
    let g = Graph::try_new(4, edges).unwrap();
    let shuffle = Shuffle::try_new(&g, &[0; 4]).unwrap();
    let mut chain = shuffle.chain(Seeds::default().generator("unused"));
    assert_eq!(chain.swap(0, 3), Step::Accepted);
    // `d` = 2 takes the part of `b` in record 7: second place. `b` = 1 takes
    // the part of `d` in record 8: first place.
    assert_eq!(chain.edges()[0].ends, [0, 2]);
    assert_eq!(chain.edges()[1].ends, [1, 3]);
    assert_eq!(chain.edges()[1].record, 8);
}

#[test]
fn joint_classes_separate_every_combination() {
    assert_eq!(
        joint_classes(&[5, 5, 9, 9, 5], &[1, 2, 1, 2, 1]),
        Ok(vec![0, 1, 2, 3, 0])
    );
    assert!(joint_classes(&[1], &[]).is_err());
}
