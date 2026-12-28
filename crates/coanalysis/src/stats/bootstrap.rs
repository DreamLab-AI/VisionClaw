//! Paired page-cluster bootstrap (section 9).

use rand::Rng;
use rayon::prelude::*;
use serde::Serialize;

use super::{Error, Kind, Ranking, Score};
use crate::seeds::{ChaCha20Rng, Seeds};

/// Replicates, `B` (section 9).
pub const REPLICATES: usize = 9_999;

/// Length of the reviewed list, `K` (section 10).
pub const TOP_K: usize = 100;

/// One scored pair of pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// Its two pages, in any order.
    pub pages: [u32; 2],
    /// Whether the pair is linked.
    pub kind: Kind,
}

/// The scores of one method, in the order of the items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Method {
    /// Name by which results are looked up.
    pub name: String,
    /// One score per item.
    pub scores: Vec<Score>,
}

/// What is computed for each method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// `A_m` (sections 2 and 9).
    Auc,
    /// `P_m(K)` for this `K` (section 10).
    TopShare(usize),
}

/// Size and contents of a bootstrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Number of replicates, `B`.
    pub replicates: usize,
    /// Measures computed in every replicate.
    pub measures: Vec<Measure>,
}

impl Default for Plan {
    /// The registered values: `B` = [`REPLICATES`], the AUC, and `K` = [`TOP_K`].
    fn default() -> Self {
        Self {
            replicates: REPLICATES,
            measures: vec![Measure::Auc, Measure::TopShare(TOP_K)],
        }
    }
}

/// How often each page comes up when `pages` pages are drawn with replacement.
///
/// # Panics
/// If `pages` is 0.
#[must_use]
pub fn page_counts(pages: u32, rng: &mut ChaCha20Rng) -> Vec<u32> {
    let mut counts = vec![0; pages as usize];
    for _ in 0..pages {
        counts[rng.gen_range(0..pages) as usize] += 1;
    }
    counts
}

/// `ω(p, q) = c_p · c_q`, and 0 for a page paired with itself.
///
/// # Panics
/// If a page has no entry in `counts`.
#[must_use]
pub fn pair_weight([p, q]: [u32; 2], counts: &[u32]) -> u64 {
    if p == q {
        return 0;
    }
    u64::from(counts[p as usize]) * u64::from(counts[q as usize])
}

/// Items with the scores of every method, ready to be resampled.
#[derive(Debug, Clone)]
pub struct Sample {
    pages: u32,
    pairs: Vec<[u32; 2]>,
    kinds: Vec<Kind>,
    names: Vec<String>,
    rankings: Vec<Ranking>,
}

impl Sample {
    /// Check and rank the scores. `pages` is `N`, the number of pages drawn in
    /// each replicate: every page of the corpus, not only those in an item.
    ///
    /// # Errors
    /// If a page is out of range or paired with itself, if linked or unlinked
    /// items are missing, or if methods repeat a name or lack a score.
    pub fn try_new(pages: usize, items: Vec<Item>, methods: Vec<Method>) -> Result<Self, Error> {
        let pages = u32::try_from(pages).map_err(|_| Error::TooLarge(pages))?;
        for item in &items {
            let [p, q] = item.pages;
            if p == q || p >= pages || q >= pages {
                return Err(Error::InvalidPair(item.pages));
            }
        }
        for kind in [Kind::Linked, Kind::Unlinked] {
            if !items.iter().any(|item| item.kind == kind) {
                return Err(Error::MissingKind(kind));
            }
        }
        let (mut names, mut rankings) = (Vec::new(), Vec::new());
        for method in methods {
            if method.scores.len() != items.len() {
                return Err(Error::ScoreCount {
                    method: method.name,
                    found: method.scores.len(),
                    expected: items.len(),
                });
            }
            if names.contains(&method.name) {
                return Err(Error::DuplicateMethod(method.name));
            }
            rankings.push(Ranking::try_new(&method.scores)?);
            names.push(method.name);
        }
        Ok(Self {
            pages,
            pairs: items.iter().map(|item| item.pages).collect(),
            kinds: items.iter().map(|item| item.kind).collect(),
            names,
            rankings,
        })
    }

    /// Number of items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Whether there are no items; never true of a checked sample.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// A measure of one method under given weights; `None` if a weight sum it
    /// divides by is zero.
    fn measure(
        &self,
        method: usize,
        measure: Measure,
        weights: &[u64],
    ) -> Result<Option<f64>, Error> {
        let ranking = &self.rankings[method];
        match measure {
            Measure::Auc => Ok(ranking.auc(&self.kinds, weights).auc()),
            Measure::TopShare(k) => ranking.top_share(&self.kinds, weights, k),
        }
    }

    /// The estimate itself, every item weighing one.
    ///
    /// # Errors
    /// [`Error::UnknownMethod`] or [`Error::InvalidTopK`].
    pub fn estimate(&self, method: &str, measure: Measure) -> Result<f64, Error> {
        let index = position(&self.names, method)?;
        let value = self.measure(index, measure, &vec![1; self.len()])?;
        Ok(value.expect("a checked sample has linked and unlinked items"))
    }

    /// Draw all replicates, in parallel.
    ///
    /// Replicate `r` uses ChaCha stream `r` of `purpose` (see
    /// [`Seeds::indexed`]) and all methods share its weights. A replicate whose
    /// linked or unlinked weights sum to zero is drawn again from the same
    /// stream and counted.
    ///
    /// # Errors
    /// [`Error::InvalidTopK`] if a list is longer than the sample.
    pub fn bootstrap(&self, seeds: &Seeds, purpose: &str, plan: &Plan) -> Result<Bootstrap, Error> {
        for &measure in &plan.measures {
            if let Measure::TopShare(k) = measure {
                if k == 0 || k > self.len() {
                    return Err(Error::InvalidTopK {
                        k,
                        items: self.len(),
                    });
                }
            }
        }
        let rows: Vec<(Vec<f64>, u64)> = (0..plan.replicates as u64)
            .into_par_iter()
            .map(|r| self.replicate(&mut seeds.indexed(purpose, r), &plan.measures))
            .collect::<Result<_, _>>()?;
        let width = self.names.len() * plan.measures.len();
        Ok(Bootstrap {
            methods: self.names.clone(),
            measures: plan.measures.clone(),
            columns: (0..width)
                .map(|c| rows.iter().map(|(row, _)| row[c]).collect())
                .collect(),
            redrawn: rows.iter().map(|(_, redrawn)| redrawn).sum(),
        })
    }

    /// One replicate: values by method, then measure, and the redraws needed.
    fn replicate(
        &self,
        rng: &mut ChaCha20Rng,
        measures: &[Measure],
    ) -> Result<(Vec<f64>, u64), Error> {
        let mut redrawn = 0;
        loop {
            let counts = page_counts(self.pages, rng);
            let weights: Vec<u64> = self
                .pairs
                .iter()
                .map(|&pair| pair_weight(pair, &counts))
                .collect();
            let weighs = |kind| {
                let mut both = self.kinds.iter().zip(&weights);
                both.any(|(&k, &w)| k == kind && w > 0)
            };
            if !(weighs(Kind::Linked) && weighs(Kind::Unlinked)) {
                redrawn += 1;
                continue;
            }
            let mut row = Vec::with_capacity(self.names.len() * measures.len());
            for method in 0..self.names.len() {
                for &measure in measures {
                    let value = self.measure(method, measure, &weights)?;
                    row.push(value.expect("both kinds have weight"));
                }
            }
            return Ok((row, redrawn));
        }
    }
}

fn position(names: &[String], name: &str) -> Result<usize, Error> {
    names
        .iter()
        .position(|n| n == name)
        .ok_or_else(|| Error::UnknownMethod(name.to_owned()))
}

/// Replicates of every method and measure, in replicate order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bootstrap {
    methods: Vec<String>,
    measures: Vec<Measure>,
    /// By method, then measure; one value per replicate.
    columns: Vec<Vec<f64>>,
    redrawn: u64,
}

impl Bootstrap {
    /// Replicates thrown away for a zero denominator and drawn again.
    #[must_use]
    pub fn redrawn(&self) -> u64 {
        self.redrawn
    }

    /// Replicates of one method, `A*_m` or `P*_m(K)`.
    ///
    /// # Errors
    /// [`Error::UnknownMethod`] or [`Error::UnknownMeasure`].
    pub fn replicates(&self, method: &str, measure: Measure) -> Result<&[f64], Error> {
        let m = position(&self.methods, method)?;
        let k = self
            .measures
            .iter()
            .position(|&x| x == measure)
            .ok_or(Error::UnknownMeasure(measure))?;
        Ok(&self.columns[m * self.measures.len() + k])
    }

    /// Paired gains over a baseline, such as `g*_m = A*_m − A*_NL`.
    ///
    /// # Errors
    /// [`Error::UnknownMethod`] or [`Error::UnknownMeasure`].
    pub fn gains(&self, method: &str, baseline: &str, measure: Measure) -> Result<Vec<f64>, Error> {
        let ours = self.replicates(method, measure)?;
        let theirs = self.replicates(baseline, measure)?;
        Ok(ours.iter().zip(theirs).map(|(a, b)| a - b).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method(name: &str, scores: &[f64]) -> Method {
        Method {
            name: name.into(),
            scores: scores.iter().map(|&s| Score::round(s).unwrap()).collect(),
        }
    }

    fn items(linked: &[[u32; 2]], unlinked: &[[u32; 2]]) -> Vec<Item> {
        let of = |pairs: &[[u32; 2]], kind| -> Vec<Item> {
            pairs.iter().map(|&pages| Item { pages, kind }).collect()
        };
        [of(linked, Kind::Linked), of(unlinked, Kind::Unlinked)].concat()
    }

    #[test]
    fn weights_by_hand() {
        let counts = [2, 0, 3, 1];
        assert_eq!(pair_weight([0, 2], &counts), 6);
        assert_eq!(pair_weight([3, 2], &counts), 3);
        assert_eq!(pair_weight([0, 1], &counts), 0);
        assert_eq!(pair_weight([2, 2], &counts), 0);
    }

    #[test]
    fn counts_are_a_draw_with_replacement() {
        let mut rng = Seeds::default().generator("test/counts");
        let counts = page_counts(1_000, &mut rng);
        assert_eq!(counts.iter().sum::<u32>(), 1_000);
        // About 1000/e = 368 pages are never drawn; the deviation is about 10.
        let missed = counts.iter().filter(|&&c| c == 0).count();
        assert!((320..=416).contains(&missed), "{missed} pages missed");
    }

    #[test]
    fn replicates_follow_the_formula() {
        // Recompute each replicate from the page counts of its own stream.
        let sample = Sample::try_new(
            5,
            items(&[[0, 1], [2, 3]], &[[0, 2], [3, 4]]),
            vec![
                method("NL", &[1.0, 2.0, 2.0, 0.0]),
                method("SN", &[5.0, 1.0, 3.0, 1.0]),
            ],
        )
        .unwrap();
        let plan = Plan {
            replicates: 200,
            measures: vec![Measure::Auc],
        };
        let seeds = Seeds::default();
        let found = sample.bootstrap(&seeds, "test/formula", &plan).unwrap();
        let mut redrawn = 0;
        for r in 0..200 {
            let mut rng = seeds.indexed("test/formula", r as u64);
            let (w, below) = loop {
                let c: Vec<f64> = page_counts(5, &mut rng)
                    .into_iter()
                    .map(f64::from)
                    .collect();
                let w = [c[0] * c[1], c[2] * c[3], c[0] * c[2], c[3] * c[4]];
                let below = (w[0] + w[1]) * (w[2] + w[3]);
                if below > 0.0 {
                    break (w, below);
                }
                redrawn += 1;
            };
            // NL: 1 beats 0; 2 ties 2 and beats 0.
            let nl = (w[0] * w[3] + w[1] * (w[2] / 2.0 + w[3])) / below;
            // SN: 5 beats both; 1 loses to 3 and ties 1.
            let sn = (w[0] * (w[2] + w[3]) + w[1] * w[3] / 2.0) / below;
            let near = |x: f64, y: f64| assert!((x - y).abs() < 1e-12, "{x} is not {y}");
            near(found.replicates("NL", Measure::Auc).unwrap()[r], nl);
            near(found.replicates("SN", Measure::Auc).unwrap()[r], sn);
            near(found.gains("SN", "NL", Measure::Auc).unwrap()[r], sn - nl);
        }
        assert!(redrawn > 0, "so few pages must need redraws");
        assert_eq!(found.redrawn(), redrawn);
    }

    #[test]
    fn bad_samples_are_refused() {
        let good = || items(&[[0, 1]], &[[1, 2]]);
        let two = || method("a", &[1.0, 2.0]);
        assert!(Sample::try_new(3, good(), vec![two()]).is_ok());
        assert_eq!(
            Sample::try_new(2, good(), vec![two()]).unwrap_err(),
            Error::InvalidPair([1, 2])
        );
        assert_eq!(
            Sample::try_new(3, items(&[[1, 1]], &[[1, 2]]), vec![]).unwrap_err(),
            Error::InvalidPair([1, 1])
        );
        assert_eq!(
            Sample::try_new(3, items(&[[0, 1]], &[]), vec![]).unwrap_err(),
            Error::MissingKind(Kind::Unlinked)
        );
        assert_eq!(
            Sample::try_new(3, good(), vec![two(), two()]).unwrap_err(),
            Error::DuplicateMethod("a".into())
        );
        assert!(Sample::try_new(3, good(), vec![method("a", &[1.0])]).is_err());
        let sample = Sample::try_new(3, good(), vec![two()]).unwrap();
        // K = 100 cannot be cut from two items.
        assert!(sample
            .bootstrap(&Seeds::default(), "test", &Plan::default())
            .is_err());
    }
}
