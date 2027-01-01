//! The list: which pairs, from which arms, in which order
//! (`PROTOCOL-MODEL-SCREEN.md` sections 3 and 4).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rand::seq::SliceRandom;
use rand::Rng;
use serde::{Deserialize, Serialize};

use super::shown::{self, Side, LEAST_WORDS};
use super::{Arm, Arms, Error};
use crate::bundle::pool::Pool;
use crate::corpus::{Corpus, PageIx, Snapshot};
use crate::eligible::{page_pair, Eligible, Ground, PagePair};
use crate::matching::{Matching, SAMPLE_SIZE};
use crate::seeds::{Seeds, MATCH, SAMPLE};
use crate::text::Texts;

/// How large a screen is. [`Sizes::default`] is the registered one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sizes {
    /// Pairs from each method.
    pub list: usize,
    /// Random pairs.
    pub random: usize,
    /// Known links.
    pub known: usize,
    /// Most pairs of one page within an arm.
    pub cap: usize,
    /// Pairs that are asked about again.
    pub repeats: usize,
    /// Matched pairs from which the two control arms are taken.
    pub matched: usize,
    /// Linked pairs that the recovery test matched, which are left out.
    pub recovery: usize,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            list: 100,
            random: 100,
            known: 60,
            cap: 5,
            repeats: 60,
            matched: 1_000,
            recovery: SAMPLE_SIZE,
        }
    }
}

impl Sizes {
    /// For quick tests on small vaults.
    #[must_use]
    pub fn small() -> Self {
        Self {
            list: 40,
            random: 40,
            known: 30,
            repeats: 24,
            matched: 300,
            recovery: 500,
            ..Self::default()
        }
    }

    /// For real calls about a handful of made-up pages: 30 pairs or fewer.
    #[must_use]
    pub fn trial() -> Self {
        Self {
            list: 5,
            random: 5,
            known: 5,
            repeats: 6,
            matched: 15,
            recovery: 0,
            ..Self::default()
        }
    }

    fn of(&self, arm: Arm) -> usize {
        match arm {
            Arm::Random => self.random,
            Arm::KnownTrue => self.known,
            _ => self.list,
        }
    }
}

/// One pair as a model sees it, on its first reading.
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

/// What no model may see of a pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// The number of the pair.
    pub number: usize,
    /// The positions of its pages in the corpus, as shown: first `a`, then `b`.
    pub pages: [u32; 2],
    /// Their ids.
    pub ids: [String; 2],
    /// The arms it stands for.
    pub arms: Vec<Arm>,
    /// Whether it is asked about again.
    pub repeated: bool,
    /// Its text similarity, by the unedited pages.
    pub similarity: f64,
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

/// How an arm was filled. Going down its order, a pair is passed over by the first of
/// these rules that forbids it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filled {
    /// The place of its last pair in the order.
    pub last: usize,
    /// Pairs excluded by `PROTOCOL.md` 4.3.
    pub excluded: usize,
    /// Pairs that the recovery test scored or tried.
    pub seen: usize,
    /// Pairs of a page that has [`Sizes::cap`] pairs in this arm.
    pub capped: usize,
    /// Pairs with a page that has fewer than [`LEAST_WORDS`] words left.
    pub short: usize,
    /// Pairs with a page whose text holds markup.
    pub markup: usize,
    /// Pairs in which a page still names the other.
    pub named: usize,
}

/// The list and its key.
#[derive(Debug)]
pub struct Drawn {
    /// The pairs in the order of their numbers.
    pub shown: Vec<Shown>,
    /// The key, in the same order.
    pub key: Vec<Key>,
    /// Figures for the report.
    pub counts: Counts,
}

/// How many pages and pairs there were at each step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    /// Public pages.
    pub pages: usize,
    /// Pairs that the methods rank.
    pub candidate_pairs: usize,
    /// How each arm was filled, in the order of [`Arm::ALL`].
    pub arms: Vec<(Arm, Filled)>,
}

/// What the draw depends on, apart from the snapshot.
pub struct Plan<'a> {
    /// The master seed.
    pub master: u64,
    /// The seeds of the recovery test.
    pub recovery: Seeds,
    /// Page ids of the pairs that the recovery test scored or tried.
    pub seen: &'a [[String; 2]],
    /// The sizes.
    pub sizes: Sizes,
}

/// The pairs with these page ids, and how many have a page that the corpus does not hold.
/// Such a page may have gone since, or have another name.
pub(crate) fn known(
    corpus: &Corpus,
    ids: &[[String; 2]],
) -> Result<(BTreeSet<PagePair>, usize), Error> {
    let pages = corpus.pages.iter().enumerate();
    let at: BTreeMap<&str, PageIx> = pages.map(|(at, page)| (page.id.as_str(), at)).collect();
    let (mut found, mut gone) = (BTreeSet::new(), 0);
    for ids in ids {
        if let [Some(&p), Some(&q)] = [&ids[0], &ids[1]].map(|id| at.get(id.as_str())) {
            if p == q {
                return Err(Error::Input("a pair seen before names one page twice"));
            }
            found.insert(page_pair(p, q));
        } else {
            gone += 1;
        }
    }
    Ok((found, gone))
}

/// Every pair that the recovery test scored, and every pair on the list of those
/// shown to somebody.
fn seen_before(
    ground: &Ground<'_>,
    eligible: &Eligible,
    plan: &Plan<'_>,
) -> Result<BTreeSet<PagePair>, Error> {
    let seeds = plan.recovery;
    let (sample, matcher) = (seeds.generator(SAMPLE), seeds.generator(MATCH));
    let scored = Matching::run(ground, eligible, sample, matcher, plan.sizes.recovery);
    let mut seen: BTreeSet<PagePair> = scored
        .items
        .iter()
        .map(|item| page_pair(item.a, item.b))
        .collect();
    seen.extend(known(ground.corpus(), plan.seen)?.0);
    Ok(seen)
}

/// Fills the arms one after another. A pair that is in two arms has one text.
struct Filling<'a> {
    corpus: &'a Corpus,
    texts: &'a Texts,
    ground: &'a Ground<'a>,
    seen: BTreeSet<PagePair>,
    sizes: Sizes,
    pairs: BTreeMap<PagePair, (Arms, [Side; 2])>,
    filled: Vec<(Arm, Filled)>,
}

impl Filling<'_> {
    /// Take pairs from `order` until the arm is full. Beside each stand the units that
    /// hiding takes from each end.
    fn fill(
        &mut self,
        arm: Arm,
        order: impl Iterator<Item = ([PageIx; 2], [Vec<usize>; 2])>,
    ) -> Result<(), Error> {
        let wanted = self.sizes.of(arm);
        let mut of = Filled::default();
        let mut on: HashMap<PageIx, usize> = HashMap::new();
        let mut taken = 0;
        for ([p, q], removed) in order {
            if taken == wanted {
                break;
            }
            of.last += 1;
            let pair = page_pair(p, q);
            let is_list = !matches!(arm, Arm::Random | Arm::KnownTrue);
            if is_list && self.ground.exclusion(p, q).is_some() {
                of.excluded += 1;
                continue;
            }
            if self.seen.contains(&pair) {
                of.seen += 1;
                continue;
            }
            if [p, q]
                .iter()
                .any(|page| on.get(page) == Some(&self.sizes.cap))
            {
                of.capped += 1;
                continue;
            }
            if let Some((arms, _)) = self.pairs.get_mut(&pair) {
                *arms = arms.with(arm);
            } else {
                let sides = [(p, &removed[0]), (q, &removed[1])]
                    .map(|(page, units)| shown::side(self.corpus, self.texts, page, units));
                if sides.iter().any(|side| side.words() < LEAST_WORDS) {
                    of.short += 1;
                    continue;
                }
                // Section 6 would stop the screen for it. The lists depend on the seed
                // only in ties, so one such page would stop it under every seed.
                if sides.iter().any(shown::has_markup) {
                    of.markup += 1;
                    continue;
                }
                let named = |side, other| shown::names(side, other, self.corpus, self.texts);
                if named(&sides[0], q) || named(&sides[1], p) {
                    of.named += 1;
                    continue;
                }
                let [first, second] = sides;
                let sides = if p < q {
                    [first, second]
                } else {
                    [second, first]
                };
                self.pairs.insert(pair, (Arms::default().with(arm), sides));
            }
            for page in [p, q] {
                *on.entry(page).or_default() += 1;
            }
            taken += 1;
        }
        self.filled.push((arm, of));
        if taken < wanted {
            return Err(Error::TooFew(match arm {
                Arm::Random => "random pairs",
                Arm::KnownTrue => "known links",
                _ => "pairs that a method proposes",
            }));
        }
        Ok(())
    }
}

/// The pairs to ask about again: as many from each arm, none twice.
pub(super) fn repeated(
    arms: &[Arms],
    wanted: usize,
    seeds: &Seeds,
) -> Result<BTreeSet<usize>, Error> {
    let mut rng = seeds.generator("screen/repeats");
    let mut chosen = BTreeSet::new();
    let each = wanted / Arm::ALL.len();
    for (at, arm) in Arm::ALL.into_iter().enumerate() {
        let mut of: Vec<usize> = (0..arms.len())
            .filter(|&i| arms[i].has(arm) && !chosen.contains(&i))
            .collect();
        of.shuffle(&mut rng);
        chosen.extend(of.into_iter().take(each));
        if chosen.len() != each * (at + 1) {
            return Err(Error::TooFew("pairs to ask about again"));
        }
    }
    Ok(chosen)
}

/// Draw the list.
///
/// # Errors
/// [`Error::TooFew`] if an arm cannot be filled, or [`Error::Input`].
pub fn draw(snapshot: &Snapshot, plan: &Plan<'_>) -> Result<Drawn, Error> {
    let corpus = &snapshot.corpus;
    let texts = Texts::new(corpus);
    let ground = Ground::new(snapshot, &texts);
    let eligible = ground.eligible();
    let seen = seen_before(&ground, &eligible, plan)?;
    let (seeds, sizes) = (Seeds::new(plan.master), plan.sizes);

    let usable = Eligible {
        pairs: eligible
            .pairs
            .iter()
            .filter(|pair| !seen.contains(&pair.pages))
            .copied()
            .collect(),
        excluded: Vec::new(),
    };
    let matching = Matching::run(
        &ground,
        &usable,
        seeds.generator("screen/sample"),
        seeds.generator("screen/match"),
        sizes.matched,
    );
    let mut filling = Filling {
        corpus,
        texts: &texts,
        ground: &ground,
        seen,
        sizes,
        pairs: BTreeMap::new(),
        filled: Vec::new(),
    };
    // Hiding takes from an unlinked pair what it takes from the link it is matched to,
    // as in the recovery test.
    for (arm, linked) in [(Arm::Random, false), (Arm::KnownTrue, true)] {
        let items = matching.items.iter().filter(|item| item.linked == linked);
        filling.fill(
            arm,
            items.map(|item| {
                let units = item.removals.each_ref().map(|r| r.units.clone());
                (item.pages(), units)
            }),
        )?;
    }
    let pool = Pool::new(snapshot, &texts, &ground)?;
    for (arm, method) in Arm::LISTS {
        let hidden = |page: PageIx, other: PageIx| {
            let text = texts.page(page);
            text.removed_by(&text.blocks(other))
        };
        let order = pool.ranked(method, plan.master);
        filling.fill(
            arm,
            order.map(|[p, q]| ([p, q], [hidden(p, q), hidden(q, p)])),
        )?;
    }

    let Filling {
        pairs, mut filled, ..
    } = filling;
    filled.sort_by_key(|&(arm, _)| arm);
    let mut order: Vec<_> = pairs.into_iter().collect();
    order.shuffle(&mut seeds.generator("screen/order"));
    let arms: Vec<Arms> = order.iter().map(|(_, (arms, _))| *arms).collect();
    let repeated = repeated(&arms, sizes.repeats, &seeds)?;
    let pages: Vec<[PageIx; 2]> = order.iter().map(|&((p, q), _)| [p, q]).collect();
    let similarity = pool.score(4, &pages)?;
    let mut flip = seeds.generator("screen/flip");
    let (mut shown, mut key) = (Vec::new(), Vec::new());
    for (at, ((p, q), (arms, [first, second]))) in order.into_iter().enumerate() {
        let (pages, a, b) = if flip.gen::<bool>() {
            ([q, p], second, first)
        } else {
            ([p, q], first, second)
        };
        let number = at + 1;
        shown.push(Shown { number, a, b });
        key.push(Key {
            number,
            pages: pages.map(|page| page as u32),
            ids: pages.map(|page| corpus.pages[page].id.clone()),
            arms: Arm::ALL.into_iter().filter(|&arm| arms.has(arm)).collect(),
            repeated: repeated.contains(&at),
            similarity: similarity[at],
        });
    }
    Ok(Drawn {
        shown,
        key,
        counts: Counts {
            pages: corpus.pages.len(),
            candidate_pairs: pool.considered(),
            arms: filled,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_come_evenly_from_the_arms() {
        let set = |arms: &[Arm]| arms.iter().fold(Arms::default(), |a, &arm| a.with(arm));
        let mut arms = Vec::new();
        for arm in Arm::ALL {
            arms.extend((0..5).map(|_| set(&[arm])));
        }
        arms.push(set(&Arm::ALL));
        let seeds = Seeds::rehearsal();
        let chosen = repeated(&arms, 12, &seeds).unwrap();
        assert_eq!(chosen.len(), 12);
        for arm in Arm::ALL {
            assert!(chosen.iter().filter(|&&i| arms[i].has(arm)).count() >= 2);
        }
        assert!(repeated(&arms[..5], 12, &seeds).is_err());
    }
}
