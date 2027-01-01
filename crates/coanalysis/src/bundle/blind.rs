//! The candidate pool of the fusion test (`PROTOCOL-FUSION.md` sections 3 and 4): what
//! the simple methods would propose if some recorded links were not there.
//!
//! A round hides many links at once, but at most one of any page. So each hidden link
//! is seen as the recovery test sees it, hidden alone: the link is out of `Γ`, and the
//! removal blocks for the other page are out of both bodies. Every other pair is treated
//! alike: whatever names the other page of the pair is taken out before the two texts
//! are read. A pair cannot stand higher, or lower, for being hidden.
//!
//! The pool of a round holds the unlinked and the hidden pairs that share a neighbour in
//! what is left of `Γ`, or a title or alias word held by at most [`TOKEN_BLOCK`] pages.
//! The third way into the pool of a bundle, one body naming the other, is left out: the
//! names are what hiding removes.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

#[cfg(doc)]
use super::TOKEN_BLOCK;
use super::{order_by, MakeError, PairView, Scores, Work};
use crate::corpus::{PageIx, Snapshot};
use crate::eligible::{Ground, PagePair};
use crate::text::Texts;

/// The corpus with every pair that any round may hold, scored with no link hidden.
pub(crate) struct Blind<'s> {
    work: Work<'s>,
    pairs: Vec<[PageIx; 2]>,
    scores: Vec<Scores>,
}

/// The pool of one round.
pub(crate) struct Round {
    /// Its pairs, lower page first, sorted.
    pub(crate) pairs: Vec<[PageIx; 2]>,
    /// The scores of each by [`crate::methods::NAMES`].
    pub(crate) scores: Vec<Scores>,
    ties: Vec<u64>,
}

/// What a round takes from the corpus.
#[derive(Default)]
struct Edits {
    /// The page whose link to each page is hidden.
    partner: HashMap<PageIx, PageIx>,
    /// The neighbours left to each of those pages.
    neighbours: HashMap<PageIx, Vec<u32>>,
    /// Their words without the removal blocks for the partner.
    text: HashMap<PageIx, Vec<String>>,
}

impl<'s> Blind<'s> {
    /// Score every pair that may come up when some of `hidden` are hidden.
    pub(crate) fn new(
        snapshot: &'s Snapshot,
        texts: &'s Texts,
        ground: &'s Ground<'s>,
        hidden: &HashSet<PagePair>,
    ) -> Result<Self, MakeError> {
        let work = Work::new(snapshot, texts, ground);
        let pairs = work.pairs_over(&work.counts.neighbours, false, false, hidden);
        let none = Edits::default();
        let scores = pairs
            .par_iter()
            .map(|&pair| edited(&work, &none, pair).scores())
            .collect::<Result<_, _>>()?;
        Ok(Self {
            work,
            pairs,
            scores,
        })
    }

    /// The pool with the links `hidden` out of the corpus. `seed` breaks ties.
    ///
    /// # Panics
    /// If a page is in two of them.
    pub(crate) fn round(&self, hidden: &[PagePair], seed: u64) -> Result<Round, MakeError> {
        let work = &self.work;
        let mut partner = HashMap::new();
        for &(p, q) in hidden {
            for (page, other) in [(p, q), (q, p)] {
                let before = partner.insert(page, other);
                assert!(before.is_none(), "one hidden link of a page in a round");
            }
        }
        let mut neighbours = work.counts.neighbours.clone();
        for (&page, &other) in &partner {
            neighbours[page].retain(|&q| q as PageIx != other);
        }
        let edits = Edits {
            neighbours: partner
                .keys()
                .map(|&page| (page, neighbours[page].clone()))
                .collect(),
            text: partner
                .par_iter()
                .map(|(&page, &other)| (page, left(work.texts, page, &[other])))
                .collect(),
            partner,
        };
        let hidden = hidden.iter().copied().collect();
        let pairs = work.pairs_over(&neighbours, false, false, &hidden);
        let scores = pairs
            .par_iter()
            .map(|pair| {
                let touched = pair.iter().any(|page| edits.partner.contains_key(page));
                match self.pairs.binary_search(pair) {
                    // Nothing of either page has changed.
                    Ok(at) if !touched => Ok(self.scores[at]),
                    _ => edited(work, &edits, *pair).scores(),
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Round {
            ties: work.ties(seed, &pairs),
            pairs,
            scores,
        })
    }
}

/// The words of `page` without the removal blocks for `others`.
fn left(texts: &Texts, page: PageIx, others: &[PageIx]) -> Vec<String> {
    let text = texts.page(page);
    let blocks: Vec<usize> = others.iter().flat_map(|&q| text.blocks(q)).collect();
    let removed = text.removed_by(&blocks);
    let mut words: Vec<String> = (0..text.units().len())
        .filter(|unit| removed.binary_search(unit).is_err())
        .flat_map(|unit| text.words(unit).iter().cloned())
        .collect();
    words.sort_unstable();
    words
}

/// One pair with what the round hides, and with what names the one page out of the
/// other's body.
fn edited<'a>(work: &'a Work<'_>, edits: &'a Edits, pair: [PageIx; 2]) -> PairView<'a> {
    let [p, q] = pair;
    let counts = &work.counts;
    PairView {
        counts,
        pair,
        neighbours: pair.map(|page| {
            let own = edits.neighbours.get(&page);
            own.unwrap_or(&counts.neighbours[page]).as_slice()
        }),
        text: [(p, q), (q, p)].map(|(page, other)| {
            let partner = edits.partner.get(&page).copied();
            let named = partner != Some(other) && !work.texts.page(page).naming(other).is_empty();
            if named {
                let others: Vec<PageIx> = partner.into_iter().chain([other]).collect();
                Cow::Owned(left(work.texts, page, &others))
            } else {
                let own = edits.text.get(&page);
                Cow::Borrowed(own.unwrap_or(&counts.text[page]).as_slice())
            }
        }),
        names: [false; 2],
    }
}

impl Round {
    /// The pairs that have a key, highest first. The seeded tie alone orders pairs with
    /// equal keys.
    pub(crate) fn ranked<'a, S: Ord + Send + 'a>(
        &'a self,
        keys: impl Iterator<Item = Option<S>>,
    ) -> impl Iterator<Item = [PageIx; 2]> + 'a {
        order_by(keys, &self.ties)
            .into_iter()
            .map(|(_, _, at)| self.pairs[at])
    }
}
