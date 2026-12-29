//! Scores, intervals and labels of `PROTOCOL.md`, on plain indices.
//!
//! * [`Score`]: a score rounded for ties (section 6).
//! * [`Ranking`]: the weighted AUC (sections 2 and 9) and the weighted top-K
//!   share (section 10) of one method.
//! * [`Sample`] and [`Bootstrap`]: the paired page-cluster bootstrap
//!   (section 9).
//! * [`Interval`], [`Level`], [`Recovery`] and [`AgainstShuffle`]: the interval
//!   rule and the labels of sections 2 and 8.3.
//!
//! Weights are whole numbers, so every sum is exact and each AUC or share is
//! rounded only when it is finally divided. Results therefore do not depend on
//! the order of summation or on the number of threads.
//!
//! ```
//! use coanalysis::seeds::{Seeds, BOOTSTRAP};
//! use coanalysis::stats::{
//!     Interval, Item, Kind, Level, Measure, Method, Plan, Recovery, Sample, Score, DELTA,
//! };
//!
//! let items = vec![
//!     Item { pages: [0, 1], kind: Kind::Linked },
//!     Item { pages: [2, 3], kind: Kind::Linked },
//!     Item { pages: [0, 2], kind: Kind::Unlinked },
//!     Item { pages: [1, 3], kind: Kind::Unlinked },
//! ];
//! let method = |name: &str, scores: [f64; 4]| -> Result<Method, coanalysis::stats::Error> {
//!     let scores = scores.into_iter().map(Score::round).collect::<Result<_, _>>()?;
//!     Ok(Method { name: name.into(), scores })
//! };
//! let sample = Sample::try_new(
//!     4,
//!     items,
//!     vec![method("NL", [1.0, 2.0, 1.0, 2.0])?, method("SN", [3.0, 2.0, 1.0, 2.0])?],
//! )?;
//! assert_eq!(sample.estimate("SN", Measure::Auc)?, 0.875);
//!
//! let plan = Plan { replicates: 199, measures: vec![Measure::Auc] };
//! let bootstrap = sample.bootstrap(&Seeds::default(), BOOTSTRAP, &plan)?;
//! let gains = bootstrap.gains("SN", "NL", Measure::Auc)?;
//! let interval = Interval::from_replicates(&gains, Level::SECONDARY)?;
//! let above_chance: Vec<f64> = bootstrap.replicates("SN", Measure::Auc)?.iter().map(|a| a - 0.5).collect();
//! let above_chance = Interval::from_replicates(&above_chance, Level::SECONDARY)?;
//! assert_eq!(Recovery::of(interval, above_chance, DELTA), Recovery::Undecided);
//! # Ok::<(), coanalysis::stats::Error>(())
//! ```

mod bootstrap;
mod interval;
mod ranking;

use std::cmp::Ordering;
use std::fmt;

use serde::Serialize;

pub use bootstrap::{
    page_counts, pair_weight, Bootstrap, Item, Measure, Method, Plan, Sample, REPLICATES, TOP_K,
};
pub use interval::{AgainstShuffle, Interval, Level, Recovery, DELTA};
pub use ranking::{AucParts, Kind, Ranking};

/// Significant decimal digits kept in a score (section 6).
pub const SIGNIFICANT_DIGITS: usize = 12;

/// Why a statistic could not be computed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// A score is infinite or not a number.
    ScoreNotFinite(f64),
    /// A method does not have one score per item.
    ScoreCount {
        /// The method.
        method: String,
        /// Scores given.
        found: usize,
        /// Items in the sample.
        expected: usize,
    },
    /// Two methods have the same name.
    DuplicateMethod(String),
    /// No method has this name.
    UnknownMethod(String),
    /// The bootstrap was not asked for this measure.
    UnknownMeasure(Measure),
    /// An item names a page outside the graph, or the same page twice.
    InvalidPair([u32; 2]),
    /// The sample lacks linked or unlinked items.
    MissingKind(Kind),
    /// More pages or items than a 32-bit index can number.
    TooLarge(usize),
    /// A top-K list that is empty or longer than the sample.
    InvalidTopK {
        /// The list length asked for.
        k: usize,
        /// Items in the sample.
        items: usize,
    },
    /// A level outside `0 < α < 1`.
    InvalidLevel {
        /// Numerator of `α`.
        numerator: u32,
        /// Denominator of `α`.
        denominator: u32,
    },
    /// Too few replicates for the level: `k = floor((B + 1)·α/2)` is 0.
    TooFewReplicates(usize),
    /// A replicate is not a finite number.
    ReplicateNotFinite(f64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScoreNotFinite(score) => write!(f, "score {score} is not finite"),
            Self::ScoreCount {
                method,
                found,
                expected,
            } => write!(f, "method {method} has {found} scores for {expected} items"),
            Self::DuplicateMethod(name) => write!(f, "method {name} is given twice"),
            Self::UnknownMethod(name) => write!(f, "no method is named {name}"),
            Self::UnknownMeasure(measure) => write!(f, "measure {measure:?} was not resampled"),
            Self::InvalidPair([p, q]) => write!(f, "invalid pair of pages {p} and {q}"),
            Self::MissingKind(kind) => write!(f, "the sample has no item of kind {kind:?}"),
            Self::TooLarge(size) => write!(f, "{size} is too large for a 32-bit index"),
            Self::InvalidTopK { k, items } => {
                write!(f, "a list of {k} cannot be cut from {items} items")
            }
            Self::InvalidLevel {
                numerator,
                denominator,
            } => write!(f, "level {numerator}/{denominator} is not between 0 and 1"),
            Self::TooFewReplicates(count) => {
                write!(f, "{count} replicates are too few for the level")
            }
            Self::ReplicateNotFinite(value) => write!(f, "replicate {value} is not finite"),
        }
    }
}

impl std::error::Error for Error {}

/// A finite score rounded to [`SIGNIFICANT_DIGITS`], so that ties are exact
/// equality (section 6). Negative zero becomes zero.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(transparent)]
pub struct Score(f64);

impl Score {
    /// Round a raw score, to the nearest decimal and half to even.
    ///
    /// # Errors
    /// [`Error::ScoreNotFinite`] for an infinity or not-a-number.
    pub fn round(raw: f64) -> Result<Self, Error> {
        if !raw.is_finite() {
            return Err(Error::ScoreNotFinite(raw));
        }
        // Decimal rounding is exact only through the decimal expansion;
        // scaling by a power of ten would itself round.
        let rounded: f64 = format!("{raw:.*e}", SIGNIFICANT_DIGITS - 1)
            .parse()
            .expect("a formatted finite number parses");
        Ok(Self(if rounded == 0.0 { 0.0 } else { rounded }))
    }

    /// The rounded value.
    #[must_use]
    pub fn value(self) -> f64 {
        self.0
    }
}

impl PartialEq for Score {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Score {}

impl PartialOrd for Score {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Score {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rounded(raw: f64) -> f64 {
        Score::round(raw).unwrap().value()
    }

    #[test]
    fn scores_keep_twelve_digits() {
        assert_eq!(rounded(0.123_456_789_012_49), 0.123_456_789_012);
        assert_eq!(rounded(0.123_456_789_012_51), 0.123_456_789_013);
        assert_eq!(rounded(-1_234_567_890_125.1), -1_234_567_890_130.0);
        assert_eq!(rounded(999_999_999_999.9), 1e12);
        assert_eq!(rounded(12_345.0), 12_345.0);
        assert_eq!(Score::round(0.1 + 0.2), Score::round(0.3));
        assert_ne!(Score::round(1.0), Score::round(1.000_000_000_01));
    }

    #[test]
    fn zeros_tie_and_non_finite_scores_are_refused() {
        assert_eq!(Score::round(-0.0), Score::round(0.0));
        assert!(Score::round(f64::NAN).is_err());
        assert!(Score::round(f64::INFINITY).is_err());
        assert!(Score::round(f64::MAX).unwrap().value().is_finite());
    }
}
