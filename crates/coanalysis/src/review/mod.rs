//! The kit of the blind review (`PROTOCOL-BLIND-REVIEW.md`): it makes the list,
//! writes a file for each reviewer, takes the answers back and works out the
//! registered result. It is offline and serves nothing.
//!
//! * [`draw`] chooses the pairs and mixes the arms.
//! * [`opening`] is all that a reviewer is shown of a page.
//! * [`leak`] checks that what is shown gives no arm away.
//! * [`pack`] writes a reviewer's file; [`verdict`] reads what comes back.
//! * [`measure`] has shares, intervals, agreement and labels.
//! * [`report`] writes the public report, with small counts held back.
//! * [`flow`] puts the steps in order and lets them happen once.
//! * [`freeze`] says what must not change between the tests and the result.
//! * [`synthetic`] and [`power`] try all of it on made-up data.

pub mod draw;
pub mod flow;
pub mod freeze;
pub mod leak;
pub mod measure;
pub mod opening;
pub mod pack;
pub mod power;
pub mod report;
pub mod synthetic;
pub mod verdict;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bundle::MakeError;
use crate::run::{FreezeError, LedgerError};

/// The question of the log, and the first part of the seed text.
pub const QUESTION: &str = "coanalysis-blind-1";

/// Where an item of the list comes from (section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arm {
    /// First by shared neighbours.
    Sn,
    /// First by keyword search.
    Kw,
    /// First by text similarity.
    Ts,
    /// First by one page naming the other.
    Nm,
    /// First by number of links, the simplest method.
    Nl,
    /// An unlinked pair drawn to match a recorded link.
    Random,
    /// A recorded link, hidden.
    KnownTrue,
}

impl Arm {
    /// Every arm.
    pub const ALL: [Self; 7] = [
        Self::Sn,
        Self::Kw,
        Self::Ts,
        Self::Nm,
        Self::Nl,
        Self::Random,
        Self::KnownTrue,
    ];
    /// The methods that get a label.
    pub const METHODS: [Self; 4] = [Self::Sn, Self::Kw, Self::Ts, Self::Nm];
    /// The arm of each method in the order of [`crate::methods::NAMES`].
    pub const BY_METHOD: [Self; 5] = [Self::Nl, Self::Sn, Self::Nm, Self::Kw, Self::Ts];

    /// As the report prints it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sn => "SN",
            Self::Kw => "KW",
            Self::Ts => "TS",
            Self::Nm => "NM",
            Self::Nl => "NL",
            Self::Random => "random",
            Self::KnownTrue => "known true",
        }
    }
}

/// A set of arms: two methods may propose one pair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arms(u8);

impl Arms {
    /// The set with `arm` in it.
    #[must_use]
    pub fn with(self, arm: Arm) -> Self {
        Self(self.0 | 1 << arm as u8)
    }

    /// Whether `arm` is in it.
    #[must_use]
    pub fn has(self, arm: Arm) -> bool {
        self.0 & (1 << arm as u8) != 0
    }
}

/// Why a step was not done. No message names a page.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// A file or argument is not as it must be.
    Input(&'static str),
    /// There are too few of these to fill the list.
    TooFew(&'static str),
    /// The order of the steps, or a rule of the review, forbids it.
    Refused(&'static str),
    /// The snapshot does not load.
    Load(String),
    /// The methods failed.
    Methods(MakeError),
    /// The code, toolchain, rules or snapshot is not the frozen one.
    Freeze(FreezeError),
    /// The log forbids it, or git failed.
    Log(LedgerError),
    /// Too few bootstrap replicates.
    Stats(crate::stats::Error),
    /// Reading or writing a file.
    Io(PathBuf, std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input(why) => f.write_str(why),
            Self::TooFew(what) => write!(f, "there are too few {what}"),
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Load(e) => write!(f, "the snapshot does not load: {e}"),
            Self::Methods(e) => e.fmt(f),
            Self::Freeze(e) => e.fmt(f),
            Self::Log(e) => e.fmt(f),
            Self::Stats(e) => e.fmt(f),
            Self::Io(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

impl From<MakeError> for Error {
    fn from(e: MakeError) -> Self {
        Self::Methods(e)
    }
}

impl From<FreezeError> for Error {
    fn from(e: FreezeError) -> Self {
        Self::Freeze(e)
    }
}

impl From<LedgerError> for Error {
    fn from(e: LedgerError) -> Self {
        Self::Log(e)
    }
}

impl From<crate::stats::Error> for Error {
    fn from(e: crate::stats::Error) -> Self {
        Self::Stats(e)
    }
}
