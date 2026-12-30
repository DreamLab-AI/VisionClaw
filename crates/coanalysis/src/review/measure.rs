//! Shares, intervals, agreement and labels (`PROTOCOL-BLIND-REVIEW.md` sections
//! 8 and 9), on plain page numbers and outcomes. Nothing here knows the corpus.

use rayon::prelude::*;
use serde::Serialize;

use super::{Arm, Arms};
use crate::seeds::Seeds;
use crate::stats::{self, page_counts, pair_weight, Interval, Level};

/// Purpose of the page bootstrap of the review.
pub const BOOTSTRAP: &str = "blind/bootstrap";
/// Level of the registered comparisons: 5% shared by the four methods.
pub const FAMILY: (u32, u32) = (1, 80);
/// Lowest Gwet's AC1 with which a label is given.
pub const LEAST_AC1: f64 = 0.60;
/// Lowest agreement on the candidates that either reviewer called right.
pub const LEAST_SHARED: f64 = 0.40;
/// Fewest candidates that either reviewer called right.
pub const FEWEST_RIGHT: usize = 30;
/// Each reviewer must call at least this share of the known links right.
pub const LEAST_KNOWN: f64 = 0.50;
/// Each reviewer may call at most this share of the random pairs right.
pub const MOST_RANDOM: f64 = 0.20;
/// Largest share of missing verdicts, in any arm.
pub const MOST_MISSING: f64 = 0.05;

/// One item with its outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    /// Its two pages.
    pub pages: [u32; 2],
    /// The arms it stands for.
    pub arms: Arms,
    /// Whether it counts as valid.
    pub valid: bool,
}

/// The share of valid items in each arm, items weighing `weight`; `None` where an
/// arm has no weight.
fn shares(items: &[Judged], weight: impl Fn(&Judged) -> u64) -> [Option<f64>; Arm::ALL.len()] {
    let mut sums = [(0u64, 0u64); Arm::ALL.len()];
    for item in items {
        let w = weight(item);
        for (arm, (valid, all)) in Arm::ALL.iter().zip(&mut sums) {
            if item.arms.has(*arm) {
                *all += w;
                *valid += if item.valid { w } else { 0 };
            }
        }
    }
    sums.map(|(valid, all)| (all > 0).then(|| valid as f64 / all as f64))
}

/// The page bootstrap of `PROTOCOL.md` section 9 on the shares of all arms: one
/// draw of the pages serves every arm, so gains are paired.
#[derive(Debug, Clone)]
pub struct Resampled {
    point: [f64; Arm::ALL.len()],
    replicates: Vec<[f64; Arm::ALL.len()]>,
}

/// What a method has over another arm, or an arm's own share.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Estimate {
    /// The point value.
    pub value: f64,
    /// Its interval.
    pub interval: Interval,
}

impl Resampled {
    /// Draw `replicates` times from the `pages` pages of the corpus.
    ///
    /// # Errors
    /// [`Empty`] names an arm without items.
    pub fn new(
        pages: u32,
        items: &[Judged],
        seeds: &Seeds,
        replicates: usize,
    ) -> Result<Self, Empty> {
        let whole = |found: [Option<f64>; Arm::ALL.len()]| {
            let mut out = [0.0; Arm::ALL.len()];
            for ((arm, share), slot) in Arm::ALL.iter().zip(found).zip(&mut out) {
                *slot = share.ok_or(Empty(*arm))?;
            }
            Ok(out)
        };
        let point = whole(shares(items, |_| 1))?;
        let replicates = (0..replicates as u64)
            .into_par_iter()
            .map(|r| {
                let mut rng = seeds.indexed(BOOTSTRAP, r);
                loop {
                    let counts = page_counts(pages, &mut rng);
                    // A draw that leaves an arm without weight is drawn again.
                    if let Ok(row) = whole(shares(items, |item| pair_weight(item.pages, &counts))) {
                        return row;
                    }
                }
            })
            .collect();
        Ok(Self { point, replicates })
    }

    /// The share of an arm, with its 95% interval.
    ///
    /// # Errors
    /// If there are too few replicates.
    pub fn share(&self, arm: Arm) -> Result<Estimate, stats::Error> {
        let values: Vec<f64> = self.replicates.iter().map(|r| r[arm as usize]).collect();
        Ok(Estimate {
            value: self.point[arm as usize],
            interval: Interval::from_replicates(&values, Level::SECONDARY)?,
        })
    }

    /// The share of `arm` less that of `other`, at the registered level.
    ///
    /// # Errors
    /// If there are too few replicates.
    pub fn gain(&self, arm: Arm, other: Arm) -> Result<Estimate, stats::Error> {
        let (a, b) = (arm as usize, other as usize);
        let values: Vec<f64> = self.replicates.iter().map(|r| r[a] - r[b]).collect();
        let level = Level::try_new(FAMILY.0, FAMILY.1)?;
        Ok(Estimate {
            value: self.point[a] - self.point[b],
            interval: Interval::from_replicates(&values, level)?,
        })
    }
}

/// An arm has no items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Empty(pub Arm);

/// The label of a method (section 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Label {
    /// The lower ends of both gains are above the margin.
    HoldsUp,
    /// The upper end of either gain is below the margin.
    Fails,
    /// Anything else, and every method if the review cannot be relied on.
    Undecided,
}

impl Label {
    /// The rule on the gains over the simplest method and over random pairs.
    #[must_use]
    pub fn of(over_simplest: Interval, over_random: Interval, margin: f64) -> Self {
        if over_simplest.lower > margin && over_random.lower > margin {
            Self::HoldsUp
        } else if over_simplest.upper < margin || over_random.upper < margin {
            Self::Fails
        } else {
            Self::Undecided
        }
    }

    /// As the report prints it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::HoldsUp => "holds up",
            Self::Fails => "fails",
            Self::Undecided => "undecided",
        }
    }
}

/// How far two reviewers agree on what is right.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Agreement {
    /// Candidates with both verdicts.
    pub items: usize,
    /// Of these, called right by one or both.
    pub either: usize,
    /// Share on which the two verdicts are the same.
    pub raw: f64,
    /// Gwet's AC1 for two classes.
    pub ac1: f64,
    /// Of those called right by either, the share called right by both.
    pub shared: Option<f64>,
}

impl Agreement {
    /// From the two verdicts on each candidate, `true` for right. `None` without
    /// candidates.
    #[must_use]
    pub fn of(verdicts: &[[bool; 2]]) -> Option<Self> {
        if verdicts.is_empty() {
            return None;
        }
        let n = verdicts.len() as f64;
        let count = |f: fn(&[bool; 2]) -> bool| verdicts.iter().filter(|v| f(v)).count();
        let both = count(|v| v[0] && v[1]);
        let either = count(|v| v[0] || v[1]);
        let raw = (verdicts.len() - (either - both)) as f64 / n;
        let right = (both + either) as f64 / (2.0 * n);
        let chance = 2.0 * right * (1.0 - right);
        Some(Self {
            items: verdicts.len(),
            either,
            raw,
            ac1: (raw - chance) / (1.0 - chance),
            shared: (either > 0).then(|| both as f64 / either as f64),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interval(lower: f64, upper: f64) -> Interval {
        Interval { lower, upper }
    }

    #[test]
    fn labels_are_strict() {
        let clear = interval(0.2, 0.4);
        for (l, u, label) in [
            (0.051, 0.3, Label::HoldsUp),
            (0.05, 0.3, Label::Undecided),
            (-0.1, 0.049, Label::Fails),
            (-0.1, 0.05, Label::Undecided),
        ] {
            assert_eq!(Label::of(interval(l, u), clear, 0.05), label);
            assert_eq!(Label::of(clear, interval(l, u), 0.05), label);
        }
        assert_eq!(
            Level::try_new(FAMILY.0, FAMILY.1).unwrap().order(9_999),
            Ok(62)
        );
    }

    #[test]
    fn agreement_by_hand() {
        // 10 items: 3 both, 2 one of them, 5 neither.
        let mut verdicts = vec![[true, true]; 3];
        verdicts.extend([[true, false], [false, true]]);
        verdicts.extend(vec![[false, false]; 5]);
        let found = Agreement::of(&verdicts).unwrap();
        assert_eq!((found.items, found.either), (10, 5));
        assert!((found.raw - 0.8).abs() < 1e-12);
        // Right in 8 of 20 verdicts: chance 2 · 0.4 · 0.6 = 0.48.
        assert!((found.ac1 - 0.32 / 0.52).abs() < 1e-12);
        assert_eq!(found.shared, Some(0.6));
        assert_eq!(Agreement::of(&[]), None);
        assert_eq!(Agreement::of(&[[false; 2]]).unwrap().shared, None);
    }

    #[test]
    fn a_shared_item_counts_in_each_of_its_arms() {
        let every = Arm::ALL.iter().fold(Arms::default(), |a, &arm| a.with(arm));
        let one = Arms::default().with(Arm::Sn);
        let judged = |pages, arms, valid| Judged { pages, arms, valid };
        let items = [judged([0, 1], every, false), judged([2, 3], one, true)];
        let found = shares(&items, |_| 1);
        assert_eq!(found[Arm::Sn as usize], Some(0.5));
        assert_eq!(found[Arm::Nl as usize], Some(0.0));
        let seeds = Seeds::rehearsal();
        let drawn = Resampled::new(4, &items, &seeds, 199).unwrap();
        assert_eq!(drawn.gain(Arm::Sn, Arm::Nl).unwrap().value, 0.5);
        assert_eq!(
            Resampled::new(4, &items[1..], &seeds, 199).unwrap_err(),
            Empty(Arm::Kw)
        );
    }
}
