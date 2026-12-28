//! The gap classifier of `PROTOCOL.md` section 7.2.
//!
//! It asks whether the gaps left by hiding tell a linked pair from an unlinked
//! one. Its input is only a plain description of those gaps, [`ItemGaps`]; it
//! reads no file and knows nothing of the corpus.
//!
//! * [`features`] turns an item into numeric, place and nearby-word features.
//! * [`Model`] is logistic regression fitted by Newton steps.
//! * [`page_groups`] and [`folds`] split the items so that no page is in both
//!   the training and the test part.
//! * [`check`] runs the whole check and applies the pass rule.
//!
//! ```
//! use coanalysis::gapclf::{check, Example, Gap, ItemGaps, PageGaps, UnitType};
//! use coanalysis::seeds::Seeds;
//! use coanalysis::stats::Kind;
//!
//! let examples: Vec<Example> = (0..200u32)
//!     .map(|i| {
//!         let gap = Gap {
//!             first_unit: i % 7,
//!             unit_types: vec![UnitType::Prose],
//!             tokens: 9,
//!             before: vec!["see".into()],
//!             after: vec!["PAGENAME".into()],
//!         };
//!         let page = PageGaps { body_units: 10, gaps: vec![gap] };
//!         Example {
//!             pages: [i % 50, (i + 1 + i / 50) % 50],
//!             kind: if i % 2 == 0 { Kind::Linked } else { Kind::Unlinked },
//!             gaps: ItemGaps { pages: [page.clone(), page] },
//!         }
//!     })
//!     .collect();
//! let report = check(50, &examples, &Seeds::default(), 999)?;
//! assert_eq!(report.passes, report.interval.upper < 0.55);
//! # Ok::<(), coanalysis::gapclf::Error>(())
//! ```

mod evaluate;
mod features;
mod model;

use std::fmt;

use crate::stats::{self, Kind};

pub use evaluate::{
    check, cross_fit, folds, group_pairs, page_groups, CrossFit, Fold, Report, FOLDS, GROUPS, LIMIT,
};
pub use features::{bucket, features, Features, BUCKETS, CONTEXT, NUMERIC, PLACE};
pub use model::{Model, LAMBDA, MAX_STEPS, TOLERANCE};

/// Type of a removed unit (section 7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitType {
    /// A heading line.
    Heading,
    /// A bullet line.
    Bullet,
    /// A table row.
    TableRow,
    /// A fenced code block.
    Code,
    /// Anything else.
    Prose,
}

/// A maximal run of removed units in one body (section 7.2).
///
/// It holds the first unit if `first_unit` is 0, and the last if
/// `first_unit + unit_types.len()` is the number of units of the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// Index of its first unit, from 0, in the unedited body.
    pub first_unit: u32,
    /// The type of each of its units, in order; their number is its length.
    pub unit_types: Vec<UnitType>,
    /// Tokens removed with it.
    pub tokens: u32,
    /// Up to [`CONTEXT`] folded tokens before it, cut at the edge of the body,
    /// removed text skipped, every name match replaced by `PAGENAME`.
    pub before: Vec<String>,
    /// Up to [`CONTEXT`] folded tokens after it, likewise.
    pub after: Vec<String>,
}

/// The gaps of one page of an item.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageGaps {
    /// Number of units in the unedited body.
    pub body_units: u32,
    /// Its gaps; none if nothing was removed.
    pub gaps: Vec<Gap>,
}

/// The gaps of both pages of an item. The order of the pages has no effect.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemGaps {
    /// One entry per page.
    pub pages: [PageGaps; 2],
}

/// One item: its two pages, whether it is linked, and its gaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    /// The pages whose bodies were edited, `(a, b)` or `(u, v)`.
    pub pages: [u32; 2],
    /// Linked or unlinked.
    pub kind: Kind,
    /// What the classifier sees.
    pub gaps: ItemGaps,
}

/// Why the check could not be completed. Any of these fails the check.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// A gap is empty, runs past its body, or has too many nearby tokens.
    InvalidGap {
        /// Index of the item.
        item: usize,
    },
    /// An item names a page outside the corpus, or the same page twice.
    InvalidPair([u32; 2]),
    /// Rows and labels differ in number.
    LabelCount {
        /// Feature rows.
        rows: usize,
        /// Labels.
        labels: usize,
    },
    /// Newton's method did not reach the tolerance (section 7.2).
    NotConverged {
        /// Steps taken.
        steps: usize,
        /// Gradient norm reached.
        gradient_norm: f64,
    },
    /// No group pair has both a linked and an unlinked item.
    NothingCompared,
    /// From the statistics of section 9.
    Stats(stats::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGap { item } => write!(f, "item {item} has an impossible gap"),
            Self::InvalidPair([p, q]) => write!(f, "invalid pair of pages {p} and {q}"),
            Self::LabelCount { rows, labels } => write!(f, "{rows} rows but {labels} labels"),
            Self::NotConverged {
                steps,
                gradient_norm,
            } => write!(
                f,
                "no convergence after {steps} Newton steps (gradient norm {gradient_norm:e})"
            ),
            Self::NothingCompared => write!(f, "no group pair has both kinds of item"),
            Self::Stats(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<stats::Error> for Error {
    fn from(error: stats::Error) -> Self {
        Self::Stats(error)
    }
}
