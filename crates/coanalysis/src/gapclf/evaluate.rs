//! Folds, cross-fitted predictions, the AUC, its interval and the pass rule
//! (sections 7.2, 9 and 12).

use rand::Rng;
use rayon::prelude::*;

use super::features::{features, Features};
use super::{Error, Example, Model};
use crate::seeds::{Seeds, BOOTSTRAP};
use crate::stats::{page_counts, pair_weight, AucParts, Interval, Kind, Level, Ranking, Score};

/// Seed purpose of the split of pages into groups (sections 7.2 and 12).
pub const FOLDS: &str = "folds";
/// Number of page groups (section 7.2).
pub const GROUPS: usize = 5;
/// The check passes if the upper end is below this (section 7.2).
pub const LIMIT: f64 = 0.55;

/// The group, 0 to 4, of each of `pages` pages.
///
/// The pages `0..pages` are shuffled by Fisher-Yates under the purpose
/// [`FOLDS`], drawing `j = gen_range(0..=i)` on 32-bit values for `i` from the
/// last index down to 1. The page at shuffled position `k` is in group
/// `k mod 5`, so group sizes differ by at most one.
#[must_use]
pub fn page_groups(pages: u32, seeds: &Seeds) -> Vec<u8> {
    let mut rng = seeds.generator(FOLDS);
    let mut order: Vec<u32> = (0..pages).collect();
    for i in (1..order.len()).rev() {
        let j = rng.gen_range(0..=i as u32) as usize;
        order.swap(i, j);
    }
    let mut groups = vec![0; order.len()];
    for (position, &page) in order.iter().enumerate() {
        groups[page as usize] = (position % GROUPS) as u8;
    }
    groups
}

/// The 15 unordered group pairs `[g, h]`, `g ≤ h`, in rising order.
#[must_use]
pub fn group_pairs() -> Vec<[u8; 2]> {
    (0..GROUPS as u8)
        .flat_map(|g| (g..GROUPS as u8).map(move |h| [g, h]))
        .collect()
}

/// One group pair's items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fold {
    /// `{g, h}`.
    pub groups: [u8; 2],
    /// Items whose two pages lie in exactly the groups `{g, h}`.
    pub test: Vec<usize>,
    /// Items with no page in `g` or `h`.
    pub train: Vec<usize>,
}

/// The 15 folds, in the order of [`group_pairs`]. Every item is tested in
/// exactly one. For `g ≠ h`, an item with both pages in `g` belongs to
/// `{g, g}`, not to `{g, h}`.
///
/// # Panics
/// If an item names a page without a group.
#[must_use]
pub fn folds(items: &[[u32; 2]], groups: &[u8]) -> Vec<Fold> {
    let of: Vec<[u8; 2]> = items
        .iter()
        .map(|&[p, q]| {
            let (g, h) = (groups[p as usize], groups[q as usize]);
            [g.min(h), g.max(h)]
        })
        .collect();
    group_pairs()
        .into_iter()
        .map(|pair| Fold {
            groups: pair,
            test: (0..of.len()).filter(|&i| of[i] == pair).collect(),
            train: (0..of.len())
                .filter(|&i| !pair.contains(&of[i][0]) && !pair.contains(&of[i][1]))
                .collect(),
        })
        .collect()
}

/// The ranked test predictions of one group pair.
#[derive(Debug, Clone)]
struct Tested {
    items: Vec<usize>,
    kinds: Vec<Kind>,
    ranking: Ranking,
}

/// A fitted fold: its ranking, predictions and Newton steps; `None` for a fold
/// of weight 0.
type Fitted = Option<(Tested, Vec<Score>, usize)>;

/// Out-of-fold predictions for every item, fixed once made.
#[derive(Debug, Clone)]
pub struct CrossFit {
    pages: u32,
    pairs: Vec<[u32; 2]>,
    tested: Vec<Tested>,
    /// The prediction of each item; `None` if its group pair lacks a linked or
    /// an unlinked item, which gives it weight 0.
    pub predictions: Vec<Option<Score>>,
    /// The index in [`group_pairs`] of the fold that tests each item.
    pub fold: Vec<u8>,
    /// Newton steps of each fold's fit; `None` for a fold of weight 0, which is
    /// not fitted.
    pub steps: Vec<Option<usize>>,
}

/// Build features, split the pages and predict every item from a model trained
/// without either of its group's pages. Folds are fitted in parallel.
///
/// `pages` is `N`, the number of pages of the corpus.
///
/// # Errors
/// [`Error::InvalidPair`], [`Error::InvalidGap`], [`Error::NotConverged`] (of
/// the first fold in order that failed) or [`Error::Stats`].
pub fn cross_fit(pages: u32, examples: &[Example], seeds: &Seeds) -> Result<CrossFit, Error> {
    let mut rows: Vec<Features> = Vec::with_capacity(examples.len());
    for (item, example) in examples.iter().enumerate() {
        let [p, q] = example.pages;
        if p == q || p >= pages || q >= pages {
            return Err(Error::InvalidPair(example.pages));
        }
        rows.push(features(&example.gaps).ok_or(Error::InvalidGap { item })?);
    }
    let pairs: Vec<[u32; 2]> = examples.iter().map(|e| e.pages).collect();
    let split = folds(&pairs, &page_groups(pages, seeds));

    let fitted: Vec<Result<Fitted, Error>> = split
        .par_iter()
        .map(|fold| {
            let kinds: Vec<Kind> = fold.test.iter().map(|&i| examples[i].kind).collect();
            if !(kinds.contains(&Kind::Linked) && kinds.contains(&Kind::Unlinked)) {
                return Ok(None);
            }
            let train: Vec<&Features> = fold.train.iter().map(|&i| &rows[i]).collect();
            let labels: Vec<bool> = fold
                .train
                .iter()
                .map(|&i| examples[i].kind == Kind::Linked)
                .collect();
            let model = Model::fit(&train, &labels)?;
            let scores = fold
                .test
                .iter()
                .map(|&i| Score::round(model.predict(&rows[i])))
                .collect::<Result<Vec<_>, _>>()?;
            let tested = Tested {
                items: fold.test.clone(),
                kinds,
                ranking: Ranking::try_new(&scores)?,
            };
            Ok(Some((tested, scores, model.steps())))
        })
        .collect();

    let mut predictions = vec![None; examples.len()];
    let mut fold_of = vec![0; examples.len()];
    let mut steps = Vec::with_capacity(split.len());
    let mut tested = Vec::new();
    for (index, (fold, result)) in split.iter().zip(fitted).enumerate() {
        for &i in &fold.test {
            fold_of[i] = index as u8;
        }
        let Some((part, scores, taken)) = result? else {
            steps.push(None);
            continue;
        };
        for (&i, score) in part.items.iter().zip(scores) {
            predictions[i] = Some(score);
        }
        steps.push(Some(taken));
        tested.push(part);
    }
    Ok(CrossFit {
        pages,
        pairs,
        tested,
        predictions,
        fold: fold_of,
        steps,
    })
}

impl CrossFit {
    /// Counts of every group pair added: their AUCs weighted by (weighted
    /// linked × weighted unlinked). `weight` gives the weight of an item.
    fn parts(&self, weight: impl Fn(usize) -> u64) -> AucParts {
        self.tested
            .iter()
            .map(|fold| {
                let weights: Vec<u64> = fold.items.iter().map(|&i| weight(i)).collect();
                fold.ranking.auc(&fold.kinds, &weights)
            })
            .fold(AucParts::default(), |sum, part| sum + part)
    }

    /// The AUC of section 7.2, every item weighing one.
    ///
    /// # Errors
    /// [`Error::NothingCompared`].
    pub fn auc(&self) -> Result<f64, Error> {
        self.parts(|_| 1).auc().ok_or(Error::NothingCompared)
    }

    /// The bootstrap of section 9 on the fixed predictions: `replicates` draws
    /// of the pages, replicate `r` on ChaCha stream `r` of the purpose
    /// `bootstrap`, redrawn if nothing is compared. Returns the replicates in
    /// order and the number of redraws.
    ///
    /// # Errors
    /// [`Error::NothingCompared`] if nothing is compared even unweighted.
    pub fn replicates(&self, seeds: &Seeds, replicates: usize) -> Result<(Vec<f64>, u64), Error> {
        self.auc()?;
        let drawn: Vec<(f64, u64)> = (0..replicates as u64)
            .into_par_iter()
            .map(|r| {
                let mut rng = seeds.indexed(BOOTSTRAP, r);
                let mut redrawn = 0;
                loop {
                    let counts = page_counts(self.pages, &mut rng);
                    let parts = self.parts(|i| pair_weight(self.pairs[i], &counts));
                    match parts.auc() {
                        Some(auc) => return (auc, redrawn),
                        None => redrawn += 1,
                    }
                }
            })
            .collect();
        let redrawn = drawn.iter().map(|d| d.1).sum();
        Ok((drawn.into_iter().map(|d| d.0).collect(), redrawn))
    }
}

/// Outcome of the check.
#[derive(Debug, Clone)]
pub struct Report {
    /// The AUC, group pairs weighted.
    pub auc: f64,
    /// Its 95% interval.
    pub interval: Interval,
    /// Whether the upper end is below [`LIMIT`].
    pub passes: bool,
    /// Bootstrap replicates drawn again.
    pub redrawn: u64,
    /// Predictions, folds and steps.
    pub fit: CrossFit,
}

/// The whole check of section 7.2. The protocol's `replicates` is
/// [`REPLICATES`](crate::stats::REPLICATES).
///
/// # Errors
/// As [`cross_fit`], [`Error::NothingCompared`], or [`Error::Stats`] if there
/// are too few replicates for a 95% interval. Every error fails the check.
pub fn check(
    pages: u32,
    examples: &[Example],
    seeds: &Seeds,
    replicates: usize,
) -> Result<Report, Error> {
    let fit = cross_fit(pages, examples, seeds)?;
    let auc = fit.auc()?;
    let (drawn, redrawn) = fit.replicates(seeds, replicates)?;
    let interval = Interval::from_replicates(&drawn, Level::SECONDARY)?;
    Ok(Report {
        auc,
        interval,
        passes: interval.upper < LIMIT,
        redrawn,
        fit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_balanced_and_seeded() {
        let seeds = Seeds::default();
        let groups = page_groups(9_902, &seeds);
        let mut sizes = [0; GROUPS];
        for &g in &groups {
            sizes[g as usize] += 1;
        }
        assert_eq!(sizes, [1_981, 1_981, 1_980, 1_980, 1_980]);
        assert_eq!(groups, page_groups(9_902, &seeds));
        assert_ne!(groups, page_groups(9_902, &Seeds::new(1)));
        assert!(page_groups(0, &seeds).is_empty());
    }

    #[test]
    fn no_page_is_on_both_sides() {
        let mut rng = Seeds::default().generator("test/gapclf/folds");
        let groups = page_groups(200, &Seeds::default());
        let items: Vec<[u32; 2]> = (0..3_000)
            .map(|_| {
                let p = rng.gen_range(0..200u32);
                [p, (p + rng.gen_range(1..200u32)) % 200]
            })
            .collect();
        let split = folds(&items, &groups);
        assert_eq!(split.len(), 15);
        let mut tested = vec![0; items.len()];
        for fold in &split {
            let pages = |of: &[usize]| -> std::collections::BTreeSet<u32> {
                of.iter().flat_map(|&i| items[i]).collect()
            };
            assert!(pages(&fold.test).is_disjoint(&pages(&fold.train)));
            for &i in &fold.test {
                tested[i] += 1;
                let [p, q] = items[i];
                let found = [groups[p as usize], groups[q as usize]];
                assert!(fold.groups.iter().all(|g| found.contains(g)));
            }
        }
        assert!(tested.iter().all(|&n| n == 1));
    }

    #[test]
    fn auc_is_weighted_over_group_pairs() {
        let part = |items: Vec<usize>, scores: &[f64]| Tested {
            items,
            kinds: vec![Kind::Linked, Kind::Unlinked, Kind::Unlinked],
            ranking: Ranking::try_new(
                &scores
                    .iter()
                    .map(|&s| Score::round(s).unwrap())
                    .collect::<Vec<_>>(),
            )
            .unwrap(),
        };
        // First: the linked item beats both, AUC 1. Second: it beats neither.
        let fit = CrossFit {
            pages: 2,
            pairs: vec![[0, 1]; 6],
            tested: vec![
                part(vec![0, 1, 2], &[0.9, 0.1, 0.2]),
                part(vec![3, 4, 5], &[0.1, 0.8, 0.7]),
            ],
            predictions: Vec::new(),
            fold: Vec::new(),
            steps: Vec::new(),
        };
        assert_eq!(fit.auc(), Ok(0.5));
        // Weights 3·(1 + 1) = 6 against 1·(1 + 1) = 2: 6/8.
        let weighted = fit.parts(|i| if i == 0 { 3 } else { 1 });
        assert_eq!(weighted.auc(), Some(0.75));
    }
}
