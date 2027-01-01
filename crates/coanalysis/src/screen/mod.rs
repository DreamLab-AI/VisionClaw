//! The kit of the directional screen by language models
//! (`PROTOCOL-MODEL-SCREEN.md`). No person judges anything in it: two models are
//! asked about each pair, and what comes out says only whether a review by people is
//! worth their time.
//!
//! * [`draw`] chooses the pairs and mixes the arms; [`beacon`] gives the seed.
//! * [`seen`] has the pairs that no arm may hold.
//! * [`shown`] is all that a model is shown of a page.
//! * [`check`] looks at what is shown before any model is asked.
//! * [`calls`] writes one request per call and reads the answers.
//! * [`runner`] feeds requests to the `claude` program. The bin `model-caller` is
//!   built on it, and knows neither the key nor the snapshot.
//! * [`measure`] has gains, their intervals and the labels.
//! * [`report`] writes the public report.
//! * [`flow`] puts the steps in order and lets them happen once.
//! * [`freeze`] says what must not change between the tests and the result.
//! * [`synthetic`] and [`power`] try all of it on made-up data.

pub mod beacon;
pub mod calls;
pub mod check;
pub mod draw;
pub mod flow;
pub mod freeze;
pub mod measure;
mod own;
pub mod power;
pub mod report;
pub mod runner;
pub mod seen;
pub mod shown;
pub mod synthetic;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bundle::MakeError;
use crate::run::{FreezeError, LedgerError};

/// The question of the log, and the first part of the seed text.
pub const QUESTION: &str = "coanalysis-model-screen-1";

/// What every output of the screen says first.
pub const HEADLINE: &str = "Directional screen by language models. No person judged anything.";

/// Who made the screen, said at the head of every report and in the rules.
pub const AUTHORS: &str = "The rules, the code and the run are the work of language-model sessions \
of the same maker as the two models that judge, directed by the owner of the corpus. Those sessions \
had seen the results of the recovery test. The calls that judge are separate and are given none of \
that.";

/// Where a pair of the list comes from (section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arm {
    /// First by shared neighbours: the main comparison, as it reads links only.
    Sn,
    /// First by keyword search.
    Kw,
    /// First by text similarity.
    Ts,
    /// First by number of links, the simplest method.
    Nl,
    /// An unlinked pair drawn to match a recorded link.
    Random,
    /// A recorded link, hidden.
    KnownTrue,
}

impl Arm {
    /// Every arm.
    pub const ALL: [Self; 6] = [
        Self::Sn,
        Self::Kw,
        Self::Ts,
        Self::Nl,
        Self::Random,
        Self::KnownTrue,
    ];
    /// The methods that get a label.
    pub const METHODS: [Self; 3] = [Self::Sn, Self::Kw, Self::Ts];
    /// The arms that are lists, with their places in [`crate::methods::NAMES`].
    pub const LISTS: [(Self, usize); 4] =
        [(Self::Sn, 1), (Self::Kw, 3), (Self::Ts, 4), (Self::Nl, 0)];

    /// As the report prints it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sn => "SN",
            Self::Kw => "KW",
            Self::Ts => "TS",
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
    /// The order of the steps, or a rule of the screen, forbids it.
    Refused(&'static str),
    /// The snapshot does not load.
    Load(String),
    /// The methods failed.
    Methods(MakeError),
    /// The code, toolchain, rules or snapshot is not the frozen one.
    Freeze(FreezeError),
    /// The log forbids it, or git failed.
    Log(LedgerError),
    /// The beacon cannot be read, or its value does not hold.
    Beacon(String),
    /// The `claude` program could not be used, or gave a model more than the request.
    Model(String),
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
            Self::Beacon(why) => write!(f, "the beacon: {why}"),
            Self::Model(why) => write!(f, "the model program: {why}"),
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
