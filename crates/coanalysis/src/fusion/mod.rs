//! The kit of the fusion test (`PROTOCOL-FUSION.md`, a draft): is a list made from two
//! simple methods better, as it is served, than the list of the better of the two?
//!
//! Recorded links are hidden in rounds; every list is made again without them; and what
//! counts is how many of the hidden links each list serves among its first places. It is
//! a test of recovery. No person judges anything, and nothing is promoted by it.
//!
//! * [`rank`] is the one fused rule.
//! * [`serve`] places the hidden links into rounds and cuts the served lists.
//! * [`recovery`] draws the links, checks them and scores the lists.
//! * [`measure`] has gains, their intervals, the labels and the marks.
//! * [`report`] is what is published.
//! * [`flow`] puts the steps in order and lets them happen once; [`freeze`] says what
//!   must not change on the way.
//! * [`power`] and [`synthetic`] try all of it on made-up data.
//!
//! The candidate pool is part of [`crate::bundle`]. The seed, the list of pairs seen
//! before and the public log are those of [`crate::screen`].

pub mod flow;
pub mod freeze;
pub mod measure;
pub mod power;
pub mod rank;
pub mod recovery;
pub mod report;
pub mod serve;
pub mod synthetic;

use serde::{Deserialize, Serialize};

use crate::run::screen_log::Registration;

/// The question of the log, and the first part of the seed text.
pub const QUESTION: &str = "coanalysis-fusion-1";

/// What every output of the test says first.
pub const HEADLINE: &str = "Development test. Rules written before the run; not a \
preregistered study. Recovery of hidden recorded links. No person judged anything, no \
new link was found, and nothing is promoted by it.";

/// Its rules, branch and public files.
pub const REGISTRATION: Registration = Registration {
    rules: "crates/coanalysis/PROTOCOL-FUSION.md",
    branch: "coanalysis/fusion-test",
    results: "crates/coanalysis/results/coanalysis-fusion-1",
    log: "crates/coanalysis/results/coanalysis-fusion-1/fusion-runs.jsonl",
    freeze: "crates/coanalysis/results/coanalysis-fusion-1/fusion-freeze.json",
    tests: "crates/coanalysis/results/coanalysis-fusion-1/fusion-synthetic-tests.md",
};

/// The name of its report, `.json` and `.md` aside.
pub const REPORT: &str = "fusion-report";

/// How many lists there are.
pub const LISTS: usize = 8;

/// The fused lists: that of the registered comparison, then one that is only reported.
pub const FUSED: [List; 2] = [List::SnKw, List::SnTs];

/// One way to order the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum List {
    /// Number of links, the simplest method.
    #[serde(rename = "NL")]
    Nl,
    /// Shared neighbours.
    #[serde(rename = "SN")]
    Sn,
    /// Keyword search.
    #[serde(rename = "KW")]
    Kw,
    /// Text similarity.
    #[serde(rename = "TS")]
    Ts,
    /// SN and KW fused ([`rank`]): the primary list.
    #[serde(rename = "SN+KW")]
    SnKw,
    /// SN and TS fused: reported without a label.
    #[serde(rename = "SN+TS")]
    SnTs,
    /// SN, with KW only to order its ties. A control without a label.
    #[serde(rename = "SN, ties by KW")]
    SnThenKw,
    /// KW, with SN only to order its ties. A control without a label.
    #[serde(rename = "KW, ties by SN")]
    KwThenSn,
}

impl List {
    /// Every list.
    pub const ALL: [Self; LISTS] = [
        Self::Nl,
        Self::Sn,
        Self::Kw,
        Self::Ts,
        Self::SnKw,
        Self::SnTs,
        Self::SnThenKw,
        Self::KwThenSn,
    ];
    /// The lists of one method.
    pub const SINGLE: [Self; 4] = [Self::Nl, Self::Sn, Self::Kw, Self::Ts];

    /// As printed.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nl => "NL",
            Self::Sn => "SN",
            Self::Kw => "KW",
            Self::Ts => "TS",
            Self::SnKw => "SN+KW",
            Self::SnTs => "SN+TS",
            Self::SnThenKw => "SN, ties by KW",
            Self::KwThenSn => "KW, ties by SN",
        }
    }

    /// The place of a single method in [`crate::methods::NAMES`].
    #[must_use]
    pub fn method(self) -> Option<usize> {
        crate::methods::NAMES.iter().position(|n| *n == self.name())
    }

    /// The two parts of a fused list.
    #[must_use]
    pub fn parts(self) -> Option<[Self; 2]> {
        match self {
            Self::SnKw => Some([Self::Sn, Self::Kw]),
            Self::SnTs => Some([Self::Sn, Self::Ts]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_list_has_its_place_and_name() {
        for (at, list) in List::ALL.into_iter().enumerate() {
            assert_eq!(list as usize, at);
            assert_eq!(serde_json::to_value(list).unwrap(), list.name());
            assert_eq!(list.method().is_some(), List::SINGLE.contains(&list));
        }
        assert_eq!(List::Kw.method(), Some(3));
    }
}
