//! Communities of a weighted graph: Louvain, and Leiden (Traag, Waltman and van Eck, 2019).
//!
//! Both run on the host, one node after the other. On the GPU all nodes moved at once, each by the
//! state before the pass. On an even graph they then follow each other round and never settle: a ring
//! of 1,000 nodes ended in 978 communities. One after the other, every move raises the modularity, so
//! the search ends, and the result depends on the graph alone (and on its nodes' order).
//!
//! Per level:
//! 1. **Local move.** Every node goes to the neighbouring community with the highest gain, or into
//!    one of its own; the neighbours of a node that moved are looked at again.
//! 2. **Split.** A move can take away the node that held a community together, so each community is
//!    split into its connected parts. That never costs modularity: no link goes, and the expected
//!    weight inside gets smaller.
//! 3. **Refinement** (Leiden only). Within each community the nodes start alone and merge along links.
//! 4. **Contraction** of the parts, or of the communities, to one node each. The next level starts from
//!    the communities of step 2.
//!
//! A round goes through the levels until nothing is left to contract. The next round starts from the
//! communities found, node by node again, which mends what the first levels got wrong.

use std::collections::{HashMap, VecDeque};
use std::thread::JoinHandle;

/// A weighted graph in CSR form, with every link in both directions.
/// A link should weigh the same both ways: only then does every move raise the modularity. With other
/// weights a search still ends and never returns less than it started from, but finds less.
#[derive(Clone, Copy)]
pub struct Links<'a> {
    pub offsets: &'a [i32],
    pub indices: &'a [i32],
    /// One that is not finite counts as 0.
    pub weights: &'a [f32],
}

impl<'a> Links<'a> {
    fn of(&self, node: usize) -> impl Iterator<Item = (usize, f64)> + 'a {
        let row = self.offsets[node] as usize..self.offsets[node + 1] as usize;
        let to = self.indices[row.clone()].iter();
        to.zip(&self.weights[row])
            .map(|(&to, &w)| (to as usize, if w.is_finite() { f64::from(w) } else { 0.0 }))
    }
}

/// The arrays behind [`Links`], for a search that must not keep the engine waiting.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedLinks {
    pub offsets: Vec<i32>,
    pub indices: Vec<i32>,
    pub weights: Vec<f32>,
}

impl OwnedLinks {
    pub fn view(&self) -> Links<'_> {
        Links {
            offsets: &self.offsets,
            indices: &self.indices,
            weights: &self.weights,
        }
    }
}

/// A detection on a thread of its own. Dropping it lets the thread finish unheard; it never holds
/// up the end of the process.
#[derive(Debug)]
pub struct Search(JoinHandle<Communities>);

impl Search {
    /// Start [`detect_near`] on `links`.
    pub fn start(
        links: OwnedLinks,
        resolution: f32,
        leiden: bool,
        max_rounds: u32,
        previous: Vec<i32>,
    ) -> std::io::Result<Self> {
        std::thread::Builder::new()
            .name("communities".into())
            .spawn(move || detect_near(links.view(), resolution, leiden, max_rounds, &previous))
            .map(Self)
    }

    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    /// What was found, waiting for it if need be. `None` if the search panicked.
    pub fn finish(self) -> Option<Communities> {
        self.0.join().ok()
    }
}

/// What a detection found. Communities are numbered from 0 in the order of their first node.
#[derive(Debug, Clone, PartialEq)]
pub struct Communities {
    pub labels: Vec<i32>,
    pub sizes: Vec<i32>,
    /// Newman's modularity, at resolution 1 whatever the search used.
    pub modularity: f32,
    pub rounds: u32,
    /// The last round gained nothing, and no limit cut a round short.
    pub converged: bool,
}

/// The weight between one node and each community around it.
struct Tied {
    weight: Vec<f64>,
    seen: Vec<bool>,
    communities: Vec<usize>,
}

impl Tied {
    fn new(n: usize) -> Self {
        Self {
            weight: vec![0.0; n],
            seen: vec![false; n],
            communities: Vec::new(),
        }
    }

    fn clear(&mut self) {
        for c in self.communities.drain(..) {
            self.weight[c] = 0.0;
            self.seen[c] = false;
        }
    }

    fn add(&mut self, community: usize, weight: f64) {
        if !std::mem::replace(&mut self.seen[community], true) {
            self.communities.push(community);
        }
        self.weight[community] += weight;
    }
}

/// How often [`local_move`] looks at a node, on average, before it stops. Links that weigh the same in
/// both directions need a few looks; with others one node can follow another round for ever.
const LOOKS_PER_NODE: usize = 100;

/// Move nodes one at a time until none gains; `false` if [`LOOKS_PER_NODE`] ended it before that.
/// `scale` is the resolution over twice the total weight.
fn local_move(graph: Links<'_>, degree: &[f64], scale: f64, community: &mut [usize]) -> bool {
    let n = community.len();
    let mut total = vec![0.0; n];
    let mut members = vec![0usize; n];
    for (node, &c) in community.iter().enumerate() {
        total[c] += degree[node];
        members[c] += 1;
    }
    let mut empty: Vec<usize> = (0..n).rev().filter(|&c| members[c] == 0).collect();
    let mut open: VecDeque<usize> = (0..n).collect();
    let mut queued = vec![true; n];
    let mut tied = Tied::new(n);
    for _ in 0..n * LOOKS_PER_NODE {
        let Some(node) = open.pop_front() else {
            break;
        };
        queued[node] = false;
        tied.clear();
        for (to, weight) in graph.of(node).filter(|&(to, _)| to != node) {
            tied.add(community[to], weight);
        }
        let own = community[node];
        total[own] -= degree[node];
        members[own] -= 1;
        let gain = |c: usize, tied: &Tied| tied.weight[c] - scale * degree[node] * total[c];
        // Less than this is rounding. Without it two equal places could take turns for ever.
        let least = 1e-9 * degree[node];
        let (mut best, mut best_gain) = (own, gain(own, &tied) + least);
        for &c in &tied.communities {
            let g = gain(c, &tied);
            if g > best_gain || (g == best_gain && best != own && c < best) {
                (best, best_gain) = (c, g);
            }
        }
        if best_gain < 0.0 && members[own] > 0 {
            if let Some(alone) = empty.pop() {
                best = alone;
            }
        }
        total[best] += degree[node];
        members[best] += 1;
        if best != own {
            if members[own] == 0 {
                empty.push(own);
            }
            community[node] = best;
            for (to, _) in graph.of(node) {
                if community[to] != best && !std::mem::replace(&mut queued[to], true) {
                    open.push_back(to);
                }
            }
        }
    }
    open.is_empty()
}

/// Split every community into the parts its links hold together, numbered by their first node.
fn split_unconnected(graph: Links<'_>, community: &[usize]) -> (Vec<usize>, usize) {
    let mut part = vec![usize::MAX; community.len()];
    let mut count = 0;
    let mut open = Vec::new();
    for first in 0..community.len() {
        if part[first] != usize::MAX {
            continue;
        }
        part[first] = count;
        open.push(first);
        while let Some(node) = open.pop() {
            for (to, weight) in graph.of(node) {
                if part[to] == usize::MAX && community[to] == community[node] && weight > 0.0 {
                    part[to] = count;
                    open.push(to);
                }
            }
        }
        count += 1;
    }
    (part, count)
}

/// Leiden's refinement: nodes start alone and join, along a link, the part of their own community
/// with the highest gain. A node that others have joined stays. Returns the part of every node and
/// the community of every part.
fn refine(
    graph: Links<'_>,
    degree: &[f64],
    scale: f64,
    community: &[usize],
) -> (Vec<usize>, Vec<usize>) {
    let n = community.len();
    let mut part: Vec<usize> = (0..n).collect();
    let mut total = degree.to_vec();
    let mut joined = vec![false; n];
    let mut tied = Tied::new(n);
    for node in 0..n {
        if joined[node] {
            continue;
        }
        tied.clear();
        for (to, weight) in graph.of(node) {
            if to != node && community[to] == community[node] {
                tied.add(part[to], weight);
            }
        }
        let (mut best, mut best_gain) = (node, 0.0);
        for &p in &tied.communities {
            let g = tied.weight[p] - scale * degree[node] * total[p];
            if g > best_gain || (g == best_gain && best != node && p < best) {
                (best, best_gain) = (p, g);
            }
        }
        if best != node {
            part[node] = best;
            total[best] += degree[node];
            joined[best] = true;
        }
    }
    let mut number = vec![usize::MAX; n];
    let mut community_of = Vec::new();
    for p in &mut part {
        if number[*p] == usize::MAX {
            number[*p] = community_of.len();
            community_of.push(community[*p]);
        }
        *p = number[*p];
    }
    (part, community_of)
}

/// A graph of its own, as [`contract`] makes one.
struct Level {
    offsets: Vec<i32>,
    indices: Vec<i32>,
    weights: Vec<f32>,
    degree: Vec<f64>,
}

impl Level {
    fn links(&self) -> Links<'_> {
        Links {
            offsets: &self.offsets,
            indices: &self.indices,
            weights: &self.weights,
        }
    }
}

/// Contract each group to one node; the links inside it become one link to itself.
fn contract(graph: Links<'_>, degree: &[f64], group: &[usize], count: usize) -> Level {
    let mut members = vec![Vec::new(); count];
    let mut degrees = vec![0.0; count];
    for (node, &g) in group.iter().enumerate() {
        members[g].push(node);
        degrees[g] += degree[node];
    }
    let mut out = Level {
        offsets: vec![0],
        indices: Vec::new(),
        weights: Vec::new(),
        degree: degrees,
    };
    let mut tied = Tied::new(count);
    for nodes in &members {
        tied.clear();
        for (to, weight) in nodes.iter().flat_map(|&node| graph.of(node)) {
            tied.add(group[to], weight);
        }
        for &g in &tied.communities {
            out.indices.push(g as i32);
            out.weights.push(tied.weight[g] as f32);
        }
        out.offsets.push(out.indices.len() as i32);
    }
    out
}

/// Newman's modularity of a partition, with the expected weight times `resolution` (Reichardt and
/// Bornholdt). Values at different resolutions cannot be compared; report the one at 1. A node with a
/// negative label belongs to no community.
pub fn modularity(graph: Links<'_>, labels: &[i32], resolution: f32) -> f64 {
    let communities = labels.iter().max().map_or(0, |&l| (l + 1).max(0)) as usize;
    let (mut inside, mut all, mut total) = (0.0, 0.0, vec![0.0; communities]);
    for (node, &label) in labels.iter().enumerate() {
        for (to, weight) in graph.of(node) {
            all += weight;
            if label >= 0 {
                total[label as usize] += weight;
                if labels[to] == label {
                    inside += weight;
                }
            }
        }
    }
    if all <= 0.0 {
        return 0.0;
    }
    let expected: f64 = total.iter().map(|t| (t / all).powi(2)).sum();
    inside / all - f64::from(resolution) * expected
}

/// One round: from the communities given, level by level, to the communities found, and whether
/// every move on the way came to its own end.
fn round(
    graph: Links<'_>,
    degree: &[f64],
    scale: f64,
    leiden: bool,
    from: Vec<usize>,
) -> (Vec<usize>, bool) {
    let mut place: Vec<usize> = (0..degree.len()).collect();
    let mut community = from;
    let mut level: Option<Level> = None;
    let mut settled = true;
    loop {
        let (links, degree) = level
            .as_ref()
            .map_or((graph, degree), |l| (l.links(), l.degree.as_slice()));
        settled &= local_move(links, degree, scale, &mut community);
        let (whole, count) = split_unconnected(links, &community);
        let (group, seed) = if leiden {
            refine(links, degree, scale, &whole)
        } else {
            (whole.clone(), (0..count).collect())
        };
        // With nothing left to contract these are the communities; else there is a node fewer.
        let last = seed.len() == whole.len();
        let next = (!last).then(|| contract(links, degree, &group, seed.len()));
        for p in &mut place {
            *p = if last { whole[*p] } else { group[*p] };
        }
        if last {
            return (place, settled);
        }
        community = seed;
        level = next;
    }
}

/// Number the groups from 0 in the order of their first node.
fn numbered(groups: &[usize]) -> (Vec<i32>, Vec<i32>) {
    let mut number = vec![-1i32; groups.len()];
    let mut sizes = Vec::new();
    let labels = groups
        .iter()
        .map(|&g| {
            if number[g] < 0 {
                number[g] = sizes.len() as i32;
                sizes.push(0);
            }
            sizes[number[g] as usize] += 1;
            number[g]
        })
        .collect();
    (labels, sizes)
}

/// Find the communities of `graph`, in at most `max_rounds` rounds. A higher `resolution` gives more
/// and smaller ones. The same graph gives the same communities every time.
pub fn detect(graph: Links<'_>, resolution: f32, leiden: bool, max_rounds: u32) -> Communities {
    let alone = (0..graph.offsets.len().saturating_sub(1)).collect();
    search(graph, resolution, leiden, max_rounds, alone)
}

/// How much more modularity a new grouping must have to take the place of the known one.
const WORTH_REGROUPING: f64 = 0.01;

/// [`detect`] for a graph that has changed since `previous` was found, so that a small change stays
/// small on the screen. Many groupings are about equally good, and a search from nothing lands on
/// another one after the least change. So this searches from the previous communities too, and takes
/// the grouping from nothing only if it is clearly better; it cannot drift further from the best.
///
/// `previous` has a label per node, negative for none, and may be too short or too long. If they
/// belong to other nodes, the outcome is still at most `WORTH_REGROUPING` worse than from nothing.
pub fn detect_near(
    graph: Links<'_>,
    resolution: f32,
    leiden: bool,
    max_rounds: u32,
    previous: &[i32],
) -> Communities {
    let fresh = detect(graph, resolution, leiden, max_rounds);
    let mut first = HashMap::new();
    let from: Vec<usize> = (0..fresh.labels.len())
        .map(|node| match previous.get(node) {
            Some(&label) if label >= 0 => *first.entry(label).or_insert(node),
            _ => node,
        })
        .collect();
    if from.iter().enumerate().all(|(node, &group)| node == group) {
        return fresh;
    }
    let near = search(graph, resolution, leiden, max_rounds, from);
    let quality = |found: &Communities| modularity(graph, &found.labels, resolution);
    if quality(&fresh) > quality(&near) + WORTH_REGROUPING {
        fresh
    } else {
        near
    }
}

/// Rounds from the groups in `place` until one gains nothing; that one is not used. Every round starts
/// from connected groups numbered by their first node, so it depends on the grouping alone: a search
/// that starts from this answer runs the same last round again and stays with it.
fn search(
    graph: Links<'_>,
    resolution: f32,
    leiden: bool,
    max_rounds: u32,
    mut place: Vec<usize>,
) -> Communities {
    let degree: Vec<f64> = (0..place.len())
        .map(|node| graph.of(node).map(|(_, w)| w).sum())
        .collect();
    let twice_total: f64 = degree.iter().sum();
    let (mut rounds, mut done, mut settled) = (0, twice_total <= 0.0, true);
    place = split_unconnected(graph, &place).0;
    let mut reached = modularity(graph, &numbered(&place).0, resolution);
    while !done && rounds < max_rounds.max(1) {
        rounds += 1;
        let scale = f64::from(resolution) / twice_total;
        let (next, ended) = round(graph, &degree, scale, leiden, place.clone());
        settled &= ended;
        let next = split_unconnected(graph, &next).0;
        let now = modularity(graph, &numbered(&next).0, resolution);
        done = now <= reached;
        if !done {
            (place, reached) = (next, now);
        }
    }
    if !settled {
        log::warn!(
            "[Communities] Nodes still moved after {LOOKS_PER_NODE} looks at each of {}: links that \
             weigh more one way than the other? The groups are the best found so far.",
            place.len()
        );
    }
    let (labels, sizes) = numbered(&place);
    Communities {
        modularity: modularity(graph, &labels, 1.0) as f32,
        labels,
        sizes,
        rounds,
        converged: done && settled,
    }
}

/// The one search beside a layout. A thread cannot be stopped, so a search whose result is no
/// longer wanted keeps its place until it is done: never two at once.
#[derive(Default)]
pub struct Aside(Option<(Search, bool)>);

impl Aside {
    pub fn is_searching(&self) -> bool {
        self.0.is_some()
    }

    /// No search is running: none was started, or the one under way is done.
    pub fn is_idle(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|(search, _)| search.is_finished())
    }

    /// Hold `search`. Only when not [`Self::is_searching`].
    pub fn begin(&mut self, search: Search) {
        debug_assert!(self.0.is_none(), "one search at a time");
        self.0 = Some((search, true));
    }

    /// What the search under way will find is for other nodes.
    pub fn give_up(&mut self) {
        if let Some((_, wanted)) = &mut self.0 {
            *wanted = false;
        }
    }

    /// Clear a finished search. `Some` if its result is still wanted: what it found, or `None`
    /// if it panicked.
    pub fn done(&mut self) -> Option<Option<Communities>> {
        if self.0.is_none() || !self.is_idle() {
            return None;
        }
        let (search, wanted) = self.0.take()?;
        let found = search.finish();
        wanted.then_some(found)
    }
}

#[cfg(test)]
mod tests {
    fn pair() -> OwnedLinks {
        OwnedLinks {
            offsets: vec![0, 1, 2, 2],
            indices: vec![1, 0],
            weights: vec![1.0, 1.0],
        }
    }

    fn begun(links: OwnedLinks, resolution: f32, leiden: bool, rounds: u32) -> Aside {
        let mut aside = Aside::default();
        aside.begin(Search::start(links, resolution, leiden, rounds, Vec::new()).expect("thread"));
        aside
    }

    fn wait(aside: &Aside) {
        while !aside.is_idle() {
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_wanted_search_is_handed_over_once() {
        let mut aside = Aside::default();
        assert!(!aside.is_searching() && aside.is_idle());
        aside.give_up();
        assert!(aside.done().is_none());
        // Given up while idle: the next search is still wanted.
        aside.begin(Search::start(pair(), 1.0, true, 10, Vec::new()).expect("thread"));
        wait(&aside);
        assert!(aside.is_searching(), "not yet collected");
        let found = aside.done().expect("wanted").expect("no panic");
        assert_eq!(found.labels, [0, 0, 1]);
        assert!(!aside.is_searching());
        assert!(aside.done().is_none());
    }

    #[test]
    fn a_given_up_search_keeps_its_place_and_hands_nothing_over() {
        // Large enough to be still under way at the next line.
        let n = 200_000i32;
        let offsets = (0..=n).map(|i| 2 * i).collect();
        let indices = (0..n)
            .flat_map(|i| [(i + 1) % n, (i + n - 1) % n])
            .collect();
        let weights = vec![1.0; 2 * n as usize];
        let ring = OwnedLinks {
            offsets,
            indices,
            weights,
        };
        let mut aside = begun(ring, 1.0, true, 100);
        aside.give_up();
        assert!(aside.done().is_none());
        assert!(aside.is_searching(), "no second search beside it");
        wait(&aside);
        assert!(aside.done().is_none());
        assert!(!aside.is_searching());
    }

    #[test]
    fn a_wanted_search_that_panics_says_so() {
        let mut broken = pair();
        broken.indices = vec![i32::MAX, i32::MAX];
        let mut aside = begun(broken, 1.0, true, 10);
        wait(&aside);
        assert!(matches!(aside.done(), Some(None)));
        assert!(!aside.is_searching());
    }

    #[test]
    fn a_search_aside_takes_its_settings() {
        // Two triangles and one link between them.
        let ends: [&[i32]; 6] = [&[1, 2], &[0, 2], &[0, 1, 3], &[2, 4, 5], &[3, 5], &[3, 4]];
        let links = || {
            let mut offsets = vec![0];
            let mut indices = Vec::new();
            for row in ends {
                indices.extend_from_slice(row);
                offsets.push(indices.len() as i32);
            }
            let weights = vec![1.0; indices.len()];
            OwnedLinks {
                offsets,
                indices,
                weights,
            }
        };
        for (resolution, groups) in [(1.0, 2), (0.01, 1), (20.0, 6)] {
            let mut aside = begun(links(), resolution, true, 10);
            wait(&aside);
            let found = aside.done().expect("wanted").expect("no panic");
            assert_eq!(found.sizes.len(), groups, "resolution {resolution}");
        }
    }

    use super::*;
    use std::collections::HashSet;

    /// A graph from undirected links.
    struct Graph {
        offsets: Vec<i32>,
        indices: Vec<i32>,
        weights: Vec<f32>,
    }

    impl Graph {
        fn new(n: usize, links: &[(usize, usize, f32)]) -> Self {
            let mut rows = vec![Vec::new(); n];
            for &(a, b, w) in links {
                rows[a].push((b as i32, w));
                if a != b {
                    rows[b].push((a as i32, w));
                }
            }
            let mut offsets = vec![0];
            for row in &rows {
                offsets.push(offsets.last().unwrap() + row.len() as i32);
            }
            let (indices, weights) = rows.into_iter().flatten().unzip();
            Self {
                offsets,
                indices,
                weights,
            }
        }

        fn links(&self) -> Links<'_> {
            Links {
                offsets: &self.offsets,
                indices: &self.indices,
                weights: &self.weights,
            }
        }
    }

    struct Random(u64);
    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }
    }

    /// `per` links from each node, most of them inside its group of `group` nodes.
    fn random(n: usize, per: usize, group: usize, weight: f32, seed: u64) -> Graph {
        let mut random = Random(seed);
        let mut links = Vec::new();
        for a in 0..n {
            for _ in 0..per {
                let b = if random.below(10) < 8 {
                    (a / group * group + random.below(group)).min(n - 1)
                } else {
                    random.below(n)
                };
                if a != b {
                    links.push((a, b, weight));
                }
            }
        }
        Graph::new(n, &links)
    }

    fn ring(n: usize) -> Graph {
        let links: Vec<_> = (0..n).map(|a| (a, (a + 1) % n, 1.0)).collect();
        Graph::new(n, &links)
    }

    fn grid(side: usize) -> Graph {
        let mut links = Vec::new();
        for v in 0..side * side {
            if v % side + 1 < side {
                links.push((v, v + 1, 1.0));
            }
            if v / side + 1 < side {
                links.push((v, v + side, 1.0));
            }
        }
        Graph::new(side * side, &links)
    }

    /// The parts that links hold together within each community.
    fn parts(graph: &Graph, labels: &[i32]) -> usize {
        let labels: Vec<usize> = labels.iter().map(|&l| l as usize).collect();
        split_unconnected(graph.links(), &labels).1
    }

    /// Nodes that all move at once follow each other round here for ever: 978 communities on the
    /// ring, modularity 0.02, and 284 or more on the grid.
    #[test]
    fn an_even_graph_settles() {
        for leiden in [false, true] {
            let found = detect(ring(1000).links(), 1.0, leiden, 100);
            assert!(found.modularity > 0.93, "ring: {}", found.modularity);
            assert!(found.converged);
            let found = detect(grid(30).links(), 1.0, leiden, 100);
            assert!(found.modularity > 0.82, "grid: {}", found.modularity);
        }
    }

    #[test]
    fn planted_groups_are_found() {
        let graph = random(3000, 12, 100, 1.0, 7);
        for leiden in [false, true] {
            let found = detect(graph.links(), 1.0, leiden, 100);
            assert_eq!(found.sizes, vec![100; 30], "leiden {leiden}");
            for (node, &label) in found.labels.iter().enumerate() {
                assert_eq!(label as usize, node / 100);
            }
        }
    }

    #[test]
    fn what_is_found_is_connected() {
        for seed in 1..6 {
            for graph in [
                random(2000, 1, 2000, 1.0, seed),
                random(2000, 3, 50, 0.7, seed),
                grid(30),
            ] {
                for resolution in [0.3, 1.0, 3.0] {
                    let found = detect(graph.links(), resolution, true, 100);
                    assert_eq!(parts(&graph, &found.labels), found.sizes.len());
                    assert_eq!(found.sizes.iter().sum::<i32>() as usize, found.labels.len());
                }
            }
        }
    }

    /// Weights a float cannot hold exactly, and many equal gains.
    #[test]
    fn the_same_graph_has_the_same_communities_every_time() {
        let graph = random(3000, 1, 3000, 0.1, 990);
        for leiden in [false, true] {
            let first = detect(graph.links(), 1.0, leiden, 100);
            for _ in 0..5 {
                assert_eq!(detect(graph.links(), 1.0, leiden, 100), first);
            }
        }
    }

    /// Another round never loses modularity, and one round is all that `max_rounds` 1 allows.
    #[test]
    fn rounds_only_gain() {
        let graph = random(3000, 4, 3000, 1.0, 1);
        let mut last = 0.0;
        for rounds in 1..5 {
            let found = detect(graph.links(), 1.0, true, rounds);
            assert!(found.rounds <= rounds);
            assert!(found.modularity >= last, "{} < {last}", found.modularity);
            last = found.modularity;
        }
        assert!(!detect(graph.links(), 1.0, true, 1).converged);
    }

    #[test]
    fn a_higher_resolution_gives_more_communities() {
        let graph = random(3000, 6, 60, 1.0, 3);
        let count = |r| detect(graph.links(), r, true, 100).sizes.len();
        assert!(count(0.1) < count(1.0) && count(1.0) < count(20.0));
    }

    #[test]
    fn graphs_with_little_in_them() {
        let none = detect(Graph::new(0, &[]).links(), 1.0, true, 100);
        assert!(none.labels.is_empty() && none.sizes.is_empty() && none.converged);
        let apart = detect(Graph::new(3, &[]).links(), 1.0, true, 100);
        assert_eq!((apart.labels, apart.modularity), (vec![0, 1, 2], 0.0));
        // A link to itself ties a node to nothing; a link of weight 0 joins nothing.
        let odd = Graph::new(5, &[(0, 0, 5.0), (0, 1, 1.0), (2, 3, 0.0), (3, 4, 1.0)]);
        let found = detect(odd.links(), 0.1, true, 100);
        assert_eq!(found.labels, [0, 0, 1, 2, 2]);
    }

    /// 0-1 and 3-4 are linked, 2 stands alone, 1-3 has weight 0, and 5 is in another community.
    #[test]
    fn a_community_without_links_between_its_parts_is_split() {
        let graph = Graph::new(6, &[(0, 1, 1.0), (1, 3, 0.0), (3, 4, 1.0), (4, 5, 1.0)]);
        let (part, count) = split_unconnected(graph.links(), &[5, 5, 5, 5, 5, 2]);
        assert_eq!((part, count), (vec![0, 0, 1, 2, 2, 3], 4));
    }

    /// Links between two communities add up, those inside become one link to itself, and the
    /// degrees still add up to twice the weight of all links.
    #[test]
    fn a_contraction_keeps_every_weight() {
        let graph = Graph::new(4, &[(0, 1, 0.5), (0, 2, 1.0), (1, 2, 2.0), (2, 3, 4.0)]);
        let degree = [1.5, 2.5, 7.0, 4.0];
        let level = contract(graph.links(), &degree, &[0, 0, 1, 1], 2);
        let row = |c: usize| {
            let mut row: Vec<_> = level.links().of(c).collect();
            row.sort_by_key(|&(to, _)| to);
            row
        };
        assert_eq!(row(0), [(0, 1.0), (1, 3.0)]);
        assert_eq!(row(1), [(0, 3.0), (1, 8.0)]);
        assert_eq!(level.degree, [4.0, 11.0]);
    }

    /// Links, communities and the modularity worked out by hand.
    #[test]
    fn modularity_is_newmans() {
        type Case<'a> = (usize, &'a [(usize, usize)], &'a [i32], f64);
        let triangle = [(0, 1), (1, 2), (0, 2)];
        let k4 = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
        let apart = [(0, 1), (1, 2), (0, 2), (3, 4), (4, 5), (3, 5)];
        let bridged = [(0, 1), (1, 2), (0, 2), (3, 4), (4, 5), (3, 5), (2, 3)];
        let cases: [Case; 9] = [
            (3, &triangle, &[0, 0, 0], 0.0),
            (3, &triangle, &[0, 1, 2], -1.0 / 3.0),
            (3, &triangle, &[-1, -1, -1], 0.0),
            (4, &k4, &[0, 0, 0, 0], 0.0),
            (4, &k4, &[0, 1, 2, 3], -0.25),
            (6, &apart, &[0, 0, 0, 1, 1, 1], 0.5),
            (6, &bridged, &[0, 0, 0, 1, 1, 1], 5.0 / 14.0),
            (6, &bridged, &[0, 0, 0, 0, 0, 0], 0.0),
            (0, &[], &[], 0.0),
        ];
        for (n, links, labels, expected) in cases {
            let links: Vec<_> = links.iter().map(|&(a, b)| (a, b, 1.0)).collect();
            let got = modularity(Graph::new(n, &links).links(), labels, 1.0);
            assert!((got - expected).abs() < 1e-12, "{labels:?}: {got}");
        }
        // All links inside, each community with half of all ends: 1 - 2 * (1/4 + 1/4).
        let links: Vec<_> = apart.iter().map(|&(a, b)| (a, b, 1.0)).collect();
        let at_two = modularity(Graph::new(6, &links).links(), &[0, 0, 0, 1, 1, 1], 2.0);
        assert!(at_two.abs() < 1e-12);
    }

    /// ADR-2061: the bars of the oracle, and the reported modularity is the oracle's.
    #[test]
    fn matches_the_oracle() {
        use visionclaw_analytics_oracle as oracle;
        let planted = |g: &oracle::GraphFixture| -> Vec<u32> {
            let per = g.n / oracle::CANONICAL_COMMUNITIES;
            (0..g.n)
                .map(|i| (i / per).min(oracle::CANONICAL_COMMUNITIES - 1) as u32)
                .collect()
        };
        let whole = |g: &oracle::GraphFixture| vec![0; g.n];
        type Case = (
            oracle::GraphFixture,
            fn(&oracle::GraphFixture) -> Vec<u32>,
            f64,
        );
        let cases: [Case; 4] = [
            (
                oracle::two_clique(),
                oracle::two_clique_optimal_partition,
                0.0,
            ),
            (oracle::triangle(), whole, 0.0),
            (oracle::star(6), whole, 0.0),
            (oracle::canonical_live_scale(), planted, 0.05),
        ];
        for (g, wanted, short) in cases {
            let links: Vec<_> = g
                .edges
                .iter()
                .map(|&(a, b)| (a as usize, b as usize, 1.0))
                .collect();
            let wanted = wanted(&g);
            for leiden in [false, true] {
                let found = detect(Graph::new(g.n, &links).links(), 1.0, leiden, 100);
                let labels: Vec<u32> = found.labels.iter().map(|&l| l as u32).collect();
                let q = oracle::modularity(&g, &labels);
                assert!((q - f64::from(found.modularity)).abs() < 1e-6, "{}", g.name);
                assert!(
                    q >= oracle::modularity(&g, &wanted) - short - 1e-9,
                    "{}: {q}",
                    g.name
                );
                let count = oracle::distinct_communities(&wanted);
                assert_eq!(found.sizes.len(), count, "{}", g.name);
                if short == 0.0 {
                    assert_eq!(labels, wanted, "{}", g.name);
                }
            }
        }
    }

    /// 4 regions of 5 groups of 30 nodes. Whatever the resolution, what is found is about as good at
    /// that resolution as the better of the two planted partitions.
    #[test]
    fn each_resolution_gets_a_partition_that_is_good_at_it() {
        let n = 600;
        let mut random = Random(17);
        let mut links = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                let per_thousand = match () {
                    () if a / 30 == b / 30 => 400,
                    () if a / 150 == b / 150 => 50,
                    () => 3,
                };
                if random.below(1000) < per_thousand {
                    links.push((a, b, 1.0));
                }
            }
        }
        let graph = Graph::new(n, &links);
        let planted = |size: usize| -> Vec<i32> { (0..n).map(|a| (a / size) as i32).collect() };
        for resolution in [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0] {
            let at = |labels: &[i32]| modularity(graph.links(), labels, resolution);
            let best = at(&planted(30)).max(at(&planted(150)));
            for leiden in [false, true] {
                let found = detect(graph.links(), resolution, leiden, 100);
                let got = at(&found.labels);
                assert!(
                    got > best - 0.01,
                    "{resolution}, leiden {leiden}: {got} < {best}"
                );
            }
        }
    }

    #[test]
    fn a_search_aside_finds_the_same_and_survives_a_panic() {
        let graph = random(2000, 4, 50, 0.7, 11);
        let owned = OwnedLinks {
            offsets: graph.offsets.clone(),
            indices: graph.indices.clone(),
            weights: graph.weights.clone(),
        };
        let search = Search::start(owned.clone(), 1.0, true, 100, Vec::new()).expect("thread");
        assert_eq!(search.finish(), Some(detect(graph.links(), 1.0, true, 100)));
        let broken = OwnedLinks {
            indices: vec![i32::MAX; owned.indices.len()],
            ..owned
        };
        let search = Search::start(broken, 1.0, true, 100, Vec::new()).expect("thread");
        assert_eq!(search.finish(), None);
    }

    /// The share of the nodes that are not in the community that took over most of their old one.
    fn moved(before: &[i32], after: &[i32]) -> f64 {
        let mut shared = HashMap::new();
        for pair in before.iter().zip(after) {
            *shared.entry(pair).or_insert(0usize) += 1;
        }
        let mut pairs: Vec<_> = shared.into_iter().map(|((b, a), n)| (n, *b, *a)).collect();
        pairs.sort_unstable_by_key(|&(n, b, a)| (std::cmp::Reverse(n), b, a));
        let (mut old, mut new, mut kept) = (HashSet::new(), HashSet::new(), 0);
        for (n, b, a) in pairs {
            if !old.contains(&b) && !new.contains(&a) {
                old.insert(b);
                new.insert(a);
                kept += n;
            }
        }
        1.0 - kept as f64 / before.len().min(after.len()) as f64
    }

    /// Links of a sparse graph with clear groups of 50, `per_node` from each node.
    fn sparse(n: usize, per_node: usize, random: &mut Random) -> Vec<(usize, usize, f32)> {
        let mut links = Vec::new();
        for a in 0..n {
            for _ in 0..per_node {
                let near = random.below(10) < 8;
                let b = if near {
                    a / 50 * 50 + random.below(50)
                } else {
                    random.below(n)
                };
                if a != b {
                    links.push((a, b, 1.0));
                }
            }
        }
        links
    }

    /// Nine classes under a root, eight children each, the children in a ring; a link weighs by its
    /// place in the arrays, so not the same in both directions. The graph of the engine's GPU tests.
    fn weighted_by_direction() -> OwnedLinks {
        let mut rows = vec![Vec::new(); 90];
        let mut link = |a: usize, b: usize| {
            rows[a].push(b as i32);
            rows[b].push(a as i32);
        };
        for class in 1..=9 {
            link(class, 0);
            (0..8).for_each(|child| link(10 + (class - 1) * 8 + child, class));
        }
        (10..90).for_each(|i| link(i, 10 + (i - 9) % 80));
        let mut offsets = vec![0];
        for row in &rows {
            offsets.push(offsets[offsets.len() - 1] + row.len() as i32);
        }
        let indices = rows.concat();
        let weights = (0..indices.len()).map(|i| 0.5 + (i % 4) as f32 / 2.0);
        OwnedLinks {
            offsets,
            weights: weights.collect(),
            indices,
        }
    }

    /// Asking again about the same graph moves nothing, not even a node with two equal places.
    #[test]
    fn a_round_that_gains_nothing_is_not_used() {
        let graph = weighted_by_direction();
        for leiden in [false, true] {
            let first = detect(graph.view(), 1.0, leiden, 50);
            assert!(first.converged, "{leiden}");
            let again = detect_near(graph.view(), 1.0, leiden, 50, &first.labels);
            assert_eq!(
                first,
                Communities {
                    rounds: first.rounds,
                    ..again
                },
                "{leiden}"
            );
        }
    }

    /// Links that weigh more one way than the other: some node always gains by moving.
    #[test]
    fn a_search_ends_even_if_nodes_follow_each_other_round() {
        let graph = OwnedLinks {
            offsets: vec![0, 3, 5, 8, 10, 14],
            indices: vec![2, 3, 4, 2, 4, 0, 1, 4, 0, 4, 0, 1, 2, 3],
            weights: vec![
                1.0, 10.0, 1.0, 0.1, 0.01, 0.1, 0.1, 10.0, 10.0, 1.0, 10.0, 10.0, 10.0, 0.1,
            ],
        };
        let found = detect(graph.view(), 1.0, false, 50);
        assert!(!found.converged, "the limit ended it");
        assert_eq!(found.labels.len(), 5);
    }

    /// The same on larger graphs, however many groupings are about as good.
    #[test]
    fn a_repeated_search_changes_nothing() {
        for (per_node, seed) in [(2, 1), (2, 9), (3, 2), (5, 3)] {
            let graph = Graph::new(10_000, &sparse(10_000, per_node, &mut Random(seed)));
            for leiden in [false, true] {
                let first = detect(graph.links(), 1.0, leiden, 100);
                let again = detect_near(graph.links(), 1.0, leiden, 100, &first.labels);
                assert_eq!(
                    moved(&first.labels, &again.labels),
                    0.0,
                    "{per_node} {leiden}"
                );
            }
        }
    }

    /// One node after the other is added to a sparse graph with clear groups. A search from nothing
    /// regroups up to a fifth of it each time.
    #[test]
    fn a_small_change_moves_few_nodes_and_does_not_add_up() {
        let n = 3000;
        let mut random = Random(5);
        let links = sparse(n, 3, &mut random);
        for leiden in [false, true] {
            let mut links = links.clone();
            let mut groups = detect(Graph::new(n, &links).links(), 1.0, leiden, 100).labels;
            for step in 0..40 {
                let nodes = n + step + 1;
                links.push((nodes - 1, random.below(n), 1.0));
                links.push((nodes - 1, random.below(n), 1.0));
                let graph = Graph::new(nodes, &links);
                let found = detect_near(graph.links(), 1.0, leiden, 100, &groups);
                let fresh = detect(graph.links(), 1.0, leiden, 100);
                assert!(found.modularity > fresh.modularity - 0.0101, "step {step}");
                let moved = moved(&groups, &found.labels);
                assert!(moved < 0.05, "step {step}, leiden {leiden}: {moved}");
                if leiden {
                    assert_eq!(parts(&graph, &found.labels), found.sizes.len());
                }
                groups = found.labels;
            }
        }
    }

    #[test]
    fn a_useless_start_loses_to_a_search_from_nothing() {
        let graph = random(3000, 12, 100, 1.0, 7);
        let fresh = detect(graph.links(), 1.0, true, 100);
        for previous in [vec![], vec![-1; 3000], vec![0; 5000], (0..7).collect()] {
            let found = detect_near(graph.links(), 1.0, true, 100, &previous);
            assert!(found.modularity > fresh.modularity - 0.0101);
        }
        let again = detect_near(graph.links(), 1.0, true, 1, &fresh.labels);
        assert_eq!(again.labels, fresh.labels);
        assert!(again.converged, "one round shows that nothing changes");
    }

    /// Louvain only moves single nodes, so from one group that holds everything it cannot part two
    /// cliques. The search from nothing can, and is clearly better, so it has to be taken.
    #[test]
    fn a_clearly_better_search_from_nothing_replaces_the_known_groups() {
        let mut links = vec![(4, 5, 1.0)];
        for clique in [0, 5] {
            for a in clique..clique + 5 {
                links.extend((a + 1..clique + 5).map(|b| (a, b, 1.0)));
            }
        }
        let graph = Graph::new(10, &links);
        let found = detect_near(graph.links(), 1.0, false, 100, &[0; 10]);
        assert_eq!(found, detect(graph.links(), 1.0, false, 100));
        assert_eq!(found.sizes.len(), 2);
    }

    #[test]
    fn a_weight_that_is_not_finite_counts_as_none() {
        let links = |w| Graph::new(5, &[(0, 1, 1.0), (1, 2, w), (2, 3, 1.0), (3, 4, 1.0)]);
        let none = detect(links(0.0).links(), 1.0, true, 100);
        for w in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(detect(links(w).links(), 1.0, true, 100), none);
        }
    }

    /// Small graphs with uneven weights, and a starting partition with few communities.
    fn muddle(seed: u64) -> (Graph, Vec<usize>) {
        let mut random = Random(seed);
        let n = 3 + random.below(20);
        let mut links = Vec::new();
        for _ in 0..random.below(3 * n) {
            let (a, b) = (random.below(n), random.below(n));
            links.push((a, b, [0.1, 0.3, 1.0, 2.5][random.below(4)]));
        }
        let few = 1 + random.below(3);
        // Every other one starts from single nodes, where no community is free to begin with.
        let start = (0..n)
            .map(|node| {
                if seed % 2 == 0 {
                    random.below(few)
                } else {
                    node
                }
            })
            .collect();
        (Graph::new(n, &links), start)
    }

    fn degrees(graph: &Graph) -> Vec<f64> {
        let n = graph.offsets.len() - 1;
        (0..n)
            .map(|node| graph.links().of(node).map(|(_, w)| w).sum())
            .collect()
    }

    /// Once local moves change nothing more (a pass looks again only at the neighbours of what moved),
    /// no node gains by moving to a neighbour's community or to one of
    /// its own.
    #[test]
    fn a_local_move_leaves_no_node_that_would_gain() {
        for seed in 0..3000 {
            let (graph, start) = muddle(seed);
            let degree = degrees(&graph);
            let twice: f64 = degree.iter().sum();
            if twice <= 0.0 {
                continue;
            }
            let mut community = start;
            loop {
                let before = community.clone();
                local_move(graph.links(), &degree, 1.0 / twice, &mut community);
                if community == before {
                    break;
                }
            }
            let q = |c: &[usize]| {
                let labels: Vec<i32> = c.iter().map(|&c| c as i32).collect();
                modularity(graph.links(), &labels, 1.0)
            };
            let reached = q(&community);
            for node in 0..community.len() {
                let mut to: Vec<usize> = graph
                    .links()
                    .of(node)
                    .map(|(to, _)| community[to])
                    .collect();
                to.extend((0..community.len()).find(|c| !community.contains(c)));
                for c in to {
                    let mut moved = community.clone();
                    moved[node] = c;
                    assert!(
                        q(&moved) <= reached + 1e-7,
                        "seed {seed}: node {node} to {c}"
                    );
                }
            }
        }
    }

    /// Node 0 is tied equally to two triangles, and lists the higher one first.
    #[test]
    fn equal_gains_go_to_the_lowest_community() {
        let graph = Graph::new(
            7,
            &[
                (0, 4, 1.0),
                (0, 1, 1.0),
                (1, 2, 1.0),
                (2, 3, 1.0),
                (1, 3, 1.0),
                (4, 5, 1.0),
                (5, 6, 1.0),
                (4, 6, 1.0),
            ],
        );
        let mut community = vec![0, 1, 1, 1, 4, 4, 4];
        local_move(graph.links(), &degrees(&graph), 1.0 / 16.0, &mut community);
        assert_eq!(community, [1, 1, 1, 1, 4, 4, 4]);
    }

    /// The refinement starts from single nodes and only joins: it never loses modularity, and
    /// every part is connected and inside one community.
    #[test]
    fn a_refinement_only_gains_and_its_parts_are_connected() {
        for seed in 0..6000 {
            let (graph, community) = muddle(seed);
            let degree = degrees(&graph);
            let twice: f64 = degree.iter().sum();
            if twice <= 0.0 {
                continue;
            }
            let (part, community_of) = refine(graph.links(), &degree, 1.0 / twice, &community);
            let labels: Vec<i32> = part.iter().map(|&p| p as i32).collect();
            let alone: Vec<i32> = (0..part.len() as i32).collect();
            assert!(
                modularity(graph.links(), &labels, 1.0)
                    >= modularity(graph.links(), &alone, 1.0) - 1e-9,
                "seed {seed}"
            );
            assert_eq!(parts(&graph, &labels), community_of.len(), "seed {seed}");
            for (node, &p) in part.iter().enumerate() {
                assert_eq!(community_of[p], community[node], "seed {seed}");
            }
        }
    }

    #[test]
    fn modularity_is_reported_at_resolution_one_and_numbering_is_by_first_node() {
        let graph = random(600, 3, 30, 1.0, 11);
        for resolution in [0.5, 3.0] {
            let found = detect(graph.links(), resolution, true, 100);
            let at_one = modularity(graph.links(), &found.labels, 1.0) as f32;
            assert_eq!(found.modularity, at_one);
            let mut next = 0;
            for &label in &found.labels {
                assert!(label <= next, "{label} before {next}");
                next += i32::from(label == next);
            }
        }
        assert_eq!(numbered(&[2, 0, 2, 1]), (vec![0, 1, 0, 2], vec![2, 1, 1]));
    }

    /// A later round starts from what the earlier one found, not from single nodes again.
    #[test]
    fn a_later_round_improves_on_the_first() {
        let graph = random(3000, 4, 3000, 1.0, 1);
        let first = detect(graph.links(), 1.0, true, 1).modularity;
        let all = detect(graph.links(), 1.0, true, 100).modularity;
        assert!(all > first + 0.005, "{first} then {all}");
    }

    /// The refinement does something: on a sparse random graph Leiden ends elsewhere than Louvain.
    #[test]
    fn leiden_refines_where_louvain_does_not() {
        let graph = random(3000, 2, 3000, 1.0, 5);
        let found = |leiden| detect(graph.links(), 1.0, leiden, 100).labels;
        assert_ne!(found(true), found(false));
    }
}
