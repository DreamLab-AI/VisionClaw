//! `vault verify`: whether each page stamped as reviewed carries a stamp the
//! estate's rule can stand on
//! (VisionClaw ADR-2234).
//!
//! The rule: a shared fact changes only when an applied change cites a
//! human-signed decision (kind 31403) bound to an agent-signed proposal (kind
//! 31402). `vault apply` writes that citation into the page as a `verified`
//! stamp. This module reads it back. For every page in scope (one that
//! carries a stamp citing a decision, or did in any commit, or that the corpus
//! roster reads as human-reviewed) the page's latest decision stamp must be:
//!
//! * **well-formed** ([`DecisionStamp::well_formed`]): decider, decision,
//!   proposal, case, base, whole-page digest and ontomark's binding, each in
//!   its form;
//! * **the page's** ([`DecisionStamp::matches_page`]): the page's bytes are
//!   the bytes the stamp attests ([`crate::apply::page_digest`], the one
//!   digest `vault propose`, `vault apply` and this check share), so nothing
//!   changed after the stamp was written;
//! * **a human's**: the decider is a human principal of the corpus roster
//!   (`ontology/attribution.yaml`), and the stamp is not marked "no human
//!   signer";
//! * and, when an [`EventCheck`] is given (the forum, or a directory of signed
//!   events; `vault` built with `--features apply`), **backed by the signed
//!   events**: the decision exists, verifies, is by a human roster key, is in
//!   force, and is bound to the cited proposal, whose digest commits to the
//!   stamp's base;
//! * and then **what was signed**: the signed change, made again to the page it
//!   was made to, gives this page byte for byte. The digests in the stamp use
//!   no key, so anybody who can edit the page can recompute them; this
//!   comparison is what ties the content to the signature.
//!
//! The page that change was made to is then checked in the same way, and so
//! back to the page as it was before its first reviewed change, its creation,
//! or a change whose diff showed its signer the whole page. A hand edit between
//! two signed changes is found there, whatever was done to its stamps. Last,
//! every review git history holds of the page ([`PageHistory::reviews`]) must
//! be on it, unless its decision was overturned: taking a stamp away, or
//! putting an earlier version back, does not make a page unreviewed. When that
//! history cannot be read to its beginning, no page is called verified or
//! unreviewed ([`Verdict::HistoryUnread`]).
//!
//! [`exit_code`] is what the command line says of a whole run. `vault apply`
//! makes the same check ([`check_before_writing`]) before it writes.
//!
//! What this cannot show is stated in `crates/vault/README.md` ("What this
//! proves, and what it does not").

use std::path::Path;

use crate::apply::{
    apply_promotion, change_is_left, decision_stamps, shows_whole_page, Citation, DecisionStamp,
    PAGE_ABSENT,
};
use crate::okf::{Actor, Status};
use crate::page::Page;
use crate::promotion::PromotionState;
use crate::proposal::PatchProposal;
use crate::roster::Roster;

/// What `vault verify` concluded about one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The signed events the stamp cites were fetched and verified (`source`
    /// says from where), and the page is what the signed change gives.
    Verified {
        /// Where the events came from.
        source: String,
    },
    /// The signed events back the stamp, but the page the change was made to
    /// was not found, so whether this page is what was signed is unknown. The
    /// content may have been edited by hand.
    ContentUnproven {
        /// Where the events came from.
        source: String,
        /// The checkout is a shallow clone, which may be all that is wrong.
        shallow: bool,
    },
    /// Git history holds a signed change to this page that still stands and is
    /// not on it: the page was put back to an earlier version, or a stamp was
    /// taken away.
    Superseded {
        /// That change's decision.
        by: String,
    },
    /// The git history could not be read, or not to its beginning, so a signed
    /// change that is missing from the page would not be seen: the page may
    /// have been put back to an earlier version, or have lost its stamps.
    HistoryUnread(Reason),
    /// The forum could not be asked, or has not settled: nothing is known.
    /// Ask again.
    NotChecked(Reason),
    /// The forum, or the directory of events, was read and does not hold the
    /// events a stamp cites: lost, or never there.
    EventsMissing(Reason),
    /// A signer is not on a roster this check needs, so whether a person signed
    /// cannot be said (a person who has left, or a roster that is missing).
    SignerUnknown {
        /// Who, and which roster.
        reason: Reason,
        /// Everything else was checked and stands: only the corpus roster does
        /// not list the signer.
        content_proven: bool,
    },
    /// The stamp is consistent with the page and the roster; its events were
    /// not checked. A claim, not yet established.
    UnverifiableOffline {
        /// A decision git history holds for this page that is not on it.
        missing: Option<String>,
    },
    /// No stamp of the page, nor any review in its git history that stands,
    /// says anybody reviewed it.
    NotReviewed,
    /// The stamp cannot stand: the reason.
    Invalid(Reason),
}

/// Why a stamp cannot stand, in the parts that may be shown of a public page,
/// of a private one, and only when private names are asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// The kind of fault: says nothing about the page.
    pub kind: &'static str,
    /// The detail, which may quote the page or its path.
    pub detail: String,
    /// Another page's name, when that is part of the reason.
    pub other_page: Option<String>,
}

impl Reason {
    /// A reason of `kind` with its `detail`.
    pub fn new(kind: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            other_page: None,
        }
    }

    /// The reason as it may be printed for a page that is `public`, or any
    /// page when `show_private`.
    #[must_use]
    pub fn shown(&self, public: bool, show_private: bool) -> String {
        let mut out = self.kind.to_owned();
        if (public || show_private) && !self.detail.is_empty() {
            out = format!("{out}: {}", self.detail);
        } else if !self.detail.is_empty() {
            out.push_str(" (--show-private says more)");
        }
        match &self.other_page {
            Some(page) if show_private => format!("{out} (`{page}`)"),
            _ => out,
        }
    }
}

impl Verdict {
    /// The verdict's label: `VERIFIED`, `CONTENT UNPROVEN`, `SUPERSEDED`,
    /// `HISTORY NOT READ`, `NOT CHECKED`, `EVENTS MISSING`, `SIGNER UNKNOWN`,
    /// `UNVERIFIABLE OFFLINE`, `NOT REVIEWED` or `INVALID`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Verified { .. } => VERIFIED,
            Self::ContentUnproven { .. } => "CONTENT UNPROVEN",
            Self::Superseded { .. } => "SUPERSEDED",
            Self::HistoryUnread(_) => "HISTORY NOT READ",
            Self::NotChecked(_) => "NOT CHECKED",
            Self::EventsMissing(_) => "EVENTS MISSING",
            Self::SignerUnknown { .. } => "SIGNER UNKNOWN",
            Self::UnverifiableOffline { .. } => "UNVERIFIABLE OFFLINE",
            Self::NotReviewed => "NOT REVIEWED",
            Self::Invalid(_) => "INVALID",
        }
    }

    /// What this verdict alone makes [`exit_code`]; 0 only for `VERIFIED`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Verified { .. } => 0,
            Self::NotChecked(_) => 3,
            Self::Invalid(_) => 10,
            Self::Superseded { .. } => 11,
            Self::ContentUnproven { shallow: false, .. } => 12,
            Self::ContentUnproven { shallow: true, .. } => 13,
            Self::UnverifiableOffline { .. } => 14,
            Self::SignerUnknown { .. } => 17,
            Self::EventsMissing(_) => 18,
            Self::NotReviewed => 19,
            Self::HistoryUnread(_) => 20,
        }
    }

    /// The reason, for the verdicts that give one.
    #[must_use]
    pub fn reason(&self) -> Option<&Reason> {
        match self {
            Self::Invalid(r)
            | Self::HistoryUnread(r)
            | Self::NotChecked(r)
            | Self::EventsMissing(r)
            | Self::SignerUnknown { reason: r, .. } => Some(r),
            _ => None,
        }
    }
}

/// The exit status of `vault verify`: 0 only when at least one page was
/// checked, every one is `VERIFIED`, and no page is `status: stable` with no
/// review stamp (`unreviewed`, 15). 16 is nothing to check. Of several, the
/// first in the order 10, 11, 18, 17, 12, 13, 20, 3, 14, 19, 15, 16. (1 is a run that could not
/// be made and 2 a command refused, as for every subcommand.)
#[must_use]
pub fn exit_code(reports: &[PageReport], unreviewed: usize) -> u8 {
    const WORST_FIRST: [u8; 10] = [10, 11, 18, 17, 12, 13, 20, 3, 14, 19];
    WORST_FIRST
        .into_iter()
        .find(|code| reports.iter().any(|r| r.verdict.exit_code() == *code))
        .unwrap_or(match (unreviewed, reports.is_empty()) {
            (0, false) => 0,
            (0, true) => 16,
            _ => 15,
        })
}

/// One page's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageReport {
    /// The page id.
    pub id: String,
    /// Whether the page is public under the vault's rules (a private page's
    /// name is printed only when asked).
    pub public: bool,
    /// The verdict.
    pub verdict: Verdict,
}

/// The signed events behind a stamp, checked: what the page must be made from.
#[derive(Debug, Clone, PartialEq)]
pub struct Backing {
    /// Where the events came from.
    pub source: String,
    /// The proposal the human was shown.
    pub proposal: PatchProposal,
    /// What `vault apply` cites for it.
    pub citation: Citation,
}

/// Why an [`EventCheck`] does not back a stamp.
#[derive(Debug, Clone, PartialEq)]
pub enum NotBacked {
    /// The events say otherwise.
    Refuted(Reason),
    /// The decision was a person's and answered this change, and is no longer
    /// in force.
    Overturned(Reason, Box<Backing>),
    /// The events were looked for and are not held.
    Missing(Reason),
    /// A signer is not on the list of who may decide.
    SignerUnknown(Reason),
    /// The events could not be read, so they say nothing.
    Unanswered(Reason),
}

/// A check of the signed events a stamp cites.
pub trait EventCheck {
    /// Check `stamp`, a decision stamp of page `page_id`.
    ///
    /// # Errors
    /// Why the events do not back the stamp.
    fn check(&mut self, page_id: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked>;
}

/// What is known of the pages as they were ([`crate::history::GitHistory`]).
pub trait PageHistory {
    /// The text `page` had when its [`crate::apply::page_digest`] was `base`,
    /// if it can be found.
    fn prior(&mut self, page: &Page, base: &str) -> Option<String>;

    /// Whether the page's history has been cut off.
    fn shallow(&mut self, page: &Page) -> bool;

    /// Every decision stamp `page` has carried in any version known.
    ///
    /// # Errors
    /// Why the versions could not be read, or not all of them: what they held
    /// is then unknown, which is not the same as none.
    fn reviews(&mut self, page: &Page) -> Result<Vec<DecisionStamp>, String>;
}

/// A page file that cannot be read as a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The page id its path gives.
    pub id: String,
    /// Why.
    pub detail: String,
}

/// Every page of the vault at `dir`, and every file there that should be one
/// and cannot be read: one bad page does not stop the others being checked.
///
/// # Errors
/// When `dir` cannot be walked.
pub fn load_pages(dir: &Path) -> Result<(Vec<Page>, Vec<Unreadable>), String> {
    let walk = crate::page::walk_vault_root(dir)
        .map_err(|e| format!("the vault cannot be walked: {e}"))?;
    let (mut pages, mut unreadable) = (Vec::new(), Vec::new());
    for path in walk.files {
        let rel = path.strip_prefix(dir).unwrap_or(&path).to_path_buf();
        let id = rel.with_extension("").to_string_lossy().replace('\\', "/");
        let page = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| Page::parse(&path, rel, id.clone(), &text).map_err(|e| e.to_string()));
        match page {
            Ok(page) => pages.push(page),
            Err(detail) => unreadable.push(Unreadable { id, detail }),
        }
    }
    Ok((pages, unreadable))
}

/// How many of `pages` are stable, as the vault reads `status` (in any letter
/// case), and not in scope: no stamp cites a decision or reads as a human's
/// review, now or in git history.
#[must_use]
pub fn stable_without_review(
    pages: &[Page],
    roster: &Roster,
    history: &mut dyn PageHistory,
) -> usize {
    pages
        .iter()
        .filter(|p| p.okf().status == Some(Status::Stable))
        .filter(|p| !in_scope(p, roster, history))
        .count()
}

/// Whether `page` is in scope: it carries a stamp citing a decision, the roster
/// reads it as human-reviewed, or git history holds a review of it. A history
/// that cannot be read puts no page in scope; each that is, or that is named,
/// is then [`Verdict::HistoryUnread`] at best.
fn in_scope(page: &Page, roster: &Roster, history: &mut dyn PageHistory) -> bool {
    page.okf()
        .verified
        .iter()
        .any(|s| s.extensions.contains_key("decision"))
        || PromotionState::of(&page.okf(), roster) == PromotionState::HumanReviewed
        || history.reviews(page).is_ok_and(|r| !r.is_empty())
}

/// The label of [`Verdict::Verified`].
pub const VERIFIED: &str = "VERIFIED";

/// The kind of [`Verdict::Invalid`] for a page whose only review stamps cite no
/// decision: nothing the governed path wrote.
pub const UNGOVERNED_REVIEW: &str =
    "it reads as reviewed, but no stamp cites a decision (a hand-written or pre-governance review stamp)";
/// The kind for a page with a change no person signed.
pub const NO_HUMAN_SIGNER: &str =
    "a change to it was applied with no human signer (--allow-no-human-signer)";
/// The kind for a page that keeps a change whose decision was overturned.
pub const KEEPS_OVERTURNED: &str = "it keeps a change whose decision was overturned";

/// The verdict on one page, offline unless `events` is given.
pub fn verify_page(
    page: &Page,
    roster: &Roster,
    history: &mut dyn PageHistory,
    events: Option<&mut (dyn EventCheck + '_)>,
) -> Verdict {
    judge(page, None, roster, history, events)
}

/// The verdict on `page` before a signed change turns it into `after`: as
/// [`verify_page`], but an overturned change counts only when `after` would
/// still hold it, so that a signed change can take it out.
pub fn check_before_writing(
    page: &Page,
    after: &str,
    roster: &Roster,
    history: &mut dyn PageHistory,
    events: &mut (dyn EventCheck + '_),
) -> Verdict {
    judge(page, Some(after), roster, history, Some(events))
}

/// What a change whose diff shows the whole of `page` would do to the signed
/// changes git history or the page holds, when `after` is what it gives. The
/// signer sees every line, but no line says that a person has rejected it, or
/// that a signed correction is missing.
///
/// `Ok` is the decisions that stand and are not on the page, for the proposal
/// to name.
///
/// # Errors
/// The verdict that stops the change: it would keep one whose decision was
/// overturned ([`KEEPS_OVERTURNED`]), or this could not be asked.
pub fn dropped_by_whole_page(
    page: &Page,
    after: &str,
    history: &mut dyn PageHistory,
    events: &mut (dyn EventCheck + '_),
) -> Result<Vec<String>, Verdict> {
    let own = decision_stamps(&page.source).unwrap_or_default();
    let known = history.reviews(page).map_err(|why| {
        Verdict::HistoryUnread(Reason::new("its git history could not be read", why))
    })?;
    let gone = known
        .into_iter()
        .filter(|r| !own.iter().any(|s| s.case == r.case));
    let mut dropped = Vec::new();
    for (stamp, on_page) in own
        .iter()
        .cloned()
        .map(|s| (s, true))
        .chain(gone.map(|s| (s, false)))
    {
        match events.check(&page.id, &stamp) {
            Ok(_) if !on_page => dropped.push(stamp.decision),
            Err(NotBacked::Overturned(reason, was)) => {
                // Lines a later decision put there are that decision's.
                let later = !on_page && own.iter().any(|s| s.at >= was.citation.decision_signed_at);
                let kept = |text: &str| change_is_left(text, &was.proposal);
                if !later && kept(after) && kept(&page.source) {
                    return Err(Verdict::Invalid(Reason::new(
                        KEEPS_OVERTURNED,
                        reason.detail,
                    )));
                }
            }
            Err(NotBacked::Unanswered(reason)) => return Err(Verdict::NotChecked(reason)),
            // The page's own verdict says so.
            Ok(_)
            | Err(NotBacked::Refuted(_) | NotBacked::Missing(_) | NotBacked::SignerUnknown(_)) => {}
        }
    }
    dropped.sort();
    dropped.dedup();
    Ok(dropped)
}

/// The latest of `versions` (texts `page` has had, each with a stamp it
/// matches) that is what its signed changes made it: its latest decision, and
/// the text. One a later signed change is missing from is taken only when there
/// is no other. Without `events`, the latest by its own stamp.
pub fn last_proven_version(
    page: &Page,
    versions: Vec<String>,
    roster: &Roster,
    history: &mut dyn PageHistory,
    mut events: Option<&mut (dyn EventCheck + '_)>,
) -> Option<(String, String)> {
    let mut versions: Vec<(DecisionStamp, String)> = versions
        .into_iter()
        .filter_map(|text| Some((decision_stamps(&text).ok()?.pop()?, text)))
        .collect();
    versions.sort_by(|a, b| b.0.at.cmp(&a.0.at));
    let mut superseded = None;
    for (stamp, text) in versions {
        let found = Some((stamp.decision, text.clone()));
        let Some(events) = events.as_deref_mut() else {
            return found;
        };
        let Ok(then) = Page::parse(&page.path, &page.rel_path, &page.id, &text) else {
            continue;
        };
        match verify_page(&then, roster, history, Some(events)) {
            Verdict::Verified { .. }
            | Verdict::SignerUnknown {
                content_proven: true,
                ..
            } => return found,
            Verdict::Superseded { .. } if superseded.is_none() => superseded = found,
            _ => {}
        }
    }
    superseded
}

/// What a signer is told of `now`, the page as it is, against `last`
/// ([`last_proven_version`]): what it is compared with, and every line taken
/// from (`-`) or added to (`+`) it since. `asked` is whether the signed events
/// were asked for. `vault propose` writes both down, and `vault apply` makes
/// them again.
#[must_use]
pub fn changed_since(
    last: Option<&(String, String)>,
    now: &str,
    asked: bool,
) -> (String, Vec<String>) {
    let Some((decision, then)) = last else {
        return (
            "nothing: git history holds no version of this page that signed changes made".into(),
            Vec::new(),
        );
    };
    let kind = if asked {
        "the last version that signed changes made"
    } else {
        "the last version whose own stamp matches it (its signed events were not asked for)"
    };
    let changed = similar::TextDiff::from_lines(then.as_str(), now)
        .iter_all_changes()
        .filter(|c| c.tag() != similar::ChangeTag::Equal)
        .map(|c| format!("{}{}", c.tag(), c.value().trim_end_matches('\n')))
        .collect();
    (format!("{kind}, by decision {decision}"), changed)
}

/// What can be said of `stamp`, the latest decision stamp of `text`, without
/// its events: whether the corpus roster lists its decider.
fn check_offline(text: &str, stamp: &DecisionStamp, roster: &Roster) -> Result<bool, Reason> {
    stamp
        .well_formed()
        .map_err(|e| Reason::new("its latest decision stamp is malformed", e))?;
    stamp
        .matches_page(text)
        .map_err(|e| Reason::new("it changed after its latest decision stamp was written", e))?;
    if stamp.no_human_signer {
        return Err(Reason::new(NO_HUMAN_SIGNER, String::new()));
    }
    let decider = stamp
        .by
        .strip_prefix(crate::principal::DID_NOSTR)
        .unwrap_or(&stamp.by);
    let decider = Actor::Did(decider.to_owned());
    if roster.is_human(&decider) {
        return Ok(true);
    }
    match roster.resolve(&decider) {
        None => Ok(false),
        Some(_) => Err(Reason::new(
            "its decider is not a human principal of the corpus roster",
            stamp.by.clone(),
        )),
    }
}

/// Why a page's own events do not back it, as its verdict.
fn unbacked(why: NotBacked) -> Verdict {
    match why {
        NotBacked::Refuted(reason) | NotBacked::Overturned(reason, _) => Verdict::Invalid(reason),
        NotBacked::Missing(reason) => Verdict::EventsMissing(reason),
        NotBacked::SignerUnknown(reason) => Verdict::SignerUnknown {
            reason,
            content_proven: false,
        },
        NotBacked::Unanswered(reason) => Verdict::NotChecked(reason),
    }
}

fn judge(
    page: &Page,
    after: Option<&str>,
    roster: &Roster,
    history: &mut dyn PageHistory,
    events: Option<&mut (dyn EventCheck + '_)>,
) -> Verdict {
    let invalid = |kind: &'static str, detail: String| Verdict::Invalid(Reason::new(kind, detail));
    let own = match decision_stamps(&page.source) {
        Ok(stamps) => stamps,
        Err(e) => return invalid("its stamps cannot be read", e),
    };
    let (reviews, unread) = match history.reviews(page) {
        Ok(reviews) => (reviews, None),
        Err(why) => (
            Vec::new(),
            Some(Reason::new("its git history could not be read", why)),
        ),
    };
    let missing: Vec<DecisionStamp> = reviews
        .into_iter()
        .filter(|r| !own.iter().any(|s| s.case == r.case))
        .collect();
    let mut unlisted: Option<Reason> = None;
    if let Some(stamp) = own.last() {
        match check_offline(&page.source, stamp, roster) {
            Ok(true) => {}
            Ok(false) => unlisted = Some(not_listed(roster, stamp)),
            Err(reason) => return Verdict::Invalid(reason),
        }
    }
    let Some(events) = events else {
        let first = missing.first().map(|s| s.decision.clone());
        return match unlisted {
            Some(reason) => Verdict::SignerUnknown {
                reason,
                content_proven: false,
            },
            None if own.is_empty() && first.is_none() => match unread {
                Some(reason) => Verdict::HistoryUnread(reason),
                None => unreviewed(page, roster),
            },
            None => Verdict::UnverifiableOffline { missing: first },
        };
    };

    // Back from the page through each signed change to the one before it.
    let mut source = String::new();
    // Every version since, with what is about to be written: a change that is
    // missing from one of them was taken out.
    let mut since: Vec<String> = after.map(str::to_owned).into_iter().collect();
    // When the oldest link's signer saw the whole page.
    let mut seen_whole: Option<String> = None;
    let mut text = page.source.clone();
    let mut latest = true;
    while let Some(stamp) = decision_stamps(&text).unwrap_or_default().pop() {
        let earlier = |reason: Reason| {
            Verdict::Invalid(if latest || reason.kind == NO_HUMAN_SIGNER {
                reason
            } else {
                Reason {
                    kind: "an earlier version it was made from cannot stand",
                    detail: format!("{}: {}", reason.kind, reason.detail),
                    other_page: reason.other_page,
                }
            })
        };
        match check_offline(&text, &stamp, roster) {
            Ok(true) => {}
            Ok(false) => {
                unlisted.get_or_insert_with(|| not_listed(roster, &stamp));
            }
            Err(reason) => return earlier(reason),
        }
        since.push(text.clone());
        let backing = match events.check(&page.id, &stamp) {
            Ok(backing) => backing,
            Err(NotBacked::Overturned(reason, backing)) => {
                if latest && after.is_none() {
                    return Verdict::Invalid(reason);
                }
                if since.iter().all(|v| change_is_left(v, &backing.proposal)) {
                    return invalid(KEEPS_OVERTURNED, reason.detail);
                }
                *backing
            }
            Err(NotBacked::Refuted(reason)) => return earlier(reason),
            Err(other) => return unbacked(other),
        };
        if latest {
            source.clone_from(&backing.source);
        }
        // The signed change, made again to the page it was made to.
        let prior = match backing.proposal.base.as_deref() {
            Some(PAGE_ABSENT) => None,
            base => match base.and_then(|b| history.prior(page, b)) {
                Some(prior) => Some(prior),
                None => {
                    let shallow = history.shallow(page);
                    // Not found in a history that cannot be read is not "not there".
                    return match unread {
                        Some(reason) if !shallow => Verdict::HistoryUnread(reason),
                        _ => Verdict::ContentUnproven {
                            source: backing.source,
                            shallow,
                        },
                    };
                }
            },
        };
        match replay(&page.id, prior.as_deref(), &backing, roster) {
            Ok(texts) if texts.contains(&text) => {}
            Ok(_) => {
                return earlier(Reason::new(
                    "it is not what the signed change gives: its content was edited, and the stamp's digests made to match",
                    String::new(),
                ))
            }
            Err(refusal) => {
                return earlier(Reason::new(
                    "the signed change cannot be made again to the page it was made to",
                    refusal.to_string(),
                ))
            }
        }
        match prior {
            Some(prior) if !shows_whole_page(&prior, &backing.proposal) => text = prior,
            _ => {
                seen_whole = Some(backing.citation.decision_signed_at);
                break;
            }
        }
        latest = false;
    }

    // Every review the history holds is on the page, or was overturned. When it
    // cannot be read, a page put back to an earlier version would pass.
    if let Some(reason) = unread {
        return Verdict::HistoryUnread(reason);
    }
    let written = after.unwrap_or(&page.source);
    for stamp in missing {
        if let Err(e) = stamp.well_formed() {
            // Its events cannot be asked for. Behind a change whose signer saw
            // the whole page it no longer matters.
            if seen_whole.is_some() {
                continue;
            }
            return invalid(
                "git history holds a decision stamp of it that is malformed, and the page no longer carries it",
                e,
            );
        }
        let before_whole = |b: &Backing| {
            seen_whole
                .as_deref()
                .is_some_and(|at| b.citation.decision_signed_at.as_str() < at)
        };
        match events.check(&page.id, &stamp) {
            Ok(backing) if before_whole(&backing) => {}
            Ok(_) => return Verdict::Superseded { by: stamp.decision },
            Err(NotBacked::Refuted(_)) => {}
            Err(NotBacked::Overturned(reason, backing)) => {
                // Lines a later decision put there are that decision's.
                let later = own
                    .iter()
                    .any(|s| s.at >= backing.citation.decision_signed_at);
                // A change taken out of the page and put to a person again is in
                // the diff that person signs.
                let kept = |text: &str| change_is_left(text, &backing.proposal);
                if !later && kept(written) && kept(&page.source) {
                    return invalid(KEEPS_OVERTURNED, reason.detail);
                }
            }
            Err(other) => return unbacked(other),
        }
    }
    match unlisted {
        Some(reason) => Verdict::SignerUnknown {
            reason,
            content_proven: true,
        },
        None if own.is_empty() => unreviewed(page, roster),
        None => Verdict::Verified { source },
    }
}

/// What the change `backing` was signed for gives when made to `prior`: under
/// the roster as it is, and as it was when everybody who decided a change to
/// this page was on it.
fn replay(
    page_id: &str,
    prior: Option<&str>,
    backing: &Backing,
    roster: &Roster,
) -> Result<Vec<String>, crate::apply::ApplyRefusal> {
    let now = roster.clone().with_human(&backing.citation.decider);
    let then = decision_stamps(prior.unwrap_or_default())
        .unwrap_or_default()
        .iter()
        .filter(|s| !s.no_human_signer)
        .fold(now.clone(), |r, s| r.with_human(&s.by));
    [now, then]
        .iter()
        .map(|r| {
            apply_promotion(page_id, prior, &backing.proposal, &backing.citation, r).map(|a| a.text)
        })
        .collect()
}

/// The verdict on a page no signed decision was ever applied to.
fn unreviewed(page: &Page, roster: &Roster) -> Verdict {
    if PromotionState::of(&page.okf(), roster) == PromotionState::HumanReviewed {
        Verdict::Invalid(Reason::new(UNGOVERNED_REVIEW, String::new()))
    } else {
        Verdict::NotReviewed
    }
}

fn not_listed(roster: &Roster, stamp: &DecisionStamp) -> Reason {
    let kind = if roster.is_empty() {
        "the corpus roster (ontology/attribution.yaml) is missing or lists nobody"
    } else {
        "the corpus roster does not list its decider (a person who has left it, or a key it never held)"
    };
    Reason::new(kind, stamp.by.clone())
}

/// Verify `pages` (every page in scope when `only` is empty, else exactly
/// the pages named, in scope or not: a named page nobody reviewed is reported
/// so rather than skipped). Each of `unreadable` is one invalid
/// page.
///
/// # Errors
/// A page named in `only` that the vault does not hold.
pub fn verify_pages<'a>(
    pages: impl IntoIterator<Item = &'a Page>,
    unreadable: &[Unreadable],
    only: &[String],
    roster: &Roster,
    is_public: impl Fn(&Page) -> bool,
    history: &mut dyn PageHistory,
    mut events: Option<&mut (dyn EventCheck + '_)>,
) -> Result<Vec<PageReport>, String> {
    let pages: Vec<&Page> = pages.into_iter().collect();
    let held =
        |id: &String| pages.iter().any(|p| p.id == *id) || unreadable.iter().any(|u| u.id == *id);
    if let Some(missing) = only.iter().find(|id| !held(id)) {
        return Err(format!("the vault holds no page `{missing}`"));
    }
    let mut out: Vec<PageReport> = unreadable
        .iter()
        .filter(|u| only.is_empty() || only.contains(&u.id))
        .map(|u| PageReport {
            id: u.id.clone(),
            // Whether it is public cannot be read either.
            public: false,
            verdict: Verdict::Invalid(Reason::new("the page cannot be read", u.detail.clone())),
        })
        .collect();
    for page in pages {
        let named = only.iter().any(|id| *id == page.id);
        if !(named || only.is_empty() && in_scope(page, roster, history)) {
            continue;
        }
        let verdict = match events.as_mut() {
            Some(e) => verify_page(page, roster, history, Some(&mut **e)),
            None => verify_page(page, roster, history, None),
        };
        out.push(PageReport {
            id: page.id.clone(),
            public: is_public(page),
            verdict,
        });
    }
    Ok(out)
}

/// How a page is named in output: its id when public or when `show_private`,
/// else `private:<first 12 hex of the SHA-256 of its id>`, which the operator
/// can match by running again with `--show-private`.
#[must_use]
pub fn display_name(report: &PageReport, show_private: bool) -> String {
    use sha2::Digest as _;
    if report.public || show_private {
        report.id.clone()
    } else {
        let h = hex::encode(sha2::Sha256::digest(report.id.as_bytes()));
        format!("private:{}", &h[..12])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::{case_id_for, page_digest};
    use crate::proposal::Level;

    const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";

    fn roster() -> Roster {
        Roster::from_yaml_str(&format!(
            "principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"
        ))
    }

    fn page(text: &str) -> Page {
        Page::parse("Golden.md", "Golden.md", "Golden", text).unwrap()
    }

    fn backing(decider: &str) -> Backing {
        let diff = "--- a/Golden\n+++ b/Golden\n@@ -1,5 +1,5 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n body\n";
        let proposal = PatchProposal::new(
            Level::Content,
            "urn:x:golden",
            "Golden",
            "h",
            diff,
            vec![],
            "process:vault/1.0",
            "g",
            "2027-01-01T00:00:00Z",
        )
        .with_base(page_digest(Some(BEFORE)));
        let citation = Citation {
            case_id: case_id_for(&proposal),
            proposal_event_id: "a".repeat(64),
            proposal_signed_at: "2026-12-20T10:00:00Z".into(),
            decision_event_id: "b".repeat(64),
            decision_signed_at: "2026-12-21T10:00:00Z".into(),
            decider: decider.into(),
            human: true,
        };
        Backing {
            source: "events".into(),
            proposal,
            citation,
        }
    }

    fn applied(decider: &str) -> String {
        let b = backing(decider);
        apply_promotion("Golden", Some(BEFORE), &b.proposal, &b.citation, &roster())
            .unwrap()
            .text
    }

    /// The answers to give: for the latest stamp, for a review only git
    /// history holds, and the prior page.
    struct Fixed(
        Result<Backing, NotBacked>,
        Option<Result<Backing, NotBacked>>,
    );
    impl EventCheck for Fixed {
        fn check(&mut self, _: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
            if stamp.decision == later() {
                self.1.clone().unwrap()
            } else {
                self.0.clone()
            }
        }
    }

    /// A page's history: the prior page, and the reviews it held.
    #[derive(Default, Clone)]
    struct Past(Option<&'static str>, Vec<DecisionStamp>);
    impl PageHistory for Past {
        fn prior(&mut self, _: &Page, base: &str) -> Option<String> {
            assert_eq!(base, page_digest(Some(BEFORE)));
            self.0.map(str::to_owned)
        }
        fn shallow(&mut self, _: &Page) -> bool {
            true
        }
        fn reviews(&mut self, _: &Page) -> Result<Vec<DecisionStamp>, String> {
            Ok(self.1.clone())
        }
    }

    fn later() -> String {
        "c".repeat(64)
    }

    /// A review of the page that is not on it.
    fn gone() -> DecisionStamp {
        let mut stamp = decision_stamps(&applied(HUMAN)).unwrap().pop().unwrap();
        stamp.decision = later();
        stamp.case = Some(format!("vault-{}", "d".repeat(64)));
        stamp
    }

    /// Each verdict: offline, with the events and the prior page, with the
    /// events alone, and with events that do not back the stamp.
    #[test]
    fn each_verdict() {
        let text = applied(HUMAN);
        let text = page(&text);
        let source = "events".to_owned();
        let verified = Verdict::Verified {
            source: source.clone(),
        };
        let ask = |answer, past: Past| {
            verify_page(
                &text,
                &roster(),
                &mut past.clone(),
                Some(&mut Fixed(answer, None)),
            )
        };
        let offline = |past: Past| verify_page(&text, &roster(), &mut past.clone(), None);
        assert_eq!(
            offline(Past::default()),
            Verdict::UnverifiableOffline { missing: None }
        );
        assert_eq!(
            offline(Past(None, vec![gone()])),
            Verdict::UnverifiableOffline {
                missing: Some(later())
            }
        );
        let known = || Past(Some(BEFORE), vec![]);
        assert_eq!(ask(Ok(backing(HUMAN)), known()), verified);
        assert_eq!(
            ask(Ok(backing(HUMAN)), Past::default()),
            Verdict::ContentUnproven {
                source,
                shallow: true
            }
        );
        let why = Reason::new("no", "the decision is not in force");
        let overturned = || NotBacked::Overturned(why.clone(), Box::new(backing(HUMAN)));
        for (answer, expected) in [
            (
                NotBacked::Refuted(why.clone()),
                Verdict::Invalid(why.clone()),
            ),
            (overturned(), Verdict::Invalid(why.clone())),
            (
                NotBacked::Unanswered(why.clone()),
                Verdict::NotChecked(why.clone()),
            ),
            (
                NotBacked::Missing(why.clone()),
                Verdict::EventsMissing(why.clone()),
            ),
            (
                NotBacked::SignerUnknown(why.clone()),
                Verdict::SignerUnknown {
                    reason: why.clone(),
                    content_proven: false,
                },
            ),
        ] {
            assert_eq!(ask(Err(answer), known()), expected);
        }
        // A review the page no longer carries counts while it stands, and the
        // page is not verified while that cannot be said. This page's own
        // signer saw the whole of it, so a review from before then does not.
        let mut before = backing(HUMAN);
        before.citation.decision_signed_at = "2026-12-21T09:00:00Z".into();
        for (answer, expected) in [
            (Ok(backing(HUMAN)), Verdict::Superseded { by: later() }),
            (Ok(before), verified.clone()),
            (Err(NotBacked::Refuted(why.clone())), verified.clone()),
            (Err(overturned()), verified),
            (
                Err(NotBacked::Unanswered(why.clone())),
                Verdict::NotChecked(why.clone()),
            ),
            (
                Err(NotBacked::Missing(why.clone())),
                Verdict::EventsMissing(why.clone()),
            ),
        ] {
            let mut events = Fixed(Ok(backing(HUMAN)), Some(answer));
            let mut past = Past(Some(BEFORE), vec![gone()]);
            assert_eq!(
                verify_page(&text, &roster(), &mut past, Some(&mut events)),
                expected
            );
        }
    }

    /// A page whose stamps are gone is not a page nobody reviewed, however
    /// they went; one whose review was overturned and taken out is.
    #[test]
    fn a_page_is_unreviewed_only_when_its_history_holds_no_review() {
        let bare = page(BEFORE);
        let why = Reason::new("no", "");
        let ask = |reviews: Vec<DecisionStamp>, answer| {
            let mut events = Fixed(Err(NotBacked::Refuted(why.clone())), Some(answer));
            verify_page(
                &bare,
                &roster(),
                &mut Past(None, reviews),
                Some(&mut events),
            )
        };
        assert_eq!(ask(vec![], Ok(backing(HUMAN))), Verdict::NotReviewed);
        assert_eq!(
            ask(vec![gone()], Ok(backing(HUMAN))),
            Verdict::Superseded { by: later() }
        );
        let overturned = NotBacked::Overturned(why.clone(), Box::new(backing(HUMAN)));
        assert_eq!(
            ask(vec![gone()], Err(overturned.clone())),
            Verdict::NotReviewed
        );
        let mut malformed = gone();
        malformed.case = None;
        assert!(
            matches!(ask(vec![malformed], Ok(backing(HUMAN))), Verdict::Invalid(w) if w.kind.contains("malformed"))
        );
        // The overturned change is still in the page, its stamp taken away.
        let kept = page("---\ntype: Class\nquality: 0.55\n---\nbody\n");
        let mut events = Fixed(Err(NotBacked::Refuted(why)), Some(Err(overturned)));
        let verdict = verify_page(
            &kept,
            &roster(),
            &mut Past(None, vec![gone()]),
            Some(&mut events),
        );
        assert!(matches!(verdict, Verdict::Invalid(w) if w.kind == KEEPS_OVERTURNED));
    }

    /// A signer the corpus roster no longer lists: the content is still
    /// compared, and an edit is still found.
    #[test]
    fn a_signer_who_left_the_roster_is_unknown_and_an_edit_is_still_invalid() {
        let text = applied(HUMAN);
        for (roster, kind) in [
            (Roster::default(), "missing or lists nobody"),
            (
                Roster::default().with_human(&"e".repeat(64)),
                "does not list its decider",
            ),
        ] {
            let ask = |text: &str| {
                let mut events = Fixed(Ok(backing(HUMAN)), None);
                verify_page(
                    &page(text),
                    &roster,
                    &mut Past(Some(BEFORE), vec![]),
                    Some(&mut events),
                )
            };
            let Verdict::SignerUnknown {
                reason,
                content_proven: true,
            } = ask(&text)
            else {
                panic!("{:?}", ask(&text))
            };
            assert!(reason.kind.contains(kind), "{reason:?}");
            assert!(matches!(
                ask(&text.replace("body", "edited")),
                Verdict::Invalid(_)
            ));
        }
        let agent = Roster::from_yaml_str(&format!(
            "principals:\n  - did: did:nostr:{HUMAN}\n    label: x\n    kind: agent\n"
        ));
        let verdict = verify_page(&page(&text), &agent, &mut Past::default(), None);
        assert!(matches!(verdict, Verdict::Invalid(w) if w.kind.contains("not a human principal")));
    }

    /// A line of changes to one page, each made to a version git history holds.
    #[derive(Default)]
    struct Line {
        texts: Vec<String>,
        backed: Vec<Result<Backing, NotBacked>>,
    }
    impl Line {
        /// Sign `from` → `to`, one line of it, as change `n`; the page it gives.
        fn sign(&mut self, n: u8, from: &str, old: &str, new: &str) -> String {
            let at = from.lines().position(|l| l == old).unwrap() + 1;
            let diff =
                format!("--- a/Golden\n+++ b/Golden\n@@ -{at},1 +{at},1 @@\n-{old}\n+{new}\n");
            let proposal = PatchProposal::new(
                Level::Content,
                "urn:x:golden",
                "Golden",
                "h",
                diff,
                vec![],
                "process:vault/1.0",
                "g",
                "2027-01-01T00:00:00Z",
            )
            .with_base(page_digest(Some(from)));
            let citation = Citation {
                case_id: case_id_for(&proposal),
                proposal_event_id: format!("{n}").repeat(64),
                proposal_signed_at: format!("2026-12-2{n}T10:00:00Z"),
                decision_event_id: format!("{n}").repeat(64),
                decision_signed_at: format!("2026-12-2{n}T11:00:00Z"),
                decider: HUMAN.into(),
                human: true,
            };
            let text = apply_promotion("Golden", Some(from), &proposal, &citation, &roster())
                .unwrap()
                .text;
            self.texts.extend([from.to_owned(), text.clone()]);
            self.backed.push(Ok(Backing {
                source: "events".into(),
                proposal,
                citation,
            }));
            text
        }
        fn overturn(&mut self, n: usize) {
            let was = self.backed[n].clone().unwrap();
            self.backed[n] = Err(NotBacked::Overturned(Reason::new("no", ""), Box::new(was)));
        }
        fn verify(&self, text: &str) -> Verdict {
            struct Texts(Vec<String>);
            impl PageHistory for Texts {
                fn prior(&mut self, _: &Page, base: &str) -> Option<String> {
                    self.0
                        .iter()
                        .find(|t| page_digest(Some(t.as_str())) == base)
                        .cloned()
                }
                fn shallow(&mut self, _: &Page) -> bool {
                    false
                }
                fn reviews(&mut self, _: &Page) -> Result<Vec<DecisionStamp>, String> {
                    Ok(self
                        .0
                        .iter()
                        .flat_map(|t| decision_stamps(t).unwrap())
                        .collect())
                }
            }
            struct Events<'a>(&'a [Result<Backing, NotBacked>]);
            impl EventCheck for Events<'_> {
                fn check(&mut self, _: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
                    let of = |b: &Backing| b.citation.decision_event_id == stamp.decision;
                    let found = self.0.iter().find(|r| match r {
                        Ok(b) => of(b),
                        Err(NotBacked::Overturned(_, b)) => of(b),
                        Err(_) => false,
                    });
                    found
                        .cloned()
                        .unwrap_or(Err(NotBacked::Missing(Reason::new("none", ""))))
                }
            }
            verify_page(
                &page(text),
                &roster(),
                &mut Texts(self.texts.clone()),
                Some(&mut Events(&self.backed)),
            )
        }
    }

    const LONG: &str = "---\ntype: Class\nquality: 0.35\n---\none\ntwo\nthree\n";

    /// Recompute both digests of the page's last stamp, as any editor can.
    fn restamp(text: &str) -> String {
        let stamp = decision_stamps(text).unwrap().pop().unwrap();
        let doc = crate::header_edit::document(text);
        let content =
            ontomark_parse::certification::content_digest(&doc, "verified", None).unwrap();
        let text = text
            .replace(stamp.content_digest.as_deref().unwrap(), &content)
            .replace(
                stamp.page_digest.as_deref().unwrap(),
                crate::apply::PAGE_DIGEST_PLACEHOLDER,
            );
        let digest = page_digest(Some(&text));
        text.replace(crate::apply::PAGE_DIGEST_PLACEHOLDER, &digest)
    }

    /// Every signed change is checked, back to the page as it was before the
    /// first: an edit between two of them is found, though the last one
    /// replays and every stamp matches its page.
    #[test]
    fn an_edit_between_two_signed_changes_is_found() {
        let mut line = Line::default();
        let first = line.sign(1, LONG, "quality: 0.35", "quality: 0.55");
        let second = line.sign(2, &first, "quality: 0.55", "quality: 0.65");
        assert!(matches!(line.verify(&second), Verdict::Verified { .. }));

        let mut line = Line::default();
        let first = line.sign(1, LONG, "quality: 0.35", "quality: 0.55");
        let edited = restamp(&first.replace("three", "an invented claim"));
        let second = line.sign(2, &edited, "quality: 0.55", "quality: 0.65");
        let verdict = line.verify(&second);
        assert!(
            matches!(&verdict, Verdict::Invalid(w) if w.kind.contains("earlier version")),
            "{verdict:?}"
        );
    }

    /// An earlier change overturned since: the page stands once a later signed
    /// change has taken it out, and not while it keeps it.
    #[test]
    fn an_overturned_change_beneath_must_have_been_taken_out() {
        let mut line = Line::default();
        let first = line.sign(1, LONG, "three", "a claim");
        let kept = line.sign(2, &first, "quality: 0.35", "quality: 0.55");
        let out = line.sign(3, &kept, "a claim", "three");
        line.overturn(0);
        assert!(
            matches!(line.verify(&out), Verdict::Verified { .. }),
            "{:?}",
            line.verify(&out)
        );
        line.texts.truncate(4);
        let verdict = line.verify(&kept);
        assert!(
            matches!(&verdict, Verdict::Invalid(w) if w.kind == KEEPS_OVERTURNED),
            "{verdict:?}"
        );
    }

    /// `status` is read as the vault reads it, in any letter case.
    #[test]
    fn every_spelling_of_stable_is_counted() {
        let pages = ["stable", "Stable", "STABLE", "draft"]
            .map(|s| page(&format!("---\nstatus: {s}\n---\nx\n")));
        assert_eq!(
            stable_without_review(&pages, &roster(), &mut Past::default()),
            3
        );
    }

    /// Every condition has its own exit code, the worst one wins, and 0 is
    /// only for a run in which every page checked is verified.
    #[test]
    fn exit_codes() {
        let report = |verdict: Verdict| PageReport {
            id: "Golden".into(),
            public: true,
            verdict,
        };
        let why = || Reason::new("no", "");
        let source = String::new;
        let worst_first = [
            (Verdict::Invalid(why()), 10),
            (Verdict::Superseded { by: String::new() }, 11),
            (Verdict::EventsMissing(why()), 18),
            (
                Verdict::SignerUnknown {
                    reason: why(),
                    content_proven: true,
                },
                17,
            ),
            (
                Verdict::ContentUnproven {
                    source: source(),
                    shallow: false,
                },
                12,
            ),
            (
                Verdict::ContentUnproven {
                    source: source(),
                    shallow: true,
                },
                13,
            ),
            (Verdict::HistoryUnread(why()), 20),
            (Verdict::NotChecked(why()), 3),
            (Verdict::UnverifiableOffline { missing: None }, 14),
            (Verdict::NotReviewed, 19),
        ];
        let verified = report(Verdict::Verified { source: source() });
        let mut all = vec![verified.clone()];
        for (verdict, code) in worst_first.into_iter().rev() {
            assert_eq!(
                exit_code(&[verified.clone(), report(verdict.clone())], 1),
                code
            );
            all.push(report(verdict));
            assert_eq!(exit_code(&all, 0), code);
        }
        assert_eq!(exit_code(&[verified.clone()], 0), 0);
        assert_eq!(exit_code(&[verified], 1), 15);
        assert_eq!(exit_code(&[], 1), 15);
        assert_eq!(exit_code(&[], 0), 16);
    }

    /// What a reason shows of a private page, and of another page.
    #[test]
    fn a_reason_names_a_private_page_only_when_asked() {
        let mut reason = Reason::new("it is wrong", "see /vault/Secret.md");
        reason.other_page = Some("Hidden".into());
        assert_eq!(
            reason.shown(false, false),
            "it is wrong (--show-private says more)"
        );
        assert_eq!(
            reason.shown(true, false),
            "it is wrong: see /vault/Secret.md"
        );
        assert_eq!(
            reason.shown(false, true),
            "it is wrong: see /vault/Secret.md (`Hidden`)"
        );
    }

    /// A page edited after its stamp, a hand-written review stamp, and a
    /// stamp that names a decision but nothing else, are INVALID offline.
    #[test]
    fn stamps_that_cannot_stand_are_invalid_offline() {
        let edited = applied(HUMAN).replace("body", "body, edited later");
        assert!(
            matches!(verify_page(&page(&edited), &roster(), &mut Past::default(), None), Verdict::Invalid(w) if w.kind.contains("changed after"))
        );
        let hand = format!("---\ntype: Class\nstatus: stable\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        assert!(
            matches!(verify_page(&page(&hand), &roster(), &mut Past::default(), None), Verdict::Invalid(w) if w.kind.contains("cites a decision"))
        );
        let forged = format!("---\ntype: Class\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n  decision: {}\n---\nbody\n", "b".repeat(64));
        assert!(
            matches!(verify_page(&page(&forged), &roster(), &mut Past::default(), None), Verdict::Invalid(w) if w.kind.contains("malformed"))
        );
        // In scope: the reviewed pages and the pages citing a decision; an
        // unreviewed page is skipped unless named.
        let pages = [
            page(&applied(HUMAN)),
            Page::parse("Other.md", "Other.md", "Other", BEFORE).unwrap(),
        ];
        let all = verify_pages(
            &pages,
            &[],
            &[],
            &roster(),
            |_| false,
            &mut Past::default(),
            None,
        )
        .unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(display_name(&all[0], false).len(), "private:".len() + 12);
        assert_eq!(display_name(&all[0], true), "Golden");
        let named = verify_pages(
            &pages,
            &[],
            &["Other".to_owned()],
            &roster(),
            |_| true,
            &mut Past::default(),
            None,
        )
        .unwrap();
        assert_eq!(named[0].verdict, Verdict::NotReviewed);
        assert!(verify_pages(
            &pages,
            &[],
            &["Missing".to_owned()],
            &roster(),
            |_| true,
            &mut Past::default(),
            None
        )
        .is_err());
    }
}
