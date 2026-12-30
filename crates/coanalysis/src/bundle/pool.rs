//! The simple methods' own order of missing links, for the model screen
//! (`PROTOCOL-MODEL-SCREEN.md` section 3): the candidate set, scores and order that a
//! bundle of missing links has.

use visionclaw_candidate::Kind;

use super::{order, MakeError, Work};
use crate::corpus::{PageIx, Snapshot};
use crate::eligible::Ground;
use crate::text::Texts;

/// The candidate set with its scores.
pub(crate) struct Pool<'s> {
    work: Work<'s>,
    pairs: Vec<[PageIx; 2]>,
    scores: Vec<super::Scores>,
}

impl<'s> Pool<'s> {
    /// Score every candidate pair by every simple method.
    pub(crate) fn new(
        snapshot: &'s Snapshot,
        texts: &'s Texts,
        ground: &'s Ground<'s>,
    ) -> Result<Self, MakeError> {
        let work = Work::new(snapshot, texts, ground);
        let pairs = work.pairs(Kind::MissingLink);
        let scores = work.scores(&pairs)?;
        Ok(Self {
            work,
            pairs,
            scores,
        })
    }

    /// Size of the candidate set.
    pub(crate) fn considered(&self) -> usize {
        self.pairs.len()
    }

    /// Every pair that a method of [`crate::methods::NAMES`] scores above 0, best
    /// first. `seed` alone breaks ties.
    pub(crate) fn ranked(
        &self,
        method: usize,
        seed: u64,
    ) -> impl Iterator<Item = [PageIx; 2]> + '_ {
        let ties = self.work.ties(seed, &self.pairs);
        order(&self.scores, &ties, method)
            .into_iter()
            .map(|(_, _, at)| self.pairs[at])
    }

    /// The scores of any pairs by one method.
    pub(crate) fn score(
        &self,
        method: usize,
        pairs: &[[PageIx; 2]],
    ) -> Result<Vec<f64>, MakeError> {
        let scores = self.work.scores(pairs)?;
        Ok(scores.iter().map(|s| s[method].value()).collect())
    }
}
