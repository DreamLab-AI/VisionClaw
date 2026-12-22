//! `vault verify`: whether each page stamped as reviewed carries a stamp the
//! estate's rule can stand on (VisionClaw ADR-2234; independent review 19,
//! B4).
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
//! [`Verdict::UnverifiableOffline`] (the stamp is consistent with the page
//! and the roster, but no events were checked: it is still only a claim) and
//! [`Verdict::Invalid`] (with the reason).
//!
//! `Verified` is about the latest signed change. What the page already held
//! before it is what the proposal's `base` was, whoever wrote that.

use std::path::Path;

use vault_core::apply::{apply_promotion, Citation, PAGE_ABSENT};
use vault_core::proposal::PatchProposal;
use vault_core::apply::{decision_stamps, DecisionStamp};
use vault_core::okf::Actor;
use vault_core::page::Page;
use vault_core::promotion::PromotionState;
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
    },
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
        Self { kind, detail: detail.into(), other_page: None }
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
    /// The verdict's label: `VERIFIED`, `CONTENT UNPROVEN`, `UNVERIFIABLE
    /// OFFLINE` or `INVALID`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Verified { .. } => "VERIFIED",
            Self::ContentUnproven { .. } => "CONTENT UNPROVEN",
            Self::UnverifiableOffline => "UNVERIFIABLE OFFLINE",
            Self::Invalid(_) => "INVALID",
        }
    }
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

/// A check of the signed events a stamp cites.
pub trait EventCheck {
    /// Check `stamp`, the latest decision stamp of page `page_id`.
    ///
    /// # Errors
    /// Why the events do not back the stamp.
    fn check(&mut self, page_id: &str, stamp: &DecisionStamp) -> Result<Backing, Reason>;

    /// The text `page` had when its [`vault_core::apply::page_digest`] was
    /// `base`, if it can be found ([`crate::history::page_with_digest`]).
    fn prior(&mut self, page: &Page, base: &str) -> Option<String>;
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
    let walk = vault_core::page::walk_vault_root(dir).map_err(|e| format!("the vault cannot be walked: {e}"))?;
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
    pages.iter().filter(stable).filter(|p| !in_scope(p, roster)).count()
}

/// Whether `page` is in scope: it carries a stamp citing a decision, or the
/// roster reads it as human-reviewed.
fn in_scope(page: &Page, roster: &Roster) -> bool {
    page.okf()
        .verified
        .iter()
        .any(|s| s.extensions.contains_key("decision"))
        || PromotionState::of_with(&page.okf(), roster) == PromotionState::HumanReviewed
}

/// The verdict on one page, offline unless `events` is given.
pub fn verify_page(page: &Page, roster: &Roster, events: Option<&mut (dyn EventCheck + '_)>) -> Verdict {
    let text = page.source.as_str();
    let invalid = |kind: &'static str, detail: String| Verdict::Invalid(Reason::new(kind, detail));
    let stamps = match decision_stamps(text) {
        Ok(s) => s,
        Err(e) => return invalid("its stamps cannot be read", e),
    };
    let Some(stamp) = stamps.last() else {
        return invalid(
            "it reads as reviewed, but no stamp cites a decision (a hand-written or pre-governance review stamp)",
            String::new(),
        );
    };
    if let Err(e) = stamp.well_formed() {
        return invalid("its latest decision stamp is malformed", e);
    }
    if let Err(e) = stamp.matches_page(text) {
        return invalid("it changed after its latest decision stamp was written", e);
    }
    if stamp.no_human_signer {
        return invalid(
            "its latest change was applied with no human signer (--allow-no-human-signer)",
            String::new(),
        );
    }
    let decider = stamp.by.strip_prefix(vault_core::principal::DID_NOSTR).unwrap_or(&stamp.by);
    if !roster.is_human(&Actor::Did(decider.to_owned())) {
        return invalid("its decider is not a human principal of the corpus roster", stamp.by.clone());
    }
    let Some(events) = events else {
        return Verdict::UnverifiableOffline;
    };
    let Backing { source, proposal, citation } = match events.check(&page.id, stamp) {
        Ok(backing) => backing,
        Err(reason) => return Verdict::Invalid(reason),
    };
    // The signed change, made again to the page it was made to.
    let prior = match proposal.base.as_deref() {
        Some(PAGE_ABSENT) => None,
        base => match base.and_then(|b| events.prior(page, b)) {
            Some(prior) => Some(prior),
            None => return Verdict::ContentUnproven { source },
        },
    };
    match apply_promotion(&page.id, prior.as_deref(), &proposal, &citation, roster) {
        Ok(applied) if applied.text == text => Verdict::Verified { source },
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
    let held = |id: &String| pages.iter().any(|p| p.id == *id) || unreadable.iter().any(|u| u.id == *id);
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
    use vault_core::apply::{case_id_for, page_digest};
    use vault_core::proposal::Level;

    const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";

    fn roster() -> Roster {
        Roster::from_yaml_str(&format!("principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"))
    }

    fn page(text: &str) -> Page {
        Page::parse("Golden.md", "Golden.md", "Golden", text).unwrap()
    }

    fn backing(decider: &str) -> Backing {
        let diff = "--- a/Golden\n+++ b/Golden\n@@ -1,5 +1,5 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n body\n";
        let proposal = PatchProposal::new(Level::Content, "urn:x:golden", "Golden", "h", diff, vec![], "process:vault/1.0", "g", "2027-01-01T00:00:00Z")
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
        Backing { source: "events".into(), proposal, citation }
    }

    fn applied(decider: &str) -> String {
        let b = backing(decider);
        apply_promotion("Golden", Some(BEFORE), &b.proposal, &b.citation, &roster()).unwrap().text
    }

    struct Fixed(Result<Backing, Reason>, Option<&'static str>);
    impl EventCheck for Fixed {
        fn check(&mut self, _: &str, _: &DecisionStamp) -> Result<Backing, Reason> {
            self.0.clone()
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
        assert_eq!(verdict(&text, Some(Fixed(Ok(backing(HUMAN)), Some(BEFORE)))), Verdict::Verified { source: source.clone() });
        assert_eq!(verdict(&text, Some(Fixed(Ok(backing(HUMAN)), None))), Verdict::ContentUnproven { source });
        let why = Reason::new("no", "the decision is not in force");
        assert_eq!(verdict(&text, Some(Fixed(Err(why.clone()), None))), Verdict::Invalid(why));
    }

    /// What a reason shows of a private page, and of another page.
    #[test]
    fn a_reason_names_a_private_page_only_when_asked() {
        let mut reason = Reason::new("it is wrong", "see /vault/Secret.md");
        reason.other_page = Some("Hidden".into());
        assert_eq!(reason.shown(false, false), "it is wrong (--show-private says more)");
        assert_eq!(reason.shown(true, false), "it is wrong: see /vault/Secret.md");
        assert_eq!(reason.shown(false, true), "it is wrong: see /vault/Secret.md (`Hidden`)");
    }

    /// A page edited after its stamp, a hand-written review stamp, and a
    /// stamp that names a decision but nothing else, are INVALID offline.
    #[test]
    fn stamps_that_cannot_stand_are_invalid_offline() {
        let edited = applied(HUMAN).replace("body", "body, edited later");
        assert!(matches!(verify_page(&page(&edited), &roster(), None), Verdict::Invalid(w) if w.kind.contains("changed after")));
        let hand = format!("---\ntype: Class\nstatus: stable\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        assert!(matches!(verify_page(&page(&hand), &roster(), None), Verdict::Invalid(w) if w.kind.contains("cites a decision")));
        let forged = format!("---\ntype: Class\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n  decision: {}\n---\nbody\n", "b".repeat(64));
        assert!(matches!(verify_page(&page(&forged), &roster(), None), Verdict::Invalid(w) if w.kind.contains("malformed")));
        // In scope: the reviewed pages and the pages citing a decision; an
        // unreviewed page is skipped unless named.
        let pages = [page(&applied(HUMAN)), Page::parse("Other.md", "Other.md", "Other", BEFORE).unwrap()];
        let all = verify_pages(&pages, &[], &[], &roster(), |_| false, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(display_name(&all[0], false).len(), "private:".len() + 12);
        assert_eq!(display_name(&all[0], true), "Golden");
        let named = verify_pages(&pages, &[], &["Other".to_owned()], &roster(), |_| true, None).unwrap();
        assert!(matches!(&named[0].verdict, Verdict::Invalid(_)));
        assert!(verify_pages(&pages, &[], &["Missing".to_owned()], &roster(), |_| true, None).is_err());
    }
}
