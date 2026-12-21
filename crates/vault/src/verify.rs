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
//!   stamp's base.
//!
//! The verdicts are [`Verdict::Verified`] (all of it, events included),
//! [`Verdict::UnverifiableOffline`] (the stamp is consistent with the page
//! and the roster, but no events were checked: it is still only a claim) and
//! [`Verdict::Invalid`] (with the reason).

use vault_core::apply::{decision_stamps, DecisionStamp};
use vault_core::okf::Actor;
use vault_core::page::Page;
use vault_core::promotion::PromotionState;
use vault_core::roster::Roster;

/// What `vault verify` concluded about one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The stamp is consistent with the page and the roster, and the signed
    /// events it cites were fetched and verified (`source` says from where).
    Verified {
        /// Where the events came from.
        source: String,
    },
    /// The stamp is consistent with the page and the roster; its events were
    /// not checked. A claim, not yet established.
    UnverifiableOffline,
    /// The stamp cannot stand: the reason.
    Invalid(String),
}

impl Verdict {
    /// The verdict's label: `VERIFIED`, `UNVERIFIABLE OFFLINE` or `INVALID`.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Verified { .. } => "VERIFIED",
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

/// A check of the signed events a stamp cites. `Ok` names where they came
/// from; `Err` is why the stamp is invalid.
pub trait EventCheck {
    /// Check `stamp`, the latest decision stamp of page `page_id`.
    ///
    /// # Errors
    /// Why the events do not back the stamp.
    fn check(&mut self, page_id: &str, stamp: &DecisionStamp) -> Result<String, String>;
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
    let stamps = match decision_stamps(text) {
        Ok(s) => s,
        Err(e) => return Verdict::Invalid(e),
    };
    let Some(stamp) = stamps.last() else {
        return Verdict::Invalid(
            "it reads as reviewed, but no stamp cites a decision (a hand-written or pre-governance review stamp)".into(),
        );
    };
    if let Err(e) = stamp.well_formed() {
        return Verdict::Invalid(format!("its latest decision stamp is malformed: {e}"));
    }
    if let Err(e) = stamp.matches_page(text) {
        return Verdict::Invalid(e);
    }
    if stamp.no_human_signer {
        return Verdict::Invalid(
            "its latest change was applied with no human signer (--allow-no-human-signer)".into(),
        );
    }
    let decider = stamp.by.strip_prefix(vault_core::principal::DID_NOSTR).unwrap_or(&stamp.by);
    if !roster.is_human(&Actor::Did(decider.to_owned())) {
        return Verdict::Invalid(format!(
            "its decider {} is not a human principal of the corpus roster",
            stamp.by
        ));
    }
    match events {
        None => Verdict::UnverifiableOffline,
        Some(check) => match check.check(&page.id, stamp) {
            Ok(source) => Verdict::Verified { source },
            Err(e) => Verdict::Invalid(e),
        },
    }
}

/// Verify `pages` (every page in scope when `only` is empty, else exactly
/// the pages named, in scope or not: a named page with no review stamp is
/// reported invalid rather than skipped).
///
/// # Errors
/// A page named in `only` that the vault does not hold.
pub fn verify_pages<'a>(
    pages: impl IntoIterator<Item = &'a Page>,
    only: &[String],
    roster: &Roster,
    is_public: impl Fn(&Page) -> bool,
    mut events: Option<&mut (dyn EventCheck + '_)>,
) -> Result<Vec<PageReport>, String> {
    let pages: Vec<&Page> = pages.into_iter().collect();
    if let Some(missing) = only.iter().find(|id| !pages.iter().any(|p| &p.id == *id)) {
        return Err(format!("the vault holds no page `{missing}`"));
    }
    let mut out = Vec::new();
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
    use vault_core::apply::{apply_promotion, case_id_for, page_digest, Citation};
    use vault_core::proposal::{Level, PatchProposal};

    const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";

    fn roster() -> Roster {
        Roster::from_yaml_str(&format!("principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"))
    }

    fn page(text: &str) -> Page {
        Page::parse("Golden.md", "Golden.md", "Golden", text).unwrap()
    }

    fn applied(decider: &str) -> String {
        let diff = "--- a/Golden\n+++ b/Golden\n@@ -1,5 +1,5 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n body\n";
        let p = PatchProposal::new(Level::Content, "urn:x:golden", "Golden", "h", diff, vec![], "process:vault/1.0", "g", "2027-01-01T00:00:00Z")
            .with_base(page_digest(Some(BEFORE)));
        let c = Citation {
            case_id: case_id_for(&p),
            proposal_event_id: "a".repeat(64),
            proposal_signed_at: "2026-12-20T10:00:00Z".into(),
            decision_event_id: "b".repeat(64),
            decision_signed_at: "2026-12-21T10:00:00Z".into(),
            decider: decider.into(),
            human: true,
        };
        apply_promotion("Golden", Some(BEFORE), &p, &c, &roster()).unwrap().text
    }

    struct Fixed(Result<String, String>);
    impl EventCheck for Fixed {
        fn check(&mut self, _: &str, _: &DecisionStamp) -> Result<String, String> {
            self.0.clone()
        }
    }

    /// Item 4b's three verdicts, offline and with an event check.
    #[test]
    fn the_three_verdicts() {
        let text = applied(HUMAN);
        assert_eq!(verify_page(&page(&text), &roster(), None), Verdict::UnverifiableOffline);
        let mut ok = Fixed(Ok("events".into()));
        assert_eq!(verify_page(&page(&text), &roster(), Some(&mut ok)), Verdict::Verified { source: "events".into() });
        let mut bad = Fixed(Err("the decision is not in force".into()));
        assert_eq!(
            verify_page(&page(&text), &roster(), Some(&mut bad)),
            Verdict::Invalid("the decision is not in force".into())
        );
    }

    /// A page edited after its stamp, a hand-written review stamp, and a
    /// stamp that names a decision but nothing else, are INVALID offline.
    #[test]
    fn stamps_that_cannot_stand_are_invalid_offline() {
        let edited = applied(HUMAN).replace("body", "body, edited later");
        assert!(matches!(verify_page(&page(&edited), &roster(), None), Verdict::Invalid(w) if w.contains("changed after")));
        let hand = format!("---\ntype: Class\nstatus: stable\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        assert!(matches!(verify_page(&page(&hand), &roster(), None), Verdict::Invalid(w) if w.contains("cites a decision")));
        let forged = format!("---\ntype: Class\nverified:\n- by: did:nostr:{HUMAN}\n  at: 2026-01-01T00:00:00Z\n  decision: {}\n---\nbody\n", "b".repeat(64));
        assert!(matches!(verify_page(&page(&forged), &roster(), None), Verdict::Invalid(w) if w.contains("malformed")));
        // In scope: the reviewed pages and the pages citing a decision; an
        // unreviewed page is skipped unless named.
        let pages = [page(&applied(HUMAN)), Page::parse("Other.md", "Other.md", "Other", BEFORE).unwrap()];
        let all = verify_pages(&pages, &[], &roster(), |_| false, None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(display_name(&all[0], false).len(), "private:".len() + 12);
        assert_eq!(display_name(&all[0], true), "Golden");
        let named = verify_pages(&pages, &["Other".to_owned()], &roster(), |_| true, None).unwrap();
        assert!(matches!(&named[0].verdict, Verdict::Invalid(_)));
        assert!(verify_pages(&pages, &["Missing".to_owned()], &roster(), |_| true, None).is_err());
    }
}
