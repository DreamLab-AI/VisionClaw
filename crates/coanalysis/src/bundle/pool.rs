//! The first pairs of every simple method, for the blind review
//! (`PROTOCOL-BLIND-REVIEW.md` section 4): the candidate set, scores and order
//! that a bundle of missing links has.

use visionclaw_candidate::Kind;

use super::{order, MakeError, Work};
use crate::corpus::{PageIx, Snapshot};
use crate::eligible::Ground;
use crate::text::Texts;

/// What [`first`] found.
pub(crate) struct Pool {
    /// Size of the candidate set, before `keep`.
    pub(crate) considered: usize,
    /// For each method of [`crate::methods::NAMES`], its first pairs, best first.
    pub(crate) lists: [Vec<[PageIx; 2]>; 5],
}

/// The first `limit` pairs of each method that `keep` lets through. `seed` breaks
/// ties.
pub(crate) fn first(
    snapshot: &Snapshot,
    texts: &Texts,
    ground: &Ground<'_>,
    seed: u64,
    limit: usize,
    keep: impl Fn(PageIx, PageIx) -> bool,
) -> Result<Pool, MakeError> {
    let work = Work::new(snapshot, texts, ground);
    let pairs = work.pairs(Kind::MissingLink);
    let scores = work.scores(&pairs)?;
    let ties = work.ties(seed, &pairs);
    let lists = [0, 1, 2, 3, 4].map(|method| {
        order(&scores, &ties, method)
            .into_iter()
            .map(|(_, _, at)| pairs[at])
            .filter(|&[p, q]| keep(p, q))
            .take(limit)
            .collect()
    });
    Ok(Pool {
        considered: pairs.len(),
        lists,
    })
}
