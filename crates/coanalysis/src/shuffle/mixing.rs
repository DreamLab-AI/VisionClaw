//! Independent chains, their diagnostics and the mixing rule (section 8.2).

use rayon::prelude::*;
use serde::Serialize;

use super::chain::{Chain, Paused, Shuffle, Tally};
use super::graph::{Edge, Graph, PairSet};
use super::{mean_and_deviation, Error};
use crate::seeds::{shuffle_purpose, Seeds};

/// Chains per shuffle, `R`.
pub const CHAINS: usize = 200;

/// Steps per edge at which the diagnostics are recorded.
pub const CHECKPOINTS: [u64; 3] = [10, 25, 50];

/// Further checkpoints for a shuffle that has not mixed.
pub const EXTENSION: [u64; 2] = [100, 200];

/// Largest difference of means allowed, in standard deviations over chains.
pub const TOLERANCE: f64 = 0.25;

/// Number and length of the chains.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Chains, `R`.
    pub chains: usize,
    /// Rising checkpoints in steps per edge. The last two are compared, and
    /// the last is the length of the chain.
    pub checkpoints: Vec<u64>,
    /// Checkpoints added, for all chains, if those do not agree; again the last
    /// two are compared.
    pub extension: Vec<u64>,
    /// Allowed difference of means, in standard deviations.
    pub tolerance: f64,
}

impl Default for Plan {
    /// The registered values.
    fn default() -> Self {
        Self {
            chains: CHAINS,
            checkpoints: CHECKPOINTS.to_vec(),
            extension: EXTENSION.to_vec(),
            tolerance: TOLERANCE,
        }
    }
}

impl Plan {
    fn check(&self) -> Result<(), Error> {
        if self.chains < 2 {
            return Err(Error::TooFewChains(self.chains));
        }
        let all = [&self.checkpoints[..], &self.extension[..]].concat();
        let rising = all.windows(2).all(|w| w[0] < w[1]);
        if self.checkpoints.len() < 2 || self.extension.len() < 2 || !rising {
            return Err(Error::InvalidCheckpoints(all));
        }
        Ok(())
    }
}

/// State of one chain at a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Checkpoint {
    /// Steps per edge taken so far.
    pub steps_per_edge: u64,
    /// Share of pairs that are edges of the original graph.
    pub original_share: f64,
    /// Correlation of the degrees at the two ends of an edge; `None` if all
    /// ends have the same degree.
    pub assortativity: Option<f64>,
    /// Number of triangles.
    pub triangles: u64,
    /// Share of pairs within one class of the second labelling (one tool).
    pub same_class_share: f64,
    /// Steps taken so far, by outcome.
    pub tally: Tally,
}

/// A diagnostic that the mixing rule judges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Statistic {
    /// [`Checkpoint::original_share`].
    OriginalShare,
    /// [`Checkpoint::assortativity`].
    Assortativity,
    /// [`Checkpoint::triangles`].
    Triangles,
}

impl Statistic {
    const ALL: [Self; 3] = [Self::OriginalShare, Self::Assortativity, Self::Triangles];

    /// Swaps keep every degree, so an undefined assortativity is undefined in
    /// all chains at all times. Zero stands for it: a constant, which passes.
    fn of(self, checkpoint: &Checkpoint) -> f64 {
        match self {
            Self::OriginalShare => checkpoint.original_share,
            Self::Assortativity => checkpoint.assortativity.unwrap_or(0.0),
            Self::Triangles => checkpoint.triangles as f64,
        }
    }
}

/// One statistic at the two checkpoints compared.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct StatisticTest {
    /// Which statistic.
    pub statistic: Statistic,
    /// Mean over chains at the earlier checkpoint.
    pub earlier_mean: f64,
    /// Mean over chains at the later one.
    pub later_mean: f64,
    /// Standard deviation over chains at the later one (divisor `R − 1`).
    pub later_deviation: f64,
    /// Whether the means differ by less than the tolerance; with no deviation,
    /// whether they are equal.
    pub passes: bool,
}

/// The mixing rule applied to two checkpoints.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MixingTest {
    /// The two checkpoints, in steps per edge.
    pub compared: [u64; 2],
    /// Share of original pairs, assortativity and triangles.
    pub statistics: Vec<StatisticTest>,
}

impl MixingTest {
    /// Whether every statistic passes.
    #[must_use]
    pub fn mixed(&self) -> bool {
        self.statistics.iter().all(|s| s.passes)
    }

    /// Compare the last two checkpoints of every chain.
    fn of(traces: &[Vec<Checkpoint>], tolerance: f64) -> Self {
        let at =
            |back: usize| -> Vec<Checkpoint> { traces.iter().map(|t| t[t.len() - back]).collect() };
        let (earlier, later) = (at(2), at(1));
        let statistics = Statistic::ALL
            .into_iter()
            .map(|statistic| {
                let summary = |points: &[Checkpoint]| {
                    let values: Vec<f64> = points.iter().map(|p| statistic.of(p)).collect();
                    mean_and_deviation(&values)
                };
                let (earlier_mean, _) = summary(&earlier);
                let (later_mean, later_deviation) = summary(&later);
                let difference = (earlier_mean - later_mean).abs();
                StatisticTest {
                    statistic,
                    earlier_mean,
                    later_mean,
                    later_deviation,
                    passes: if later_deviation == 0.0 {
                        difference == 0.0
                    } else {
                        difference < tolerance * later_deviation
                    },
                }
            })
            .collect();
        Self {
            compared: [earlier[0].steps_per_edge, later[0].steps_per_edge],
            statistics,
        }
    }
}

/// Outcome of the mixing rule for a shuffle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mixing {
    /// The last comparison made passed for every statistic.
    Mixed,
    /// It did not, even after the extension; the shuffle gets no label.
    NotMixed,
}

/// One finished chain.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChainRun {
    /// Diagnostics at every checkpoint reached.
    pub checkpoints: Vec<Checkpoint>,
    /// The last state, the only one that is scored.
    pub graph: Graph,
}

/// All chains of one shuffle.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShuffleRun {
    /// Name of the shuffle, as used in its seeds.
    pub shuffle: String,
    /// The chains, in order of their number.
    pub chains: Vec<ChainRun>,
    /// The mixing rule at the planned length and, if that failed, after the
    /// extension.
    pub tests: Vec<MixingTest>,
}

impl ShuffleRun {
    /// Whether the shuffle mixed, at the planned length or after the extension.
    #[must_use]
    pub fn mixing(&self) -> Mixing {
        if self.tests.last().is_some_and(MixingTest::mixed) {
            Mixing::Mixed
        } else {
            Mixing::NotMixed
        }
    }

    /// Whether the chains were extended.
    #[must_use]
    pub fn extended(&self) -> bool {
        self.tests.len() > 1
    }
}

/// What stays the same while the diagnostics of a shuffle are computed.
struct Observer<'a> {
    pages: usize,
    original: PairSet,
    second: &'a [u32],
    degrees: Vec<u32>,
}

impl Observer<'_> {
    fn observe(&self, chain: &Chain<'_>, steps_per_edge: u64) -> Checkpoint {
        let edges = chain.edges();
        let share = |test: &dyn Fn([u32; 2]) -> bool| {
            edges.iter().filter(|e| test(e.ends)).count() as f64 / edges.len() as f64
        };
        Checkpoint {
            steps_per_edge,
            original_share: share(&|[a, b]| self.original.contains(a, b)),
            assortativity: self.assortativity(edges),
            triangles: self.triangles(edges),
            same_class_share: share(&|[a, b]| self.second[a as usize] == self.second[b as usize]),
            tally: chain.tally(),
        }
    }

    /// Pearson correlation of degrees over oriented edges, from whole-number
    /// sums: `(2|E|·Σ d_a d_b − (Σ d²)²) / (2|E|·Σ d³ − (Σ d²)²)`, the first
    /// sum over oriented edges and the others over pages.
    fn assortativity(&self, edges: &[Edge]) -> Option<f64> {
        let power = |n| -> i128 { self.degrees.iter().map(|&d| i128::from(d).pow(n)).sum() };
        let ends = 2 * edges.len() as i128;
        let products: i128 = edges
            .iter()
            .map(|e| {
                let [x, y] = e.ends.map(|page| i128::from(self.degrees[page as usize]));
                2 * x * y
            })
            .sum();
        let square = power(2).pow(2);
        let variance = ends * power(3) - square;
        (variance != 0).then(|| (ends * products - square) as f64 / variance as f64)
    }

    /// Count each triangle once: point every edge to the end of higher degree
    /// (then higher number), and count common targets of the two ends.
    fn triangles(&self, edges: &[Edge]) -> u64 {
        let mut targets = vec![Vec::new(); self.pages];
        for &Edge { ends: [a, b], .. } in edges {
            let rank = |page: u32| (self.degrees[page as usize], page);
            let (low, high) = if rank(a) < rank(b) { (a, b) } else { (b, a) };
            targets[low as usize].push(high);
        }
        let mut seen_from = vec![u32::MAX; self.pages];
        let mut triangles = 0;
        for (page, own) in (0u32..).zip(&targets) {
            for &target in own {
                seen_from[target as usize] = page;
            }
            triangles += own
                .iter()
                .flat_map(|&target| &targets[target as usize])
                .filter(|&&third| seen_from[third as usize] == page)
                .count() as u64;
        }
        triangles
    }
}

/// Run every chain of one shuffle, in parallel.
///
/// `classes` says which pages may replace each other (S1 to S4). `second` is
/// the labelling, such as tool, whose share of pairs within one class is
/// recorded but not judged. Chain `r` draws from purpose
/// `shuffle/<name>/<r>`, so the outcome does not depend on the threads. If the
/// last two checkpoints disagree, all chains go on from where they are to the
/// extension; if those disagree too, the run is [`Mixing::NotMixed`].
///
/// Memory: one bit per ordered pair of pages for each running thread, and one
/// edge list per chain.
///
/// # Errors
/// If a class vector does not fit the graph or the plan is not usable.
pub fn run(
    graph: &Graph,
    classes: &[u32],
    second: &[u32],
    name: &str,
    seeds: &Seeds,
    plan: &Plan,
) -> Result<ShuffleRun, Error> {
    plan.check()?;
    if second.len() != graph.pages() {
        return Err(Error::ClassCount {
            found: second.len(),
            expected: graph.pages(),
        });
    }
    let shuffle = Shuffle::try_new(graph, classes)?;
    let observer = Observer {
        pages: graph.pages(),
        original: PairSet::of(graph.pages(), graph.edges()),
        second,
        degrees: graph.degrees(),
    };
    let edges = graph.edges().len() as u64;
    let follow = |mut chain: Chain<'_>, checkpoints: &[u64]| -> (Paused, Vec<Checkpoint>) {
        let trace = checkpoints
            .iter()
            .map(|&steps_per_edge| {
                chain.advance(steps_per_edge * edges - chain.tally().steps());
                observer.observe(&chain, steps_per_edge)
            })
            .collect();
        (chain.pause(), trace)
    };

    let (mut states, mut traces): (Vec<Paused>, Vec<Vec<Checkpoint>>) = (0..plan.chains)
        .into_par_iter()
        .map(|r| {
            let rng = seeds.generator(&shuffle_purpose(name, r));
            follow(shuffle.chain(rng), &plan.checkpoints)
        })
        .unzip();
    let mut tests = vec![MixingTest::of(&traces, plan.tolerance)];
    if !tests[0].mixed() {
        let more: Vec<Vec<Checkpoint>>;
        (states, more) = states
            .into_par_iter()
            .map(|state| follow(shuffle.resume(state), &plan.extension))
            .unzip();
        for (trace, more) in traces.iter_mut().zip(more) {
            trace.extend(more);
        }
        tests.push(MixingTest::of(&traces, plan.tolerance));
    }
    let chains = states
        .into_iter()
        .zip(traces)
        .map(|(state, checkpoints)| ChainRun {
            checkpoints,
            graph: Graph::from_checked(graph.pages(), state.into_edges()),
        })
        .collect();
    Ok(ShuffleRun {
        shuffle: name.to_owned(),
        chains,
        tests,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(pages: usize, ends: &[[u32; 2]]) -> Graph {
        let edges = (0..)
            .zip(ends)
            .map(|(record, &ends)| Edge { ends, record })
            .collect();
        Graph::try_new(pages, edges).unwrap()
    }

    fn observe(g: &Graph, original: &Graph, second: &[u32]) -> Checkpoint {
        let observer = Observer {
            pages: g.pages(),
            original: PairSet::of(g.pages(), original.edges()),
            second,
            degrees: g.degrees(),
        };
        let shuffle = Shuffle::try_new(g, second).unwrap();
        let chain = shuffle.chain(Seeds::default().generator("unused"));
        observer.observe(&chain, 0)
    }

    #[test]
    fn diagnostics_by_hand() {
        // A triangle 0-1-2 with a tail 2-3.
        let g = graph(4, &[[0, 1], [1, 2], [2, 0], [3, 2]]);
        let other = graph(4, &[[1, 0], [1, 3], [0, 3], [2, 3]]);
        let seen = observe(&g, &other, &[0, 0, 1, 1]);
        assert_eq!(seen.triangles, 1);
        assert_eq!(seen.original_share, 0.5);
        assert_eq!(seen.same_class_share, 0.5);
        // Degrees 2, 2, 3, 1: Σd² = 18, Σd³ = 44, 2Σ over edges of the product
        // = 2(4 + 6 + 6 + 3) = 38. (8·38 − 324) / (8·44 − 324) = −20/28.
        let r = seen.assortativity.unwrap();
        assert!((r + 5.0 / 7.0).abs() < 1e-12, "{r}");
    }

    #[test]
    fn complete_graph_has_all_triangles_and_no_assortativity() {
        let ends: Vec<[u32; 2]> = (0..7).flat_map(|b| (0..b).map(move |a| [a, b])).collect();
        let g = graph(7, &ends);
        let seen = observe(&g, &g, &[0; 7]);
        assert_eq!(seen.triangles, 35);
        assert_eq!(seen.assortativity, None);
        assert_eq!(seen.original_share, 1.0);
    }

    /// Chains whose share of original pairs is as given at two checkpoints.
    fn traces(shares: &[[f64; 2]]) -> Vec<Vec<Checkpoint>> {
        let point = |steps_per_edge, original_share| Checkpoint {
            steps_per_edge,
            original_share,
            assortativity: None,
            triangles: 4,
            same_class_share: 0.0,
            tally: Tally::default(),
        };
        shares
            .iter()
            .map(|&[x, y]| vec![point(25, x), point(50, y)])
            .collect()
    }

    #[test]
    fn mixing_rule_by_hand() {
        // Later values 1, 2, 3: mean 2, deviation 1, so less than ¼ may differ.
        let mixed = |shift: f64| {
            let shares = [1.0, 2.0, 3.0].map(|y| [y + shift, y]);
            MixingTest::of(&traces(&shares), TOLERANCE).mixed()
        };
        assert!(mixed(0.0));
        assert!(mixed(-0.24));
        assert!(!mixed(0.25), "a difference of exactly a quarter fails");
        // Without deviation only equality passes.
        let still = |x| MixingTest::of(&traces(&[[x, 0.1], [x, 0.1], [x, 0.1]]), TOLERANCE);
        assert!(still(0.1).mixed());
        assert!(!still(0.1 + 1e-9).mixed());
        assert_eq!(still(0.1).statistics[0].later_deviation, 0.0);
        assert_eq!(still(0.1).compared, [25, 50]);
    }

    /// A ring of 40 pages with chords: slow enough for short chains to be
    /// caught before they mix.
    fn ring() -> Graph {
        let ends: Vec<[u32; 2]> = (0..40)
            .flat_map(|a| [[a, (a + 1) % 40], [a, (a + 2) % 40]])
            .collect();
        graph(40, &ends)
    }

    #[test]
    fn unmixed_chains_are_extended_from_where_they_stopped() {
        let g = ring();
        let seeds = Seeds::default();
        let second: Vec<u32> = (0..40).map(|p| p % 3).collect();
        let short = Plan {
            chains: 20,
            checkpoints: vec![0, 1],
            extension: vec![30, 60],
            tolerance: TOLERANCE,
        };
        let found = run(&g, &[0; 40], &second, "S1", &seeds, &short).unwrap();
        assert!(found.extended());
        assert_eq!(found.tests[0].compared, [0, 1]);
        assert_eq!(found.tests[1].compared, [30, 60]);
        for (r, chain) in found.chains.iter().enumerate() {
            let steps: Vec<u64> = chain.checkpoints.iter().map(|c| c.tally.steps()).collect();
            assert_eq!(steps, [0, 80, 2_400, 4_800]);
            // The same as one chain never interrupted.
            let shuffle = Shuffle::try_new(&g, &[0; 40]).unwrap();
            let mut whole = shuffle.chain(seeds.generator(&shuffle_purpose("S1", r)));
            whole.advance(4_800);
            assert_eq!(whole.edges(), chain.graph.edges());
        }

        // With no tolerance the extension cannot succeed either.
        let never = Plan {
            tolerance: 0.0,
            ..short
        };
        let found = run(&g, &[0; 40], &second, "S1", &seeds, &never).unwrap();
        assert!(found.extended());
        assert_eq!(found.mixing(), Mixing::NotMixed);
    }

    #[test]
    fn frozen_chains_count_as_mixed() {
        // Every page its own class: only the same edge can be drawn twice.
        let g = ring();
        let classes: Vec<u32> = (0..40).collect();
        let plan = Plan {
            chains: 3,
            ..Plan::default()
        };
        let found = run(&g, &classes, &classes, "S4", &Seeds::default(), &plan).unwrap();
        assert!(!found.extended());
        assert_eq!(found.mixing(), Mixing::Mixed);
        assert_eq!(found.chains[0].graph, g);
        assert_eq!(found.chains[0].checkpoints[2].tally.acceptance(), 0.0);
    }

    #[test]
    fn unusable_plans_are_refused() {
        let g = ring();
        let attempt = |plan: Plan, classes: usize| {
            run(
                &g,
                &vec![0; classes],
                &[0; 40],
                "S1",
                &Seeds::default(),
                &plan,
            )
            .unwrap_err()
        };
        let plan = Plan::default;
        assert_eq!(
            attempt(
                Plan {
                    chains: 1,
                    ..plan()
                },
                40
            ),
            Error::TooFewChains(1)
        );
        assert!(matches!(
            attempt(
                Plan {
                    extension: vec![50, 200],
                    ..plan()
                },
                40
            ),
            Error::InvalidCheckpoints(_)
        ));
        assert!(matches!(attempt(plan(), 39), Error::ClassCount { .. }));
    }
}
