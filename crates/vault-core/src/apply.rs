//! The pure page transformation of a governed `vault apply`.
//!
//! A governed apply is: a forum case (`vault-<digest>`) carries a
//! [`PatchProposal`]; a decision on that case is signed; the page changes, and
//! the change cites both signed events. This module is the middle of that
//! pipeline and nothing else: it takes the proposal, the page as it is now, the
//! decision's citation and the principal roster, and returns the page text as it
//! should be written. It performs **no I/O, reads no clock and touches no
//! network**; every instant comes from the [`Citation`], so the same inputs
//! always give the same bytes.
//!
//! * [`case_id_for`] and [`digest_of_case_id`] map a proposal to its case id and
//!   back. The id form is `vault-` followed by the proposal digest's 64
//!   lowercase hex characters ([`VAULT_CASE_PREFIX`]), a prefix outside
//!   VisionClaw's `vc-` (which the forum gives the panel key: one prefix per
//!   registered agent key, overlapping prefixes refused). The forms `vault
//!   propose` filed before, the bare digest and `vc-vault-<digest>`, are
//!   refused as [`ApplyRefusal::LegacyCaseId`].
//! * [`bind_request`] binds a 31402 request's content to its case id: the
//!   proposal must hash to its own `digest`, and that digest must be the case's.
//! * [`apply_promotion`] applies the diff with the strict [`crate::patch`]
//!   applier, then drives the promotion state machine through
//!   [`crate::promotion::apply`] (never around it), so only a decider the
//!   roster calls human can make a page `stable`.
//! * [`cites_decision`] is the idempotence test: a page whose `verified` already
//!   carries the decision is not changed again.
//!
//! ```
//! use vault_core::apply::{case_id_for, digest_of_case_id, ApplyRefusal};
//! use vault_core::proposal::{Level, PatchProposal};
//!
//! let proposal = PatchProposal::new(
//!     Level::Content, "urn:ngm:class:x", "X", "why", "-a\n+b\n",
//!     vec![], "process:vault/1.0", "g@1", "2026-12-01T00:00:00Z",
//! );
//! let case = case_id_for(&proposal);
//! assert!(case.starts_with("vault-"));
//! assert_eq!(digest_of_case_id(&case).unwrap(), proposal.digest_hex());
//! // The bare digest and `vc-vault-<digest>` are the old id forms.
//! for old in [proposal.digest_hex().to_owned(), format!("vc-vault-{}", proposal.digest_hex())] {
//!     let legacy = digest_of_case_id(&old).unwrap_err();
//!     assert!(matches!(legacy, ApplyRefusal::LegacyCaseId { .. }));
//!     assert_eq!(legacy.code(), "LEGACY_CASE_ID");
//! }
//! ```

use serde_yaml::Value as Yaml;

use crate::header_edit::{append_verified, set_status};
use crate::okf::{Actor, Stamp, Status};
use crate::page::Page;
use crate::patch::{self, PatchError};
use crate::principal::is_hex64;
use crate::promotion::{self, PromotionError, PromotionState, Transition};
use crate::proposal::{Level, PatchProposal, ProposalKind};
use crate::roster::Roster;

/// The prefix of a vault case id: `vault-<64 lowercase hex>`. The forum's
/// operator assigns it to the `vault propose` key (and `vc-` to VisionClaw's
/// panel key) before the forum's case namespace is set to `enforce`.
pub const VAULT_CASE_PREFIX: &str = "vault-";

/// The prefix `vault propose` used before `vault-`, inside VisionClaw's
/// `vc-` (refused: [`ApplyRefusal::LegacyCaseId`]).
pub const LEGACY_VAULT_CASE_PREFIX: &str = "vc-vault-";

/// Why a governed apply was refused. Each variant has a stable
/// [`ApplyRefusal::code`]; each message is one plain sentence naming the case
/// and what to do.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApplyRefusal {
    /// The content is not a proposal, the diff is unreadable or the page text
    /// does not parse.
    #[error("case {case}: {detail}; re-propose with `vault propose`")]
    Malformed {
        /// The case id.
        case: String,
        /// What could not be read.
        detail: String,
    },
    /// The proposal's `digest` field is not the hash of its own content.
    #[error("case {case}: the request's digest is not the hash of its content, so it was altered after it was proposed; re-propose with `vault propose`")]
    DigestMismatch {
        /// The case id.
        case: String,
    },
    /// The proposal hashes correctly but to a different case.
    #[error("case {case}: the request's content belongs to a different case; apply the request filed under its own case id")]
    CaseMismatch {
        /// The case id.
        case: String,
    },
    /// A case id in a form `vault propose` used to file: the bare 64-hex
    /// digest, or `vc-vault-<digest>`.
    #[error("case {case}: proposed under an old id form (a bare digest, or {LEGACY_VAULT_CASE_PREFIX}<digest>, which sits inside VisionClaw's `vc-` prefix that the forum gives another key), so it is never applied; re-propose with `vault propose`, which files the change as {VAULT_CASE_PREFIX}<digest>; the old case lapses on the forum at its stale_after")]
    LegacyCaseId {
        /// The case id as given.
        case: String,
    },
    /// Not `vault-` plus 64 lowercase hex.
    #[error("case {case}: not a vault case id (expected {VAULT_CASE_PREFIX} followed by 64 lowercase hex characters); apply only cases filed by `vault propose`")]
    NotAVaultCase {
        /// The case id as given.
        case: String,
    },
    /// A proposal over several pages.
    #[error("case {case}: a grouped proposal is not applied; propose the pages one by one")]
    Grouped {
        /// The case id.
        case: String,
    },
    /// The proposal carries blockers.
    #[error("case {case}: the proposal carries blockers and is never applied; clear them and re-propose")]
    Blocked {
        /// The case id.
        case: String,
    },
    /// An amendment of a page that does not exist.
    #[error("case {case}: the page `{page}` does not exist, so an amendment cannot apply; re-propose it as a creation")]
    NoPage {
        /// The case id.
        case: String,
        /// The page id.
        page: String,
    },
    /// A creation of a page that already exists.
    #[error("case {case}: the page `{page}` already exists, so it cannot be created again; re-propose it as an amendment")]
    PageExists {
        /// The case id.
        case: String,
        /// The page id.
        page: String,
    },
    /// The diff does not apply exactly to the page as it is now.
    #[error("case {case}: the page `{page}` has changed since it was proposed ({detail}); re-propose against the current page")]
    Stale {
        /// The case id.
        case: String,
        /// The page id.
        page: String,
        /// The applier's reason.
        detail: String,
    },
    /// The decider is not a human under the roster.
    #[error("case {case}: the decider is not a human under the roster ({detail}); only a human can decide this case")]
    NotHuman {
        /// The case id.
        case: String,
        /// The state machine's reason.
        detail: String,
    },
    /// The promotion state machine has no such edge.
    #[error("case {case}: the promotion state machine refuses it ({detail}); inspect the page's `verified` stamps")]
    IllegalTransition {
        /// The case id.
        case: String,
        /// The state machine's reason.
        detail: String,
    },
    /// A demotion decided by a non-human.
    #[error("case {case}: a demotion needs a human decision, and this one was custodial; ask a roster human to decide it")]
    CustodialDemotion {
        /// The case id.
        case: String,
    },
    /// A custodial decision amending a page a human reviewed: the earlier
    /// human stamp would go on reading as a review of content no human saw.
    #[error("case {case}: a custodial decision cannot amend a page a human has reviewed (the human's stamp would read as a review of content they never saw); ask a roster human to decide it")]
    CustodialOverReview {
        /// The case id.
        case: String,
    },
    /// The page id would leave the vault or name a page the vault never
    /// loads, or the diff names another file than the page.
    #[error("case {case}: {detail}; nothing is read or written")]
    BadPage {
        /// The case id.
        case: String,
        /// What is wrong.
        detail: String,
    },
    /// The request does not commit to the page it was made against (a
    /// proposal from before that binding, or a malformed `base`).
    #[error("case {case}: the request does not commit to the page it was proposed against (no valid `base`), so what the human saw cannot be told from what would be written; re-propose with `vault propose`")]
    NoBase {
        /// The case id.
        case: String,
    },
    /// A diff that changes the record of reviews ([`check_review_entries`]),
    /// or, under a decision that is not a human's, any `verified` stamp.
    #[error("case {case}: the diff may not change the page's `verified` (review) stamps: {detail}; propose the change without that")]
    ReviewStampChanged {
        /// The case id.
        case: String,
        /// What it does.
        detail: String,
    },
    /// The page was edited after its latest decision stamp was written
    /// ([`check_own_stamp`]): the signed diff does not show that edit, and the
    /// new stamp would cover it.
    #[error("case {case}: the page `{page}` was edited after its last reviewed change ({detail}), and the signed diff does not show that edit; put the page back as it was reviewed (`git log` has it), then propose the edit itself")]
    EditedAfterReview {
        /// The case id.
        case: String,
        /// The page id.
        page: String,
        /// How the page fails its stamp.
        detail: String,
    },
    /// The page's header cannot take the `status` and `verified` edits as
    /// text ([`crate::header_edit`]), so writing it would change bytes the
    /// signed diff does not show.
    #[error("case {case}: the page's header cannot be edited without changing more than was signed: {detail}; put the header right and re-propose with `vault propose`")]
    HeaderNotEditable {
        /// The case id.
        case: String,
        /// Why not.
        detail: String,
    },
}

impl ApplyRefusal {
    /// The stable code of this refusal: `MALFORMED`, `DIGEST_MISMATCH`,
    /// `CASE_MISMATCH`, `LEGACY_CASE_ID`, `NOT_A_VAULT_CASE`, `GROUPED`,
    /// `BLOCKED`, `NO_PAGE`, `PAGE_EXISTS`, `STALE`, `NOT_HUMAN`,
    /// `ILLEGAL_TRANSITION`, `CUSTODIAL_DEMOTION`, `CUSTODIAL_OVER_REVIEW`,
    /// `REVIEW_STAMP_CHANGED`, `EDITED_AFTER_REVIEW`, `HEADER_NOT_EDITABLE`,
    /// `NO_BASE` or `BAD_PAGE`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Malformed { .. } => "MALFORMED",
            Self::DigestMismatch { .. } => "DIGEST_MISMATCH",
            Self::CaseMismatch { .. } => "CASE_MISMATCH",
            Self::LegacyCaseId { .. } => "LEGACY_CASE_ID",
            Self::NotAVaultCase { .. } => "NOT_A_VAULT_CASE",
            Self::Grouped { .. } => "GROUPED",
            Self::Blocked { .. } => "BLOCKED",
            Self::NoPage { .. } => "NO_PAGE",
            Self::PageExists { .. } => "PAGE_EXISTS",
            Self::Stale { .. } => "STALE",
            Self::NotHuman { .. } => "NOT_HUMAN",
            Self::IllegalTransition { .. } => "ILLEGAL_TRANSITION",
            Self::CustodialDemotion { .. } => "CUSTODIAL_DEMOTION",
            Self::CustodialOverReview { .. } => "CUSTODIAL_OVER_REVIEW",
            Self::ReviewStampChanged { .. } => "REVIEW_STAMP_CHANGED",
            Self::EditedAfterReview { .. } => "EDITED_AFTER_REVIEW",
            Self::HeaderNotEditable { .. } => "HEADER_NOT_EDITABLE",
            Self::NoBase { .. } => "NO_BASE",
            Self::BadPage { .. } => "BAD_PAGE",
        }
    }
}

/// The signed events a governed apply cites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Citation {
    /// The case id, `vault-<digest>`.
    pub case_id: String,
    /// The id of the signed 31402 request.
    pub proposal_event_id: String,
    /// When the request was signed, RFC 3339.
    pub proposal_signed_at: String,
    /// The id of the signed decision.
    pub decision_event_id: String,
    /// When the decision was signed, RFC 3339.
    pub decision_signed_at: String,
    /// The decider's key: 64 lowercase hex characters.
    pub decider: String,
    /// Whether the caller admits the decision as a human's. `false` is a
    /// custodial decision, admitted only under the development profile.
    pub human: bool,
}

/// What a governed apply produced: the page to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The whole page, ready to write.
    pub text: String,
    /// The page's promotion state.
    pub state: PromotionState,
    /// [`page_digest`] attested by the decision stamp: the digest of the
    /// whole page written, with the stamp's own value as the placeholder.
    pub page_digest: String,
}

/// The case id of `proposal`: [`VAULT_CASE_PREFIX`] plus its digest in hex.
#[must_use]
pub fn case_id_for(proposal: &PatchProposal) -> String {
    format!("{VAULT_CASE_PREFIX}{}", proposal.digest_hex())
}

/// What [`page_digest`] says of a page that does not exist.
pub const PAGE_ABSENT: &str = "absent";

/// The placeholder a stamp's own `page_digest` stands as while the page's
/// digest is taken (`sha256:` and 64 zeros): the stamp is part of the page it
/// attests, so its own value cannot be inside what it hashes.
pub const PAGE_DIGEST_PLACEHOLDER: &str =
    "sha256:0000000000000000000000000000000000000000000000000000000000000000";

/// The one digest of a page's state, used by `vault propose` (the proposal's
/// `base`), `vault apply` (the page it applies to, and the page it writes)
/// and `vault verify`: `sha256:<64 hex>` over the page's bytes exactly as
/// they are, or [`PAGE_ABSENT`] when there is no page. Any byte changed, the
/// digest changes.
#[must_use]
pub fn page_digest(text: Option<&str>) -> String {
    use sha2::Digest as _;
    match text {
        Some(t) => format!("sha256:{}", hex::encode(sha2::Sha256::digest(t.as_bytes()))),
        None => PAGE_ABSENT.to_owned(),
    }
}

/// The digest a stamp claiming `claimed` as its `page_digest` attests over
/// `text`: [`page_digest`] of the page with that one value replaced by
/// [`PAGE_DIGEST_PLACEHOLDER`]. `None` when `claimed` is not a digest, or
/// does not occur in the page exactly once (so the replacement could be
/// ambiguous). A stamp is consistent with the page iff this returns
/// `Some(claimed)`.
#[must_use]
pub fn attested_page_digest(text: &str, claimed: &str) -> Option<String> {
    if !is_sha256_digest(claimed)
        || claimed == PAGE_DIGEST_PLACEHOLDER
        || text.matches(claimed).count() != 1
    {
        return None;
    }
    Some(page_digest(Some(&text.replacen(
        claimed,
        PAGE_DIGEST_PLACEHOLDER,
        1,
    ))))
}

/// `sha256:` followed by 64 lowercase hex characters.
#[must_use]
pub fn is_sha256_digest(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(is_hex64)
}

/// The digest hex a case id names.
///
/// # Errors
/// [`ApplyRefusal::LegacyCaseId`] for a bare 64-hex id or
/// `vc-vault-<64 hex>`, and
/// [`ApplyRefusal::NotAVaultCase`] for anything that is not the prefix plus
/// exactly 64 lowercase hex characters.
pub fn digest_of_case_id(case_id: &str) -> Result<&str, ApplyRefusal> {
    if let Some(hex) = case_id.strip_prefix(VAULT_CASE_PREFIX) {
        if is_hex64(hex) {
            return Ok(hex);
        }
    } else if is_hex64(case_id)
        || case_id
            .strip_prefix(LEGACY_VAULT_CASE_PREFIX)
            .is_some_and(is_hex64)
    {
        return Err(ApplyRefusal::LegacyCaseId {
            case: case_id.to_owned(),
        });
    }
    Err(ApplyRefusal::NotAVaultCase {
        case: case_id.to_owned(),
    })
}

/// Bind a 31402 request's content to the case it was filed under.
///
/// The content must be a [`PatchProposal`] whose `digest` is the hash of its
/// own fields, whose digest is the case id's, and which is neither grouped nor
/// blocked.
///
/// # Errors
/// [`ApplyRefusal`] with the code of the first check that fails.
pub fn bind_request(case_id: &str, request_content: &str) -> Result<PatchProposal, ApplyRefusal> {
    let case = case_id.to_owned();
    let proposal: PatchProposal =
        serde_json::from_str(request_content).map_err(|e| ApplyRefusal::Malformed {
            case: case.clone(),
            detail: format!("the request content is not a patch proposal: {e}"),
        })?;
    if proposal.recompute_digest() != proposal.digest {
        return Err(ApplyRefusal::DigestMismatch { case });
    }
    if proposal.digest_hex() != digest_of_case_id(case_id)? {
        return Err(ApplyRefusal::CaseMismatch { case });
    }
    if proposal.is_grouped() {
        return Err(ApplyRefusal::Grouped { case });
    }
    if !proposal.is_postable() {
        return Err(ApplyRefusal::Blocked { case });
    }
    // The page the request names must be a page inside the vault (the vault's
    // own path rules; a creation is a flat name), and the diff must name that
    // page and no other.
    let bad_page = |detail: String| ApplyRefusal::BadPage {
        case: case.clone(),
        detail,
    };
    crate::page::page_rel_path(&proposal.page).map_err(&bad_page)?;
    if proposal.kind == ProposalKind::Create && !crate::page::is_valid_page_filename(&proposal.page)
    {
        return Err(bad_page(format!(
            "a creation must be one flat, visible name, not {:?}",
            proposal.page
        )));
    }
    let files = patch::parse(&proposal.diff).map_err(|e| ApplyRefusal::Malformed {
        case: case.clone(),
        detail: format!("the diff is unreadable: {e}"),
    })?;
    let expected_old = if proposal.kind == ProposalKind::Create {
        "/dev/null"
    } else {
        proposal.page.as_str()
    };
    match files.as_slice() {
        [one] if one.old_name == expected_old && one.new_name == proposal.page => {}
        [one] => {
            return Err(bad_page(format!(
                "the diff names `{}` -> `{}`, not the page `{}` the request names",
                one.old_name, one.new_name, proposal.page
            )))
        }
        many => {
            return Err(bad_page(format!(
                "the diff names {} files, not the one page",
                many.len()
            )))
        }
    }
    let base_ok = match (proposal.kind, proposal.base.as_deref()) {
        (ProposalKind::Create, Some(PAGE_ABSENT)) => true,
        (ProposalKind::Amend, Some(b)) => is_sha256_digest(b),
        _ => false,
    };
    if !base_ok {
        return Err(ApplyRefusal::NoBase { case });
    }
    Ok(proposal)
}

/// Whether the page's bytes satisfy its own latest decision stamp. A page with
/// no such stamp passes: nobody has reviewed it. One that fails was edited
/// after a human's decision was applied to it, and a further change would put
/// that edit, which no diff showed anybody, under a new human stamp.
///
/// # Errors
/// Why not.
pub fn check_own_stamp(text: &str) -> Result<(), String> {
    match decision_stamps(text)?.last() {
        None => Ok(()),
        Some(stamp) => {
            stamp
                .well_formed()
                .map_err(|e| format!("its latest decision stamp is malformed: {e}"))?;
            stamp.matches_page(text)
        }
    }
}

/// Whether the diff `proposal` carries shows every line of `before`, the page
/// it is made against ([`patch::FilePatch::shows_all_of`]): its signer saw the
/// whole page, so nothing in it passes unseen.
#[must_use]
pub fn shows_whole_page(before: &str, proposal: &PatchProposal) -> bool {
    patch::parse(&proposal.diff)
        .is_ok_and(|files| matches!(&files[..], [f] if f.shows_all_of(before)))
}

/// The `verified` entries of `page` that say a person reviewed it: each that
/// cites a decision, and each that may be a human's.
fn review_entries(page: &Page, roster: &Roster) -> Vec<Yaml> {
    verified_entries(page)
        .into_iter()
        .filter(|e| e.get("decision").is_some() || may_be_human(e, roster))
        .collect()
}

/// Whether the change from `before` (`None`: a creation) to `after` leaves the
/// record of reviews to `vault apply`: it adds no `verified` entry that reads
/// as a person's review, and takes away or alters none that cites a decision.
///
/// # Errors
/// What it does instead, or a page that does not parse.
pub fn check_review_entries(
    before: Option<&str>,
    after: &str,
    roster: &Roster,
) -> Result<(), String> {
    let read =
        |text: &str| parse_page("", text).map_err(|e| format!("the page does not parse: {e}"));
    let old = match before {
        Some(text) => review_entries(&read(text)?, roster),
        None => Vec::new(),
    };
    let new = review_entries(&read(after)?, roster);
    if new.iter().any(|e| !old.contains(e)) {
        return Err("it adds or alters a review stamp, which only `vault apply` writes".to_owned());
    }
    if old
        .iter()
        .any(|e| e.get("decision").is_some() && !new.contains(e))
    {
        return Err("it takes away the stamp of a signed decision".to_owned());
    }
    Ok(())
}

/// Whether any of the lines `proposal` changed is left in `text`
/// ([`patch::FilePatch::is_left_in`]), whatever stamps the page has. A diff
/// that cannot be read is taken to be left.
#[must_use]
pub fn change_is_left(text: &str, proposal: &PatchProposal) -> bool {
    patch::parse(&proposal.diff).map_or(true, |files| files.iter().any(|f| f.is_left_in(text)))
}

/// Whether the page `text` (`None`: there is no page) still carries the change
/// `proposal` made as `case_id`: its latest decision stamp is the case's, or
/// any line the change made is left ([`change_is_left`]). The page the
/// proposal was made against does not carry it. A page that cannot be read is
/// taken to carry it.
#[must_use]
pub fn carries_change(text: Option<&str>, case_id: &str, proposal: &PatchProposal) -> bool {
    if proposal.base.as_deref() == Some(page_digest(text).as_str()) {
        return false;
    }
    let Some(text) = text else { return false };
    match decision_stamps(text) {
        Ok(stamps) => {
            stamps
                .last()
                .is_some_and(|s| s.case.as_deref() == Some(case_id))
                || change_is_left(text, proposal)
        }
        Err(_) => true,
    }
}

/// Whether the page's `verified` carries a stamp whose `decision` extension is
/// `decision_event_id` (compared case-insensitively). Text that does not parse
/// as a page cites nothing.
#[must_use]
pub fn cites_decision(text: &str, decision_event_id: &str) -> bool {
    parse_page("", text).is_ok_and(|page| {
        page.okf().verified.iter().any(|stamp| {
            stamp
                .extensions
                .get("decision")
                .and_then(Yaml::as_str)
                .is_some_and(|id| id.eq_ignore_ascii_case(decision_event_id))
        })
    })
}

fn parse_page(page_id: &str, text: &str) -> crate::error::Result<Page> {
    Page::parse(
        format!("{page_id}.md"),
        format!("{page_id}.md"),
        page_id,
        text,
    )
}

/// Apply a decided proposal to the page.
///
/// `current` is the page text as it stands (`None` when the page does not
/// exist). A caller asks [`cites_decision`] first: this function does not look for a
/// change that is already in the page. In order: the diff is applied
/// strictly; the result is parsed; and the promotion state machine is driven
/// through [`promotion::apply`] under `roster`. A page still in `Draft`
/// first receives the proposer's `Propose` stamp. A content or schema decision
/// by a human `Approve`s the page (`status: stable`); a custodial one adds a
/// stamp marked `signer: no human signer` and leaves the status alone. A
/// demotion needs a human and sets `status: deprecated`. The decision stamp
/// carries `content_digest` (a whole-page binding over the final text),
/// `decision`, `proposal` and `case`.
///
/// The result is the text the signed diff gives, with the `status` value and
/// the end of the `verified` list edited in place ([`crate::header_edit`]):
/// the page is never rendered again, so every other byte is as signed. A page
/// that cannot be edited so is [`ApplyRefusal::HeaderNotEditable`].
///
/// # Errors
/// [`ApplyRefusal`] with the code naming what was wrong.
#[allow(clippy::too_many_lines)]
pub fn apply_promotion(
    page_id: &str,
    current: Option<&str>,
    proposal: &PatchProposal,
    citation: &Citation,
    roster: &Roster,
) -> Result<Applied, ApplyRefusal> {
    let case = citation.case_id.clone();
    let malformed = |detail: String| ApplyRefusal::Malformed {
        case: case.clone(),
        detail,
    };

    // 2. The diff, exactly.
    match (proposal.kind, current) {
        (ProposalKind::Create, Some(_)) => {
            return Err(ApplyRefusal::PageExists {
                case,
                page: page_id.to_owned(),
            })
        }
        (ProposalKind::Amend, None) => {
            return Err(ApplyRefusal::NoPage {
                case,
                page: page_id.to_owned(),
            })
        }
        _ => {}
    }
    // The page must be, byte for byte, the one the proposal was made against:
    // an edit made after proposing, even away
    // from the changed lines, would otherwise be carried in under the
    // human's stamp.
    let now = page_digest(current);
    match proposal.base.as_deref() {
        Some(base) if base == now => {}
        Some(base) => {
            return Err(ApplyRefusal::Stale {
                case,
                page: page_id.to_owned(),
                detail: format!("the page's digest is {now}; the proposal was made against {base}"),
            })
        }
        None => return Err(ApplyRefusal::NoBase { case }),
    }
    if let Some(Err(e)) = current.map(decision_stamps) {
        return Err(malformed(e));
    }
    // `base` commits to the page's bytes, but the human is shown only the
    // diff: an edit already in the page must not pass under this signature,
    // unless the diff shows the whole page.
    let unseen = current.filter(|text| !shows_whole_page(text, proposal));
    if let Some(Err(detail)) = unseen.map(check_own_stamp) {
        return Err(ApplyRefusal::EditedAfterReview {
            case,
            page: page_id.to_owned(),
            detail,
        });
    }
    let mut files = patch::parse(&proposal.diff)
        .map_err(|e| malformed(format!("the diff is unreadable: {e}")))?;
    if files.len() != 1 {
        return Err(malformed(format!(
            "the diff names {} files, not one",
            files.len()
        )));
    }
    let text = files
        .remove(0)
        .apply(current.unwrap_or(""))
        .map_err(|e| match e {
            PatchError::Stale(detail) => ApplyRefusal::Stale {
                case: case.clone(),
                page: page_id.to_owned(),
                detail,
            },
            PatchError::Malformed(detail) => malformed(format!("the diff is unreadable: {detail}")),
        })?;

    // 3. The result, and where the page stood BEFORE the change. Every rule
    // about reviews is decided on the stored page and its stamps, never on
    // what the diff made of them (a diff that
    // deleted the human's stamp once let a custodial decision through).
    let page = parse_page(page_id, &text)
        .map_err(|e| malformed(format!("the page does not parse after the diff: {e}")))?;
    let before_page = match current {
        Some(old) => Some(
            parse_page(page_id, old)
                .map_err(|e| malformed(format!("the page does not parse: {e}")))?,
        ),
        None => None,
    };
    let before_state = before_page
        .as_ref()
        .map(|p| PromotionState::of(&p.okf(), roster));
    let stamps_before = before_page
        .as_ref()
        .map(verified_entries)
        .unwrap_or_default();
    let stamps_after = verified_entries(&page);
    if !citation.human {
        if proposal.level == Level::Demotion {
            return Err(ApplyRefusal::CustodialDemotion { case });
        }
        if before_state == Some(PromotionState::HumanReviewed)
            || stamps_before
                .iter()
                .any(|entry| may_be_human(entry, roster))
        {
            return Err(ApplyRefusal::CustodialOverReview { case });
        }
        if stamps_after != stamps_before {
            return Err(ApplyRefusal::ReviewStampChanged {
                case,
                detail: "it removes, alters or adds one, and no human decided it".to_owned(),
            });
        }
        // Also any key another YAML reader could take for one of the two
        // (`Status`, `<<`).
        if before_page.as_ref().map(review_fields).unwrap_or_default() != review_fields(&page) {
            return Err(ApplyRefusal::CustodialOverReview { case });
        }
    }
    // A human's decision may take away an old stamp that cites no decision: the
    // human was shown the diff that does it. No diff writes a review.
    if let Err(detail) = check_review_entries(current, &text, roster) {
        return Err(ApplyRefusal::ReviewStampChanged { case, detail });
    }
    let mut state = before_state.unwrap_or_else(|| PromotionState::of(&page.okf(), roster));

    let refuse = |e: PromotionError| match e {
        PromotionError::NotHuman { .. } => ApplyRefusal::NotHuman {
            case: case.clone(),
            detail: e.to_string(),
        },
        other => ApplyRefusal::IllegalTransition {
            case: case.clone(),
            detail: other.to_string(),
        },
    };
    let decider = Actor::Did(citation.decider.clone());
    let at = citation.decision_signed_at.clone();

    // 4. Transitions.
    let mut stamps: Vec<Stamp> = Vec::new();
    if state == PromotionState::Draft {
        let by: Actor = proposal
            .proposer
            .parse()
            .map_err(|e: String| malformed(format!("the proposer is unreadable: {e}")))?;
        let outcome = promotion::apply(
            state,
            &Transition::Propose {
                by,
                at: citation.proposal_signed_at.clone(),
            },
            &[],
            roster,
        )
        .map_err(refuse)?;
        state = outcome.state;
        if let Some(mut stamp) = outcome.stamp {
            put(&mut stamp, "proposal", &citation.proposal_event_id);
            put(&mut stamp, "case", &case);
            stamps.push(stamp);
        }
    }

    let uneditable = |e: crate::header_edit::EditRefused| ApplyRefusal::HeaderNotEditable {
        case: case.clone(),
        detail: e.to_string(),
    };
    let mut text = text;
    let mut decision_stamp: Stamp;
    match proposal.level {
        Level::Content | Level::Schema => {
            if citation.human {
                // An amendment of a page a human already reviewed changes the
                // content those stamps attested (their content bindings go
                // stale), so the new decision approves the new content from
                // `machine-confirmed`: the agent-signed proposal is its
                // machine attestation, and the human approves it again.
                let from = if state == PromotionState::HumanReviewed {
                    PromotionState::MachineConfirmed
                } else {
                    state
                };
                let outcome =
                    promotion::apply(from, &Transition::Approve { by: decider, at }, &[], roster)
                        .map_err(refuse)?;
                text = set_status(&text, outcome.status).map_err(uneditable)?;
                decision_stamp = outcome
                    .stamp
                    .ok_or_else(|| malformed("the approval gave no stamp".to_owned()))?;
            } else {
                decision_stamp = Stamp::new(decider, at);
                decision_stamp.extensions.insert(
                    "signer".to_owned(),
                    Yaml::String("no human signer".to_owned()),
                );
            }
        }
        Level::Demotion => {
            if !citation.human {
                return Err(ApplyRefusal::CustodialDemotion { case });
            }
            promotion::apply(
                state,
                &Transition::Demote {
                    by: decider.clone(),
                    at: at.clone(),
                },
                &[],
                roster,
            )
            .map_err(refuse)?;
            text = set_status(&text, Status::Deprecated).map_err(uneditable)?;
            decision_stamp = Stamp::new(decider, at);
        }
    }

    // `verified` is excluded from the binding, so the digest taken now stays
    // valid once the stamp is appended.
    let content = ontomark_parse::certification::content_digest(
        &crate::header_edit::document(&text),
        "verified",
        None,
    )
    .ok_or_else(|| {
        uneditable(crate::header_edit::EditRefused(
            "ontomark cannot bind the header".to_owned(),
        ))
    })?;
    put(&mut decision_stamp, "content_digest", &content);
    put(&mut decision_stamp, "decision", &citation.decision_event_id);
    put(&mut decision_stamp, "proposal", &citation.proposal_event_id);
    put(&mut decision_stamp, "case", &case);
    if let Some(base) = &proposal.base {
        put(&mut decision_stamp, "base", base);
    }
    put(&mut decision_stamp, "page_digest", PAGE_DIGEST_PLACEHOLDER);
    stamps.push(decision_stamp);
    let stamped = append_verified(&text, &stamps).map_err(uneditable)?;

    // 5. The result, its whole-page digest put in the stamp in place of the
    // placeholder.
    if stamped.matches(PAGE_DIGEST_PLACEHOLDER).count() != 1 {
        return Err(malformed(
            "the page would hold the stamp's digest placeholder more than once".to_owned(),
        ));
    }
    let digest = page_digest(Some(&stamped));
    let text = stamped.replacen(PAGE_DIGEST_PLACEHOLDER, &digest, 1);
    // The page written must satisfy its own stamp, as `vault verify` reads it.
    decision_stamps(&text)
        .and_then(|all| {
            all.into_iter()
                .last()
                .ok_or_else(|| "it has no stamp".to_owned())
        })
        .and_then(|stamp| stamp.matches_page(&text))
        .map_err(|e| {
            malformed(format!(
                "the page to write does not match its own stamp: {e}"
            ))
        })?;
    let written = parse_page(page_id, &text)
        .map_err(|e| malformed(format!("the page to write does not parse: {e}")))?;
    Ok(Applied {
        state: PromotionState::of(&written.okf(), roster),
        text,
        page_digest: digest,
    })
}

/// A `verified` stamp that cites a decision, as `vault apply` writes one
/// (read back by `vault apply` to tell whether a case is already applied, and
/// by `vault verify`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DecisionStamp {
    /// Its position in the page's `verified` sequence.
    pub index: usize,
    /// The decider, `did:nostr:<hex>`.
    pub by: String,
    /// When the decision was signed.
    pub at: String,
    /// The decision's event id.
    pub decision: String,
    /// The proposal (kind 31402) the decision answered.
    pub proposal: Option<String>,
    /// The case id.
    pub case: Option<String>,
    /// The prior page's digest the proposal committed to.
    pub base: Option<String>,
    /// The whole page's digest when the stamp was written
    /// ([`attested_page_digest`]).
    pub page_digest: Option<String>,
    /// Ontomark's review binding (`sha256-v1:`, VisionFlow ADR-2024).
    pub content_digest: Option<String>,
    /// Marked `signer: no human signer` (a custodial decision applied under
    /// `--allow-no-human-signer`).
    pub no_human_signer: bool,
}

/// Every `verified` stamp of the page that carries a `decision`, in order.
///
/// # Errors
/// When the page does not parse.
pub fn decision_stamps(text: &str) -> Result<Vec<DecisionStamp>, String> {
    let page = parse_page("", text).map_err(|e| format!("the page does not parse: {e}"))?;
    let ext = |stamp: &Stamp, key: &str| {
        stamp
            .extensions
            .get(key)
            .and_then(Yaml::as_str)
            .map(str::to_owned)
    };
    Ok(page
        .okf()
        .verified
        .iter()
        .enumerate()
        .filter_map(|(index, stamp)| {
            Some(DecisionStamp {
                index,
                by: stamp.by.as_string(),
                at: stamp.at.clone(),
                decision: ext(stamp, "decision")?,
                proposal: ext(stamp, "proposal"),
                case: ext(stamp, "case"),
                base: ext(stamp, "base"),
                page_digest: ext(stamp, "page_digest"),
                content_digest: ext(stamp, "content_digest"),
                no_human_signer: ext(stamp, "signer").as_deref() == Some("no human signer"),
            })
        })
        .collect())
}

impl DecisionStamp {
    /// Whether the stamp carries everything `vault apply` writes, each in its
    /// form: the decider `did:nostr:<64 hex>`, the decision and proposal ids
    /// (64 hex), a vault case id, the base (`sha256:<hex>` or `absent`), the
    /// page digest (`sha256:<hex>`) and ontomark's `sha256-v1:` binding.
    ///
    /// # Errors
    /// The first thing missing or malformed.
    pub fn well_formed(&self) -> Result<(), String> {
        let hex_id = |name: &str, v: Option<&str>| match v {
            Some(v) if is_hex64(v) => Ok(()),
            Some(v) => Err(format!("its {name} `{v}` is not a 64-hex event id")),
            None => Err(format!("it has no {name}")),
        };
        match self.by.strip_prefix("did:nostr:") {
            Some(k) if is_hex64(k) => {}
            _ => {
                return Err(format!(
                    "its decider `{}` is not did:nostr:<64 hex>",
                    self.by
                ))
            }
        }
        hex_id("decision", Some(&self.decision))?;
        hex_id("proposal", self.proposal.as_deref())?;
        match self.case.as_deref() {
            Some(c) => {
                digest_of_case_id(c).map_err(|e| format!("its case: {e}"))?;
            }
            None => return Err("it has no case".to_owned()),
        }
        match self.base.as_deref() {
            Some(b) if b == PAGE_ABSENT || is_sha256_digest(b) => {}
            Some(b) => return Err(format!("its base `{b}` is not a page digest")),
            None => return Err("it has no base (the page it was proposed against)".to_owned()),
        }
        match self.page_digest.as_deref() {
            Some(d) if is_sha256_digest(d) => {}
            Some(d) => return Err(format!("its page_digest `{d}` is not sha256:<64 hex>")),
            None => return Err("it has no page_digest".to_owned()),
        }
        match self.content_digest.as_deref() {
            Some(d) if d.starts_with("sha256-v1:") => Ok(()),
            Some(d) => Err(format!(
                "its content_digest `{d}` is not ontomark's sha256-v1 binding"
            )),
            None => Err("it has no content_digest".to_owned()),
        }
    }

    /// Whether the decider is a human principal of `roster`.
    #[must_use]
    pub fn decider_is_human(&self, roster: &Roster) -> bool {
        let key = self
            .by
            .strip_prefix(crate::principal::DID_NOSTR)
            .unwrap_or(&self.by);
        roster.is_human(&Actor::Did(key.to_owned()))
    }

    /// Whether `text`, the page as it is now, is the page this stamp was
    /// written into: its `page_digest` is the page's ([`attested_page_digest`])
    /// and ontomark's binding is current.
    ///
    /// # Errors
    /// Why not.
    pub fn matches_page(&self, text: &str) -> Result<(), String> {
        let claimed = self.page_digest.as_deref().unwrap_or_default();
        if attested_page_digest(text, claimed).as_deref() != Some(claimed) {
            return Err(format!(
                "the page is not the page the stamp attests ({claimed}): it changed after the stamp was written"
            ));
        }
        let fresh = ontomark_parse::certification::freshness(
            &crate::header_edit::document(text),
            "verified",
            None,
            self.content_digest.as_deref(),
        );
        if fresh != ontomark_parse::certification::Freshness::Current {
            return Err(format!(
                "ontomark's binding of the stamp is not current ({fresh:?})"
            ));
        }
        Ok(())
    }
}

/// Why a page's latest decision stamp does not pass [`check_latest_stamp`], in
/// the order the check runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StampFault {
    /// The page's stamps cannot be read.
    Unreadable(String),
    /// No stamp cites a decision (there may be a hand-written review stamp).
    NoDecision,
    /// The latest decision stamp is not in the form `vault apply` writes.
    Malformed(String),
    /// The page's text is not the text the stamp attests. Why is not known: it
    /// was edited, or the stamp was copied or typed by hand.
    Mismatch {
        /// The stamp the page carries.
        stamp: Box<DecisionStamp>,
        /// What does not match.
        detail: String,
    },
    /// The latest change was applied with no human signer.
    NoHumanSigner,
    /// The decider (given) is not a human principal of the roster.
    NotHuman(String),
}

/// The offline check of a page's latest decision stamp: well-formed, matching
/// this text, and naming a human of the `roster`. It asks nobody and checks no
/// signature, and the digests use no key, so a stamp that passes is still only a
/// claim. The stamp binds neither file name nor identity: a copied or renamed
/// page passes with the stamp of the original.
///
/// # Errors
/// The first [`StampFault`] met.
pub fn check_latest_stamp(text: &str, roster: &Roster) -> Result<DecisionStamp, StampFault> {
    let stamp = decision_stamps(text)
        .map_err(StampFault::Unreadable)?
        .pop()
        .ok_or(StampFault::NoDecision)?;
    stamp.well_formed().map_err(StampFault::Malformed)?;
    if let Err(detail) = stamp.matches_page(text) {
        return Err(StampFault::Mismatch {
            stamp: Box::new(stamp),
            detail,
        });
    }
    if stamp.no_human_signer {
        return Err(StampFault::NoHumanSigner);
    }
    if !stamp.decider_is_human(roster) {
        return Err(StampFault::NotHuman(stamp.by));
    }
    Ok(stamp)
}

/// What the offline check says of a page's approval, in the words shown to an
/// analyst (ADR-2267). None of them means "verified": that takes the
/// signed events, which only `vault verify` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApprovalState {
    /// The latest decision stamp passes [`check_latest_stamp`].
    Claimed,
    /// The latest decision stamp names a human, but does not match the text. The
    /// page may have been edited since, or never approved: a stamp can be typed
    /// by hand or pasted from another page.
    Mismatch,
    /// No stamp cites a decision.
    Never,
    /// A decision stamp is there, but it is malformed or names no human of the
    /// roster.
    Unconfirmed,
}

impl ApprovalState {
    /// The state's name in node metadata and in the sync's answer.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "approval_claimed",
            Self::Mismatch => "approval_mismatch",
            Self::Never => "never_approved",
            Self::Unconfirmed => "unconfirmed",
        }
    }
}

/// The [`ApprovalState`] of the page `text`.
#[must_use]
pub fn approval_state(text: &str, roster: &Roster) -> ApprovalState {
    match check_latest_stamp(text, roster) {
        Ok(_) => ApprovalState::Claimed,
        Err(StampFault::NoDecision) => ApprovalState::Never,
        Err(StampFault::Mismatch { stamp, .. })
            if !stamp.no_human_signer && stamp.decider_is_human(roster) =>
        {
            ApprovalState::Mismatch
        }
        Err(_) => ApprovalState::Unconfirmed,
    }
}

/// The page's `verified` entries as written (a single entry reads as one).
fn verified_entries(page: &Page) -> Vec<Yaml> {
    match page.frontmatter.get("verified") {
        Some(Yaml::Sequence(items)) => items.clone(),
        Some(Yaml::Null) | None => Vec::new(),
        Some(other) => vec![other.clone()],
    }
}

fn put(stamp: &mut Stamp, key: &str, value: &str) {
    stamp
        .extensions
        .insert(key.to_owned(), Yaml::String(value.to_owned()));
}

/// Whether a `verified` entry may be a human's review: its `by` is a person
/// (whatever its date), a key the roster does not list as something else (it
/// may have been a person's when it signed; `vault apply` marks the stamps that
/// are not a human's), or cannot be read, as the retired `human:` spelling
/// cannot.
fn may_be_human(entry: &Yaml, roster: &Roster) -> bool {
    match entry
        .get("by")
        .and_then(Yaml::as_str)
        .map(str::parse::<Actor>)
    {
        Some(Ok(actor @ Actor::Did(_))) => {
            let marked = entry.get("signer").and_then(Yaml::as_str) == Some("no human signer");
            roster.is_human(&actor) || (roster.resolve(&actor).is_none() && !marked)
        }
        Some(Ok(_)) => false,
        Some(Err(_)) | None => true,
    }
}

/// The entries of the header that say, or that a YAML reader other than this
/// one could take to say, the page's `status` or `verified`.
fn review_fields(page: &Page) -> Vec<(String, Yaml)> {
    page.frontmatter
        .map
        .iter()
        .filter_map(|(key, value)| Some((key.as_str()?, value)))
        .filter(|(key, _)| {
            *key == "<<" || ["status", "verified"].contains(&key.to_lowercase().as_str())
        })
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ontomark_parse::certification::{freshness, Freshness};

    const B41: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    const STRANGER: &str = "94773a699927da1ef879b90843890b1fe0e671ae898163f4337dcbe5f96992c0";
    const PAGE: &str = "Knowledge Graph";

    fn roster() -> Roster {
        Roster::from_yaml_str(&format!(
            "principals:\n  - did: did:nostr:{B41}\n    label: jjohare\n    kind: human\n"
        ))
    }

    /// A one-file diff over texts with the same number of lines: every line is
    /// context unless it differs, in the shape `similar` renders.
    fn swap_diff(before: &str, after: &str) -> String {
        let (old, new): (Vec<&str>, Vec<&str>) = (
            before.split_inclusive('\n').collect(),
            after.split_inclusive('\n').collect(),
        );
        assert_eq!(old.len(), new.len());
        let mut out = format!(
            "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,{n} +1,{n} @@\n",
            n = old.len()
        );
        for (o, n) in old.iter().zip(&new) {
            if o == n {
                out.push_str(&format!(" {o}"));
            } else {
                out.push_str(&format!("-{o}+{n}"));
            }
        }
        out
    }

    /// A one-hunk diff replacing every line of `before` with `after`.
    fn whole_diff(before: &str, after: &str) -> String {
        let mut out = format!(
            "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,{} +1,{} @@\n",
            before.split_inclusive('\n').count(),
            after.split_inclusive('\n').count()
        );
        for line in before.split_inclusive('\n') {
            out.push_str(&format!("-{line}"));
        }
        for line in after.split_inclusive('\n') {
            out.push_str(&format!("+{line}"));
        }
        out
    }

    fn create_diff(after: &str) -> String {
        let mut out = format!(
            "--- /dev/null\n+++ b/{PAGE}\n@@ -0,0 +1,{} @@\n",
            after.lines().count()
        );
        for line in after.split_inclusive('\n') {
            out.push_str(&format!("+{line}"));
        }
        out
    }

    const DRAFT: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";
    const DRAFT_AFTER: &str = "---\ntype: Class\nquality: 0.55\n---\nbody\n";

    fn stable_page() -> String {
        format!(
            "---\ntype: Class\nstatus: stable\nverified:\n- by: did:nostr:{B41}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n"
        )
    }

    fn proposal_with(level: Level, diff: String) -> PatchProposal {
        PatchProposal::new(
            level,
            "urn:ngm:class:knowledge-graph",
            PAGE,
            "quality is understated",
            diff,
            vec![],
            "process:vault/1.0",
            "visionGraph@abc1234",
            "2026-12-30T00:00:00Z",
        )
    }

    fn amend() -> PatchProposal {
        proposal_with(Level::Content, swap_diff(DRAFT, DRAFT_AFTER))
    }

    fn citation(proposal: &PatchProposal, decider: &str, human: bool) -> Citation {
        Citation {
            case_id: case_id_for(proposal),
            proposal_event_id: "a".repeat(64),
            proposal_signed_at: "2026-12-20T10:00:00Z".into(),
            decision_event_id: "b".repeat(64),
            decision_signed_at: "2026-12-21T09:30:00Z".into(),
            decider: decider.into(),
            human,
        }
    }

    fn written(applied: Applied) -> (String, PromotionState) {
        (applied.text, applied.state)
    }

    /// [`apply_promotion`] with the proposal bound (`base`) to the page it is
    /// applied to, as `vault propose` binds it to the page it read.
    fn apply_bound(
        page_id: &str,
        current: Option<&str>,
        proposal: &PatchProposal,
        citation: &Citation,
        roster: &Roster,
    ) -> Result<Applied, ApplyRefusal> {
        let bound = proposal.clone().with_base(page_digest(current));
        apply_promotion(page_id, current, &bound, citation, roster)
    }

    fn code<T: std::fmt::Debug>(r: Result<T, ApplyRefusal>) -> &'static str {
        r.unwrap_err().code()
    }

    #[test]
    fn binding_accepts_a_genuine_proposal() {
        let p = amend().with_base(page_digest(Some(DRAFT)));
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(bind_request(&case_id_for(&p), &json).unwrap(), p);
    }

    #[test]
    fn binding_refuses_altered_content() {
        let p = amend();
        let json = serde_json::to_string(&p).unwrap().replace("0.55", "9.99");
        assert_eq!(
            code(bind_request(&case_id_for(&p), &json)),
            "DIGEST_MISMATCH"
        );
        assert_eq!(code(bind_request(&case_id_for(&p), "{}")), "MALFORMED");
    }

    #[test]
    fn binding_refuses_another_cases_content() {
        let p = amend();
        let other = proposal_with(
            Level::Content,
            swap_diff(DRAFT, "---\ntype: Class\nquality: 0.9\n---\nbody\n"),
        );
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(
            code(bind_request(&case_id_for(&other), &json)),
            "CASE_MISMATCH"
        );
    }

    /// Item 2: the case prefix is `vault-`,
    /// outside `vc-` in both directions, and the old forms are refused with
    /// a message naming the new one. Failed at 23a0e07b2 (`vc-vault-`).
    #[test]
    fn the_case_prefix_does_not_overlap_visionclaws() {
        let id = case_id_for(&amend());
        assert!(id.starts_with("vault-"), "{id}");
        assert!(!id.starts_with("vc-") && !"vc-".starts_with(VAULT_CASE_PREFIX));
    }

    #[test]
    fn binding_refuses_the_old_and_foreign_case_ids() {
        let p = amend();
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(code(bind_request(p.digest_hex(), &json)), "LEGACY_CASE_ID");
        let old = format!("{LEGACY_VAULT_CASE_PREFIX}{}", p.digest_hex());
        assert_eq!(code(bind_request(&old, &json)), "LEGACY_CASE_ID");
        assert!(bind_request(&old, &json)
            .unwrap_err()
            .to_string()
            .contains("vault-<digest>"));
        assert_eq!(code(bind_request("some-case", &json)), "NOT_A_VAULT_CASE");
        let upper = format!("{VAULT_CASE_PREFIX}{}", p.digest_hex().to_uppercase());
        assert_eq!(code(bind_request(&upper, &json)), "NOT_A_VAULT_CASE");
        let short = format!("{VAULT_CASE_PREFIX}abc");
        assert_eq!(code(bind_request(&short, &json)), "NOT_A_VAULT_CASE");
    }

    #[test]
    fn binding_refuses_grouped_and_blocked() {
        let grouped = amend().with_pages(["Other".to_owned()]);
        let json = serde_json::to_string(&grouped).unwrap();
        assert_eq!(code(bind_request(&case_id_for(&grouped), &json)), "GROUPED");

        let mut blocked = amend();
        blocked.blockers = vec![crate::promotion::Blocker::new("CONFLICT", "x")];
        let json = serde_json::to_string(&blocked).unwrap();
        assert_eq!(code(bind_request(&case_id_for(&blocked), &json)), "BLOCKED");
    }

    #[test]
    fn a_human_decision_makes_a_draft_page_stable_with_both_citations() {
        let p = amend();
        let c = citation(&p, B41, true);
        let (text, state) = written(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        assert_eq!(state, PromotionState::HumanReviewed);

        let page = parse_page(PAGE, &text).unwrap();
        assert_eq!(page.frontmatter.text("status").as_deref(), Some("stable"));
        assert_eq!(page.frontmatter.text("quality").as_deref(), Some("0.55"));
        let verified = page.okf().verified;
        assert_eq!(verified.len(), 2, "Propose stamp first, then the decision");
        assert_eq!(verified[0].by.as_string(), "process:vault/1.0");
        assert_eq!(verified[0].at, c.proposal_signed_at);
        assert_eq!(
            verified[0]
                .extensions
                .get("proposal")
                .and_then(Yaml::as_str),
            Some(c.proposal_event_id.as_str())
        );
        let decision = &verified[1];
        assert_eq!(decision.by.as_string(), format!("did:nostr:{B41}"));
        assert_eq!(decision.at, c.decision_signed_at);
        for (key, want) in [
            ("decision", &c.decision_event_id),
            ("proposal", &c.proposal_event_id),
            ("case", &c.case_id),
        ] {
            assert_eq!(
                decision.extensions.get(key).and_then(Yaml::as_str),
                Some(want.as_str()),
                "{key}"
            );
        }
        let digest = decision
            .extensions
            .get("content_digest")
            .and_then(Yaml::as_str)
            .unwrap();
        assert_eq!(
            freshness(
                &ontomark_parse::Document::parse(&text),
                "verified",
                None,
                Some(digest)
            ),
            Freshness::Current
        );
        assert!(cites_decision(&text, &c.decision_event_id));
    }

    #[test]
    fn a_decider_the_roster_does_not_call_human_is_refused() {
        let p = amend();
        let c = citation(&p, STRANGER, true);
        assert_eq!(
            code(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster())),
            "NOT_HUMAN"
        );
    }

    #[test]
    fn a_custodial_decision_is_stamped_without_promoting() {
        let p = amend();
        let c = citation(&p, STRANGER, false);
        let (text, state) = written(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        assert_eq!(state, PromotionState::MachineConfirmed);
        let page = parse_page(PAGE, &text).unwrap();
        assert_ne!(page.frontmatter.text("status").as_deref(), Some("stable"));
        let last = page.okf().verified.pop().unwrap();
        assert_eq!(last.by.as_string(), format!("did:nostr:{STRANGER}"));
        assert_eq!(
            last.extensions.get("signer").and_then(Yaml::as_str),
            Some("no human signer")
        );
        assert!(last.extensions.contains_key("content_digest"));
        assert!(cites_decision(&text, &c.decision_event_id));
    }

    #[test]
    fn a_human_demotion_deprecates_the_page() {
        let before = stable_page();
        let after = before.replace("status: stable", "status: deprecated");
        let p = proposal_with(Level::Demotion, swap_diff(&before, &after));
        let c = citation(&p, B41, true);
        let (text, state) = written(apply_bound(PAGE, Some(&before), &p, &c, &roster()).unwrap());
        assert_eq!(state, PromotionState::Deprecated);
        let page = parse_page(PAGE, &text).unwrap();
        assert_eq!(
            page.frontmatter.text("status").as_deref(),
            Some("deprecated")
        );
        let last = page.okf().verified.pop().unwrap();
        assert_eq!(last.by.as_string(), format!("did:nostr:{B41}"));
        assert_eq!(
            last.extensions.get("case").and_then(Yaml::as_str),
            Some(c.case_id.as_str())
        );
    }

    /// Steps the promotion rules do not have: a proposal in a human's name, and a
    /// demotion of a page that is deprecated already.
    #[test]
    fn a_step_the_promotion_rules_do_not_have_is_refused() {
        let mut p = amend();
        p.proposer = format!("did:nostr:{B41}");
        let c = citation(&p, B41, true);
        let r = apply_bound(PAGE, Some(DRAFT), &p, &c, &roster());
        assert_eq!(code(r), "ILLEGAL_TRANSITION");

        let before = stable_page().replace("status: stable", "status: deprecated");
        let after = before.replace("body", "body, again");
        let p = proposal_with(Level::Demotion, swap_diff(&before, &after));
        let c = citation(&p, B41, true);
        let r = apply_bound(PAGE, Some(&before), &p, &c, &roster());
        assert_eq!(code(r), "ILLEGAL_TRANSITION");
    }

    /// A header whose `status` or `verified` cannot be edited in place is refused, not rendered
    /// again.
    #[test]
    fn a_header_that_cannot_be_edited_in_place_is_refused() {
        for header in [
            "type: &t Class\nalso: *t\n",
            "type: Class\nverified: []\nstatus: >\n  draft\n",
        ] {
            let before = format!("---\n{header}---\nbody\n");
            let after = before.replace("body", "text");
            let p = proposal_with(Level::Content, swap_diff(&before, &after));
            let c = citation(&p, B41, true);
            let r = apply_bound(PAGE, Some(&before), &p, &c, &roster());
            assert_eq!(code(r), "HEADER_NOT_EDITABLE", "{header}");
        }
    }

    #[test]
    fn a_custodial_demotion_is_refused() {
        let before = stable_page();
        let after = before.replace("status: stable", "status: deprecated");
        let p = proposal_with(Level::Demotion, swap_diff(&before, &after));
        let c = citation(&p, B41, false);
        assert_eq!(
            code(apply_bound(PAGE, Some(&before), &p, &c, &roster())),
            "CUSTODIAL_DEMOTION"
        );
    }

    #[test]
    fn a_creation_applies_to_nothing_and_refuses_an_existing_page() {
        let p = proposal_with(Level::Content, create_diff(DRAFT)).with_kind(ProposalKind::Create);
        let c = citation(&p, B41, true);
        let (text, state) = written(apply_bound(PAGE, None, &p, &c, &roster()).unwrap());
        assert_eq!(state, PromotionState::HumanReviewed);
        assert!(text.contains("quality: 0.35"));
        assert_eq!(
            code(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster())),
            "PAGE_EXISTS"
        );
    }

    #[test]
    fn an_amendment_needs_the_page() {
        let p = amend();
        let c = citation(&p, B41, true);
        assert_eq!(code(apply_bound(PAGE, None, &p, &c, &roster())), "NO_PAGE");
    }

    #[test]
    fn a_page_that_drifted_inside_a_hunk_is_stale() {
        let p = amend();
        let c = citation(&p, B41, true);
        let drifted = DRAFT.replace("body", "a different body");
        assert_eq!(
            code(apply_bound(PAGE, Some(&drifted), &p, &c, &roster())),
            "STALE"
        );
    }

    /// The proposal applied once cannot apply again: the page is no longer
    /// the one it was made against.
    #[test]
    fn applying_the_result_again_is_stale() {
        let p = amend().with_base(page_digest(Some(DRAFT)));
        let c = citation(&p, B41, true);
        let (text, _) = written(apply_promotion(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        assert_eq!(
            code(apply_promotion(PAGE, Some(&text), &p, &c, &roster())),
            "STALE"
        );
    }

    /// An edit made after proposing,
    /// below the diff's context, is no longer carried in under the human's
    /// stamp: the page's digest is not the proposal's `base`. Failed at
    /// 23a0e07b2 (the injected line was written, `human-reviewed`).
    #[test]
    fn an_edit_after_proposing_outside_the_hunk_is_stale() {
        let base = "---\ntype: Class\nquality: 0.35\n---\nl1\nl2\nl3\nl4\nl5\nl6\n";
        let diff = format!(
            "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,6 +1,6 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n l1\n l2\n"
        );
        let p = proposal_with(Level::Content, diff).with_base(page_digest(Some(base)));
        let c = citation(&p, B41, true);
        assert!(apply_promotion(PAGE, Some(base), &p, &c, &roster()).is_ok());
        let drifted = base.replace("l6\n", "l6\nINJECTED AFTER PROPOSAL\n");
        let r = apply_promotion(PAGE, Some(&drifted), &p, &c, &roster());
        assert_eq!(r.map_err(|e| e.code()).err(), Some("STALE"));
        // A request without a base is refused at binding and at apply.
        let unbound = proposal_with(Level::Content, swap_diff(DRAFT, DRAFT_AFTER));
        let json = serde_json::to_string(&unbound).unwrap();
        assert_eq!(code(bind_request(&case_id_for(&unbound), &json)), "NO_BASE");
        assert_eq!(
            code(apply_promotion(PAGE, Some(DRAFT), &unbound, &c, &roster())),
            "NO_BASE"
        );
    }

    /// The stamp attests the digest of the whole page written: the page with
    /// the stamp's own value as the placeholder hashes to it, and any byte
    /// changed afterwards breaks it.
    #[test]
    fn the_stamp_attests_the_whole_page() {
        let p = amend();
        let c = citation(&p, B41, true);
        let a = apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap();
        assert!(is_sha256_digest(&a.page_digest));
        assert_eq!(
            attested_page_digest(&a.text, &a.page_digest).as_deref(),
            Some(a.page_digest.as_str())
        );
        assert!(
            a.text
                .contains(&format!("base: {}", page_digest(Some(DRAFT)))),
            "{}",
            a.text
        );
        let edited = a.text.replace("body", "body!");
        assert_ne!(
            attested_page_digest(&edited, &a.page_digest).as_deref(),
            Some(a.page_digest.as_str())
        );
        assert_eq!(page_digest(None), PAGE_ABSENT);
    }

    #[test]
    fn cites_decision_matches_the_stamp_case_insensitively() {
        let p = amend();
        let c = citation(&p, B41, true);
        let (text, _) = written(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        assert!(cites_decision(&text, &c.decision_event_id));
        assert!(cites_decision(&text, &c.decision_event_id.to_uppercase()));
        assert!(!cites_decision(&text, &"c".repeat(64)));
        assert!(!cites_decision(DRAFT, &c.decision_event_id));
        assert!(!cites_decision(
            "---\n: [unclosed\n---\n",
            &c.decision_event_id
        ));
    }

    #[test]
    fn an_amendment_of_a_stable_page_is_approved_again_by_the_human() {
        let before = stable_page();
        let after = before.replace("type: Class", "type: Concept");
        let p = proposal_with(Level::Content, swap_diff(&before, &after));
        let (text, state) = written(
            apply_bound(PAGE, Some(&before), &p, &citation(&p, B41, true), &roster()).unwrap(),
        );
        assert_eq!(state, PromotionState::HumanReviewed);
        assert!(text.contains("type: Concept"), "{text}");
        assert!(cites_decision(&text, &"b".repeat(64)), "{text}");
        let page = parse_page(PAGE, &text).unwrap();
        assert_eq!(page.okf().verified.len(), 2, "{text}");
        // A custodial decision cannot amend it: the human's earlier stamp
        // would read as a review of content no human saw.
        assert_eq!(
            code(apply_bound(
                PAGE,
                Some(&before),
                &p,
                &citation(&p, STRANGER, false),
                &roster()
            )),
            "CUSTODIAL_OVER_REVIEW"
        );
    }

    /// A custodial decision on a diff
    /// that strips a human's stamp (and `status: stable`) from a reviewed page
    /// is refused, judged on the page as stored. Failed at 23a0e07b2: the
    /// page was written `machine-confirmed`, the human's stamp gone.
    #[test]
    fn a_custodial_diff_that_strips_the_human_stamp_is_refused() {
        let before = stable_page();
        let diff = format!(
            "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -1,8 +1,5 @@\n ---\n-type: Class\n-status: stable\n-verified:\n-- by: did:nostr:{B41}\n-  at: 2026-01-01T00:00:00Z\n+type: Concept\n+status: draft\n ---\n body\n"
        );
        let p = proposal_with(Level::Content, diff);
        let r = apply_bound(
            PAGE,
            Some(&before),
            &p,
            &citation(&p, STRANGER, false),
            &roster(),
        );
        assert_eq!(r.map_err(|e| e.code()).err(), Some("CUSTODIAL_OVER_REVIEW"));
    }

    /// A custodial decision may not remove, alter or add a `verified` stamp
    /// or change `status`, even on a page no human reviewed; a human's
    /// decision may (the human saw the diff).
    #[test]
    fn only_a_human_decision_may_change_review_stamps() {
        let before = format!("---\ntype: Class\nverified:\n- by: process:vault/1.0\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        let without = "---\ntype: Class\n---\nbody\n".to_owned();
        let forged = format!("---\ntype: Class\nverified:\n- by: did:nostr:{B41}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n");
        for (from, to) in [
            (before.clone(), forged.clone()),
            (
                DRAFT.to_owned(),
                DRAFT.replace("type: Class", "type: Class\nstatus: stable"),
            ),
        ] {
            let diff = whole_diff(&from, &to);
            let p = proposal_with(Level::Content, diff);
            let r = apply_bound(
                PAGE,
                Some(&from),
                &p,
                &citation(&p, STRANGER, false),
                &roster(),
            );
            assert!(
                matches!(
                    r.as_ref().map_err(ApplyRefusal::code),
                    Err("REVIEW_STAMP_CHANGED" | "CUSTODIAL_OVER_REVIEW")
                ),
                "{from:?} -> {to:?}: {r:?}"
            );
        }
        let diff = whole_diff(&before, &without);
        let p = proposal_with(Level::Content, diff);
        assert_eq!(
            apply_bound(
                PAGE,
                Some(&before),
                &p,
                &citation(&p, STRANGER, false),
                &roster()
            )
            .map_err(|e| e.code())
            .err(),
            Some("REVIEW_STAMP_CHANGED")
        );
        let (text, _) = written(
            apply_bound(PAGE, Some(&before), &p, &citation(&p, B41, true), &roster()).unwrap(),
        );
        assert!(!text.contains("at: 2026-01-01T00:00:00Z"), "{text}");
    }

    /// Item 4: the stamp `vault apply` writes reads back well-formed and
    /// attesting its page; a page edited afterwards, or a hand-written stamp
    /// naming the decision, does not.
    #[test]
    fn a_written_stamp_reads_back_and_a_forged_one_does_not() {
        let p = amend();
        let c = citation(&p, B41, true);
        let a = apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap();
        let stamps = decision_stamps(&a.text).unwrap();
        assert_eq!(stamps.len(), 1);
        let s = &stamps[0];
        assert_eq!(s.decision, c.decision_event_id);
        s.well_formed().unwrap();
        s.matches_page(&a.text).unwrap();
        assert!(s
            .matches_page(&a.text.replace("body", "edited body"))
            .is_err());
        let forged = format!(
            "---\ntype: Class\nverified:\n- by: did:nostr:{B41}\n  at: 2026-12-21T09:30:00Z\n  decision: {}\n---\nunrelated\n",
            c.decision_event_id
        );
        let f = &decision_stamps(&forged).unwrap()[0];
        assert!(f.well_formed().is_err());
        assert!(f.matches_page(&forged).is_err());
    }

    /// Page ids that leave the vault or
    /// name what it never loads, and a diff naming another page, are refused
    /// at binding. Failed at 23a0e07b2: `../../outside`, `/tmp/…` and
    /// `sub/dir` bound, and the diff's file names were never compared.
    #[test]
    fn bad_page_ids_and_foreign_diff_headers_are_refused() {
        for page in [
            "../../outside",
            "/tmp/r19-absolute",
            "sub/../../x",
            ".hidden",
            "templates/x",
        ] {
            let diff =
                swap_diff(DRAFT, DRAFT_AFTER).replace(&format!("/{PAGE}"), &format!("/{page}"));
            let p = PatchProposal::new(
                Level::Content,
                "urn:x",
                page,
                "h",
                diff,
                vec![],
                "process:vault/1.0",
                "g",
                "2026-12-30T00:00:00Z",
            )
            .with_base(page_digest(Some(DRAFT)));
            let json = serde_json::to_string(&p).unwrap();
            assert_eq!(
                code(bind_request(&case_id_for(&p), &json)),
                "BAD_PAGE",
                "{page:?}"
            );
        }
        let diff = swap_diff(DRAFT, DRAFT_AFTER)
            .replace(&format!("a/{PAGE}"), "a/Other")
            .replace(&format!("b/{PAGE}"), "b/Other");
        let p = proposal_with(Level::Content, diff).with_base(page_digest(Some(DRAFT)));
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(code(bind_request(&case_id_for(&p), &json)), "BAD_PAGE");
        // A subdirectory page the vault loads binds; a creation must be flat.
        let diff = swap_diff(DRAFT, DRAFT_AFTER).replace(&format!("/{PAGE}"), "/ETSI/Domain");
        let p = PatchProposal::new(
            Level::Content,
            "urn:x",
            "ETSI/Domain",
            "h",
            diff,
            vec![],
            "process:vault/1.0",
            "g",
            "2026-12-30T00:00:00Z",
        )
        .with_base(page_digest(Some(DRAFT)));
        assert!(bind_request(&case_id_for(&p), &serde_json::to_string(&p).unwrap()).is_ok());
        let create = format!("--- /dev/null\n+++ b/ETSI/New\n@@ -0,0 +1,1 @@\n+x\n");
        let p = PatchProposal::new(
            Level::Content,
            "urn:x",
            "ETSI/New",
            "h",
            create,
            vec![],
            "process:vault/1.0",
            "g",
            "2026-12-30T00:00:00Z",
        )
        .with_kind(ProposalKind::Create)
        .with_base(PAGE_ABSENT);
        assert_eq!(
            code(bind_request(
                &case_id_for(&p),
                &serde_json::to_string(&p).unwrap()
            )),
            "BAD_PAGE"
        );
    }

    /// A page carries a change until the change is taken out: restored to the
    /// page it was made to, or without the stamp and the added lines.
    #[test]
    fn a_change_is_carried_until_it_is_taken_out() {
        let p = amend().with_base(page_digest(Some(DRAFT)));
        let c = citation(&p, B41, true);
        let text = apply_promotion(PAGE, Some(DRAFT), &p, &c, &roster())
            .unwrap()
            .text;
        let carries = |t: Option<&str>| carries_change(t, &c.case_id, &p);
        assert!(carries(Some(&text)));
        assert!(carries(Some(DRAFT_AFTER)), "the stamp alone was taken away");
        assert!(
            carries(Some("---\na: [\n---\n")),
            "a page that cannot be read"
        );
        assert!(!carries(Some(DRAFT)));
        assert!(!carries(Some(&DRAFT.replace("body", "another edit"))));
        assert!(!carries(None));
    }

    /// Any line a change added is the change: altering or deleting the others,
    /// or the stamp, does not take it out. Lines the diff shows as they were,
    /// and lines with nothing in them, say nothing.
    #[test]
    fn a_change_partly_taken_out_is_still_carried() {
        let after = DRAFT.replace("body", "body\n\nfirst claim\nsecond claim\n---");
        let p = proposal_with(Level::Content, whole_diff(DRAFT, &after))
            .with_base(page_digest(Some(DRAFT)));
        let carries = |t: &str| carries_change(Some(t), &case_id_for(&p), &p);
        assert!(carries(&after));
        assert!(carries(&after.replace("first claim", "another claim")));
        assert!(carries(&after.replace("second claim\n", "")));
        let altered = |t: &str| t.replace("first claim", "x").replace("second claim", "y");
        assert!(!carries(&altered(&after)));
        // The page still says its last change was this one.
        let stamped = apply_promotion(PAGE, Some(DRAFT), &p, &citation(&p, B41, true), &roster())
            .unwrap()
            .text;
        assert!(!change_is_left(&altered(&stamped), &p) && carries(&altered(&stamped)));
        // A change that only removed a line is taken out by putting it back.
        let shorter = DRAFT.replace("body\n", "");
        let p = proposal_with(Level::Content, whole_diff(DRAFT, &shorter))
            .with_base(page_digest(Some(DRAFT)));
        let carries = |t: &str| carries_change(Some(t), &case_id_for(&p), &p);
        assert!(carries(&shorter));
        assert!(!carries(&format!("{DRAFT}more\n")));
    }

    /// A page edited after its last decision stamp takes no further change,
    /// though the proposal commits to the page as edited, unless its diff
    /// shows the whole page.
    #[test]
    fn a_page_edited_after_its_stamp_takes_no_further_change() {
        let p = amend().with_base(page_digest(Some(DRAFT)));
        let page = apply_promotion(PAGE, Some(DRAFT), &p, &citation(&p, B41, true), &roster())
            .unwrap()
            .text;
        for (current, expected) in [
            (page.clone(), None),
            (
                format!("{page}an edit by hand\n"),
                Some("EDITED_AFTER_REVIEW"),
            ),
        ] {
            let after = format!("{current}the change proposed\n");
            let last = current.lines().count();
            let line = current.lines().last().unwrap();
            let part = format!(
                "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -{last},1 +{last},2 @@\n {line}\n+the change proposed\n"
            );
            for (diff, expected) in [(part, expected), (whole_diff(&current, &after), None)] {
                let p = proposal_with(Level::Content, diff).with_base(page_digest(Some(&current)));
                let refused = apply_promotion(
                    PAGE,
                    Some(&current),
                    &p,
                    &citation(&p, B41, true),
                    &roster(),
                )
                .err()
                .map(|e| e.code());
                assert_eq!(refused, expected);
            }
        }
    }

    /// No diff writes a person's review, or takes away the stamp of a signed
    /// decision, though a person approves it; a process's attestation, and an
    /// old stamp that cites no decision, are the author's to change.
    #[test]
    fn a_diff_never_writes_a_review() {
        let p = amend().with_base(page_digest(Some(DRAFT)));
        let page = apply_promotion(PAGE, Some(DRAFT), &p, &citation(&p, B41, true), &roster())
            .unwrap()
            .text;
        let entry = |by: &str, more: &str| {
            page.replacen(
                "verified:\n",
                &format!("verified:\n- by: {by}\n  at: 2026-01-01T00:00:00Z\n{more}"),
                1,
            )
        };
        let by_hand =
            format!("verified:\n- by: did:nostr:{B41}\n  at: 2026-01-01T00:00:00Z\n---\nbody");
        let old = DRAFT.replacen("---\nbody", &by_hand, 1);
        assert_ne!(old, DRAFT);
        for (before, after, allowed) in [
            (&page, entry("process:check/1.0", ""), true),
            (&page, entry(&format!("did:nostr:{B41}"), ""), false),
            (
                &page,
                entry("process:x/1.0", "  decision: invented\n"),
                false,
            ),
            (&page, page.replace("decision:", "decided:"), false),
            (
                &page,
                page.replace("  case: vault-", "  case: vault-0"),
                false,
            ),
            (&old, DRAFT.to_owned(), true),
        ] {
            assert_eq!(
                check_review_entries(Some(before), &after, &roster()).is_ok(),
                allowed,
                "{after}"
            );
            let p = proposal_with(Level::Content, whole_diff(before, &after))
                .with_base(page_digest(Some(before)));
            let refused =
                apply_promotion(PAGE, Some(before), &p, &citation(&p, B41, true), &roster());
            let code = refused.err().map(|e| e.code());
            assert_eq!(
                code,
                (!allowed).then_some("REVIEW_STAMP_CHANGED"),
                "{after}"
            );
        }
        assert!(
            check_review_entries(None, &page, &roster()).is_err(),
            "a creation"
        );
    }

    /// A page that does not parse is said to be that, not edited since a
    /// review it never had.
    #[test]
    fn a_page_that_does_not_parse_is_malformed() {
        let broken = "---\ntype: Class\ntype: Class\n---\nbody\n";
        let diff = format!("--- a/{PAGE}\n+++ b/{PAGE}\n@@ -5,1 +5,1 @@\n-body\n+better\n");
        let p = proposal_with(Level::Content, diff).with_base(page_digest(Some(broken)));
        let refused = apply_promotion(PAGE, Some(broken), &p, &citation(&p, B41, true), &roster());
        assert_eq!(refused.unwrap_err().code(), "MALFORMED");
    }

    #[test]
    fn the_approval_state_is_what_the_offline_check_can_say() {
        let p = amend();
        let c = citation(&p, B41, true);
        let (done, _) = written(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        assert_eq!(approval_state(&done, &roster()), ApprovalState::Claimed);
        assert_eq!(
            approval_state(&format!("{done}more\n"), &roster()),
            ApprovalState::Mismatch
        );
        assert_eq!(approval_state(DRAFT, &roster()), ApprovalState::Never);
        // Nobody on the roster: the same stamp, changed or not, names no human.
        let nobody = Roster::default();
        assert_eq!(approval_state(&done, &nobody), ApprovalState::Unconfirmed);
        assert_eq!(
            approval_state(&format!("{done}more\n"), &nobody),
            ApprovalState::Unconfirmed
        );
        let malformed = done.replace("base: ", "was: ");
        assert_ne!(malformed, done);
        assert_eq!(
            approval_state(&malformed, &roster()),
            ApprovalState::Unconfirmed
        );
    }

    #[test]
    fn the_approval_state_reads_the_latest_stamp_and_never_a_stamp_with_no_human() {
        let p = amend();
        let c = citation(&p, B41, true);
        let (done, _) = written(apply_bound(PAGE, Some(DRAFT), &p, &c, &roster()).unwrap());
        // A decision no human signed is no approval, even when it names a
        // person of the roster, and a later edit does not turn it into one.
        let custodial = citation(&p, B41, false);
        let (unsigned, _) =
            written(apply_bound(PAGE, Some(DRAFT), &p, &custodial, &roster()).unwrap());
        for page in [unsigned.clone(), format!("{unsigned}more\n")] {
            assert_eq!(approval_state(&page, &roster()), ApprovalState::Unconfirmed);
        }
        // A later, incomplete decision stamp is the one that counts.
        let mut lines: Vec<&str> = done.lines().collect();
        let entry = lines
            .iter()
            .rposition(|l| l.trim_start().starts_with("- by:"))
            .unwrap();
        let indent = &lines[entry][..lines[entry].find('-').unwrap()];
        let inside = format!("{indent}  ");
        let end = entry
            + 1
            + lines[entry + 1..]
                .iter()
                .take_while(|l| l.starts_with(&inside))
                .count();
        let by = lines[entry].to_owned();
        let decision = format!("{inside}decision: {}", "c".repeat(64));
        let at = format!("{inside}at: 2026-12-22T09:30:00Z");
        lines.splice(end..end, [by.as_str(), at.as_str(), decision.as_str()]);
        let later = lines.join("\n") + "\n";
        assert_eq!(decision_stamps(&later).unwrap().len(), 2, "{later}");
        assert_eq!(
            approval_state(&later, &roster()),
            ApprovalState::Unconfirmed
        );
        // Stamps that cannot be read are not "no stamp".
        assert_eq!(
            approval_state("---\nverified: [\n---\n", &roster()),
            ApprovalState::Unconfirmed
        );
    }
}
