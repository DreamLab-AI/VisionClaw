//! The fused ranking (`PROTOCOL-FUSION.md` section 3), on plain scores.
//!
//! Each method ranks all `n` pairs of the pool by rising score, from 0 to `n − 1`; pairs
//! with equal scores share the mean of their ranks. The fused value of a pair is the
//! mean of its two ranks, each divided by `n − 1`. This is the rule of the exploratory
//! analysis, to the letter.
//!
//! Every value is a whole number divided by `4(n − 1)`, so only the whole number is
//! kept: twice the one mean rank plus twice the other. Two pairs are equal exactly when
//! their fused values are.

use rand::seq::SliceRandom;
use rayon::prelude::*;

use crate::seeds::ChaCha20Rng;
use crate::stats::Score;

/// Twice the mean rank of each score among all of them, by rising score from 0.
#[must_use]
pub fn twice_ranks(scores: &[Score]) -> Vec<u64> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_unstable_by_key(|&i| scores[i]);
    let mut ranks = vec![0; scores.len()];
    let mut first = 0;
    for tied in order.chunk_by(|&i, &j| scores[i] == scores[j]) {
        // First and last rank of the block add up to twice their mean.
        let twice = (2 * first + tied.len() - 1) as u64;
        for &i in tied {
            ranks[i] = twice;
        }
        first += tied.len();
    }
    ranks
}

/// The fused value of each pair, times `4(n − 1)`.
///
/// # Panics
/// If the two methods did not score the same pairs.
#[must_use]
pub fn fused(one: &[Score], two: &[Score]) -> Vec<u64> {
    assert_eq!(one.len(), two.len(), "both methods score every pair");
    let sum = |(a, b)| a + b;
    let ranks = twice_ranks(one).into_iter().zip(twice_ranks(two));
    ranks.map(sum).collect()
}

/// What a pair brings from one method: twice its mean rank, and whether its score is 0.
type Part = (u64, bool);

/// What every pair brings from one method.
#[must_use]
pub fn part(scores: &[Score]) -> Vec<Part> {
    let zero = scores.iter().map(|score| score.value() == 0.0);
    twice_ranks(scores).into_iter().zip(zero).collect()
}

/// Join two parts to the keys by which the fused list is ordered.
///
/// # Panics
/// If the two methods did not score the same pairs.
#[must_use]
pub fn join(one: &[Part], two: &[Part]) -> Vec<Option<u64>> {
    assert_eq!(one.len(), two.len(), "both methods score every pair");
    let key = |(a, b): (&Part, &Part)| (!(a.1 && b.1)).then_some(a.0 + b.0);
    one.iter().zip(two).map(key).collect()
}

/// The keys by which the fused list is ordered: [`fused`], and nothing for a pair to
/// which both methods give 0. A list of one method leaves out what that method gives 0.
///
/// # Panics
/// As [`fused`].
#[must_use]
pub fn keys(one: &[Score], two: &[Score]) -> Vec<Option<u64>> {
    join(&part(one), &part(two))
}

/// The cells of the control: the places of pairs with equal `one` (SN) and the same band
/// `floor(log2(links + 1))` of the number of links (NL), by rising `one` and band, each
/// in the order of the pairs.
///
/// # Panics
/// If the two methods did not score the same pairs.
#[must_use]
pub fn cells(one: &[Score], links: &[Score]) -> Vec<Vec<usize>> {
    assert_eq!(one.len(), links.len(), "both methods score every pair");
    // A product of two degrees, so a whole number.
    let band = |i: usize| (links[i].value() as u64 + 1).ilog2();
    let mut order: Vec<usize> = (0..one.len()).collect();
    order.par_sort_unstable_by_key(|&i| (one[i], band(i), i));
    order
        .chunk_by(|&i, &j| one[i] == one[j] && band(i) == band(j))
        .map(<[usize]>::to_vec)
        .collect()
}

/// What the pairs of each cell bring, exchanged at random among them.
#[must_use]
pub fn exchanged(cells: &[Vec<usize>], part: &[Part], rng: &mut ChaCha20Rng) -> Vec<Part> {
    let mut out = part.to_vec();
    for cell in cells {
        let mut from = cell.clone();
        from.shuffle(rng);
        for (&to, from) in cell.iter().zip(from) {
            out[to] = part[from];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use rand::Rng;

    use super::*;
    use crate::seeds::Seeds;

    fn scores(raw: &[f64]) -> Vec<Score> {
        raw.iter().map(|&x| Score::round(x).unwrap()).collect()
    }

    /// Few values, so that ties are common.
    fn drawn(k: u64) -> [Vec<f64>; 2] {
        let mut rng = Seeds::rehearsal().indexed("fusion/rank", k);
        let n = rng.gen_range(2..60);
        [0, 1].map(|_| (0..n).map(|_| f64::from(rng.gen_range(0..8_u8))).collect())
    }

    /// The exploratory rule as it was written: mean ranks from 0, divided by `n − 1`,
    /// and the mean of the two.
    fn by_the_book(one: &[f64], two: &[f64]) -> Vec<f64> {
        let share = |of: &[f64], i: usize| {
            let below = of.iter().filter(|&&x| x < of[i]).count() as f64;
            let equal = of.iter().filter(|&&x| x == of[i]).count() as f64;
            (below + (equal - 1.0) / 2.0) / (of.len() - 1) as f64
        };
        let mean = |i| f64::midpoint(share(one, i), share(two, i));
        (0..one.len()).map(mean).collect()
    }

    #[test]
    fn worked_by_hand() {
        // Ranks 0, 1.5, 1.5, 3 and 3, 0.5, 0.5, 2.
        let (one, two) = (scores(&[0.0, 2.0, 2.0, 9.0]), scores(&[4.0, 0.0, 0.0, 1.0]));
        assert_eq!(twice_ranks(&one), [0, 3, 3, 6]);
        assert_eq!(twice_ranks(&two), [6, 1, 1, 4]);
        assert_eq!(fused(&one, &two), [6, 4, 4, 10]);
        assert!(fused(&[], &[]).is_empty());
    }

    #[test]
    fn it_is_the_exploratory_rule() {
        for k in 0..200 {
            let [one, two] = drawn(k);
            let n = one.len() as f64;
            let whole = fused(&scores(&one), &scores(&two));
            for (whole, value) in whole.iter().zip(by_the_book(&one, &two)) {
                let found = *whole as f64 / (4.0 * (n - 1.0));
                assert!((found - value).abs() < 1e-12, "{found} {value}");
            }
        }
    }

    #[test]
    fn neither_part_comes_first() {
        for k in 0..200 {
            let [one, two] = drawn(k).map(|x| scores(&x));
            assert_eq!(keys(&one, &two), keys(&two, &one));
        }
    }

    /// Only the order of the scores counts. 0 stays 0, as it means that nothing was found.
    #[test]
    fn a_rising_change_of_scale_changes_nothing() {
        for k in 0..200 {
            let [one, two] = drawn(k);
            let rescaled: Vec<f64> = one.iter().map(|x| x.powi(3) * 7.0 + x).collect();
            let rooted: Vec<f64> = two.iter().map(|x| x.sqrt() / 100.0).collect();
            assert_eq!(
                keys(&scores(&one), &scores(&two)),
                keys(&scores(&rescaled), &scores(&rooted))
            );
        }
    }

    /// The place of a pair in the input gives it nothing.
    #[test]
    fn the_order_of_the_pairs_changes_nothing() {
        for k in 0..200 {
            let [mut one, mut two] = drawn(k).map(|x| scores(&x));
            let mut forwards = fused(&one, &two);
            one.reverse();
            two.reverse();
            forwards.reverse();
            assert_eq!(fused(&one, &two), forwards);
        }
    }

    #[test]
    fn a_pair_that_neither_finds_has_no_place() {
        let (one, two) = (scores(&[0.0, 0.0, 1.0]), scores(&[0.0, 1.0, 0.0]));
        assert_eq!(keys(&one, &two), [None, Some(5), Some(5)]);
    }

    /// A method that ties every pair adds the same to each, so the other decides.
    #[test]
    fn a_part_that_says_nothing_leaves_the_other_order() {
        for k in 0..200 {
            let [one, _] = drawn(k).map(|x| scores(&x));
            let flat = scores(&vec![1.0; one.len()]);
            let both = fused(&one, &flat);
            for (i, j) in (0..one.len()).flat_map(|i| (0..i).map(move |j| (i, j))) {
                assert_eq!(both[i].cmp(&both[j]), one[i].cmp(&one[j]));
            }
        }
    }

    #[test]
    fn an_exchange_stays_among_pairs_of_equal_links_and_moves_there() {
        // SN and NL; the bands of NL + 1 are 1, 2 to 3, 4 to 7, and so on.
        let one = scores(&[0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0]);
        let links = scores(&[0.0, 1.0, 2.0, 3.0, 6.0, 7.0, 4.0]);
        let cells = cells(&one, &links);
        assert_eq!(cells, [vec![0], vec![1, 2], vec![3, 4, 6], vec![5]]);
        let two = part(&scores(&[7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0]));
        let mut moved = 0;
        for k in 0..50 {
            let rng = &mut Seeds::rehearsal().indexed("fusion/exchange", k);
            let new = exchanged(&cells, &two, rng);
            for cell in &cells {
                let sorted = |of: &[Part]| {
                    let mut all: Vec<Part> = cell.iter().map(|&i| of[i]).collect();
                    all.sort_unstable();
                    all
                };
                assert_eq!(sorted(&new), sorted(&two));
            }
            moved += usize::from(new != two);
        }
        assert!(moved > 30, "{moved}");
    }
}
