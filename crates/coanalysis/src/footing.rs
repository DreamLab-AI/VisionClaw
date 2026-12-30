//! Unnamed prerequisites (`PROTOCOL-debian.md` section 5).
//!
//! [`Net`] is the graph, [`cases`] draws what is hidden, [`ranks`] places a hidden
//! page under each method, and [`Report`] holds the differences and the label.

use std::collections::{BTreeMap, BTreeSet};

use rand::Rng;
use rayon::prelude::*;
use serde::Serialize;

use crate::eligible::{Ground, Rule};
use crate::scores::Estimate;
use crate::seeds::Seeds;
use crate::stats::{self, Interval, Level, REPLICATES};

/// Cases drawn.
pub const CASES: usize = 5_000;
/// Fewer than these are not scored.
pub const FEWEST_CASES: usize = 2_000;
/// The methods, footing last.
pub const METHODS: [&str; 4] = [
    "shared neighbours",
    "most needed",
    "most needed in the section",
    "footing",
];
/// Neighbours a page needs besides the hidden one.
const OTHER_LINKS: usize = 3;
/// Similar pages that vote.
const SIMILAR: usize = 20;
/// What a neighbour's vote weighs.
const NEIGHBOUR: f64 = 0.3;
/// Hidden pages that control 4 leaves out.
const POPULAR: usize = 100;
/// Smallest share of hits.
const SMALLEST_SHARE: f64 = 0.2;
/// Smallest useful difference.
const USEFUL: f64 = 0.05;
/// Purposes of the generators.
const DRAW: &str = "q2/cases";
const BY_CASE: &str = "q2/bootstrap/cases";
const BY_PACKAGE: &str = "q2/bootstrap/packages";

/// The graph as section 5 reads it. Every list is sorted and without repeats.
#[derive(Debug, Clone, Default)]
pub struct Net {
    /// Pages linked in any way.
    pub near: Vec<Vec<usize>>,
    /// Pages needed.
    pub needs: Vec<Vec<usize>>,
    /// Pages that need it.
    pub needed_by: Vec<Vec<usize>>,
    /// Section of each page.
    pub section: Vec<usize>,
    /// Maintainer of each page.
    pub maintainer: Vec<usize>,
    /// Pages with an equivalent, which are never hidden.
    pub equivalent: Vec<bool>,
    /// Pages whose names nest with those of each page.
    pub nested: Vec<Vec<usize>>,
}

/// What is left out as evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Without {
    /// Nothing.
    Nothing,
    /// Control 1.
    SameMaintainer,
    /// Control 2.
    SameNeeds,
    /// Control 3.
    Both,
}

fn numbered<'a>(values: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let mut numbers = BTreeMap::new();
    values
        .map(|v| {
            let next = numbers.len();
            *numbers.entry(v).or_insert(next)
        })
        .collect()
}

impl Net {
    /// The graph of a corpus.
    #[must_use]
    pub fn new(ground: &Ground<'_>) -> Self {
        let corpus = ground.corpus();
        let mut needs = vec![Vec::new(); corpus.pages.len()];
        for link in &corpus.links {
            if corpus.relations[link.relation].key == "requires" {
                needs[link.source].extend(link.target.page().filter(|&t| t != link.source));
            }
        }
        let near = (0..corpus.pages.len()).map(|p| ground.graph().neighbours(p).to_vec());
        let pages = corpus.pages.iter();
        let section = numbered(pages.map(|p| p.domain.as_deref().unwrap_or("")));
        let pages = corpus.pages.iter();
        let maintainer = numbered(pages.map(|p| p.tool.as_ref().map_or("", |t| &t.via)));
        let mut net = Self::from_lists(near.collect(), needs, section, maintainer);
        for (page, equivalent) in net.equivalent.iter_mut().enumerate() {
            *equivalent = ground.page_excluded(page);
        }
        for (a, b) in ground.nested_pairs() {
            net.nested[a].push(b);
            net.nested[b].push(a);
        }
        net
    }

    /// A graph from its lists, in any order.
    #[must_use]
    pub fn from_lists(
        mut near: Vec<Vec<usize>>,
        mut needs: Vec<Vec<usize>>,
        section: Vec<usize>,
        maintainer: Vec<usize>,
    ) -> Self {
        for list in near.iter_mut().chain(&mut needs) {
            list.sort_unstable();
            list.dedup();
        }
        let mut needed_by = vec![Vec::new(); needs.len()];
        for (page, needs) in needs.iter().enumerate() {
            for &need in needs {
                needed_by[need].push(page);
            }
        }
        Self {
            equivalent: vec![false; near.len()],
            nested: vec![Vec::new(); near.len()],
            near,
            needs,
            needed_by,
            section,
            maintainer,
        }
    }

    /// The needs of `p` without the hidden pair.
    fn needs_of(&self, p: usize, (i, j): (usize, usize)) -> impl Iterator<Item = usize> + '_ {
        let hidden = if p == i {
            j
        } else if p == j {
            i
        } else {
            usize::MAX
        };
        self.needs[p].iter().copied().filter(move |&b| b != hidden)
    }

    /// Every page but `i`, its neighbours and pages with an equivalent; `narrow` also
    /// leaves out what is derivable or has a nested name, and so is never hidden.
    fn candidates(&self, case: (usize, usize), narrow: bool) -> Vec<bool> {
        let (i, j) = case;
        let mut candidate: Vec<bool> = self.equivalent.iter().map(|e| !e).collect();
        if narrow {
            for &page in &self.nested[i] {
                candidate[page] = false;
            }
            // What `i` needs through others, then what needs `i` through others.
            for lists in [&self.needs, &self.needed_by] {
                let mut seen = vec![false; self.near.len()];
                seen[i] = true;
                let mut queue = vec![i];
                while let Some(page) = queue.pop() {
                    for &next in &lists[page] {
                        let hidden = (page, next) == (i, j) || (page, next) == (j, i);
                        if !hidden && !seen[next] {
                            seen[next] = true;
                            candidate[next] = false;
                            queue.push(next);
                        }
                    }
                }
            }
        }
        candidate[i] = false;
        for &page in self.near[i].iter().filter(|&&p| p != j) {
            candidate[page] = false;
        }
        candidate
    }

    /// Pages that may give no evidence about `i`.
    fn silent(&self, case: (usize, usize), without: Without) -> Vec<bool> {
        let (i, j) = case;
        let mut silent = vec![false; self.near.len()];
        if matches!(without, Without::SameMaintainer | Without::Both) {
            for (page, silent) in silent.iter_mut().enumerate() {
                *silent = self.maintainer[page] == self.maintainer[i];
            }
        }
        if matches!(without, Without::SameNeeds | Without::Both) {
            let mine: BTreeSet<usize> = self.needs_of(i, case).collect();
            let sharing: BTreeSet<usize> = mine
                .iter()
                .flat_map(|&b| self.needed_by[b].iter().copied())
                .collect();
            for page in sharing {
                let common = self
                    .needs_of(page, case)
                    .filter(|b| mine.contains(b))
                    .count();
                silent[page] |= 2 * common >= mine.len();
            }
            for &page in self.needed_by[i].iter().filter(|&&p| p != j) {
                silent[page] = true;
            }
        }
        silent[i] = false;
        silent
    }
}

/// Values divided by the mean of their ten largest.
fn scaled(values: &[f64]) -> Vec<f64> {
    let mut top = values.to_vec();
    let ten = top.len().min(10);
    if ten < top.len() {
        top.select_nth_unstable_by(ten - 1, |a, b| b.total_cmp(a));
    }
    top.truncate(ten);
    top.sort_unstable_by(f64::total_cmp);
    let mean = top.iter().sum::<f64>() / ten as f64 + 1e-9;
    values.iter().map(|x| x / mean).collect()
}

/// The scores of every page by each of [`METHODS`], for the need `j` of `i` hidden.
#[must_use]
pub fn scores(net: &Net, case: (usize, usize), without: Without) -> [Vec<f64>; 4] {
    let (i, j) = case;
    scores_hiding(net, i, Some(j), without)
}

/// [`scores`], or with nothing hidden, which only a test does.
fn scores_hiding(net: &Net, i: usize, hidden: Option<usize>, without: Without) -> [Vec<f64>; 4] {
    let j = hidden.unwrap_or(usize::MAX);
    let case = (i, j);
    let pages = net.near.len();
    let silent = net.silent(case, without);
    let size = |p: usize| net.near[p].len() - usize::from(hidden.is_some() && (p == i || p == j));
    let witnesses: Vec<usize> = net.near[i]
        .iter()
        .copied()
        .filter(|&a| a != j && !silent[a])
        .collect();

    let mut needed: Vec<f64> = net.needed_by.iter().map(|by| by.len() as f64).collect();
    if let Some(j) = hidden {
        needed[j] -= 1.0;
        if net.needs[j].binary_search(&i).is_ok() {
            needed[i] -= 1.0;
        }
    }
    let mut here = vec![0.0; pages];
    for page in (0..pages).filter(|&p| net.section[p] == net.section[i]) {
        for b in net.needs_of(page, case) {
            here[b] += 1.0;
        }
    }
    let mut shared = vec![0.0; pages];
    for &a in &witnesses {
        let weight = 1.0 / (2.0 + size(a) as f64).ln();
        for &b in &net.near[a] {
            shared[b] += weight;
        }
    }
    let mut similar: Vec<(f64, usize)> = (0..pages)
        .filter(|&a| a != i && !silent[a] && shared[a] > 0.0)
        .map(|a| (shared[a] / (1.0 + size(a) as f64).sqrt(), a))
        .collect();
    similar.sort_unstable_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    similar.truncate(SIMILAR);
    let mut votes = vec![0.0; pages];
    for &(sim, a) in &similar {
        for b in net.needs_of(a, case) {
            votes[b] += sim / similar[0].0;
        }
    }
    for &a in &witnesses {
        for b in net.needs_of(a, case) {
            votes[b] += NEIGHBOUR;
        }
    }
    for (vote, n) in votes.iter_mut().zip(&needed) {
        *vote /= (5.0 + n).sqrt();
    }
    let popularity: Vec<f64> = needed.iter().map(|n| n.ln_1p()).collect();
    let (v, s, p) = (scaled(&votes), scaled(&shared), scaled(&popularity));
    let footing = (0..pages).map(|b| v[b] + s[b] + 0.3 * p[b]).collect();
    [shared, needed, here, footing]
}

/// The rank of the hidden page under each method, from 0; ties count half. `narrow`
/// leaves out candidates that are derivable or nested.
#[must_use]
pub fn ranks(net: &Net, case: (usize, usize), without: Without, narrow: bool) -> [f64; 4] {
    ranks_by(
        &net.candidates(case, narrow),
        case.1,
        &scores(net, case, without),
    )
}

fn ranks_by(candidate: &[bool], j: usize, scores: &[Vec<f64>; 4]) -> [f64; 4] {
    scores.each_ref().map(|scores| {
        let (mut above, mut tied) = (0.0, 0.0);
        for (b, x) in scores.iter().enumerate() {
            if !candidate[b] || b == j {
                continue;
            }
            if *x > scores[j] {
                above += 1.0;
            } else if *x == scores[j] {
                tied += 1.0;
            }
        }
        above + tied / 2.0
    })
}

/// Invented graphs (section 6), and what the tests on them measure.
pub mod invented {
    use super::{ranks_by, scores_hiding, Net, Without, OTHER_LINKS};
    use crate::seeds::ChaCha20Rng;
    use rand::Rng;
    use rayon::prelude::*;

    /// Needs that every page has.
    const NEEDS: usize = 6;
    /// Pages of a planted group.
    const GROUP: usize = 30;
    /// First pages of a planted group, which all of it needs from.
    const POOL: usize = 10;

    /// A graph of `pages` pages. Needs are drawn by popularity alone; with `groups`,
    /// four of six come from a pool that a group of pages shares.
    #[must_use]
    pub fn net(pages: usize, groups: bool, rng: &mut ChaCha20Rng) -> Net {
        let mut total = 0.0;
        let popularity: Vec<f64> = (0..pages)
            .map(|p| {
                total += 1.0 / (p as f64 + 10.0);
                total
            })
            .collect();
        let mut near = vec![Vec::new(); pages];
        let mut needs = vec![Vec::new(); pages];
        for page in 0..pages {
            for n in 0..NEEDS {
                let need = if groups && n < 4 {
                    (page / GROUP * GROUP + rng.gen_range(0..POOL)).min(pages - 1)
                } else {
                    let at = rng.gen::<f64>() * total;
                    popularity.partition_point(|&x| x < at).min(pages - 1)
                };
                if need != page {
                    needs[page].push(need);
                    near[page].push(need);
                    near[need].push(page);
                }
            }
        }
        let mut drawn = |n: usize| (0..pages).map(|_| rng.gen_range(0..n)).collect();
        let section = drawn(30);
        let maintainer = drawn(300);
        Net::from_lists(near, needs, section, maintainer)
    }

    /// Up to `wanted` cases.
    #[must_use]
    pub fn cases(net: &Net, wanted: usize, rng: &mut ChaCha20Rng) -> Vec<(usize, usize)> {
        let pages = (0..net.near.len()).filter(|&i| net.near[i].len() > OTHER_LINKS);
        pages
            .filter(|&i| !net.needs[i].is_empty())
            .take(wanted)
            .map(|i| (i, net.needs[i][rng.gen_range(0..net.needs[i].len())]))
            .collect()
    }

    /// Share of hidden pages that footing puts in the first three when the link is
    /// left in the graph.
    #[must_use]
    pub fn leaking(net: &Net, cases: &[(usize, usize)]) -> f64 {
        let hits = cases.par_iter().filter(|&&case| {
            let scores = scores_hiding(net, case.0, None, Without::Nothing);
            ranks_by(&net.candidates(case, false), case.1, &scores)[3] < 3.0
        });
        hits.count() as f64 / cases.len() as f64
    }
}

/// Draw the cases: one need for each page that has one to hide, then the pages.
#[must_use]
pub fn cases(ground: &Ground<'_>, net: &Net, seeds: &Seeds) -> Vec<(usize, usize)> {
    let texts = ground.texts();
    let can_hide = |i: usize, j: usize| {
        ground.excluded_by_name(i, j).is_none()
            && texts.page(i).blocks(j).is_empty()
            && !ground
                .derivations()
                .derivable(i, j, &[(i, j)], Rule::Registered)
    };
    let found: Vec<(usize, Vec<usize>)> = (0..net.near.len())
        .into_par_iter()
        .filter(|&i| net.near[i].len() > OTHER_LINKS)
        .map(|i| {
            let needs = net.needs[i].iter().copied();
            (i, needs.filter(|&j| can_hide(i, j)).collect::<Vec<_>>())
        })
        .filter(|(_, needs)| !needs.is_empty())
        .collect();
    let mut rng = seeds.generator(DRAW);
    let mut below = |n: usize| rng.gen_range(0..u32::try_from(n).expect("few pages")) as usize;
    let mut drawn: Vec<(usize, usize)> = found
        .iter()
        .map(|(i, needs)| (*i, needs[below(needs.len())]))
        .collect();
    let wanted = drawn.len().min(CASES);
    for at in 0..wanted {
        let other = at + below(drawn.len() - at);
        drawn.swap(at, other);
    }
    drawn.truncate(wanted);
    drawn
}

/// Hits and the difference under one restriction.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    /// What is left out.
    pub what: &'static str,
    /// Cases.
    pub cases: usize,
    /// Share of hidden pages in the first three, by method.
    pub first_three: BTreeMap<&'static str, f64>,
    /// First place.
    pub first: BTreeMap<&'static str, f64>,
    /// First ten.
    pub first_ten: BTreeMap<&'static str, f64>,
    /// Footing less the best simple method, with the wider interval.
    pub difference: Estimate,
    /// Interval from resampling cases.
    pub by_case: Interval,
    /// Interval from resampling hidden pages.
    pub by_package: Interval,
}

/// The label of section 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// Every condition holds.
    Holds,
    /// Too small a difference or share.
    DoesNotHold,
    /// Anything else.
    Undecided,
}

/// The result of the second question.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Distinct hidden pages.
    pub hidden_packages: usize,
    /// No restriction.
    pub main: Compared,
    /// Controls 1 to 4.
    pub controls: Vec<Compared>,
    /// Without candidates that are derivable or nested; decides nothing.
    pub fewer_candidates: Compared,
    /// The label.
    pub label: Label,
}

/// One case with its ranks, by restriction and method.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    /// The page and its hidden need.
    pub case: (usize, usize),
    /// Without restriction, controls 1 to 3, then with fewer candidates.
    pub ranks: [[f64; 4]; 5],
}

fn difference(hits: [f64; 4]) -> f64 {
    hits[3] - hits[0].max(hits[1]).max(hits[2])
}

/// Resample groups of cases, given by the sums of their hits and their sizes.
fn resampled(
    groups: &[([f64; 4], f64)],
    seeds: &Seeds,
    purpose: &str,
    replicates: usize,
) -> Result<Interval, stats::Error> {
    let count = u32::try_from(groups.len()).expect("few cases");
    let drawn: Vec<f64> = (0..replicates)
        .into_par_iter()
        .map(|r| {
            let mut rng = seeds.indexed(purpose, r as u64);
            let (mut hits, mut cases) = ([0.0; 4], 0.0);
            for _ in 0..count {
                let (more, size) = &groups[rng.gen_range(0..count) as usize];
                hits.iter_mut().zip(more).for_each(|(h, m)| *h += m);
                cases += size;
            }
            difference(hits.map(|h| h / cases))
        })
        .collect();
    Interval::from_replicates(&drawn, Level::SECONDARY)
}

fn compared(
    what: &'static str,
    rows: &[(usize, [f64; 4])],
    seeds: &Seeds,
    replicates: usize,
) -> Result<Compared, stats::Error> {
    let hit = |ranks: &[f64; 4], within: f64| ranks.map(|r| f64::from(u8::from(r < within)));
    let share = |within: f64| {
        let mut sum = [0.0; 4];
        for (_, ranks) in rows {
            sum.iter_mut()
                .zip(hit(ranks, within))
                .for_each(|(s, h)| *s += h);
        }
        sum.map(|s| s / rows.len() as f64)
    };
    let named = |shares: [f64; 4]| METHODS.into_iter().zip(shares).collect();
    let single: Vec<([f64; 4], f64)> = rows.iter().map(|(_, r)| (hit(r, 3.0), 1.0)).collect();
    let mut groups: BTreeMap<usize, ([f64; 4], f64)> = BTreeMap::new();
    for ((hidden, _), (hits, _)) in rows.iter().zip(&single) {
        let group = groups.entry(*hidden).or_default();
        group.0.iter_mut().zip(hits).for_each(|(s, h)| *s += h);
        group.1 += 1.0;
    }
    let groups: Vec<_> = groups.into_values().collect();
    let by_case = resampled(&single, seeds, BY_CASE, replicates)?;
    let by_package = resampled(&groups, seeds, BY_PACKAGE, replicates)?;
    Ok(Compared {
        what,
        cases: rows.len(),
        first_three: named(share(3.0)),
        first: named(share(1.0)),
        first_ten: named(share(10.0)),
        difference: Estimate {
            value: difference(share(3.0)),
            interval: Interval {
                lower: by_case.lower.min(by_package.lower),
                upper: by_case.upper.max(by_package.upper),
            },
        },
        by_case,
        by_package,
    })
}

/// Rank every case under every restriction.
#[must_use]
pub fn rank_all(net: &Net, cases: &[(usize, usize)]) -> Vec<Ranked> {
    use Without::{Both, Nothing, SameMaintainer, SameNeeds};
    cases
        .par_iter()
        .map(|&case| {
            let (main, narrow) = (net.candidates(case, false), net.candidates(case, true));
            let rank = |w, candidates: &[bool]| ranks_by(candidates, case.1, &scores(net, case, w));
            Ranked {
                case,
                ranks: [
                    rank(Nothing, &main),
                    rank(SameMaintainer, &main),
                    rank(SameNeeds, &main),
                    rank(Both, &main),
                    rank(Nothing, &narrow),
                ],
            }
        })
        .collect()
}

impl Report {
    /// Compare and label.
    ///
    /// # Errors
    /// If there are too few replicates or no case is left.
    pub fn new(net: &Net, ranked: &[Ranked], seeds: &Seeds) -> Result<Self, stats::Error> {
        let mut popular: Vec<usize> = (0..net.near.len()).collect();
        popular.sort_by_key(|&p| (std::cmp::Reverse(net.needed_by[p].len()), p));
        popular.truncate(POPULAR);
        let rows = |w: usize, keep: &dyn Fn(usize) -> bool| -> Vec<(usize, [f64; 4])> {
            let kept = ranked.iter().filter(|r| keep(r.case.1));
            kept.map(|r| (r.case.1, r.ranks[w])).collect()
        };
        let all = |_: usize| true;
        let compare = |what, rows: Vec<_>| compared(what, &rows, seeds, REPLICATES);
        let main = compare("nothing left out", rows(0, &all))?;
        let controls = vec![
            compare("1: no evidence from the same maintainer", rows(1, &all))?,
            compare(
                "2: none from like needs or from pages that need it",
                rows(2, &all),
            )?,
            compare("3: both", rows(3, &all))?,
            compare(
                "4: hidden need not among the 100 most needed",
                rows(0, &|j| !popular.contains(&j)),
            )?,
        ];
        let hidden: BTreeSet<usize> = ranked.iter().map(|r| r.case.1).collect();
        let enough = main.first_three["footing"] >= SMALLEST_SHARE;
        let interval = main.difference.interval;
        let label = if !enough || interval.upper < USEFUL {
            Label::DoesNotHold
        } else if interval.lower > USEFUL
            && controls.iter().all(|c| c.difference.interval.lower > 0.0)
        {
            Label::Holds
        } else {
            Label::Undecided
        };
        Ok(Self {
            fewer_candidates: compare(
                "nothing left out, no derivable or nested candidate",
                rows(4, &all),
            )?,
            hidden_packages: hidden.len(),
            main,
            controls,
            label,
        })
    }
}
