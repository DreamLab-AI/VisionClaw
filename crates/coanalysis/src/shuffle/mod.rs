//! Link shuffles of the draft protocol (section 8), on plain indices.
//!
//! * [`Graph`]: one edge per linked pair, each with an opaque record number.
//! * [`Shuffle`] and [`Chain`]: the swaps of section 8.1. S1 to S4 are the same
//!   code with other class vectors: one class, domain, tool, and
//!   [`joint_classes`] of domain and tool.
//! * [`run`]: independent chains with the diagnostics and mixing rule of
//!   section 8.2.
//! * [`Comparison`]: `Δ_s`, its interval, rank and label (section 8.3).
//!
//! Sampling and scoring pairs on a shuffled graph belong to a later module. It
//! gets each chain's last graph from [`ChainRun::graph`], reads it through
//! [`Graph::edges`], [`Graph::degrees`] and [`Graph::neighbours`], and hands its
//! AUCs to [`Comparison::try_new`].

mod chain;
mod compare;
mod graph;
mod mixing;

use std::fmt;

pub use chain::{joint_classes, Chain, Rejection, Shuffle, Step, Tally};
pub use compare::Comparison;
pub use graph::{Edge, Graph, MAX_PAGES};
pub use mixing::{
    run, ChainRun, Checkpoint, Mixing, MixingTest, Plan, ShuffleRun, Statistic, StatisticTest,
    CHAINS, CHECKPOINTS, EXTENSION, TOLERANCE,
};

use crate::stats;

/// Why a shuffle could not be set up or compared.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The graph has no edge, so none can be drawn.
    NoEdges,
    /// More pages than [`MAX_PAGES`].
    TooManyPages(usize),
    /// An edge names a page outside the graph, or joins a page to itself.
    InvalidEdge([u32; 2]),
    /// A pair of pages has two edges.
    DuplicateEdge([u32; 2]),
    /// A class vector does not have one entry per page.
    ClassCount {
        /// Entries given.
        found: usize,
        /// Pages in the graph.
        expected: usize,
    },
    /// Checkpoints must be two or more, rising, and an extension must start
    /// after them.
    InvalidCheckpoints(Vec<u64>),
    /// The mixing rule needs two chains to have a deviation.
    TooFewChains(usize),
    /// An AUC is not a finite number.
    AucNotFinite(f64),
    /// The interval could not be formed.
    Interval(stats::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEdges => write!(f, "the graph has no edges"),
            Self::TooManyPages(pages) => write!(f, "{pages} pages exceed {MAX_PAGES}"),
            Self::InvalidEdge([a, b]) => write!(f, "invalid edge between pages {a} and {b}"),
            Self::DuplicateEdge([a, b]) => write!(f, "pages {a} and {b} have two edges"),
            Self::ClassCount { found, expected } => {
                write!(f, "{found} classes for {expected} pages")
            }
            Self::InvalidCheckpoints(points) => write!(f, "invalid checkpoints {points:?}"),
            Self::TooFewChains(chains) => write!(f, "{chains} chains are too few to judge mixing"),
            Self::AucNotFinite(value) => write!(f, "AUC {value} is not finite"),
            Self::Interval(_) => write!(f, "the interval could not be formed"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Interval(cause) => Some(cause),
            _ => None,
        }
    }
}

impl From<stats::Error> for Error {
    fn from(cause: stats::Error) -> Self {
        Self::Interval(cause)
    }
}

/// Mean and sample standard deviation (divisor `n − 1`), summed in order.
/// Equal values give exactly that value and 0, which the mixing rule relies on.
fn mean_and_deviation(values: &[f64]) -> (f64, f64) {
    if values.windows(2).all(|w| w[0] == w[1]) {
        return (values[0], 0.0);
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let squares: f64 = values.iter().map(|x| (x - mean).powi(2)).sum();
    (mean, (squares / (n - 1.0)).sqrt())
}
