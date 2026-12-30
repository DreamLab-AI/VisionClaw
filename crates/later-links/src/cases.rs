//! True links with their controls. The only module that reads both releases.
//!
//! What it writes is split in two. The *question* lists the true link among its
//! controls, in random order and unmarked; the *key* says which it was.

use std::collections::{BTreeMap, BTreeSet};

use rand::seq::SliceRandom;
use rand::Rng;
use rand_chacha::ChaCha20Rng;
use serde::{Deserialize, Serialize};

use crate::release::Release;
use crate::seeds::Seeds;

/// Most controls of a case.
pub const CONTROLS: usize = 20;
/// Fewest controls of a case.
pub const FEWEST: usize = 5;
/// Cases of each check.
const CHECKED: usize = 2_000;
/// Fewest words of a page whose halves are compared.
const HALVED: usize = 40;

/// Which comparison a case belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Set {
    /// New needs, with controls as popular as the true link and from its section.
    Main,
    /// The same, with the 20 controls of the whole archive closest in popularity.
    Archive,
    /// New recommended, suggested or enhanced packages.
    Soft,
    /// Check 1: needs of the older release, the link removed.
    KnownNeed,
    /// Check 2: the other half of the same page.
    Halves,
}

/// What the scorer is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Its comparison.
    pub set: Set,
    /// Its number in the comparison.
    pub id: usize,
    /// The package.
    pub page: String,
    /// The true link and its controls, in random order.
    pub members: Vec<String>,
}

/// What the scorer is not given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// As in [`Question`].
    pub set: Set,
    /// As in [`Question`].
    pub id: usize,
    /// The true link.
    pub truth: String,
    /// Whether the package dropped a need between the releases.
    pub dropped_a_need: bool,
    /// Whether both have one maintainer.
    pub same_maintainer: bool,
}

/// Cases, answers, and why the other new links are none.
#[derive(Debug, Default)]
pub struct Cases {
    /// For the scorer.
    pub questions: Vec<Question>,
    /// For the report.
    pub answers: Vec<Answer>,
    /// New needs by what became of them.
    pub counts: BTreeMap<String, usize>,
}

/// Why `page` and `other` cannot be a case, given the older release alone; `implied` is
/// that of `page`. `None` if they can.
#[must_use]
pub fn barred(old: &Release, page: usize, other: usize, implied: &[bool]) -> Option<&'static str> {
    if page == other {
        Some("the same package")
    } else if old.versioned[page] || old.versioned[other] {
        Some("another version")
    } else if implied[other] {
        Some("already implied")
    } else if old.alternatives[page].binary_search(&other).is_ok()
        || old.alternatives[other].binary_search(&page).is_ok()
    {
        Some("already an alternative")
    } else if old.nested(page, other) {
        Some("names nest")
    } else if old.naming[page].binary_search(&other).is_ok()
        || old.naming[other].binary_search(&page).is_ok()
    {
        Some("the text names it")
    } else {
        None
    }
}

/// Whether `c` is in the section of `truth` and within a tenth of its popularity.
fn alike(old: &Release, c: usize, truth: usize, popularity: usize) -> bool {
    old.section[c] == old.section[truth]
        && 10 * old.needed_by[c].len().abs_diff(popularity) <= popularity
}

/// The pages allowed by `allow` whose popularity is closest to that of `truth`, ties in
/// random order.
fn closest(
    old: &Release,
    truth: usize,
    allow: impl Fn(usize) -> bool,
    popularity: usize,
    rng: &mut ChaCha20Rng,
) -> Vec<usize> {
    let mut found: Vec<(usize, u64, usize)> = (0..old.names.len())
        .map(|c| {
            (
                old.needed_by[c].len().abs_diff(popularity),
                rng.gen::<u64>(),
                c,
            )
        })
        .collect();
    found.sort_unstable();
    let kept = found.into_iter().map(|(_, _, c)| c);
    kept.filter(|&c| c != truth && allow(c))
        .take(CONTROLS)
        .collect()
}

impl Cases {
    fn add(
        &mut self,
        old: &Release,
        set: Set,
        (page, truth): (usize, usize),
        controls: Vec<usize>,
        dropped: bool,
        rng: &mut ChaCha20Rng,
    ) {
        let id = self
            .questions
            .iter()
            .rev()
            .take_while(|q| q.set == set)
            .count();
        let mut members = controls;
        members.push(truth);
        members.shuffle(rng);
        self.questions.push(Question {
            set,
            id,
            page: old.names[page].clone(),
            members: members.iter().map(|&m| old.names[m].clone()).collect(),
        });
        self.answers.push(Answer {
            set,
            id,
            truth: old.names[truth].clone(),
            dropped_a_need: dropped,
            same_maintainer: old.maintainer[page] == old.maintainer[truth],
        });
    }

    fn count(&mut self, what: &str) {
        *self.counts.entry(what.to_owned()).or_insert(0) += 1;
    }

    /// Every case of a step from one release to the next, and of the two checks.
    #[must_use]
    pub fn new(old: &Release, new: &Release, seeds: &Seeds) -> Self {
        let mut all = Self::default();
        let both: Vec<(usize, usize)> = (0..old.names.len())
            .filter_map(|p| Some((p, new.page(&old.names[p])?)))
            .collect();
        let links = |lists: &[Vec<usize>], page: usize| -> BTreeSet<usize> {
            let there = lists[page].iter().filter_map(|&t| old.page(&new.names[t]));
            there.collect()
        };
        let mut found: BTreeMap<Set, Vec<(usize, usize, bool)>> = BTreeMap::new();
        for &(page, now) in &both {
            let needs = links(&new.needs, now);
            let soft = links(&new.soft, now);
            let is_new = |b: &&usize| old.near[page].binary_search(b).is_err();
            if needs.iter().chain(&soft).find(is_new).is_none() {
                continue;
            }
            let dropped = old.needs[page].iter().any(|b| !needs.contains(b));
            let implied = old.implied(page, None);
            for &b in needs.iter().filter(is_new) {
                all.count("new needs between packages of both releases");
                let target = new.page(&old.names[b]).expect("it is in both");
                // By a name that was not asked for before and did not lead elsewhere.
                let fresh = new.asked_for(now, target).any(|name| {
                    !old.asks(page, name) && old.leads_to(name).is_none_or(|before| before == b)
                });
                if let Some(why) = barred(old, page, b, &implied) {
                    all.count(&format!("dropped: {why}"));
                } else if !fresh {
                    all.count("dropped: only moved to another source");
                } else {
                    all.count("cases");
                    found.entry(Set::Main).or_default().push((page, b, dropped));
                }
            }
            for &b in soft.iter().filter(is_new).filter(|b| !needs.contains(b)) {
                if barred(old, page, b, &implied).is_none() {
                    found.entry(Set::Soft).or_default().push((page, b, dropped));
                }
            }
        }
        // Whether a link of any kind joins two packages of the older release in the newer.
        let joined = |a: usize, b: usize| match (new.page(&old.names[a]), new.page(&old.names[b])) {
            (Some(a), Some(b)) => new.near[a].binary_search(&b).is_ok(),
            _ => true,
        };
        for set in [Set::Main, Set::Archive, Set::Soft] {
            let from = if set == Set::Soft {
                Set::Soft
            } else {
                Set::Main
            };
            for (n, &(page, truth, dropped)) in found.get(&from).into_iter().flatten().enumerate() {
                let mut rng = seeds.indexed(&format!("controls/{set:?}"), n as u64);
                let implied = old.implied(page, None);
                let popularity = old.needed_by[truth].len();
                let allow = |c: usize| {
                    (set == Set::Archive || alike(old, c, truth, popularity))
                        && old.near[page].binary_search(&c).is_err()
                        && barred(old, page, c, &implied).is_none()
                        && !joined(page, c)
                };
                let controls = closest(old, truth, allow, popularity, &mut rng);
                if controls.len()
                    >= if set == Set::Archive {
                        CONTROLS
                    } else {
                        FEWEST
                    }
                {
                    all.add(old, set, (page, truth), controls, dropped, &mut rng);
                } else {
                    all.count(&format!("dropped from {set:?}: too few controls"));
                }
            }
        }
        all.known_needs(old, seeds);
        all.halves(old, seeds);
        all
    }

    /// Check 1. The scorer removes any link between a page and a member.
    fn known_needs(&mut self, old: &Release, seeds: &Seeds) {
        let mut rng = seeds.indexed("known-needs", 0);
        let mut needs: Vec<(usize, usize)> = (0..old.names.len())
            .flat_map(|p| old.needs[p].iter().map(move |&b| (p, b)))
            .collect();
        needs.shuffle(&mut rng);
        let mut made = 0;
        for (page, truth) in needs {
            let implied = old.implied(page, Some(truth));
            if barred(old, page, truth, &implied).is_some() {
                continue;
            }
            let popularity = old.needed_by[truth].len() - 1;
            let allow = |c: usize| {
                alike(old, c, truth, popularity)
                    && old.near[page].binary_search(&c).is_err()
                    && barred(old, page, c, &implied).is_none()
            };
            let controls = closest(old, truth, allow, popularity, &mut rng);
            if controls.len() >= FEWEST {
                self.add(
                    old,
                    Set::KnownNeed,
                    (page, truth),
                    controls,
                    false,
                    &mut rng,
                );
                made += 1;
            }
            if made == CHECKED {
                break;
            }
        }
    }

    /// Check 2. A member that is the page itself stands for its second half.
    fn halves(&mut self, old: &Release, seeds: &Seeds) {
        let mut rng = seeds.indexed("halves", 0);
        let mut pages: Vec<usize> = (0..old.names.len())
            .filter(|&p| old.tokens[p].len() >= HALVED && old.units[p].len() >= 2)
            .collect();
        pages.shuffle(&mut rng);
        // Controls from the same pages, so that few texts are embedded for this.
        pages.truncate(CHECKED);
        for &page in &pages {
            let mut controls = BTreeSet::new();
            while controls.len() < CONTROLS.min(pages.len() - 1) {
                controls.insert(pages[rng.gen_range(0..pages.len())]);
                controls.remove(&page);
            }
            let controls = controls.into_iter().collect();
            self.add(old, Set::Halves, (page, page), controls, false, &mut rng);
        }
    }
}
