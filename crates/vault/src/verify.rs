//! `vault verify`: whether each page stamped as reviewed carries a stamp the
//! estate's rule can stand on
//! (VisionClaw ADR-2234).
//!
//! The rule: a shared fact changes only when an applied change cites a
//! human-signed decision (kind 31403) bound to an agent-signed proposal (kind
//! 31402). `vault apply` writes that citation into the page as a `verified`
//! stamp. This module reads it back. For every page in scope (one that
//! carries a stamp citing a decision, or that the corpus roster reads as
//! human-reviewed) the page's latest decision stamp must be:
//!
//! * **well-formed** ([`DecisionStamp::well_formed`]): decider, decision,
//!   proposal, case, base, whole-page digest and ontomark's binding, each in
//!   its form;
//! * **the page's** ([`DecisionStamp::matches_page`]): the page's bytes are
//!   the bytes the stamp attests ([`vault_core::apply::page_digest`], the one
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
//! The verdicts are [`Verdict::Verified`] (all of it),
//! [`Verdict::ContentUnproven`] (the signed events back the stamp, but the
//! prior page was not found, so the content was compared with nothing),
//! [`Verdict::Superseded`] (all of it, but git history holds a later change
//! made to exactly this page whose decision stands: the page was put back),
//! [`Verdict::NotChecked`] (the forum could not be asked),
//! [`Verdict::UnverifiableOffline`] (the stamp is consistent with the page
//! and the roster, but no events were checked: it is still only a claim) and
//! [`Verdict::Invalid`] (with the reason).
//!
//! [`exit_code`] is what the command line says of a whole run.
//!
//! `Verified` is about the latest signed change. What the page already held
//! before it is what the proposal's `base` was, whoever wrote that.

use std::path::Path;

use vault_core::apply::{apply_promotion, Citation, PAGE_ABSENT};
use vault_core::apply::{check_latest_stamp, DecisionStamp, StampFault};
use vault_core::page::Page;
use vault_core::promotion::PromotionState;
use vault_core::proposal::PatchProposal;
use vault_core::roster::Roster;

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
    /// The page is what a signed change gave, and a later change made to
    /// exactly this page was signed and still stands: the page was put back to
    /// an earlier version.
    Superseded {
        /// The later change's decision.
        by: String,
    },
    /// The forum could not be asked, or has not settled: nothing is known.
    /// Ask again.
    NotChecked(Reason),
    /// The stamp is consistent with the page and the roster; its events were
    /// not checked. A claim, not yet established.
    UnverifiableOffline,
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
    /// `NOT CHECKED`, `UNVERIFIABLE OFFLINE` or `INVALID`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Verified { .. } => "VERIFIED",
            Self::ContentUnproven { .. } => "CONTENT UNPROVEN",
            Self::Superseded { .. } => "SUPERSEDED",
            Self::NotChecked(_) => "NOT CHECKED",
            Self::UnverifiableOffline => "UNVERIFIABLE OFFLINE",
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
            Self::UnverifiableOffline => 14,
        }
    }
}

/// The exit status of `vault verify`: 0 only when at least one page was
/// checked, every one is `VERIFIED`, and no page is `status: stable` with no
/// review stamp (`unreviewed`, 15). 16 is nothing to check. Of several, the
/// first in the order 10, 11, 12, 13, 3, 14, 15, 16. (1 is a run that could not
/// be made and 2 a command refused, as for every subcommand.)
#[must_use]
pub fn exit_code(reports: &[PageReport], unreviewed: usize) -> u8 {
    const WORST_FIRST: [u8; 6] = [10, 11, 12, 13, 3, 14];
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotBacked {
    /// The events say otherwise.
    Refuted(Reason),
    /// The events could not be read, so they say nothing.
    Unanswered(Reason),
}

/// A check of the signed events a stamp cites, and the page's history.
pub trait EventCheck {
    /// Check `stamp`, a decision stamp of page `page_id`.
    ///
    /// # Errors
    /// Why the events do not back the stamp.
    fn check(&mut self, page_id: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked>;

    /// The text `page` had when its [`vault_core::apply::page_digest`] was
    /// `base`, if it can be found ([`crate::history::page_with_digest`]).
    fn prior(&mut self, page: &Page, base: &str) -> Option<String>;

    /// Whether the page's history has been cut off
    /// ([`crate::history::is_shallow`]).
    fn shallow(&mut self, page: &Page) -> bool;

    /// The stamps of later changes made to exactly this version of `page`
    /// ([`crate::history::changes_made_to`]).
    fn later(&mut self, page: &Page) -> Vec<DecisionStamp>;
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
    let walk = vault_core::page::walk_vault_root(dir)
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

/// How many of `pages` say `status: stable` and are not in scope: no stamp
/// cites a decision or reads as a human's review. A page whose stamps were
/// taken away is among them, which is all that can be said of it here.
#[must_use]
pub fn stable_without_review(pages: &[Page], roster: &Roster) -> usize {
    let stable = |p: &&Page| p.frontmatter.text("status").as_deref() == Some("stable");
    pages
        .iter()
        .filter(stable)
        .filter(|p| !in_scope(p, roster))
        .count()
}

/// Whether `page` is in scope: it carries a stamp citing a decision, or the
/// roster reads it as human-reviewed.
fn in_scope(page: &Page, roster: &Roster) -> bool {
    page.okf()
        .verified
        .iter()
        .any(|s| s.extensions.contains_key("decision"))
        || PromotionState::of(&page.okf(), roster) == PromotionState::HumanReviewed
}

/// The verdict on one page, offline unless `events` is given.
pub fn verify_page(
    page: &Page,
    roster: &Roster,
    events: Option<&mut (dyn EventCheck + '_)>,
) -> Verdict {
    let text = page.source.as_str();
    let invalid = |kind: &'static str, detail: String| Verdict::Invalid(Reason::new(kind, detail));
    let stamp = match check_latest_stamp(text, roster) {
        Ok(stamp) => stamp,
        Err(StampFault::Unreadable(e)) => return invalid("its stamps cannot be read", e),
        Err(StampFault::NoDecision) => {
            return invalid(
                "it reads as reviewed, but no stamp cites a decision (a hand-written or pre-governance review stamp)",
                String::new(),
            )
        }
        Err(StampFault::Malformed(e)) => {
            return invalid("its latest decision stamp is malformed", e)
        }
        Err(StampFault::ChangedSince { detail, .. }) => {
            return invalid(
                "it changed after its latest decision stamp was written",
                detail,
            )
        }
        Err(StampFault::NoHumanSigner) => {
            return invalid(
                "its latest change was applied with no human signer (--allow-no-human-signer)",
                String::new(),
            )
        }
        Err(StampFault::NotHuman(by)) => {
            return invalid(
                "its decider is not a human principal of the corpus roster",
                by,
            )
        }
    };
    let Some(events) = events else {
        return Verdict::UnverifiableOffline;
    };
    let Backing {
        source,
        proposal,
        citation,
    } = match events.check(&page.id, &stamp) {
        Ok(backing) => backing,
        Err(NotBacked::Refuted(reason)) => return Verdict::Invalid(reason),
        Err(NotBacked::Unanswered(reason)) => return Verdict::NotChecked(reason),
    };
    // The signed change, made again to the page it was made to.
    let prior = match proposal.base.as_deref() {
        Some(PAGE_ABSENT) => None,
        base => match base.and_then(|b| events.prior(page, b)) {
            Some(prior) => Some(prior),
            None => {
                return Verdict::ContentUnproven {
                    source,
                    shallow: events.shallow(page),
                }
            }
        },
    };
    match apply_promotion(&page.id, prior.as_deref(), &proposal, &citation, roster) {
        Ok(applied) if applied.text == text => {
            // Whether it was changed again since, by a change that stands.
            for later in events.later(page) {
                match events.check(&page.id, &later) {
                    Ok(_) => return Verdict::Superseded { by: later.decision },
                    Err(NotBacked::Unanswered(reason)) => return Verdict::NotChecked(reason),
                    Err(NotBacked::Refuted(_)) => {}
                }
            }
            Verdict::Verified { source }
        }
        Ok(_) => invalid(
            "it is not what the signed change gives: its content was edited, and the stamp's digests made to match",
            String::new(),
        ),
        Err(refusal) => invalid(
            "the signed change cannot be made again to the page it was made to",
            refusal.to_string(),
        ),
    }
}

/// Verify `pages` (every page in scope when `only` is empty, else exactly
/// the pages named, in scope or not: a named page with no review stamp is
/// reported invalid rather than skipped). Each of `unreadable` is one invalid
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
        if !(named || only.is_empty() && in_scope(page, roster)) {
            continue;
        }
        let verdict = match events.as_mut() {
            Some(e) => verify_page(page, roster, Some(&mut **e)),
            None => verify_page(page, roster, None),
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
    use vault_core::apply::{case_id_for, decision_stamps, page_digest};
    use vault_core::proposal::Level;

    const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";
    const LATER: &str = "the later decision";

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

    /// The answer for the page's stamp, its prior text, and a later change
    /// with the answer for that.
    struct Fixed(
        Result<Backing, NotBacked>,
        Option<&'static str>,
        Option<Result<Backing, NotBacked>>,
    );
    impl EventCheck for Fixed {
        fn check(&mut self, _: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
            if stamp.decision == LATER {
                self.2.clone().unwrap()
            } else {
                self.0.clone()
            }
        }
        fn shallow(&mut self, _: &Page) -> bool {
            true
        }
        fn later(&mut self, page: &Page) -> Vec<DecisionStamp> {
            let mut stamp = decision_stamps(&page.source).unwrap().pop().unwrap();
            stamp.decision = LATER.into();
            self.2.iter().map(|_| stamp.clone()).collect()
        }
        fn prior(&mut self, _: &Page, base: &str) -> Option<String> {
            assert_eq!(base, page_digest(Some(BEFORE)));
            self.1.map(str::to_owned)
        }
    }

    /// Each verdict: offline, with the events and the prior page, with the
    /// events alone, and with events that do not back the stamp.
    #[test]
    fn each_verdict() {
        let text = applied(HUMAN);
        let verdict = |text: &str, check: Option<Fixed>| match check {
            Some(mut c) => verify_page(&page(text), &roster(), Some(&mut c)),
            None => verify_page(&page(text), &roster(), None),
        };
        let source = "events".to_owned();
        assert_eq!(verdict(&text, None), Verdict::UnverifiableOffline);
        let verified = Verdict::Verified {
            source: source.clone(),
        };
        assert_eq!(
            verdict(&text, Some(Fixed(Ok(backing(HUMAN)), Some(BEFORE), None))),
            verified
        );
        assert_eq!(
            verdict(&text, Some(Fixed(Ok(backing(HUMAN)), None, None))),
            Verdict::ContentUnproven {
                source,
                shallow: true
            }
        );
        let why = Reason::new("no", "the decision is not in force");
        let (refuted, unanswered) = (
            NotBacked::Refuted(why.clone()),
            NotBacked::Unanswered(why.clone()),
        );
        assert_eq!(
            verdict(&text, Some(Fixed(Err(refuted.clone()), None, None))),
            Verdict::Invalid(why.clone())
        );
        assert_eq!(
            verdict(&text, Some(Fixed(Err(unanswered.clone()), None, None))),
            Verdict::NotChecked(why.clone())
        );
        // A later change to this very page: it counts when it stands.
        for (later, expected) in [
            (Ok(backing(HUMAN)), Verdict::Superseded { by: LATER.into() }),
            (Err(refuted), verified),
            (Err(unanswered), Verdict::NotChecked(why)),
        ] {
            assert_eq!(
                verdict(
                    &text,
                    Some(Fixed(Ok(backing(HUMAN)), Some(BEFORE), Some(later)))
                ),
                expected
            );
        }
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
            (Verdict::NotChecked(why()), 3),
            (Verdict::UnverifiableOffline, 14),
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
            matches!(verify_page(&page(&edited), &roster(), None), Verdict::Invalid(w) if w.kind.contains("changed after"))
        );
        let hand = format!("---\ntype: Class\nstatus: stable\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        assert!(
            matches!(verify_page(&page(&hand), &roster(), None), Verdict::Invalid(w) if w.kind.contains("cites a decision"))
        );
        let forged = format!("---\ntype: Class\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n  decision: {}\n---\nbody\n", "b".repeat(64));
        assert!(
            matches!(verify_page(&page(&forged), &roster(), None), Verdict::Invalid(w) if w.kind.contains("malformed"))
        );
        // In scope: the reviewed pages and the pages citing a decision; an
        // unreviewed page is skipped unless named.
        let pages = [
            page(&applied(HUMAN)),
            Page::parse("Other.md", "Other.md", "Other", BEFORE).unwrap(),
        ];
        let all = verify_pages(&pages, &[], &[], &roster(), |_| false, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(display_name(&all[0], false).len(), "private:".len() + 12);
        assert_eq!(display_name(&all[0], true), "Golden");
        let named = verify_pages(
            &pages,
            &[],
            &["Other".to_owned()],
            &roster(),
            |_| true,
            None,
        )
        .unwrap();
        assert!(matches!(&named[0].verdict, Verdict::Invalid(_)));
        assert!(verify_pages(
            &pages,
            &[],
            &["Missing".to_owned()],
            &roster(),
            |_| true,
            None
        )
        .is_err());
    }
}
