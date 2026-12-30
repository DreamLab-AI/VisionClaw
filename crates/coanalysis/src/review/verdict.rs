//! Answers, the file a reviewer hands back, and what two answers make of an item
//! (`PROTOCOL-BLIND-REVIEW.md` sections 6 and 8).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::draw::Shown;
use super::pack::Pack;
use super::Error;

/// The answers to "Should a link between these two be recorded?".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// Right, and a source outside the corpus states it: level D3.
    KnownElsewhere,
    /// Right, without such a source: level D4.
    RightNoSource,
    /// True only because it follows from something else: level D2.
    Follows,
    /// Two names of one thing.
    SameThing,
    /// No particular relation, or a false one.
    Wrong,
    /// Cannot tell.
    CannotTell,
}

impl Answer {
    /// Every answer.
    pub const ALL: [Self; 6] = [
        Self::KnownElsewhere,
        Self::RightNoSource,
        Self::Follows,
        Self::SameThing,
        Self::Wrong,
        Self::CannotTell,
    ];

    /// The answers offered: the first needs outside sources.
    #[must_use]
    pub fn offered(outside_sources: bool) -> Vec<Self> {
        let all = Self::ALL.into_iter();
        all.filter(|&a| outside_sources || a != Self::KnownElsewhere)
            .collect()
    }

    /// Whether the link is right in the reviewer's judgement.
    #[must_use]
    pub fn is_right(self) -> bool {
        matches!(self, Self::KnownElsewhere | Self::RightNoSource)
    }
}

/// One verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    /// The number of the item.
    pub number: usize,
    /// The answer.
    pub answer: Answer,
    /// The source that states the link; needed for [`Answer::KnownElsewhere`].
    #[serde(default)]
    pub source: String,
    /// Whether anything outside the pack was looked at.
    #[serde(default)]
    pub consulted: bool,
    /// The relation in a sentence, or any remark. May be empty.
    #[serde(default)]
    pub note: String,
    /// Seconds the item was open.
    #[serde(default)]
    pub seconds: u64,
    /// When the answer was given, as the reviewer's clock had it.
    #[serde(default)]
    pub at: String,
}

/// The file that the pack saves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filled {
    /// The question's name.
    pub format: String,
    /// The digest of the pack.
    pub pack: String,
    /// The reviewer's code.
    pub reviewer: String,
    /// The items as they were shown.
    pub items: Vec<Shown>,
    /// First verdicts, in the order given.
    pub verdicts: Vec<Verdict>,
    /// Later changes of mind, in the order given. The measures do not use them.
    pub revisions: Vec<Verdict>,
}

impl Filled {
    /// An empty one for a pack.
    #[must_use]
    pub fn of(pack: &Pack) -> Self {
        Self {
            format: pack.format.clone(),
            pack: pack.digest(),
            reviewer: pack.reviewer.clone(),
            items: pack.items.clone(),
            verdicts: Vec::new(),
            revisions: Vec::new(),
        }
    }

    /// Check a file against the pack it must be for, and against what the same
    /// reviewer handed in before.
    ///
    /// # Errors
    /// [`Error::Input`]: another pack, a changed item, an unknown or repeated
    /// number, an answer that was not offered, a source that is missing, a revision
    /// without a verdict, or a first verdict that is no longer what it was.
    pub fn check(&self, pack: &Pack, before: Option<&Self>) -> Result<(), Error> {
        let refuse = |why| Err(Error::Input(why));
        if self.format != pack.format || self.reviewer != pack.reviewer {
            return refuse("the answers are for another reviewer or review");
        }
        if self.pack != pack.digest() || self.items != pack.items {
            return refuse("the items are not those of the pack that was given out");
        }
        let first = self.first();
        if first.len() != self.verdicts.len() {
            return refuse("an item has two first verdicts");
        }
        for verdict in self.verdicts.iter().chain(&self.revisions) {
            if !pack.items.iter().any(|item| item.number == verdict.number) {
                return refuse("a verdict is on an item that is not in the pack");
            }
            if !pack.answers.contains(&verdict.answer) {
                return refuse("an answer was not among those offered");
            }
            if verdict.answer == Answer::KnownElsewhere && verdict.source.trim().is_empty() {
                return refuse("an answer that names a source has none");
            }
        }
        if self
            .revisions
            .iter()
            .any(|r| !first.contains_key(&r.number))
        {
            return refuse("a revision has no first verdict");
        }
        let kept = |old: &Verdict| first.get(&old.number) == Some(&old);
        if before.is_some_and(|before| !before.verdicts.iter().all(kept)) {
            return refuse("a first verdict that was handed in before is missing or changed");
        }
        Ok(())
    }

    /// The first verdicts by item number.
    #[must_use]
    pub fn first(&self) -> BTreeMap<usize, &Verdict> {
        self.verdicts.iter().map(|v| (v.number, v)).collect()
    }
}

/// What the two first verdicts make of an item. Whenever the two do not agree that
/// the link is right, it is not valid: no third person decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// Both say right and at least one names a source: D3.
    Confirmed,
    /// Both say right and neither names a source: D4.
    Unconfirmed,
    /// Both say that it only follows from something else: D2.
    Follows,
    /// Anything else.
    NotValid,
    /// A verdict is missing.
    Missing,
}

impl Outcome {
    /// Every outcome.
    pub const ALL: [Self; 5] = [
        Self::Confirmed,
        Self::Unconfirmed,
        Self::Follows,
        Self::NotValid,
        Self::Missing,
    ];

    /// From the two answers.
    #[must_use]
    pub fn of(answers: [Option<Answer>; 2]) -> Self {
        let [Some(a), Some(b)] = answers else {
            return Self::Missing;
        };
        match (a, b) {
            _ if a.is_right() && b.is_right() => {
                if a == Answer::KnownElsewhere || b == Answer::KnownElsewhere {
                    Self::Confirmed
                } else {
                    Self::Unconfirmed
                }
            }
            (Answer::Follows, Answer::Follows) => Self::Follows,
            _ => Self::NotValid,
        }
    }

    /// Whether it counts as valid. Where outside sources are not allowed nothing
    /// can be confirmed, and the judgement alone counts.
    #[must_use]
    pub fn is_valid(self, outside_sources: bool) -> bool {
        self == Self::Confirmed || (!outside_sources && self == Self::Unconfirmed)
    }
}

#[cfg(test)]
mod tests {
    use super::Answer::{CannotTell, Follows, KnownElsewhere, RightNoSource, Wrong};
    use super::*;

    #[test]
    fn disagreement_is_never_valid() {
        let of = |a, b| Outcome::of([Some(a), Some(b)]);
        assert_eq!(of(KnownElsewhere, RightNoSource), Outcome::Confirmed);
        assert_eq!(of(RightNoSource, RightNoSource), Outcome::Unconfirmed);
        assert_eq!(of(Follows, Follows), Outcome::Follows);
        for other in [Follows, Answer::SameThing, Wrong, CannotTell] {
            assert_eq!(of(KnownElsewhere, other), Outcome::NotValid);
            assert_eq!(of(other, KnownElsewhere), Outcome::NotValid);
        }
        assert_eq!(Outcome::of([Some(KnownElsewhere), None]), Outcome::Missing);
        assert!(!Outcome::Unconfirmed.is_valid(true));
        assert!(Outcome::Unconfirmed.is_valid(false));
    }
}
