//! The promotion state machine (PRD §3.3).
//!
//! ```text
//! draft ──propose──► machine-confirmed ──approve(human)──► human-reviewed
//!   ▲                      │                                    │
//!   └──────expire──────────┘                                    │
//!                                                          demote(human)
//!                                                               ▼
//!                                                          deprecated
//! ```
//!
//! Two rules make this worth being a type rather than a convention:
//!
//! 1. **A blocker is not an opinion.** Whelk inconsistency, a subclass cycle, a
//!    relation contradiction or a vocabulary violation *prevents* a transition;
//!    it is never something a human can wave through (decision Q6).
//! 2. **Only a human promotes.** [`Transition::Approve`] and
//!    [`Transition::Demote`] require a signer the roster says is human
//!    ([`Roster::is_human`]); a process stamp can reach `machine-confirmed` and
//!    no further (decision Q7).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::okf::{Actor, OkfBlock, Stamp, Status};
use crate::roster::Roster;

/// Where a page sits in the governance loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PromotionState {
    /// Authored or proposed; no attestation at all.
    Draft,
    /// Attested by a process or agent, awaiting a human.
    MachineConfirmed,
    /// Attested by a human; this is what `status: stable` means.
    HumanReviewed,
    /// Withdrawn.
    Deprecated,
}

impl PromotionState {
    /// The kebab-case name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::MachineConfirmed => "machine-confirmed",
            Self::HumanReviewed => "human-reviewed",
            Self::Deprecated => "deprecated",
        }
    }

    /// The `status` a page in this state must carry.
    #[must_use]
    pub fn status(self) -> Status {
        match self {
            Self::Draft | Self::MachineConfirmed => Status::Draft,
            Self::HumanReviewed => Status::Stable,
            Self::Deprecated => Status::Deprecated,
        }
    }

    /// Read the state off a page's OKF block.
    ///
    /// `deprecated` wins outright; otherwise a human attestation means
    /// `human-reviewed`, any other attestation means `machine-confirmed`, and
    /// nothing means `draft`. `status: stable` without any attestation is
    /// reported as `draft` — the attestation, not the label, is the evidence.
    ///
    /// An attestation is a human's when `roster` resolves its key to a principal
    /// of kind human (ruling B8).
    #[must_use]
    pub fn of(okf: &OkfBlock, roster: &Roster) -> Self {
        if okf.status == Some(Status::Deprecated) {
            return Self::Deprecated;
        }
        if okf.is_human_verified(roster) {
            Self::HumanReviewed
        } else if okf.verified.is_empty() {
            Self::Draft
        } else {
            Self::MachineConfirmed
        }
    }
}

impl fmt::Display for PromotionState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A move through the state machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "transition")]
pub enum Transition {
    /// `vault propose`: a process attests the page.
    Propose {
        /// The proposing process or agent.
        by: Actor,
        /// ISO-8601 instant.
        at: String,
    },
    /// A human 31403 `Promote`.
    Approve {
        /// Must be human in the roster.
        by: Actor,
        /// ISO-8601 instant.
        at: String,
    },
    /// A human 31403 `Demote`.
    Demote {
        /// Must be human in the roster.
        by: Actor,
        /// ISO-8601 instant.
        at: String,
    },
    /// The proposal's `stale_after` passed with no response.
    Expire,
}

impl Transition {
    /// The actor driving this transition, when there is one.
    #[must_use]
    pub fn actor(&self) -> Option<&Actor> {
        match self {
            Self::Propose { by, .. } | Self::Approve { by, .. } | Self::Demote { by, .. } => {
                Some(by)
            }
            Self::Expire => None,
        }
    }
}

/// The blocker for an amendment that would change an existing page's resource IRI
/// (`resource` is immutable). Emitted by `vault propose` into posted proposals.
pub const RESOURCE_IMMUTABLE: &str = "RESOURCE_IMMUTABLE";

/// Older names still accepted for a blocker code, each with the code it means. This is the
/// one place an alias lives: the corpus vocabulary's `validation.blockers` still says
/// `RESOURCE_MUTATED`, and reading it through [`canonical_blocker_code`] gives the code the
/// producer emits.
pub const BLOCKER_CODE_ALIASES: &[(&str, &str)] = &[("RESOURCE_MUTATED", RESOURCE_IMMUTABLE)];

/// The canonical form of a blocker `code`: its alias target when it is an older name
/// ([`BLOCKER_CODE_ALIASES`]), else `code` itself.
///
/// ```
/// use vault_core::promotion::{canonical_blocker_code, RESOURCE_IMMUTABLE};
/// assert_eq!(canonical_blocker_code("RESOURCE_MUTATED"), RESOURCE_IMMUTABLE);
/// assert_eq!(canonical_blocker_code("SUBCLASS_CYCLE"), "SUBCLASS_CYCLE");
/// ```
#[must_use]
pub fn canonical_blocker_code(code: &str) -> &str {
    BLOCKER_CODE_ALIASES
        .iter()
        .find(|(alias, _)| *alias == code)
        .map_or(code, |(_, canonical)| canonical)
}

/// A machine-checkable reason a transition cannot happen.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Blocker {
    /// A stable code, e.g. `SUBCLASS_CYCLE` or `WHELK_INCONSISTENT`.
    pub code: String,
    /// One line a human can act on.
    pub detail: String,
}

impl Blocker {
    /// Build a blocker.
    #[must_use]
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Blocker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code, self.detail)
    }
}

/// Why a transition was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PromotionError {
    /// The machine has no such edge from the current state.
    #[error("cannot {transition} from {from}")]
    IllegalTransition {
        /// Where the page is.
        from: PromotionState,
        /// What was attempted.
        transition: &'static str,
    },
    /// A process or agent tried to do a human's job.
    #[error("{actor} is not human; only a human can {transition}")]
    NotHuman {
        /// The offending actor.
        actor: String,
        /// What was attempted.
        transition: &'static str,
    },
    /// One or more automatic blockers are outstanding.
    #[error("blocked: {}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    Blocked(Vec<Blocker>),
}

/// The effect of a successful transition: the new state, and the attestation
/// (if any) to append to `verified`.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The resulting state.
    pub state: PromotionState,
    /// The stamp to append to `verified`, if the transition produced one.
    pub stamp: Option<Stamp>,
    /// The `status` the page must now carry.
    pub status: Status,
}

/// Apply `transition` to `from`, refusing on an illegal edge, a non-human
/// signer, or any outstanding `blockers`. A signer is human only if `roster`
/// resolves its key to a principal of kind human; an organisation, an unknown
/// key, an agent and a process are not.
///
/// Blockers are checked **first and unconditionally**: no transition, not even
/// an expiry, proceeds while the graph is known-broken.
///
/// # Errors
/// [`PromotionError`] describing exactly which of the three rules failed.
///
/// # Examples
///
/// ```
/// use vault_core::okf::{Actor, Status};
/// use vault_core::promotion::{apply, PromotionState, Transition};
/// use vault_core::roster::Roster;
///
/// const KEY: &str = "did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
/// let roster = Roster::from_yaml_str(&format!(
///     "principals:\n  - did: {KEY}\n    label: owner\n    kind: human\n"
/// ));
/// let human: Actor = KEY.parse().unwrap();
/// let out = apply(
///     PromotionState::MachineConfirmed,
///     &Transition::Approve { by: human.clone(), at: "2026-09-22T00:00:00Z".into() },
///     &[],
///     &roster,
/// ).unwrap();
/// assert_eq!(out.state, PromotionState::HumanReviewed);
/// assert_eq!(out.status, Status::Stable);
/// assert_eq!(out.stamp.unwrap().by, human);
/// ```
pub fn apply(
    from: PromotionState,
    transition: &Transition,
    blockers: &[Blocker],
    roster: &Roster,
) -> Result<Outcome, PromotionError> {
    if !blockers.is_empty() {
        return Err(PromotionError::Blocked(blockers.to_vec()));
    }

    let require_human = |by: &Actor, name: &'static str| -> Result<(), PromotionError> {
        if roster.is_human(by) {
            Ok(())
        } else {
            Err(PromotionError::NotHuman {
                actor: by.as_string(),
                transition: name,
            })
        }
    };

    let state = match (from, transition) {
        (PromotionState::Draft, Transition::Propose { by, at }) => {
            if roster.is_human(by) {
                return Err(PromotionError::IllegalTransition {
                    from,
                    transition: "propose as a human (use approve)",
                });
            }
            return Ok(Outcome {
                state: PromotionState::MachineConfirmed,
                stamp: Some(Stamp::new(by.clone(), at.clone())),
                status: Status::Draft,
            });
        }
        (
            PromotionState::MachineConfirmed | PromotionState::Deprecated,
            Transition::Approve { by, at },
        ) => {
            require_human(by, "approve")?;
            return Ok(Outcome {
                state: PromotionState::HumanReviewed,
                stamp: Some(Stamp::new(by.clone(), at.clone())),
                status: Status::Stable,
            });
        }
        (PromotionState::HumanReviewed, Transition::Demote { by, .. })
        | (PromotionState::MachineConfirmed, Transition::Demote { by, .. }) => {
            require_human(by, "demote")?;
            PromotionState::Deprecated
        }
        (PromotionState::MachineConfirmed, Transition::Expire) => PromotionState::Draft,
        (from, t) => {
            return Err(PromotionError::IllegalTransition {
                from,
                transition: match t {
                    Transition::Propose { .. } => "propose",
                    Transition::Approve { .. } => "approve",
                    Transition::Demote { .. } => "demote",
                    Transition::Expire => "expire",
                },
            })
        }
    };

    Ok(Outcome {
        state,
        stamp: None,
        status: state.status(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontmatter::Frontmatter;

    fn human() -> Actor {
        did(B41)
    }

    fn process() -> Actor {
        Actor::Process {
            name: "vault".into(),
            version: "1.0".into(),
        }
    }

    const NOW: &str = "2026-09-22T00:00:00Z";

    #[test]
    fn state_is_read_from_attestations_not_from_the_label() {
        let fm = Frontmatter::parse("status: stable\n").unwrap();
        assert_eq!(
            PromotionState::of(&OkfBlock::from_frontmatter(&fm), &roster()),
            PromotionState::Draft
        );
        let fm = Frontmatter::parse(
            "status: stable\nverified: [{ by: 'did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a', at: 2026-01-01T00:00:00Z }]\n",
        )
        .unwrap();
        assert_eq!(
            PromotionState::of(&OkfBlock::from_frontmatter(&fm), &roster()),
            PromotionState::HumanReviewed
        );
    }

    #[test]
    fn deprecated_wins_over_any_attestation() {
        let fm = Frontmatter::parse(
            "status: deprecated\nverified: [{ by: 'did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a', at: 2026-01-01T00:00:00Z }]\n",
        )
        .unwrap();
        assert_eq!(
            PromotionState::of(&OkfBlock::from_frontmatter(&fm), &roster()),
            PromotionState::Deprecated
        );
    }

    #[test]
    fn propose_moves_draft_to_machine_confirmed() {
        let out = apply(
            PromotionState::Draft,
            &Transition::Propose {
                by: process(),
                at: NOW.into(),
            },
            &[],
            &roster(),
        )
        .unwrap();
        assert_eq!(out.state, PromotionState::MachineConfirmed);
        assert_eq!(out.status, Status::Draft);
        assert_eq!(out.stamp.unwrap().by, process());
    }

    #[test]
    fn a_process_cannot_approve() {
        let err = apply(
            PromotionState::MachineConfirmed,
            &Transition::Approve {
                by: process(),
                at: NOW.into(),
            },
            &[],
            &roster(),
        )
        .unwrap_err();
        assert!(matches!(err, PromotionError::NotHuman { .. }));
    }

    #[test]
    fn blockers_refuse_every_transition() {
        let blockers = vec![Blocker::new("SUBCLASS_CYCLE", "A -> B -> A")];
        for t in [
            Transition::Propose {
                by: process(),
                at: NOW.into(),
            },
            Transition::Approve {
                by: human(),
                at: NOW.into(),
            },
            Transition::Expire,
        ] {
            let err =
                apply(PromotionState::MachineConfirmed, &t, &blockers, &roster()).unwrap_err();
            assert!(matches!(err, PromotionError::Blocked(_)), "{err}");
        }
    }

    #[test]
    fn expiry_returns_a_proposal_to_draft() {
        let out = apply(
            PromotionState::MachineConfirmed,
            &Transition::Expire,
            &[],
            &roster(),
        )
        .unwrap();
        assert_eq!(out.state, PromotionState::Draft);
        assert!(out.stamp.is_none());
    }

    #[test]
    fn demote_requires_a_human_and_reaches_deprecated() {
        let out = apply(
            PromotionState::HumanReviewed,
            &Transition::Demote {
                by: human(),
                at: NOW.into(),
            },
            &[],
            &roster(),
        )
        .unwrap();
        assert_eq!(out.state, PromotionState::Deprecated);
        assert_eq!(out.status, Status::Deprecated);
    }

    #[test]
    fn a_draft_cannot_be_approved_directly() {
        let err = apply(
            PromotionState::Draft,
            &Transition::Approve {
                by: human(),
                at: NOW.into(),
            },
            &[],
            &roster(),
        )
        .unwrap_err();
        assert!(matches!(err, PromotionError::IllegalTransition { .. }));
    }

    #[test]
    fn a_deprecated_page_can_be_reinstated_by_a_human() {
        let out = apply(
            PromotionState::Deprecated,
            &Transition::Approve {
                by: human(),
                at: NOW.into(),
            },
            &[],
            &roster(),
        )
        .unwrap();
        assert_eq!(out.state, PromotionState::HumanReviewed);
    }

    const B41: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const EA3: &str = "ea3d03d62a8eb3ce6364c0dd02f239a16fa22956a9f31626619f330361be9c00";

    fn roster() -> Roster {
        Roster::from_yaml_str(&format!(
            "principals:\n  - did: did:nostr:{B41}\n    label: jjohare\n    kind: human\n  - did: did:nostr:{EA3}\n    label: acme\n    kind: organisation\n"
        ))
    }

    fn did(hex: &str) -> Actor {
        format!("did:nostr:{hex}").parse().unwrap()
    }

    #[test]
    fn a_did_nostr_human_verified_page_reads_as_human_reviewed() {
        let fm = Frontmatter::parse(&format!(
            "status: stable\nverified: [{{ by: did:nostr:{B41}, at: 2026-11-02T00:00:00Z }}]\n"
        ))
        .unwrap();
        let okf = OkfBlock::from_frontmatter(&fm);
        assert_eq!(
            PromotionState::of(&okf, &roster()),
            PromotionState::HumanReviewed
        );
        assert_eq!(
            PromotionState::of(&okf, &Roster::default()),
            PromotionState::MachineConfirmed,
            "without the roster a did is not known to be human"
        );
    }

    #[test]
    fn a_did_nostr_human_approval_is_accepted_and_an_organisations_is_refused() {
        let approve = |by: Actor| Transition::Approve { by, at: NOW.into() };
        let out = apply(
            PromotionState::MachineConfirmed,
            &approve(did(B41)),
            &[],
            &roster(),
        )
        .unwrap();
        assert_eq!(out.state, PromotionState::HumanReviewed);
        assert_eq!(out.stamp.unwrap().by, did(B41));
        assert!(matches!(
            apply(
                PromotionState::MachineConfirmed,
                &approve(did(EA3)),
                &[],
                &roster()
            ),
            Err(PromotionError::NotHuman { .. })
        ));
        assert!(
            matches!(
                apply(
                    PromotionState::MachineConfirmed,
                    &approve(did(B41)),
                    &[],
                    &Roster::default()
                ),
                Err(PromotionError::NotHuman { .. })
            ),
            "a key no roster names is nobody's approval"
        );
    }

    #[test]
    fn a_did_nostr_human_cannot_propose_as_a_machine() {
        let propose = Transition::Propose {
            by: did(B41),
            at: NOW.into(),
        };
        assert!(matches!(
            apply(PromotionState::Draft, &propose, &[], &roster()),
            Err(PromotionError::IllegalTransition { .. })
        ));
    }
}
