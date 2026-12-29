//! The links-only procedure on `Γ` and on shuffled graphs (`PROTOCOL.md`
//! sections 8.3 and 8.4).
//!
//! [`Procedure`] draws linked pairs of a graph, builds an unlinked pair for each
//! from links and domains alone, and scores SN and NL with the pairs hidden. It
//! reads no text. [`shuffle_all`] runs it on `Γ` in both versions and on the last
//! state of every chain, and compares them.
//!
//! # Order of the draws
//!
//! One generator per graph. First all linked pairs, by a partial Fisher–Yates over
//! the allowed edges in the order of their records; on `Γ` in the version *all
//! links* then one replacement for each eligible edge, in the order drawn, by a
//! partial Fisher–Yates over this run's linked pairs in sample order. Then for
//! each linked pair, up to 1,000 times: the half for `u`, the half for `v`, `w`,
//! `x`. The halves of a domain are ordered by record, then side.
//!
//! # Readings
//!
//! * `(a, b)` is read with the lower page first, on `Γ` and on every `H`.
//! * The half of `u` is any edge read from an allowed page of the domain of `a`,
//!   so `u` is drawn in proportion to its links. Its partner may be a page left
//!   out under 4.3 (1) or (2): the text leaves out only `a`, `b`, `u` and `v`.
//! * If fewer than 10,000 edges are allowed, all are used. An edge without an
//!   unlinked pair after 1,000 draws is left out and counted.
//! * If this run's linked pairs run out, an eligible edge is dropped and counted.

use std::collections::{BTreeMap, HashSet};

use rand::Rng;
use rayon::prelude::*;
use serde::Serialize;

use crate::eligible::{page_pair, Eligible, Ground, PagePair};
use crate::leaks::{below, choose};
use crate::matching::{Matching, MOST_DRAWS, SAMPLE_SIZE};
use crate::run::{is_small, that_add_up, Count};
use crate::scores::Estimate;
use crate::seeds::{graph_purpose, ChaCha20Rng, Seeds, BOOTSTRAP, GRAPH_ALL, GRAPH_ELIGIBLE, OPEN};
use crate::shuffle::{
    self, joint_classes, Comparison, Edge, Graph, Mixing, Plan as ChainPlan, ShuffleRun,
};
use crate::stats::{
    self, AgainstShuffle, Item, Kind, Level, Measure, Method, Plan, Ranking, Sample, Score, DELTA,
};

/// The names of the shuffles, as in section 8.1 and in the seeds.
pub const SHUFFLES: [&str; 4] = ["S1", "S2", "S3", "S4"];

/// The page classes the procedure needs, the same for `Γ` and every `H`.
#[derive(Debug, Clone)]
pub struct Procedure {
    /// Domain number of each page.
    domains: Vec<u32>,
    /// Pages left out under 4.3 (1) and (2).
    left_out: Vec<bool>,
    /// Linked pairs drawn from a graph.
    draws: usize,
}

/// Scored pairs of one graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawn {
    /// The pairs, linked and unlinked in turn.
    pub items: Vec<Item>,
    /// Their SN and NL.
    pub scores: [Vec<Score>; 2],
    /// Linked pairs for which no unlinked pair was found.
    pub unmatched: usize,
}

/// Number the values of a page attribute in order of first appearance.
fn classes<T: Ord>(values: impl Iterator<Item = T>) -> Vec<u32> {
    let mut numbers = BTreeMap::new();
    values
        .map(|value| {
            let next = numbers.len() as u32;
            *numbers.entry(value).or_insert(next)
        })
        .collect()
}

/// `|Nb(p) ∩ Nb(q)|` of two sorted lists, `skip` left out of each.
fn shared(one: &[u32], two: &[u32], skip: [u32; 2]) -> u64 {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < one.len() && j < two.len() {
        match one[i].cmp(&two[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                count += u64::from(one[i] != skip[0] && two[j] != skip[1]);
                i += 1;
                j += 1;
            }
        }
    }
    count
}

fn whole(count: u64) -> Score {
    Score::round(count as f64).expect("a whole number is finite")
}

/// SN and NL of `{p, q}` with the pairs `{p, hidden[0]}` and `{q, hidden[1]}`
/// taken out. `None` hides nothing.
fn score(neighbours: &[Vec<u32>], [p, q]: [u32; 2], hidden: Option<[u32; 2]>) -> [Score; 2] {
    let (one, two) = (&neighbours[p as usize], &neighbours[q as usize]);
    let less = u64::from(hidden.is_some());
    let skip = hidden.unwrap_or([u32::MAX; 2]);
    [
        whole(shared(one, two, skip)),
        whole((one.len() as u64 - less) * (two.len() as u64 - less)),
    ]
}

impl Drawn {
    fn push(&mut self, pages: [u32; 2], kind: Kind, scores: [Score; 2]) {
        self.items.push(Item { pages, kind });
        self.scores[0].push(scores[0]);
        self.scores[1].push(scores[1]);
    }

    fn empty() -> Self {
        Self {
            items: Vec::new(),
            scores: [Vec::new(), Vec::new()],
            unmatched: 0,
        }
    }

    /// `A_SN` and `A_NL`, every pair weighing one.
    ///
    /// # Errors
    /// If there is no linked or no unlinked pair.
    pub fn aucs(&self) -> Result<[f64; 2], stats::Error> {
        let kinds: Vec<Kind> = self.items.iter().map(|item| item.kind).collect();
        let weights = vec![1; kinds.len()];
        let of = |scores: &[Score]| {
            let parts = Ranking::try_new(scores)?.auc(&kinds, &weights);
            parts.auc().ok_or(stats::Error::MissingKind(Kind::Linked))
        };
        Ok([of(&self.scores[0])?, of(&self.scores[1])?])
    }

    /// Bootstrap SN and NL.
    fn bootstrap(
        &self,
        pages: usize,
        seeds: &Seeds,
        replicates: usize,
    ) -> Result<(Sample, stats::Bootstrap), stats::Error> {
        let method = |name: &str, scores: &Vec<Score>| Method {
            name: name.to_owned(),
            scores: scores.clone(),
        };
        let methods = vec![method("SN", &self.scores[0]), method("NL", &self.scores[1])];
        let sample = Sample::try_new(pages, self.items.clone(), methods)?;
        let plan = Plan {
            replicates,
            measures: vec![Measure::Auc],
        };
        let bootstrap = sample.bootstrap(seeds, BOOTSTRAP, &plan)?;
        Ok((sample, bootstrap))
    }
}

/// Edges of `Γ` drawn for *all links*, replacements made (section 8.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    /// The linked pairs, lower page first.
    pub linked: Vec<[u32; 2]>,
    /// Eligible edges drawn, each replaced by one of this run's pairs.
    pub eligible_drawn: usize,
    /// Of those, edges dropped because this run's pairs had run out.
    pub dropped: usize,
}

impl Procedure {
    /// Read domains and exclusions. `draws` is the number of linked pairs of
    /// section 8.3, [`SAMPLE_SIZE`] in the run.
    #[must_use]
    pub fn new(ground: &Ground<'_>, draws: usize) -> Self {
        let pages = &ground.corpus().pages;
        Self {
            domains: classes(pages.iter().map(|p| p.domain.as_deref())),
            left_out: (0..pages.len()).map(|p| ground.page_excluded(p)).collect(),
            draws,
        }
    }

    fn allowed(&self, [a, b]: [u32; 2]) -> bool {
        !self.left_out[a as usize] && !self.left_out[b as usize]
    }

    /// Different edges of a graph, uniformly, lower page first.
    fn draw_edges(&self, graph: &Graph, rng: &mut ChaCha20Rng) -> Vec<[u32; 2]> {
        let edges = graph.edges().iter().map(|e| e.ends);
        let edges: Vec<[u32; 2]> = edges
            .filter(|&ends| self.allowed(ends))
            .map(|[a, b]| [a.min(b), a.max(b)])
            .collect();
        choose(edges, self.draws, rng)
    }

    /// Give each linked pair an unlinked one and score both.
    fn fill(&self, graph: &Graph, linked: &[[u32; 2]], rng: &mut ChaCha20Rng) -> Drawn {
        let neighbours = graph.neighbours();
        // Oriented edges by the domain of their near end, if that page is allowed.
        let count = self.domains.iter().max().map_or(0, |d| *d as usize + 1);
        let mut halves: Vec<Vec<u32>> = vec![Vec::new(); count];
        for page in graph.edges().iter().flat_map(|e| e.ends) {
            if !self.left_out[page as usize] {
                halves[self.domains[page as usize] as usize].push(page);
            }
        }
        let is_linked = |p: u32, q: u32| neighbours[p as usize].binary_search(&q).is_ok();
        let mut used: HashSet<[u32; 2]> = HashSet::new();
        let mut out = Drawn::empty();
        for &[a, b] in linked {
            let pools = [a, b].map(|p| &halves[self.domains[p as usize] as usize]);
            let found = (0..MOST_DRAWS).find_map(|_| {
                let u = pools[0][below(rng, pools[0].len())];
                let v = pools[1][below(rng, pools[1].len())];
                let pair = [u.min(v), u.max(v)];
                if u == v || is_linked(u, v) || used.contains(&pair) {
                    return None;
                }
                let mut partner = |page: u32, other: u32| {
                    let near = neighbours[page as usize].iter().copied();
                    let left: Vec<u32> = near
                        .filter(|&q| q != other && !is_linked(q, other))
                        .collect();
                    (!left.is_empty()).then(|| left[below(rng, left.len())])
                };
                let w = partner(u, v)?;
                let x = partner(v, u)?;
                (w != x).then_some(([u, v], [w, x]))
            });
            let Some(([u, v], hidden)) = found else {
                out.unmatched += 1;
                continue;
            };
            used.insert([u.min(v), u.max(v)]);
            out.push(
                [a, b],
                Kind::Linked,
                score(&neighbours, [a, b], Some([b, a])),
            );
            let scores = score(&neighbours, [u, v], Some(hidden));
            out.push([u, v], Kind::Unlinked, scores);
        }
        out
    }

    /// The procedure on a shuffled graph.
    #[must_use]
    pub fn on_shuffled(&self, graph: &Graph, mut rng: ChaCha20Rng) -> Drawn {
        let linked = self.draw_edges(graph, &mut rng);
        self.fill(graph, &linked, &mut rng)
    }

    /// Edges drawn from all of `Γ`, each eligible one replaced by one of this
    /// run's linked pairs, so that no reserved pair is ever scored. Goes on with
    /// `rng`, which [`Procedure::fill`] then uses.
    fn draw_real(
        &self,
        graph: &Graph,
        eligible: &HashSet<PagePair>,
        run: &[[u32; 2]],
        rng: &mut ChaCha20Rng,
    ) -> Replaced {
        let mut linked = self.draw_edges(graph, rng);
        let is_eligible = |&[a, b]: &[u32; 2]| eligible.contains(&(a as usize, b as usize));
        let eligible_drawn = linked.iter().filter(|pair| is_eligible(pair)).count();
        let mut replacements = choose(run.to_vec(), eligible_drawn, rng).into_iter();
        linked = linked
            .into_iter()
            .filter_map(|pair| {
                if is_eligible(&pair) {
                    replacements.next()
                } else {
                    Some(pair)
                }
            })
            .collect();
        Replaced {
            linked,
            eligible_drawn,
            dropped: eligible_drawn.saturating_sub(run.len()),
        }
    }

    /// Section 8.4: `linked` against as many different unlinked pairs as section
    /// 8.3 draws, uniform over all allowed pairs of pages without an edge.
    fn open(&self, graph: &Graph, linked: &[[u32; 2]], mut rng: ChaCha20Rng) -> Drawn {
        let neighbours = graph.neighbours();
        let pages: Vec<u32> = (0..graph.pages() as u32)
            .filter(|&p| !self.left_out[p as usize])
            .collect();
        let edges = graph
            .edges()
            .iter()
            .filter(|e| self.allowed(e.ends))
            .count();
        let possible = pages.len() * pages.len().saturating_sub(1) / 2 - edges;
        let mut out = Drawn::empty();
        for &[a, b] in linked {
            out.push(
                [a, b],
                Kind::Linked,
                score(&neighbours, [a, b], Some([b, a])),
            );
        }
        let mut used: HashSet<[u32; 2]> = HashSet::new();
        while used.len() < self.draws.min(possible) {
            let p = pages[rng.gen_range(0..pages.len() as u32) as usize];
            let q = pages[rng.gen_range(0..pages.len() as u32) as usize];
            let pair = [p.min(q), p.max(q)];
            let edge = neighbours[p as usize].binary_search(&q).is_ok();
            if p != q && !edge && used.insert(pair) {
                out.push(pair, Kind::Unlinked, score(&neighbours, pair, None));
            }
        }
        out
    }
}

/// `Γ` for the shuffles: one edge per linked pair, its record the pair's place
/// among the edges.
///
/// # Errors
/// If `Γ` has no edge or too many pages.
pub fn shuffle_graph(ground: &Ground<'_>) -> Result<Graph, shuffle::Error> {
    let edges = ground.graph().edges().iter().zip(0..);
    let edges = edges
        .map(|(&(a, b), record)| Edge {
            ends: [a as u32, b as u32],
            record,
        })
        .collect();
    Graph::try_new(ground.corpus().pages.len(), edges)
}

/// SN and NL of one version of `Γ` against one shuffle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Against {
    /// SN. Its label is for S1 to S3 only; S4 is descriptive.
    pub sn: Comparison,
    /// NL, never labelled.
    pub nl: Comparison,
}

/// What a report says of one shuffle.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShuffleSummary {
    /// S1 to S4.
    pub shuffle: &'static str,
    /// Whether the chains mixed.
    pub mixing: Mixing,
    /// Whether they were extended to 200 steps per edge.
    pub extended: bool,
    /// The mixing rule's comparisons.
    pub tests: Vec<shuffle::MixingTest>,
    /// Steps per edge, then means over chains: share of original pairs, share of
    /// pairs with one tool, and steps accepted.
    pub trace: Vec<(u64, [f64; 3])>,
    /// Mean number of linked pairs left without an unlinked one. `None` if it
    /// stands for 1 to 4 pairs over all chains.
    pub mean_unmatched: Option<f64>,
    /// The version *all links*.
    pub all: Against,
    /// The version *eligible links*.
    pub eligible: Against,
}

/// One version of `Γ`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    /// Linked pairs scored, each with an unlinked one.
    pub pairs: Count,
    /// Linked pairs left without an unlinked one.
    pub unmatched: Count,
    /// `A_SN`, 98.33%.
    pub sn: Estimate,
    /// `A_NL`, 98.33%.
    pub nl: Estimate,
}

/// Section 8.4.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unbalanced {
    /// Linked pairs.
    pub linked: Count,
    /// Unlinked pairs.
    pub unlinked: Count,
    /// `A_SN`, 95%.
    pub sn: Estimate,
    /// `A_NL`, 95%.
    pub nl: Estimate,
    /// `A_SN − A_NL`, 95%.
    pub difference: Estimate,
}

/// Everything section 8 reports.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shuffled {
    /// `Γ`, all links.
    pub all: Version,
    /// Eligible edges drawn for it and replaced.
    pub replaced: Count,
    /// Eligible edges dropped because this run's pairs had run out.
    pub dropped: Count,
    /// `Γ`, eligible links.
    pub eligible: Version,
    /// S1 to S4.
    pub shuffles: Vec<ShuffleSummary>,
    /// Section 8.4.
    pub unbalanced: Unbalanced,
    /// The mark *trace of how the corpus was made*: SN vanishes under S3 in the
    /// version [`TRACE_DECIDED_BY`].
    pub trace: bool,
    /// [`TRACE_DECIDED_BY`].
    pub trace_decided_by: &'static str,
    /// [`ELIGIBLE_NOTE`].
    pub eligible_note: &'static str,
}

/// The version that decides the mark *trace of how the corpus was made*
/// (Deviation D2).
pub const TRACE_DECIDED_BY: &str = "all links under S3";
/// What the reports say of the version *eligible links* (Deviation D2).
pub const ELIGIBLE_NOTE: &str = "not used for the mark: biased downwards by the derivability rule \
                                 (see Deviation D2)";

/// Chain traces and AUCs, for the private folder (section 15).
#[derive(Debug, Clone, Serialize)]
pub struct ChainTrace {
    /// The shuffle.
    pub shuffle: &'static str,
    /// The chain.
    pub chain: usize,
    /// Its checkpoints.
    pub checkpoints: Vec<shuffle::Checkpoint>,
    /// `A_SN` and `A_NL` on its last state.
    pub aucs: [f64; 2],
    /// Linked pairs left without an unlinked one.
    pub unmatched: usize,
}

/// Why section 8 could not be computed.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// From the shuffles.
    Shuffle(shuffle::Error),
    /// From the statistics.
    Stats(stats::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shuffle(e) => e.fmt(f),
            Self::Stats(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<shuffle::Error> for Error {
    fn from(e: shuffle::Error) -> Self {
        Self::Shuffle(e)
    }
}

impl From<stats::Error> for Error {
    fn from(e: stats::Error) -> Self {
        Self::Stats(e)
    }
}

/// How much of section 8 is computed; the registered values by default.
#[derive(Debug, Clone, PartialEq)]
pub struct Effort {
    /// Linked pairs drawn from each graph.
    pub draws: usize,
    /// Bootstrap replicates.
    pub replicates: usize,
    /// The chains.
    pub chains: ChainPlan,
}

impl Default for Effort {
    fn default() -> Self {
        Self {
            draws: SAMPLE_SIZE,
            replicates: stats::REPLICATES,
            chains: ChainPlan::default(),
        }
    }
}

/// `Γ` in one version, scored and resampled.
struct Real {
    values: [f64; 2],
    replicates: [Vec<f64>; 2],
    version: Version,
}

/// Score and resample one version of `Γ`. `dropped` edges were drawn for it and not
/// used; readers know how many were drawn.
fn real(
    drawn: &Drawn,
    dropped: usize,
    pages: usize,
    seeds: &Seeds,
    count: usize,
) -> Result<Real, Error> {
    let (sample, bootstrap) = drawn.bootstrap(pages, seeds, count)?;
    let one = |name: &str| -> Result<(f64, Vec<f64>, Estimate), stats::Error> {
        let value = sample.estimate(name, Measure::Auc)?;
        let replicates = bootstrap.replicates(name, Measure::Auc)?.to_vec();
        let interval = stats::Interval::from_replicates(&replicates, Level::PRIMARY)?;
        Ok((value, replicates, Estimate { value, interval }))
    };
    let (sn, nl) = (one("SN")?, one("NL")?);
    let (counts, _) = that_add_up(&[drawn.items.len() / 2, drawn.unmatched, dropped]);
    Ok(Real {
        values: [sn.0, nl.0],
        replicates: [sn.1, nl.1],
        version: Version {
            pairs: counts[0],
            unmatched: counts[1],
            sn: sn.2,
            nl: nl.2,
        },
    })
}

impl Real {
    fn against(
        &self,
        name: &str,
        shuffled: &[[f64; 2]],
        mixing: Mixing,
    ) -> Result<Against, shuffle::Error> {
        let descriptive = name == "S4";
        let level = if descriptive {
            Level::SECONDARY
        } else {
            Level::PRIMARY
        };
        let compare = |m: usize| {
            let values: Vec<f64> = shuffled.iter().map(|a| a[m]).collect();
            let replicates = &self.replicates[m];
            Comparison::try_new(self.values[m], replicates, &values, level, DELTA, mixing)
        };
        let (mut sn, mut nl) = (compare(0)?, compare(1)?);
        nl.label = None;
        if descriptive {
            sn.label = None;
        }
        Ok(Against { sn, nl })
    }
}

/// Run the chains of one shuffle and the procedure on each last state.
fn one_shuffle(
    procedure: &Procedure,
    run: &ShuffleRun,
    name: &'static str,
    seeds: &Seeds,
) -> Result<Vec<ChainTrace>, Error> {
    run.chains
        .par_iter()
        .enumerate()
        .map(|(r, chain)| {
            let rng = seeds.generator(&graph_purpose(name, r));
            let drawn = procedure.on_shuffled(&chain.graph, rng);
            Ok(ChainTrace {
                shuffle: name,
                chain: r,
                checkpoints: chain.checkpoints.clone(),
                aucs: drawn.aucs()?,
                unmatched: drawn.unmatched,
            })
        })
        .collect()
}

/// All of section 8: both versions of `Γ`, the four shuffles, and 8.4. `matching`
/// is this run's sample.
///
/// # Errors
/// If a graph has no pair to score, or a plan is unusable.
pub fn shuffle_all(
    ground: &Ground<'_>,
    eligible: &Eligible,
    matching: &Matching,
    seeds: &Seeds,
    effort: &Effort,
) -> Result<(Shuffled, Vec<ChainTrace>), Error> {
    let graph = shuffle_graph(ground)?;
    let pages = graph.pages();
    let procedure = Procedure::new(ground, effort.draws);
    let run: Vec<[u32; 2]> = matching
        .items
        .iter()
        .filter(|item| item.linked)
        .map(|item| page_pair(item.a, item.b))
        .map(|(a, b)| [a as u32, b as u32])
        .collect();
    let eligible: HashSet<PagePair> = eligible.pairs.iter().map(|p| p.pages).collect();

    let mut rng = seeds.generator(GRAPH_ALL);
    let replaced = procedure.draw_real(&graph, &eligible, &run, &mut rng);
    let drawn = procedure.fill(&graph, &replaced.linked, &mut rng);
    let all = real(&drawn, replaced.dropped, pages, seeds, effort.replicates)?;
    let drawn = procedure.fill(&graph, &run, &mut seeds.generator(GRAPH_ELIGIBLE));
    let only_eligible = real(&drawn, 0, pages, seeds, effort.replicates)?;

    let records = &ground.corpus().pages;
    let tools = classes(records.iter().map(|p| p.tool.as_ref().map(|t| &t.via)));
    let domains = &procedure.domains;
    let page_classes = [
        vec![0; pages],
        domains.clone(),
        tools.clone(),
        joint_classes(domains, &tools)?,
    ];
    let (mut shuffles, mut traces) = (Vec::new(), Vec::new());
    for (name, classes) in SHUFFLES.into_iter().zip(&page_classes) {
        let run = shuffle::run(&graph, classes, &tools, name, seeds, &effort.chains)?;
        let chains = one_shuffle(&procedure, &run, name, seeds)?;
        let aucs: Vec<[f64; 2]> = chains.iter().map(|c| c.aucs).collect();
        let mixing = run.mixing();
        let mean = |of: &dyn Fn(&ChainTrace) -> f64| {
            chains.iter().map(of).sum::<f64>() / chains.len() as f64
        };
        let trace = (0..chains[0].checkpoints.len())
            .map(|i| {
                let means = [
                    mean(&|c| c.checkpoints[i].original_share),
                    mean(&|c| c.checkpoints[i].same_class_share),
                    mean(&|c| c.checkpoints[i].tally.acceptance()),
                ];
                (chains[0].checkpoints[i].steps_per_edge, means)
            })
            .collect();
        shuffles.push(ShuffleSummary {
            shuffle: name,
            mixing,
            extended: run.extended(),
            trace,
            mean_unmatched: (!is_small(chains.iter().map(|c| c.unmatched).sum()))
                .then(|| mean(&|c| c.unmatched as f64)),
            all: all.against(name, &aucs, mixing)?,
            eligible: only_eligible.against(name, &aucs, mixing)?,
            tests: run.tests,
        });
        traces.extend(chains);
    }
    let trace = shuffles
        .iter()
        .any(|s| s.shuffle == "S3" && s.all.sn.label == Some(AgainstShuffle::Vanishes));
    let mut unbalanced = unbalanced(&procedure, &graph, &replaced.linked, seeds, effort)?;
    let linked = replaced.linked.len();
    unbalanced.linked = Count::part(linked, linked + replaced.dropped);
    let shuffled = Shuffled {
        all: all.version,
        replaced: Count::new(replaced.eligible_drawn - replaced.dropped),
        dropped: Count::new(replaced.dropped),
        eligible: only_eligible.version,
        shuffles,
        unbalanced,
        trace,
        trace_decided_by: TRACE_DECIDED_BY,
        eligible_note: ELIGIBLE_NOTE,
    };
    Ok((shuffled, traces))
}

/// Section 8.4.
fn unbalanced(
    procedure: &Procedure,
    graph: &Graph,
    linked: &[[u32; 2]],
    seeds: &Seeds,
    effort: &Effort,
) -> Result<Unbalanced, Error> {
    let drawn = procedure.open(graph, linked, seeds.generator(OPEN));
    let (sample, bootstrap) = drawn.bootstrap(graph.pages(), seeds, effort.replicates)?;
    let estimate = |name: &str| -> Result<Estimate, stats::Error> {
        let replicates = bootstrap.replicates(name, Measure::Auc)?;
        Ok(Estimate {
            value: sample.estimate(name, Measure::Auc)?,
            interval: stats::Interval::from_replicates(replicates, Level::SECONDARY)?,
        })
    };
    let (sn, nl) = (estimate("SN")?, estimate("NL")?);
    let gains = bootstrap.gains("SN", "NL", Measure::Auc)?;
    Ok(Unbalanced {
        linked: Count::new(linked.len()),
        unlinked: Count::new(drawn.items.len() - linked.len()),
        sn,
        nl,
        difference: Estimate {
            value: sn.value - nl.value,
            interval: stats::Interval::from_replicates(&gains, Level::SECONDARY)?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(pages: usize, ends: &[[u32; 2]]) -> Graph {
        let edges = ends.iter().zip(0..);
        let edges = edges.map(|(&ends, record)| Edge { ends, record });
        Graph::try_new(pages, edges.collect()).unwrap()
    }

    fn random_graph(pages: u32, edges: usize) -> Graph {
        let mut rng = Seeds::default().generator("test/linksonly");
        let mut found: Vec<[u32; 2]> = Vec::new();
        while found.len() < edges {
            let (p, q) = (rng.gen_range(0..pages), rng.gen_range(0..pages));
            if p < q && !found.contains(&[p, q]) {
                found.push([p, q]);
            }
        }
        graph(pages as usize, &found)
    }

    fn procedure(pages: u32, draws: usize) -> Procedure {
        Procedure {
            domains: (0..pages).map(|p| p % 3).collect(),
            left_out: (0..pages).map(|p| p % 10 == 7).collect(),
            draws,
        }
    }

    #[test]
    fn scores_by_hand() {
        // 0 and 1 share 2 and 3; 0 is also linked to 1 and 4.
        let g = graph(5, &[[0, 1], [0, 2], [0, 3], [0, 4], [1, 2], [1, 3]]);
        let near = g.neighbours();
        let values = |s: [Score; 2]| s.map(Score::value);
        assert_eq!(values(score(&near, [0, 1], None)), [2.0, 12.0]);
        // The pair itself hidden: degrees 3 and 2.
        assert_eq!(values(score(&near, [0, 1], Some([1, 0]))), [2.0, 6.0]);
        // {0, 2} and {1, 3} hidden: nothing shared is left.
        assert_eq!(values(score(&near, [0, 1], Some([2, 3]))), [0.0, 6.0]);
    }

    #[test]
    fn pairs_follow_section_8_3() {
        let g = random_graph(120, 500);
        let p = procedure(120, 200);
        let drawn = p.on_shuffled(&g, Seeds::default().generator("test/graph"));
        let near = g.neighbours();
        let linked = |[a, b]: [u32; 2]| near[a as usize].contains(&b);
        assert_eq!(drawn.items.len() / 2 + drawn.unmatched, 200);
        let mut seen = HashSet::new();
        for (pair, scores) in drawn.items.chunks(2).zip(drawn.scores[1].chunks(2)) {
            let ([a, b], [u, v]) = (pair[0].pages, pair[1].pages);
            assert!(linked([a, b]) && !linked([u, v]) && u != v && a < b);
            assert!([a, b, u, v].iter().all(|q| q % 10 != 7));
            assert_eq!((a % 3, b % 3), (u % 3, v % 3));
            assert!(seen.insert([a, b]) && seen.insert([u.min(v), u.max(v)]));
            let degree = |q: u32| near[q as usize].len() as f64 - 1.0;
            assert_eq!(scores[0].value(), degree(a) * degree(b));
            assert_eq!(scores[1].value(), degree(u) * degree(v));
        }
    }

    #[test]
    fn reserved_pairs_are_never_scored() {
        let g = random_graph(120, 500);
        let p = procedure(120, 400);
        let allowed: Vec<[u32; 2]> = g.edges().iter().map(|e| e.ends).collect();
        let allowed: Vec<[u32; 2]> = allowed.into_iter().filter(|&e| p.allowed(e)).collect();
        // Every other allowed edge is eligible; a few of those are this run's.
        let eligible: Vec<[u32; 2]> = allowed.iter().copied().step_by(2).collect();
        let run: Vec<[u32; 2]> = eligible.iter().copied().step_by(3).collect();
        let set: HashSet<PagePair> = eligible
            .iter()
            .map(|&[a, b]| (a as usize, b as usize))
            .collect();
        let mut rng = Seeds::default().generator("test/real");
        let found = p.draw_real(&g, &set, &run, &mut rng);
        let mut seen = HashSet::new();
        for pair in &found.linked {
            assert!(seen.insert(*pair), "{pair:?} twice");
            assert!(run.contains(pair) || !eligible.contains(pair));
        }
        assert!(found.dropped > 0, "the run's pairs are too few here");
        let drawn = p.draws.min(allowed.len());
        assert_eq!(found.linked.len() + found.dropped, drawn);
        let taken = found.linked.iter().filter(|p| run.contains(p)).count();
        assert_eq!(taken, found.eligible_drawn - found.dropped);
    }

    #[test]
    fn open_pairs_are_different_and_unlinked() {
        let g = random_graph(30, 100);
        let p = procedure(30, 10_000);
        let linked: Vec<[u32; 2]> = vec![g.edges()[0].ends];
        let drawn = p.open(&g, &linked, Seeds::default().generator("test/open"));
        let near = g.neighbours();
        let open: HashSet<[u32; 2]> = drawn.items[1..].iter().map(|i| i.pages).collect();
        // All 27 allowed pages' pairs without an edge.
        let edges = g.edges().iter().filter(|e| p.allowed(e.ends)).count();
        assert_eq!(open.len(), 27 * 26 / 2 - edges);
        assert_eq!(open.len(), drawn.items.len() - 1);
        assert!(open.iter().all(|[a, b]| !near[*a as usize].contains(b)));
    }
}
