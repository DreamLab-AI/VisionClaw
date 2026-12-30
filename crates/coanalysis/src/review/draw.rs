//! The list: which pairs, from which arms, in which order
//! (`PROTOCOL-BLIND-REVIEW.md` sections 3 to 5).

use std::collections::{BTreeMap, BTreeSet};

use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::opening::{Openings, Side};
use super::{Arm, Arms, Error, QUESTION};
use crate::bundle::pool;
use crate::corpus::{PageIx, Snapshot};
use crate::eligible::{page_pair, Eligible, Ground, PagePair};
use crate::matching::{Item as Matched, Matching, SAMPLE_SIZE};
use crate::seeds::{Seeds, MATCH, SAMPLE};
use crate::stats::REPLICATES;
use crate::text::Texts;

/// How large a review is. [`Sizes::default`] is the registered one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// Pairs from each method, `K`.
    pub list: usize,
    /// Pairs in each of the two control arms.
    pub controls: usize,
    /// Matched pairs drawn for the check of the presentation; the controls are the
    /// first of them.
    pub checked: usize,
    /// Fewest of them that must be left for the check to count.
    pub least_checked: usize,
    /// Linked pairs that the recovery test matched, which are left out.
    pub recovery: usize,
    /// Bootstrap replicates.
    pub replicates: usize,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            list: 150,
            controls: 100,
            checked: 5_000,
            least_checked: 2_000,
            recovery: SAMPLE_SIZE,
            replicates: REPLICATES,
        }
    }
}

impl Sizes {
    /// For quick tests on small vaults.
    #[must_use]
    pub fn small() -> Self {
        Self {
            list: 60,
            controls: 50,
            checked: 2_000,
            least_checked: 500,
            recovery: 500,
            replicates: 999,
        }
    }
}

/// The seeds of a review: the first 8 bytes, big-endian, of the SHA-256 of
/// `coanalysis-blind-1|<commit of the rules>|<digest of the code>` are the master
/// seed of `PROTOCOL.md` section 12. There is no other way to set it.
#[must_use]
pub fn master(rules_commit: &str, code: &str) -> u64 {
    let digest = Sha256::digest(format!("{QUESTION}|{rules_commit}|{code}"));
    u64::from_be_bytes(digest[..8].try_into().expect("eight of 32 bytes"))
}

/// One item as a reviewer sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shown {
    /// Its number in the list, which is in random order.
    pub number: usize,
    /// One page.
    pub a: Side,
    /// The other.
    pub b: Side,
}

/// What nobody who reviews may see of an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// The number of the item.
    pub number: usize,
    /// The positions of its pages in the corpus, as shown: first `a`, then `b`.
    pub pages: [u32; 2],
    /// Their ids.
    pub ids: [String; 2],
    /// The arms it stands for.
    pub arms: Vec<Arm>,
    /// Whether it is an open chain too: two domains and a shared neighbour.
    pub chain: bool,
    /// The two reviewers it goes to, counted from 0.
    pub reviewers: [u8; 2],
}

impl Key {
    /// The arms as a set.
    #[must_use]
    pub fn arms(&self) -> Arms {
        self.arms
            .iter()
            .fold(Arms::default(), |a, &arm| a.with(arm))
    }
}

/// One matched pair of the check: a recorded link or its unlinked counterpart.
#[derive(Debug, Clone)]
pub struct Checked {
    /// Its pages.
    pub pages: [PageIx; 2],
    /// Whether it is a recorded link.
    pub linked: bool,
    /// As shown.
    pub sides: [Side; 2],
}

/// The list, its key, and what the checks need.
#[derive(Debug)]
pub struct Drawn {
    /// The items in the order of their numbers.
    pub shown: Vec<Shown>,
    /// The key, in the same order.
    pub key: Vec<Key>,
    /// The matched pairs of the check, each link followed by its counterpart.
    pub checked: Vec<Checked>,
    /// Figures for the report.
    pub counts: Counts,
}

/// How many pages and pairs there were at each step.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Public pages.
    pub pages: usize,
    /// Pages with words enough to show.
    pub usable_pages: usize,
    /// Pairs that the methods rank.
    pub candidate_pairs: usize,
    /// Recorded links from which the known ones were drawn.
    pub eligible_links: usize,
    /// Different pairs left out because an earlier run or person saw them.
    pub seen_before: usize,
    /// Matched pairs in the check of the presentation.
    pub checked: usize,
}

/// Which pairs may be used, and how they are shown.
struct Fit<'a> {
    ground: &'a Ground<'a>,
    openings: &'a Openings<'a>,
    seen: &'a BTreeSet<PagePair>,
}

impl Fit<'_> {
    /// Nothing removed from either page lies within its opening, and the pair was
    /// not seen before.
    fn clear(&self, [p, q]: [PageIx; 2], removed: [&[usize]; 2]) -> bool {
        let clear = |page, units| {
            let opening = self.openings.get(page);
            opening.is_some_and(|opening| opening.is_clear_of(units))
        };
        !self.seen.contains(&page_pair(p, q)) && clear(p, removed[0]) && clear(q, removed[1])
    }

    /// The same, with the units that hiding removes for the other page.
    fn clear_when_hidden(&self, p: PageIx, q: PageIx) -> bool {
        let removed = |page, other| {
            let text = self.ground.texts().page(page);
            text.removed_by(&text.blocks(other))
        };
        self.openings.get(p).is_some()
            && self.openings.get(q).is_some()
            && self.clear([p, q], [&removed(p, q), &removed(q, p)])
    }

    fn sides(&self, pages: [PageIx; 2]) -> [Side; 2] {
        pages.map(|page| {
            self.openings
                .side(page)
                .expect("only pages with an opening")
        })
    }
}

fn matched_is_clear(fit: &Fit<'_>, item: &Matched) -> bool {
    let removed = item.removals.each_ref().map(|r| r.units.as_slice());
    fit.clear(item.pages(), removed)
}

/// What the draw depends on, apart from the snapshot.
pub struct Plan<'a> {
    /// The master seed, from [`master`].
    pub master: u64,
    /// The seeds of the recovery test, if this snapshot is the one it used.
    pub recovery: Option<Seeds>,
    /// Page ids of pairs that a person or model was shown before.
    pub seen: &'a [[String; 2]],
    /// The sizes.
    pub sizes: Sizes,
    /// Reviewers.
    pub reviewers: u8,
}

/// Every pair that the recovery test scored, and every pair on the list of those
/// shown to somebody.
fn seen_before(
    ground: &Ground<'_>,
    eligible: &Eligible,
    plan: &Plan<'_>,
) -> Result<BTreeSet<PagePair>, Error> {
    let mut seen = BTreeSet::new();
    if let Some(seeds) = plan.recovery {
        let (sample, matcher) = (seeds.generator(SAMPLE), seeds.generator(MATCH));
        let size = plan.sizes.recovery;
        let scored = Matching::run(ground, eligible, sample, matcher, size);
        seen.extend(scored.items.iter().map(|item| page_pair(item.a, item.b)));
    }
    let pages = &ground.corpus().pages;
    let at: BTreeMap<&str, PageIx> = pages
        .iter()
        .enumerate()
        .map(|(at, page)| (page.id.as_str(), at))
        .collect();
    for ids in plan.seen {
        // A page may have gone from the corpus since; then the pair cannot be drawn.
        if let [Some(&p), Some(&q)] = [&ids[0], &ids[1]].map(|id| at.get(id.as_str())) {
            if p == q {
                return Err(Error::Input("a pair seen before names one page twice"));
            }
            seen.insert(page_pair(p, q));
        }
    }
    Ok(seen)
}

/// Draw the list.
///
/// # Errors
/// [`Error::TooFew`] if an arm or the check cannot be filled, or [`Error::Input`].
pub fn draw(snapshot: &Snapshot, plan: &Plan<'_>) -> Result<Drawn, Error> {
    let corpus = &snapshot.corpus;
    let texts = Texts::new(corpus);
    let ground = Ground::new(snapshot, &texts);
    let openings = Openings::new(corpus, &texts);
    let eligible = ground.eligible();
    let seen = seen_before(&ground, &eligible, plan)?;
    let fit = Fit {
        ground: &ground,
        openings: &openings,
        seen: &seen,
    };
    let (seeds, sizes) = (Seeds::new(plan.master), plan.sizes);

    let usable = Eligible {
        pairs: eligible
            .pairs
            .iter()
            .filter(|pair| fit.clear_when_hidden(pair.pages.0, pair.pages.1))
            .copied()
            .collect(),
        excluded: Vec::new(),
    };
    let matching = Matching::run(
        &ground,
        &usable,
        seeds.generator("blind/sample"),
        seeds.generator("blind/match"),
        sizes.checked,
    );
    // Each link is followed by its counterpart. Both stay or both go.
    let checked: Vec<Checked> = matching
        .items
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|two| two.iter().all(|item| matched_is_clear(&fit, item)))
        .flatten()
        .map(|item| Checked {
            pages: item.pages(),
            linked: item.linked,
            sides: fit.sides(item.pages()),
        })
        .collect();
    if checked.len() / 2 < sizes.least_checked.max(sizes.controls) {
        return Err(Error::TooFew("matched pairs"));
    }

    let mut arms: BTreeMap<PagePair, Arms> = BTreeMap::new();
    let mut add = |[p, q]: [PageIx; 2], arm| {
        let of = arms.entry(page_pair(p, q)).or_default();
        *of = of.with(arm);
    };
    for item in &checked[..2 * sizes.controls] {
        let arm = if item.linked {
            Arm::KnownTrue
        } else {
            Arm::Random
        };
        add(item.pages, arm);
    }
    let pool = pool::first(
        snapshot,
        &texts,
        &ground,
        plan.master,
        sizes.list,
        |p, q| ground.exclusion(p, q).is_none() && fit.clear_when_hidden(p, q),
    )?;
    for (list, arm) in pool.lists.iter().zip(Arm::BY_METHOD) {
        if list.len() < sizes.list {
            return Err(Error::TooFew("pairs that a method proposes"));
        }
        for &pair in list {
            add(pair, arm);
        }
    }

    let mut order: Vec<(PagePair, Arms)> = arms.into_iter().collect();
    order.shuffle(&mut seeds.generator("blind/order"));
    let mut flip = seeds.generator("blind/flip");
    let teams = teams(plan.reviewers);
    let graph = ground.graph();
    let (mut shown, mut key) = (Vec::new(), Vec::new());
    for (at, ((p, q), arms)) in order.into_iter().enumerate() {
        let pages = if flip.gen::<bool>() { [q, p] } else { [p, q] };
        let [a, b] = fit.sides(pages);
        let number = at + 1;
        shown.push(Shown { number, a, b });
        let domains = pages.map(|page| &corpus.pages[page].domain);
        key.push(Key {
            number,
            pages: pages.map(|page| page as u32),
            ids: pages.map(|page| corpus.pages[page].id.clone()),
            arms: Arm::ALL.into_iter().filter(|&arm| arms.has(arm)).collect(),
            chain: domains[0] != domains[1]
                && graph.neighbours(p).iter().any(|&n| graph.linked(q, n)),
            reviewers: teams[at % teams.len()],
        });
    }
    Ok(Drawn {
        shown,
        key,
        counts: Counts {
            pages: corpus.pages.len(),
            usable_pages: openings.usable(),
            candidate_pairs: pool.considered,
            eligible_links: usable.pairs.len(),
            seen_before: seen.len(),
            checked: checked.len() / 2,
        },
        checked,
    })
}

/// Every two of `reviewers` reviewers.
fn teams(reviewers: u8) -> Vec<[u8; 2]> {
    (0..reviewers)
        .flat_map(|a| (a + 1..reviewers).map(move |b| [a, b]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_follows_from_the_rules_and_the_code() {
        // printf 'coanalysis-blind-1|c|d' | sha256sum
        assert_eq!(master("c", "d"), 0x62d2_dd72_3a0d_3aa8);
        assert_ne!(master("c", "d"), master("d", "d"));
        assert_ne!(master("c", "d"), master("c", "c"));
    }

    #[test]
    fn work_is_shared_evenly() {
        assert_eq!(teams(2), [[0, 1]]);
        assert_eq!(teams(3), [[0, 1], [0, 2], [1, 2]]);
        assert_eq!(teams(4).len(), 6);
    }
}
