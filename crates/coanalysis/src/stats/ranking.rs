//! Weighted AUC and top-K share of one method's scores.

use std::cmp::Reverse;

use serde::Serialize;

use super::{Error, Score};

/// What an item is (section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A hidden recorded link.
    Linked,
    /// An unlinked pair built to match one.
    Unlinked,
}

/// Exact counts behind an AUC.
///
/// Counts of several blocks may be added, which gives the average of their
/// AUCs weighted by (weighted linked × weighted unlinked), as section 7.2 asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AucParts {
    /// Twice the weight of comparisons won by the linked item, a tie counting
    /// one: `2·Σ_i Σ_j ω_i ω_j [1(s_i > s_j) + ½·1(s_i = s_j)]`.
    pub twice_won: u128,
    /// Weight of all comparisons, `Σ_i ω_i · Σ_j ω_j`.
    pub compared: u128,
}

impl AucParts {
    /// The AUC, or `None` if nothing was compared.
    #[must_use]
    pub fn auc(self) -> Option<f64> {
        (self.compared > 0).then(|| self.twice_won as f64 / (2 * self.compared) as f64)
    }
}

impl std::ops::Add for AucParts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            twice_won: self.twice_won + other.twice_won,
            compared: self.compared + other.compared,
        }
    }
}

/// Items in falling order of score, with equal scores in one block.
///
/// Sorting takes `O(n log n)`; each AUC or share for a new set of weights then
/// takes `O(n)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranking {
    order: Vec<u32>,
    block_ends: Vec<u32>,
}

/// Weights of one block of tied items.
#[derive(Debug, Clone, Copy, Default)]
struct Block {
    linked: u64,
    unlinked: u64,
}

impl Ranking {
    /// Rank items by score, highest first.
    ///
    /// # Errors
    /// [`Error::TooLarge`] if the items cannot be numbered in 32 bits.
    pub fn try_new(scores: &[Score]) -> Result<Self, Error> {
        let count = u32::try_from(scores.len()).map_err(|_| Error::TooLarge(scores.len()))?;
        let score = |i: u32| scores[i as usize];
        let mut order: Vec<u32> = (0..count).collect();
        order.sort_by_key(|&i| Reverse(score(i)));
        let mut end = 0;
        let block_ends = order
            .chunk_by(|&i, &j| score(i) == score(j))
            .map(|block| {
                end += block.len() as u32;
                end
            })
            .collect();
        Ok(Self { order, block_ends })
    }

    /// Number of items ranked.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether there are no items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    fn check(&self, kinds: &[Kind], weights: &[u64]) {
        assert_eq!(kinds.len(), self.len(), "one kind per ranked item");
        assert_eq!(weights.len(), self.len(), "one weight per ranked item");
    }

    fn blocks<'a>(
        &'a self,
        kinds: &'a [Kind],
        weights: &'a [u64],
    ) -> impl Iterator<Item = Block> + 'a {
        let mut start = 0;
        self.block_ends.iter().map(move |&end| {
            let mut block = Block::default();
            for &i in &self.order[start..end as usize] {
                let i = i as usize;
                match kinds[i] {
                    Kind::Linked => block.linked += weights[i],
                    Kind::Unlinked => block.unlinked += weights[i],
                }
            }
            start = end as usize;
            block
        })
    }

    /// Counts behind the weighted AUC: the chance that a linked item scores
    /// above an unlinked one, ties counting one half (sections 2 and 9).
    ///
    /// # Panics
    /// If `kinds` or `weights` does not hold one entry per ranked item.
    #[must_use]
    pub fn auc(&self, kinds: &[Kind], weights: &[u64]) -> AucParts {
        self.check(kinds, weights);
        let (mut linked, mut unlinked, mut twice_won) = (0u128, 0u128, 0u128);
        for block in self.blocks(kinds, weights) {
            let (l, u) = (u128::from(block.linked), u128::from(block.unlinked));
            twice_won += u * (2 * linked + l);
            linked += l;
            unlinked += u;
        }
        AucParts {
            twice_won,
            compared: linked * unlinked,
        }
    }

    /// Weighted share of linked items in the top `k` (section 10).
    ///
    /// The list is cut where the running weight reaches `k·Σω/n`, `n` being the
    /// number of items. The item on the boundary counts in part, and a tied
    /// block there by its share of linked weight. `None` if all weights are 0.
    ///
    /// # Errors
    /// [`Error::InvalidTopK`] unless `1 ≤ k ≤ n`.
    ///
    /// # Panics
    /// If `kinds` or `weights` does not hold one entry per ranked item.
    pub fn top_share(
        &self,
        kinds: &[Kind],
        weights: &[u64],
        k: usize,
    ) -> Result<Option<f64>, Error> {
        self.check(kinds, weights);
        let items = self.len();
        if k == 0 || k > items {
            return Err(Error::InvalidTopK { k, items });
        }
        let total: u128 = weights.iter().map(|&w| u128::from(w)).sum();
        if total == 0 {
            return Ok(None);
        }
        // Everything is multiplied by n, which keeps the cut a whole number.
        let n = items as u128;
        let cut = k as u128 * total;
        let (mut above, mut linked) = (0u128, 0u128);
        for block in self.blocks(kinds, weights) {
            let l = u128::from(block.linked);
            let weight = l + u128::from(block.unlinked);
            if n * (above + weight) >= cut {
                // Here weight > 0, since n·above < cut.
                let inside = (cut - n * above) as f64 * (l as f64 / weight as f64);
                return Ok(Some(((n * linked) as f64 + inside) / cut as f64));
            }
            above += weight;
            linked += l;
        }
        unreachable!("k ≤ n puts the cut within the total weight")
    }
}

#[cfg(test)]
mod tests {
    use rand::Rng;

    use super::*;
    use crate::seeds::Seeds;

    const L: Kind = Kind::Linked;
    const U: Kind = Kind::Unlinked;

    fn ranking(scores: &[f64]) -> Ranking {
        let scores: Vec<Score> = scores.iter().map(|&s| Score::round(s).unwrap()).collect();
        Ranking::try_new(&scores).unwrap()
    }

    fn near(found: f64, expected: f64) {
        assert!(
            (found - expected).abs() < 1e-12,
            "{found} is not {expected}"
        );
    }

    /// The definition of section 9, pair by pair.
    fn direct(scores: &[f64], kinds: &[Kind], weights: &[u64]) -> Option<f64> {
        let (mut won, mut all) = (0.0, 0.0);
        for i in (0..scores.len()).filter(|&i| kinds[i] == L) {
            for j in (0..scores.len()).filter(|&j| kinds[j] == U) {
                let weight = weights[i] as f64 * weights[j] as f64;
                all += weight;
                if scores[i] > scores[j] {
                    won += weight;
                } else if scores[i] == scores[j] {
                    won += weight / 2.0;
                }
            }
        }
        (all > 0.0).then(|| won / all)
    }

    #[test]
    fn auc_by_hand() {
        // Linked 3, 2, 2; unlinked 2, 1. Wins: 3 beats both, each 2 ties one
        // and beats one: (2 + 1.5 + 1.5) / 6.
        let r = ranking(&[3.0, 2.0, 2.0, 2.0, 1.0]);
        let kinds = [L, L, L, U, U];
        near(r.auc(&kinds, &[1; 5]).auc().unwrap(), 5.0 / 6.0);
        // Weights 1, 2, 0 against 3, 1:
        // 1·3 + 1·1 + 2·3·½ + 2·1 = 9 of 3·4 = 12.
        near(r.auc(&kinds, &[1, 2, 0, 3, 1]).auc().unwrap(), 0.75);
        assert_eq!(r.auc(&kinds, &[0, 0, 0, 1, 1]).auc(), None);
        near(ranking(&[7.0; 5]).auc(&kinds, &[1; 5]).auc().unwrap(), 0.5);
    }

    #[test]
    fn auc_parts_add_to_the_weighted_average_of_blocks() {
        let a = ranking(&[2.0, 1.0]).auc(&[L, U], &[1, 1]); // AUC 1, weight 1
        let b = ranking(&[1.0, 2.0]).auc(&[L, U], &[1, 3]); // AUC 0, weight 3
        near((a + b).auc().unwrap(), 0.25);
    }

    #[test]
    fn auc_equals_the_direct_sum() {
        let mut rng = Seeds::default().generator("test/auc");
        for case in 0..300 {
            let n = rng.gen_range(2..60);
            let levels = rng.gen_range(1..20);
            let scores: Vec<f64> = (0..n)
                .map(|_| f64::from(rng.gen_range(0..levels)))
                .collect();
            let kinds: Vec<Kind> = (0..n)
                .map(|_| if rng.gen_range(0..2) == 0 { L } else { U })
                .collect();
            let weights: Vec<u64> = (0..n).map(|_| rng.gen_range(0..5)).collect();
            let fast = ranking(&scores).auc(&kinds, &weights).auc();
            match (fast, direct(&scores, &kinds, &weights)) {
                (Some(x), Some(y)) => near(x, y),
                (x, y) => assert_eq!(x, y, "case {case}"),
            }
        }
    }

    #[test]
    fn top_share_by_hand() {
        let kinds = [L, U, L, U];
        let r = ranking(&[4.0, 3.0, 2.0, 1.0]);
        let share = |r: &Ranking, w: [u64; 4], k| r.top_share(&kinds, &w, k).unwrap().unwrap();
        near(share(&r, [1; 4], 1), 1.0);
        near(share(&r, [1; 4], 2), 0.5);
        near(share(&r, [1; 4], 3), 2.0 / 3.0);
        near(share(&r, [1; 4], 4), 0.5);
        // Σω = 10, cut 2·10/4 = 5: linked 3, then 2 of the unlinked 4.
        near(share(&r, [3, 4, 2, 1], 2), 0.6);
        // Cut 1·10/4 = 2.5, inside the first item.
        near(share(&r, [3, 4, 2, 1], 1), 1.0);
        // The first item has no weight: Σω = 7, cut 3.5, all unlinked.
        near(share(&r, [0, 4, 2, 1], 2), 0.0);

        // Tied block at the cut: 4 | 3 3 | 1 with k = 2. One place is left for
        // a block that is half linked: (1 + ½) / 2.
        let tied = ranking(&[4.0, 3.0, 3.0, 1.0]);
        near(share(&tied, [1; 4], 2), 0.75);
        // Weights 1, 1, 3, 1: Σω = 6, cut 3. Above 1; 2 left of a block of 4
        // that is ¾ linked: (1 + 1.5) / 3.
        near(share(&tied, [1, 1, 3, 1], 2), 2.5 / 3.0);

        assert_eq!(r.top_share(&kinds, &[0; 4], 2), Ok(None));
        assert!(r.top_share(&kinds, &[1; 4], 0).is_err());
        assert!(r.top_share(&kinds, &[1; 4], 5).is_err());
    }
}
