//! The swap chain of section 8.1.

use std::collections::BTreeMap;

use rand::Rng;
use serde::Serialize;

use super::graph::{Edge, Graph, PairSet};
use super::Error;
use crate::seeds::ChaCha20Rng;

/// A graph with a class per page, ready to be shuffled any number of times.
///
/// Side `s` of edge `e` is the *slot* `2e + s`, the edge read from that end. A
/// swap replaces a page only by one of its own class, so a slot's pair of
/// classes never changes and the slots of each pair of classes can be listed
/// once, for all chains.
#[derive(Debug, Clone)]
pub struct Shuffle<'g> {
    graph: &'g Graph,
    /// Slots grouped by (class of the near end, class of the far end).
    slots: Vec<u32>,
    /// For each slot, where its group lies in `slots`: start and length.
    groups: Vec<(u32, u32)>,
}

impl<'g> Shuffle<'g> {
    /// Prepare to shuffle `graph` with one class per page. The class numbers
    /// have no meaning beyond being equal or not.
    ///
    /// # Errors
    /// [`Error::ClassCount`] unless there is one class per page.
    pub fn try_new(graph: &'g Graph, classes: &[u32]) -> Result<Self, Error> {
        if classes.len() != graph.pages() {
            return Err(Error::ClassCount {
                found: classes.len(),
                expected: graph.pages(),
            });
        }
        let mut by_classes: BTreeMap<[u32; 2], Vec<u32>> = BTreeMap::new();
        for (e, edge) in graph.edges().iter().enumerate() {
            let [x, y] = edge.ends.map(|page| classes[page as usize]);
            // `MAX_PAGES` keeps twice the number of edges below 2^32.
            let slot = 2 * e as u32;
            by_classes.entry([x, y]).or_default().push(slot);
            by_classes.entry([y, x]).or_default().push(slot + 1);
        }
        let mut slots = Vec::with_capacity(2 * graph.edges().len());
        let mut groups = vec![(0, 0); 2 * graph.edges().len()];
        for group in by_classes.values() {
            let place = (slots.len() as u32, group.len() as u32);
            for &slot in group {
                groups[slot as usize] = place;
            }
            slots.extend_from_slice(group);
        }
        Ok(Self {
            graph,
            slots,
            groups,
        })
    }

    /// The graph being shuffled.
    #[must_use]
    pub fn graph(&self) -> &'g Graph {
        self.graph
    }

    /// Start a chain at the graph itself.
    #[must_use]
    pub fn chain(&self, rng: ChaCha20Rng) -> Chain<'_> {
        self.resume(Paused {
            edges: self.graph.edges().to_vec(),
            rng,
            tally: Tally::default(),
        })
    }

    /// Go on with a chain of this shuffle from where it was paused.
    pub(super) fn resume(&self, state: Paused) -> Chain<'_> {
        Chain {
            present: PairSet::of(self.graph.pages(), &state.edges),
            shuffle: self,
            state,
        }
    }
}

/// A chain without its set of present pairs, which can be rebuilt.
#[derive(Debug, Clone)]
pub(super) struct Paused {
    edges: Vec<Edge>,
    rng: ChaCha20Rng,
    tally: Tally,
}

impl Paused {
    pub(super) fn into_edges(self) -> Vec<Edge> {
        self.edges
    }
}

/// Why a step kept the graph (rule 3 of section 8.1), by the first reason met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Both draws gave the same edge.
    SameEdge,
    /// `a = d` or `c = b`: a page would be joined to itself.
    SelfPair,
    /// `{a, d}` and `{c, b}` are the same pair. Two different edges of a simple
    /// graph cannot give this, so it is checked but never happens.
    SameProposals,
    /// `{a, d}` or `{c, b}` is already an edge.
    PairExists,
}

/// Outcome of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The two records moved.
    Accepted,
    /// The graph was kept; the step still counts.
    Rejected(Rejection),
}

/// Steps taken, by outcome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Tally {
    /// Steps that moved two records.
    pub accepted: u64,
    /// Steps rejected as [`Rejection::SameEdge`].
    pub same_edge: u64,
    /// Steps rejected as [`Rejection::SelfPair`].
    pub self_pair: u64,
    /// Steps rejected as [`Rejection::SameProposals`].
    pub same_proposals: u64,
    /// Steps rejected as [`Rejection::PairExists`].
    pub pair_exists: u64,
}

impl Tally {
    /// All steps, rejected ones included.
    #[must_use]
    pub fn steps(&self) -> u64 {
        self.accepted + self.same_edge + self.self_pair + self.same_proposals + self.pair_exists
    }

    /// Share of steps accepted, or 0 before the first.
    #[must_use]
    pub fn acceptance(&self) -> f64 {
        self.accepted as f64 / self.steps().max(1) as f64
    }

    fn count(&mut self, step: Step) {
        *match step {
            Step::Accepted => &mut self.accepted,
            Step::Rejected(Rejection::SameEdge) => &mut self.same_edge,
            Step::Rejected(Rejection::SelfPair) => &mut self.self_pair,
            Step::Rejected(Rejection::SameProposals) => &mut self.same_proposals,
            Step::Rejected(Rejection::PairExists) => &mut self.pair_exists,
        } += 1;
    }
}

/// One running chain.
#[derive(Debug, Clone)]
pub struct Chain<'s> {
    shuffle: &'s Shuffle<'s>,
    state: Paused,
    present: PairSet,
}

impl Chain<'_> {
    /// Take one step.
    ///
    /// The first oriented edge is uniform over all; the second is uniform over
    /// those with the same ordered pair of classes, the first one included.
    pub fn step(&mut self) -> Step {
        let Shuffle { slots, groups, .. } = self.shuffle;
        let rng = &mut self.state.rng;
        let first = rng.gen_range(0..groups.len() as u32);
        let (start, length) = groups[first as usize];
        let second = slots[(start + rng.gen_range(0..length)) as usize];
        let step = self.swap(first, second);
        self.state.tally.count(step);
        step
    }

    /// Take `steps` steps.
    pub fn advance(&mut self, steps: u64) {
        for _ in 0..steps {
            self.step();
        }
    }

    /// Rules 2 and 3 of section 8.1 for the oriented edges `(a, b)` and
    /// `(c, d)` in two slots.
    fn swap(&mut self, first: u32, second: u32) -> Step {
        let [(e, near_a), (f, near_c)] =
            [first, second].map(|slot| (slot as usize / 2, slot as usize % 2));
        let edges = &mut self.state.edges;
        let (a, b) = (edges[e].ends[near_a], edges[e].ends[1 - near_a]);
        let (c, d) = (edges[f].ends[near_c], edges[f].ends[1 - near_c]);
        if e == f {
            return Step::Rejected(Rejection::SameEdge);
        }
        if a == d || c == b {
            return Step::Rejected(Rejection::SelfPair);
        }
        if (a == c && d == b) || (a == b && d == c) {
            return Step::Rejected(Rejection::SameProposals);
        }
        if self.present.contains(a, d) || self.present.contains(c, b) {
            return Step::Rejected(Rejection::PairExists);
        }
        edges[e].ends[1 - near_a] = d;
        edges[f].ends[1 - near_c] = b;
        self.present.remove(a, b);
        self.present.remove(c, d);
        self.present.insert(a, d);
        self.present.insert(c, b);
        Step::Accepted
    }

    /// The edges now, record `i` still at position `i`.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.state.edges
    }

    /// Steps taken so far.
    #[must_use]
    pub fn tally(&self) -> Tally {
        self.state.tally
    }

    pub(super) fn pause(self) -> Paused {
        self.state
    }
}

/// One class per distinct pair of classes, for S4 (domain and tool jointly).
/// Classes are numbered in order of first appearance.
///
/// # Errors
/// [`Error::ClassCount`] if the vectors differ in length.
pub fn joint_classes(first: &[u32], second: &[u32]) -> Result<Vec<u32>, Error> {
    if first.len() != second.len() {
        return Err(Error::ClassCount {
            found: second.len(),
            expected: first.len(),
        });
    }
    let mut numbers = BTreeMap::new();
    Ok(first
        .iter()
        .zip(second)
        .map(|pair| {
            let next = numbers.len() as u32;
            *numbers.entry(pair).or_insert(next)
        })
        .collect())
}

#[cfg(test)]
mod tests;
