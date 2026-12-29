//! Cases for the kinds of candidate that a rule finds, planted into a drawn vault.
//!
//! Every case has pages of its own that no other case touches, so that each is
//! found or missed by itself. They are existing pages, which keep their drawn
//! links; the planted links come on top.

use std::collections::{BTreeSet, HashSet};

use rand::seq::SliceRandom;

use super::graph::{Page, Plan};
use super::lexicon::capital;
use super::{Cause, Form, LinkTruth, Mention, Plant, PlantKind};
use crate::seeds::ChaCha20Rng;

/// Sentences, and words of each, of a page that shares no word with another.
const SENTENCES: usize = 8;
const SENTENCE_WORDS: usize = 9;

/// The plan as the plants change it.
struct Ground<'p> {
    plan: &'p mut Plan,
    /// For each page, the pages it has a link with.
    linked: Vec<BTreeSet<usize>>,
    used: HashSet<usize>,
}

/// Neither a root nor the same as another page, and with nothing above it by a
/// relation that chains, but a root: no planted chain can close a circle.
fn is_top(plan: &Plan, p: usize) -> bool {
    let page: &Page = &plan.pages[p];
    let chains = ["is-a", "requires", "depends-on"].iter();
    !page.truth.root
        && !page.relations.contains_key("same-as")
        && chains
            .filter_map(|key| page.relations.get(key))
            .flatten()
            .all(|&above| plan.pages[above].truth.root)
}

impl Ground<'_> {
    /// Record `from` – `relation` – `to`.
    fn link(&mut self, from: usize, relation: &'static str, to: usize) {
        let page = &mut self.plan.pages[from];
        page.relations.entry(relation).or_default().push(to);
        if self.linked[from].insert(to) {
            self.linked[to].insert(from);
            self.plan.pages[from].degree += 1;
            self.plan.pages[to].degree += 1;
            self.plan.links.push(LinkTruth {
                a: from.min(to),
                b: from.max(to),
                relation,
                cause: Cause::Plant,
            });
        }
    }

    /// The first three unused pages of `pool` with no link among them.
    fn three(&mut self, pool: &[usize]) -> Result<[usize; 3], String> {
        let mut chosen: Vec<usize> = Vec::with_capacity(3);
        for &p in pool {
            let free = |q: &usize| !self.linked[p].contains(q);
            if !self.used.contains(&p) && chosen.iter().all(free) {
                chosen.push(p);
                if let [a, b, c] = chosen[..] {
                    self.used.extend([a, b, c]);
                    return Ok([a, b, c]);
                }
            }
        }
        Err("the vault has too few pages for its plants".to_owned())
    }

    /// One of the five forms of a conflict; returns the pages of its claim.
    fn conflict(&mut self, form: usize, [a, b, c]: [usize; 3]) -> Vec<usize> {
        match form % 5 {
            0 => {
                self.link(a, "is-a", b);
                self.link(a, "contrasts-with", b);
            }
            1 => {
                self.link(a, "is-a", c);
                self.link(c, "is-a", b);
                self.link(b, "disjoint-with", a);
            }
            2 => {
                self.link(a, "same-as", b);
                self.link(b, "disjoint-with", a);
            }
            3 => {
                self.link(a, "is-a", b);
                self.link(b, "is-a", a);
            }
            _ => {
                self.link(c, "is-a", a);
                self.link(c, "is-a", b);
                self.link(a, "disjoint-with", b);
            }
        }
        vec![a, b]
    }

    /// Two pages for an unexpected link, from `pool`, which has the pages with
    /// the fewest links first.
    fn strangers(&mut self, pool: &[usize]) -> Result<[usize; 2], String> {
        for (at, &p) in pool.iter().enumerate() {
            if self.used.contains(&p) {
                continue;
            }
            let other = pool[at + 1..].iter().copied().find(|q| {
                let pages = &self.plan.pages;
                !self.used.contains(q)
                    && pages[p].truth.domain != pages[*q].truth.domain
                    && !self.linked[p].contains(q)
                    && self.linked[p].is_disjoint(&self.linked[*q])
            });
            if let Some(q) = other {
                self.used.extend([p, q]);
                return Ok([p, q]);
            }
        }
        Err("the vault has too few pages with few links for its plants".to_owned())
    }

    /// Give a page a text of words that no other page has.
    fn own_words_only(&mut self, rng: &mut ChaCha20Rng, p: usize) {
        let mut text = format!("{}.\n\n", self.plan.pages[p].truth.title);
        for _ in 0..SENTENCES {
            let words = self.plan.lexicon.words(rng, SENTENCE_WORDS).join(" ");
            text.push_str(&format!("{}.\n", capital(&words)));
        }
        self.plan.pages[p].planted_text = Some(text);
    }
}

/// Plant `count` cases of each kind.
pub(super) fn plant(
    count: usize,
    rng: &mut ChaCha20Rng,
    plan: &mut Plan,
    mentions: &mut Vec<Mention>,
) -> Result<Vec<Plant>, String> {
    let mut linked = vec![BTreeSet::new(); plan.pages.len()];
    for link in &plan.links {
        linked[link.a].insert(link.b);
        linked[link.b].insert(link.a);
    }
    let mut pool: Vec<usize> = (0..plan.pages.len()).filter(|&p| is_top(plan, p)).collect();
    pool.shuffle(rng);
    // Links of another page to an unexpected pair's pages are fine, but these
    // pages lose their own text, so they must name nobody.
    let naming: HashSet<usize> = mentions.iter().map(|m| m.from).collect();
    let mut quiet: Vec<usize> = pool
        .iter()
        .copied()
        .filter(|p| !naming.contains(p) && !linked[*p].is_empty())
        .collect();
    quiet.sort_by_key(|&p| linked[p].len());

    let mut ground = Ground {
        plan,
        linked,
        used: HashSet::new(),
    };
    let mut plants = Vec::with_capacity(3 * count);
    // First, as only few pages are fit for it.
    for _ in 0..count {
        let [p, q] = ground.strangers(&quiet)?;
        ground.link(p, "bridges-to", q);
        ground.own_words_only(rng, p);
        ground.own_words_only(rng, q);
        plants.push(Plant {
            kind: PlantKind::Unexpected,
            pages: vec![p, q],
        });
    }
    for form in 0..count {
        let pages = ground.three(&pool)?;
        plants.push(Plant {
            kind: PlantKind::Conflict,
            pages: ground.conflict(form, pages),
        });
    }
    for at in 0..count {
        let [a, b, c] = ground.three(&pool)?;
        ground.link(a, "requires", c);
        let (from, to) = if at % 2 == 0 {
            ground.link(a, "requires", b);
            (b, c)
        } else {
            ground.link(b, "requires", c);
            (a, b)
        };
        mentions.push(Mention {
            from,
            to,
            form: Form::Title,
            follow_on: false,
        });
        plants.push(Plant {
            kind: PlantKind::Step,
            pages: vec![a, b, c],
        });
    }
    ground.plan.links.sort_unstable_by_key(|l| (l.a, l.b));
    mentions.sort_unstable_by_key(|m| (m.from, m.to));
    Ok(plants)
}
