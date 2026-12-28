//! The one durable state machine of a governance case.
//!
//! Every write to the case, decision, supersession and transition tables of
//! `enrichment.sqlite3` is in this module, and every change of a case's
//! `status` is one conditional `UPDATE … WHERE status = <from>` inside one
//! `BEGIN IMMEDIATE` transaction, logged in `enrichment_case_transitions` in
//! the same transaction. A source-scanning test (`writer_scan`:
//! `no_source_outside_the_lifecycle_module_writes_the_case_tables`, whole
//! statements across `src/`, `tests/`, `scripts/`, `crates/` and
//! `migrations/`) fails if any other file writes those tables.
//!
//! Until 2026-12-21 the lifecycle of an
//! elevation case was spread over the two elevation actors, the relay intake,
//! the decide routes, boot reconciliation and the write-back route, each with
//! its own in-memory working set, unconditional `set_status` writes and its
//! own reading of what a status meant. Three rounds of point fixes each left a
//! neighbouring defect. This module replaces those writers.
//!
//! ## States and transitions
//!
//! | from | to | cause | how |
//! |---|---|---|---|
//! | (none) | `pending` | opened | [`SqliteEnrichmentRepository::open_case`] |
//! | `pending` | `approved`, `rejected`, `reviewed` | decision | [`SqliteEnrichmentRepository::record_signed_decision`]; an unsigned administrative write only for a case that is not an elevation case |
//! | `pending` | `expired` | expiry | [`SqliteEnrichmentRepository::close_to_propose_anew`] (the visibility rule); never age |
//! | `pending` | `publish_failed` | publish refused | [`SqliteEnrichmentRepository::mark_publish_failed`] |
//! | `approved` | `superseded` | supersession | [`SqliteEnrichmentRepository::record_supersession`] |
//! | `approved` | `applying` | claim | [`SqliteEnrichmentRepository::claim_application`] |
//! | `approved` | `expired` | legacy reconciliation | [`SqliteEnrichmentRepository::reconcile_legacy_cases`] (boot) |
//! | `approved` | `elevating` | legacy reconciliation | [`SqliteEnrichmentRepository::reconcile_legacy_cases`] (boot; the recorded URL is kept) |
//! | `applying` | `elevating` | pull request opened | [`SqliteEnrichmentRepository::mark_elevating`] (the URL is kept) |
//! | `applying` | `failed` | application failed | [`SqliteEnrichmentRepository::mark_application_failed`] (the reason is kept), [`SqliteEnrichmentRepository::close_to_propose_anew`] |
//! | `approved`, `applying` | `approved` | waiting | [`SqliteEnrichmentRepository::hold_application`] (the approval stays, the reason is kept) |
//! | `applying` | `superseded` | supersession | [`SqliteEnrichmentRepository::confirm_in_force`], [`SqliteEnrichmentRepository::mark_application_failed`] |
//! | `applying` | `expired` | legacy reconciliation | [`SqliteEnrichmentRepository::reconcile_legacy_cases`] (boot; an earlier version's row with no signed approval) |
//! | `elevating` | `elevated`, `abandoned` | pull request resolved | [`SqliteEnrichmentRepository::resolve_pull_request`] |
//! | `elevating` | `failed` | legacy reconciliation | [`SqliteEnrichmentRepository::reconcile_legacy_cases`] (boot) |
//! | `failed` | `approved` | retry | [`SqliteEnrichmentRepository::retry_application`] |
//! | `failed` | `superseded` | supersession | [`SqliteEnrichmentRepository::record_supersession`] |
//!
//! `rejected`, `reviewed`, `expired`, `publish_failed`, `superseded`,
//! `elevated` and `abandoned` are terminal. `failed` is not: a deliberate
//! retry moves it back to `approved` while its approval is in force, and a
//! supersession moves it to `superseded`. A re-proposal never reopens a case;
//! it opens the next generation (`<base>--<n>`).
//!
//! What may move an elevation case (`vc-elev-…`, `vc-decelev-…`) out of
//! `pending` towards application is only a decision row that is signed and
//! attributed, built from the sealed [`VerifiedDecision`]; a claim needs that
//! row too, and the application re-admits the stored signed event.
//!
//! ## The outcome in force
//!
//! A case's outcome in force is computed by ONE SQL statement
//! ([`OUTCOME_IN_FORCE_SQL`], read through [`outcome_in_force_tx`]): start at
//! the signed decision that decided the case and follow its supersession
//! chain by its links (`superseded_event_id` → `superseding_event_id`). The
//! chain is a line: [`SqliteEnrichmentRepository::record_supersession`]
//! refuses a second successor of a decision or supersession that already has
//! one, whatever its signed date (this is not left to the forum), and the relay
//! intake keeps the refusal with its reason. Two successors of one link
//! recorded by an earlier version are ordered by when they were received
//! (`recorded_at_ms`, then the lower event id), never by a signer-chosen date
//! (L2 had dating ahead win; the earliest-signed rule that replaced
//! it let a backdated sibling win). The supersession,
//! the claim, the retry, the retry route and the application's own checks
//! all read it from there.
//!
//! What a recorded supersession does, by the state it finds the case in, when
//! it takes an approval out of force:
//!
//! | state | effect |
//! |---|---|
//! | `pending`, `expired`, `publish_failed` | none possible: no decision is recorded to supersede, so it is parked and blocks nothing |
//! | `approved` | `approved → superseded` (`application-stopped`); for a non-elevation case already written back, `pending-review` |
//! | `applying` | recorded `pending-review`; the application stops at its next step ([`SqliteEnrichmentRepository::confirm_in_force`] before the pull request is requested, or [`SqliteEnrichmentRepository::mark_application_failed`]): `applying → superseded`, and the row becomes `application-stopped`. If the pull request was already requested it is recorded (`elevating`, with that reason) and stays `pending-review` |
//! | `failed` | `failed → superseded` (`application-stopped`) |
//! | `elevating`, `elevated` | `pending-review`: applied (a pull request is open or merged); never reversed here (owner decision) |
//! | `abandoned`, `superseded`, `rejected`, `reviewed` | `recorded`: nothing was or will be applied |
//!
//! An approval coming INTO force through a supersession is never applied by
//! it: `pending-review` in every state. Nor is it applied afterwards: a case
//! may be applied only while EVERY link of its chain is approval-class
//! ([`OutcomeInForce::permits_application`]), so a chain that passed through
//! a refusal never applies from any state. From `approved` or `failed` the
//! refusal already moved the case to `superseded`; from `applying` the
//! application stops at its next step (`applying → superseded`) even when a
//! re-approval has superseded the refusal by then
//! (before, that re-approval was applied when it landed while `applying`).
//! The way on is a deliberate re-proposal. For an elevation case "applied" is
//! having entered `elevating`; the `:summary` write-back of a decide-route
//! approval (`writeback_committed`) no longer counts (H1 path 2).
//!
//! ## Invariants
//!
//! The property test (`lifecycle_properties`) drives random sequences of
//! events against the store and asserts these after every step.
//!
//! * **I1.** A case is claimed for application only if the outcome in force
//!   for it is an approval, from a signed, attributed decision, reached
//!   through approval-class links only (never through a refusal): the claim
//!   ([`SqliteEnrichmentRepository::claim_application`]), and so every retry,
//!   which must pass through a claim, read it from [`outcome_in_force_tx`]
//!   in the claim's own transaction; the retry transition and the retry
//!   route read it from the same statement. Hence a case in `approved` or
//!   `failed` always has an approval in force.
//! * **I2.** No pull request is requested for a case whose outcome in force
//!   is not an approval, on any path: the claim checks it, the application
//!   re-checks it in the store immediately before the pull request is
//!   requested ([`SqliteEnrichmentRepository::confirm_in_force`]), and boot
//!   only ever carries an existing pull request (never opens one). Timing
//!   around the external call itself is open for the owner (ADR-2233).
//! * **I3.** Each case's pull request is on a branch that belongs to that
//!   case alone (`GitHubPRService` names it from the case id); a case never
//!   adopts or overwrites another case's branch or pull request.
//! * **I4.** Every state has an exit or is deliberately terminal. Every
//!   terminal state permits a deliberate re-proposal of the subject except
//!   `elevated` (merged into the corpus): that is a deliberate permanent
//!   block, because a change to a merged page is a new subject.
//! * **I5.** Nothing that runs at boot fails or alters an application this
//!   same process started: each claim records the process that took it
//!   ([`ProcessMarker`]), boot reconciliation fails only an `applying` case
//!   claimed by another process (judged by its random id, never the clock),
//!   the legacy
//!   reconciliation touches only rows this code never writes, and the
//!   actors do not drive before their boot reconciliation has finished.
//!
//! ## Interactions of the review-4 additions
//!
//! * `failed → superseded`: taken by a supersession only; a retry is then
//!   refused (not `failed`); re-proposal allowed (`superseded`); boot
//!   ignores it; no expiry; the write-back route cannot reach it.
//! * `applying → superseded`: taken only by the application's own next step
//!   after a supersession, never by the supersession itself (so an
//!   application in flight is never pulled from under the actor); boot's
//!   interrupted-application step takes it instead of `failed` when the
//!   approval is no longer in force.
//! * The legacy transitions (`approved → expired`, `approved → elevating`,
//!   `elevating → failed`, `applying → expired`, cause
//!   `legacy_reconciliation`) run at boot only,
//!   before the actors drive, and only for rows this code never writes: an
//!   `approved` elevation case with no applicable signed approval or with a
//!   `pr_url` in its body, an `elevating` case with no pull request
//!   recorded, an `applying` case with no signed approval (the interrupted
//!   application step takes the same move if it meets one). A
//!   supersession, retry or re-proposal then sees an ordinary
//!   `expired`, `elevating` or `failed` case.

use std::sync::OnceLock;

use rusqlite::TransactionBehavior;
use serde::Serialize;

use super::{
    map_db_err, map_json_err, ApprovalRule, EnrichmentProposal, EnrichmentStoreError, Result,
    SqliteEnrichmentRepository, StoredDecision, StoredSupersession, SupersessionEffect,
    SupersessionOutcome,
};
use crate::services::signed_decision::VerifiedDecision;

// ---------------------------------------------------------------------------
// States
// ---------------------------------------------------------------------------

/// The status of a case. The stored form is [`CaseState::as_str`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseState {
    /// Opened, awaiting a decision.
    Pending,
    /// A decision approved it; nothing has been applied yet.
    Approved,
    /// A decision refused it.
    Rejected,
    /// A decision answered it with neither approval nor refusal (amend,
    /// delegate, …).
    Reviewed,
    /// Closed unanswered, to be proposed anew; also rows the removed age
    /// limit closed.
    Expired,
    /// The signed request could not be published, or the forum did not take
    /// the case: nobody can answer it.
    PublishFailed,
    /// An approval the forum superseded before it was applied.
    Superseded,
    /// Claimed for application; the external effect is under way.
    Applying,
    /// The corpus pull request is open; its URL is recorded.
    Elevating,
    /// The pull request merged.
    Elevated,
    /// The pull request closed unmerged.
    Abandoned,
    /// The application failed after its claim; the reason is recorded. A
    /// deliberate retry or a re-proposal follows.
    Failed,
}

impl CaseState {
    /// Every state, in table order.
    pub const ALL: [CaseState; 12] = [
        Self::Pending,
        Self::Approved,
        Self::Rejected,
        Self::Reviewed,
        Self::Expired,
        Self::PublishFailed,
        Self::Superseded,
        Self::Applying,
        Self::Elevating,
        Self::Elevated,
        Self::Abandoned,
        Self::Failed,
    ];

    /// The stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Reviewed => "reviewed",
            Self::Expired => "expired",
            Self::PublishFailed => "publish_failed",
            Self::Superseded => "superseded",
            Self::Applying => "applying",
            Self::Elevating => "elevating",
            Self::Elevated => "elevated",
            Self::Abandoned => "abandoned",
            Self::Failed => "failed",
        }
    }

    /// Parse a stored status. `published` is how the decision-elevation actor
    /// wrote a merged pull request before the two actors shared this state
    /// machine; such rows are read as [`CaseState::Elevated`] and never
    /// rewritten.
    pub fn parse(s: &str) -> Option<Self> {
        if s == "published" {
            return Some(Self::Elevated);
        }
        Self::ALL.into_iter().find(|st| st.as_str() == s)
    }

    /// No further transition leaves this state.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Rejected
                | Self::Reviewed
                | Self::Expired
                | Self::PublishFailed
                | Self::Superseded
                | Self::Elevated
                | Self::Abandoned
        )
    }

    /// A deliberate re-proposal of the same subject may open the next
    /// generation after a case in this state. Every terminal state permits
    /// it except `elevated`, a deliberate permanent block (I4: merged into the
    /// corpus; a change to the merged page is a new subject); `failed` permits
    /// it too. `pending` with no recorded
    /// request (a case from before requests were recorded, or one whose
    /// publication never completed) is also re-proposable: see
    /// [`next_generation`].
    pub const fn may_repropose_after(self) -> bool {
        matches!(
            self,
            Self::Rejected
                | Self::Reviewed
                | Self::Expired
                | Self::PublishFailed
                | Self::Superseded
                | Self::Abandoned
                | Self::Failed
        )
    }

    /// Whether the signed request that opened a case in this state must be
    /// kept in the request journal: a decision may still be admitted on it,
    /// or its approval may still be (re-)applied, which re-admits the signed
    /// decision against that request.
    pub const fn keeps_request(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Approved | Self::Applying | Self::Failed
        )
    }
}

impl std::fmt::Display for CaseState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What caused a transition. Stored in the transition log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// A recorded decision.
    Decision,
    /// Closed unanswered (formerly also for its age).
    Expiry,
    /// The request was not published or the forum did not take the case.
    PublishRefused,
    /// A recorded supersession stopped an unapplied approval.
    Supersession,
    /// The owning actor claimed the application.
    Claim,
    /// The corpus pull request was opened.
    PullRequestOpened,
    /// The application failed.
    ApplicationFailed,
    /// The pull request merged or closed.
    PullRequestResolved,
    /// A deliberate retry of a failed application.
    Retry,
    /// The application waits for something that is not a failure and is tried
    /// again by itself; the approval stays.
    Waiting,
    /// Boot: a row an earlier version left with no way out moved to a state
    /// that has one.
    Legacy,
}

impl Cause {
    /// The stored form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Expiry => "expiry",
            Self::PublishRefused => "publish_refused",
            Self::Supersession => "supersession",
            Self::Claim => "claim",
            Self::PullRequestOpened => "pull_request_opened",
            Self::ApplicationFailed => "application_failed",
            Self::PullRequestResolved => "pull_request_resolved",
            Self::Retry => "retry",
            Self::Waiting => "waiting",
            Self::Legacy => "legacy_reconciliation",
        }
    }
}

/// THE transition table: every allowed `(from, to)` pair and its cause.
/// Nothing else moves a case.
pub const TRANSITIONS: [(CaseState, CaseState, Cause); 20] = [
    (CaseState::Pending, CaseState::Approved, Cause::Decision),
    (CaseState::Pending, CaseState::Rejected, Cause::Decision),
    (CaseState::Pending, CaseState::Reviewed, Cause::Decision),
    (CaseState::Pending, CaseState::Expired, Cause::Expiry),
    (
        CaseState::Pending,
        CaseState::PublishFailed,
        Cause::PublishRefused,
    ),
    (
        CaseState::Approved,
        CaseState::Superseded,
        Cause::Supersession,
    ),
    (CaseState::Approved, CaseState::Applying, Cause::Claim),
    (CaseState::Approved, CaseState::Approved, Cause::Waiting),
    (CaseState::Applying, CaseState::Approved, Cause::Waiting),
    (CaseState::Approved, CaseState::Expired, Cause::Legacy),
    (CaseState::Approved, CaseState::Elevating, Cause::Legacy),
    (
        CaseState::Applying,
        CaseState::Elevating,
        Cause::PullRequestOpened,
    ),
    (
        CaseState::Applying,
        CaseState::Failed,
        Cause::ApplicationFailed,
    ),
    (
        CaseState::Applying,
        CaseState::Superseded,
        Cause::Supersession,
    ),
    (CaseState::Applying, CaseState::Expired, Cause::Legacy),
    (
        CaseState::Elevating,
        CaseState::Elevated,
        Cause::PullRequestResolved,
    ),
    (
        CaseState::Elevating,
        CaseState::Abandoned,
        Cause::PullRequestResolved,
    ),
    (CaseState::Elevating, CaseState::Failed, Cause::Legacy),
    (CaseState::Failed, CaseState::Approved, Cause::Retry),
    (
        CaseState::Failed,
        CaseState::Superseded,
        Cause::Supersession,
    ),
];

/// The cause under which `from → to` is allowed, or `None`.
pub fn transition_cause(from: CaseState, to: CaseState) -> Option<Cause> {
    TRANSITIONS
        .iter()
        .find(|(f, t, _)| *f == from && *t == to)
        .map(|(_, _, c)| *c)
}

// ---------------------------------------------------------------------------
// Elevation case ids and generations
// ---------------------------------------------------------------------------

/// The case-id prefixes of the two elevation actors. A case under either is
/// applied (a corpus pull request), so it moves towards application only on a
/// signed, attributed decision.
pub const ELEVATION_CASE_PREFIXES: [&str; 2] = ["vc-elev-", "vc-decelev-"];

/// Whether `case_id` is an elevation case, any generation.
///
/// A vault case (`vault-`, applied by `vault apply`, ADR-2234) takes the
/// same strict rules: it moves towards application only on a signed,
/// attributed decision.
pub fn is_elevation_case_id(case_id: &str) -> bool {
    ELEVATION_CASE_PREFIXES
        .iter()
        .any(|p| case_id.starts_with(p))
        || case_id.starts_with(vault_core::apply::VAULT_CASE_PREFIX)
}

/// Split a case id into its base id and generation: `<base>--<n>` with
/// `n >= 2`, else the id itself as generation 1. A slug never contains `--`.
pub fn generation_of(case_id: &str) -> (&str, u32) {
    match case_id.rsplit_once("--") {
        Some((base, n)) => match n.parse::<u32>() {
            Ok(g) if g >= 2 => (base, g),
            _ => (case_id, 1),
        },
        None => (case_id, 1),
    }
}

/// The case id of the `generation`-th proposal under `base`.
pub fn case_id_for_generation(base: &str, generation: u32) -> String {
    if generation <= 1 {
        base.to_string()
    } else {
        format!("{base}--{generation}")
    }
}

/// The request id a stored case records, if any.
pub fn recorded_request_id(p: &EnrichmentProposal) -> Option<String> {
    p.proposal_json
        .get("request_event_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
}

/// A pending case that records no request: opened before requests were
/// recorded (local `main`), or whose publication never completed. No signed
/// decision can be bound to it.
pub fn is_unbound_pending(p: &EnrichmentProposal) -> bool {
    p.status == CaseState::Pending.as_str() && recorded_request_id(p).is_none()
}

/// The body field that marks a pending case whose signed request the relay
/// has not confirmed it holds: `{ "reason",
/// "since_ms", "checks" }`. It is not a state: the case is `pending` and
/// bound to its request like any other (and
/// counts against the open-case budget like any other), and the field
/// goes when the relay confirms the request; after the case leaves
/// `pending` it is ignored. `since_ms` is when the request first went
/// unconfirmed and `checks` the relay checks since; the lifecycle view and
/// the case history show all three.
pub const REQUEST_UNCONFIRMED: &str = "request_unconfirmed";

/// The body field of a case that is closed because its text is not published:
/// the subject is proposed again by itself, as a new case. It is not a state:
/// the case is `expired`, or `failed` and not to be retried.
pub const TO_PROPOSE_ANEW: &str = "to_propose_anew";

/// Whether `p` closed for its subject to be proposed anew.
pub fn is_to_propose_anew(p: &EnrichmentProposal) -> bool {
    let closed = [CaseState::Expired.as_str(), CaseState::Failed.as_str()];
    p.proposal_json[TO_PROPOSE_ANEW] == true && closed.contains(&p.status.as_str())
}

fn unconfirmed_marker(reason: &str, since_ms: i64, checks: u32) -> serde_json::Value {
    serde_json::json!({ "reason": reason, "since_ms": since_ms, "checks": checks })
}

/// How many times the relay has been asked again about an unconfirmed
/// request (`Some(0)` right after publishing), or `None` when the case is not
/// a pending case with an unconfirmed request.
pub fn unconfirmed_checks(p: &EnrichmentProposal) -> Option<u32> {
    if p.status != CaseState::Pending.as_str() {
        return None;
    }
    p.proposal_json
        .get(REQUEST_UNCONFIRMED)
        .and_then(|m| m.get("checks"))
        .and_then(|c| c.as_u64())
        .map(|c| c as u32)
}

/// A case that counts against an actor's open-case budget: `pending` and
/// bound to a request, whether or not the relay has confirmed that request
/// (an earlier version had taken unconfirmed cases out
/// of the budget, so a relay that takes writes but answers slowly could be
/// sent about 30 cases an hour against a budget of 5). The re-check bound
/// (`case_application::UNCONFIRMED_WINDOW` and at least
/// `UNCONFIRMED_CHECK_LIMIT` relay checks) limits how long an unconfirmed
/// case holds its slot, so the budget is again an upper bound on the cases
/// the forum can see. An unbound legacy row does not count: nobody can
/// answer it.
pub fn counts_against_budget(p: &EnrichmentProposal) -> bool {
    p.status == CaseState::Pending.as_str() && !is_unbound_pending(p)
}

/// The unconfirmed marker of a pending case: `(reason, since_ms, checks)`,
/// or `None` when the case is not a pending case with an unconfirmed
/// request. `since_ms` is when the request first went unconfirmed; a
/// re-check never moves it forward.
pub fn unconfirmed_marker_of(p: &EnrichmentProposal) -> Option<(Option<String>, i64, u32)> {
    let checks = unconfirmed_checks(p)?;
    let m = p.proposal_json.get(REQUEST_UNCONFIRMED)?;
    Some((
        m.get("reason").and_then(|r| r.as_str()).map(str::to_string),
        m.get("since_ms").and_then(|t| t.as_i64()).unwrap_or(0),
        checks,
    ))
}

/// The generation a deliberate re-proposal of `base` may open, given every
/// stored case: `Ok(n)`, or `Err((case_id, status))` naming the case that
/// blocks it (open, being applied, or applied).
pub fn next_generation(
    base: &str,
    stored: &[EnrichmentProposal],
) -> std::result::Result<u32, (String, String)> {
    let latest = stored
        .iter()
        .filter(|p| generation_of(&p.case_id).0 == base)
        .max_by_key(|p| generation_of(&p.case_id).1);
    match latest {
        None => Ok(1),
        Some(p)
            if CaseState::parse(&p.status).is_some_and(CaseState::may_repropose_after)
                || is_unbound_pending(p) =>
        {
            Ok(generation_of(&p.case_id).1 + 1)
        }
        Some(p) => Err((p.case_id.clone(), p.status.clone())),
    }
}

// ---------------------------------------------------------------------------
// The approval bell
// ---------------------------------------------------------------------------

static APPROVALS: OnceLock<tokio::sync::watch::Sender<u64>> = OnceLock::new();

fn bell() -> &'static tokio::sync::watch::Sender<u64> {
    APPROVALS.get_or_init(|| tokio::sync::watch::channel(0).0)
}

/// A receiver that changes whenever a case enters `approved` in this process,
/// however the decision arrived (decide route, headset, relay, retry). The
/// owning actor then applies it from the store.
pub fn approvals() -> tokio::sync::watch::Receiver<u64> {
    bell().subscribe()
}

fn ring() {
    bell().send_modify(|n| *n = n.wrapping_add(1));
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// One logged transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseTransition {
    pub case_id: String,
    /// `None` for the row that opened the case.
    pub from_status: Option<String>,
    pub to_status: String,
    pub cause: String,
    /// Why (a failure, a refusal), when there is a reason.
    pub reason: Option<String>,
    /// What (the pull-request URL, the decision event id), when there is one.
    pub detail: Option<String>,
    pub at_ms: i64,
}

/// How a decision with no signed event is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsignedDecision {
    /// An unsigned administrative write (`POST /api/ingest/writeback`): it
    /// closes a pending case that is not an elevation case; an elevation case
    /// is refused ([`EnrichmentStoreError::ElevationNeedsSignedDecision`]).
    Administrative,
    /// A recommendation: recorded, the case left as it is.
    Recommendation,
    /// A record a system actor made (the EL++ consistency gate's refusal of
    /// an application): recorded, the case left as it is.
    SystemRecord,
}

/// Where a signed decision's provenance points, beside what the verified
/// event itself says.
#[derive(Debug, Clone, Default)]
pub struct DecisionProvenance {
    pub activity_urn: String,
    pub proposal_urn: Option<String>,
    pub owner_did: Option<String>,
    pub decided_at_ms: i64,
}

/// A supersession that could not be recorded when it arrived, kept durably:
/// `awaiting-target` while the decision it names is not recorded here,
/// `refused` (with the reason) when it was verified and refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParkedSupersession {
    pub superseding_event_id: String,
    pub case_id: String,
    pub superseded_event_id: String,
    /// The signed event, exactly as received.
    pub event_json: String,
    pub signed_at_s: i64,
    pub received_at_ms: i64,
    /// `awaiting-target` or `refused`.
    pub state: String,
    pub reason: Option<String>,
}

/// A parked supersession waiting for its target.
pub const AWAITING_TARGET: &str = "awaiting-target";
/// A parked supersession that was verified and refused.
pub const REFUSED: &str = "refused";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn log_transition(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    from: Option<&str>,
    to: &str,
    cause: &str,
    reason: Option<&str>,
    detail: Option<&str>,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO enrichment_case_transitions
             (case_id, from_status, to_status, cause, reason, detail, at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![case_id, from, to, cause, reason, detail, now_ms()],
    )?;
    Ok(())
}

/// The one conditional status write: `from → to` iff the case is in `from`.
fn conditional_update(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    from: CaseState,
    to: CaseState,
) -> rusqlite::Result<bool> {
    Ok(tx.execute(
        "UPDATE enrichment_proposals SET status = ?3, updated_at = unixepoch()
         WHERE case_id = ?1 AND status = ?2",
        rusqlite::params![case_id, from.as_str(), to.as_str()],
    )? == 1)
}

fn current_status(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    tx.query_row(
        "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
        [case_id],
        |r| r.get(0),
    )
    .optional()
}

// ---------------------------------------------------------------------------
// The outcome in force (I1): ONE statement
// ---------------------------------------------------------------------------

/// The outcome in force for case `?1`: the signed decision that decided the
/// case (the newest signed decision row; production records exactly one,
/// since a second signed decision on a decided case is refused), then its
/// supersession chain followed by its links. A link has one successor (a
/// second is refused when recorded); where an earlier version
/// recorded more than one, the first received (then the lowest event id) is
/// followed, so no signer-chosen date decides it.
/// The
/// last row of the walk is the outcome in force. `path` carries every
/// outcome on the walk, root first, separated by U+001F, so the caller can
/// tell whether the chain ever passed through a refusal (independent review
/// 6, F2) with the one classification of outcomes ([`ApprovalRule`]);
/// `ids` carries every event id on the walk the same way (hex, so the
/// separator cannot occur in it), so the caller can find the refused
/// siblings of any link. An action is signed
/// text and may itself contain U+001F, so `path` is trusted only when it
/// splits into exactly `depth + 1` outcomes.
pub const OUTCOME_IN_FORCE_SQL: &str = "
WITH RECURSIVE
  root AS (
    SELECT decision_event_id AS event_id, outcome, attributed
      FROM enrichment_decisions
     WHERE case_id = ?1 AND decision_event_id IS NOT NULL
     ORDER BY decision_created_at_s DESC, id DESC
     LIMIT 1),
  chain(event_id, outcome, depth, path, ids) AS (
    SELECT event_id, outcome, 0, outcome, event_id FROM root
    UNION ALL
    SELECT s.superseding_event_id, s.action, chain.depth + 1,
           chain.path || char(31) || s.action,
           chain.ids || char(31) || s.superseding_event_id
      FROM chain
      JOIN enrichment_supersessions s
        ON s.case_id = ?1 AND s.superseded_event_id = chain.event_id
     WHERE chain.depth < 4096
       AND s.superseding_event_id = (
             SELECT s2.superseding_event_id FROM enrichment_supersessions s2
              WHERE s2.case_id = ?1 AND s2.superseded_event_id = chain.event_id
              ORDER BY s2.recorded_at_ms ASC, s2.superseding_event_id ASC
              LIMIT 1))
SELECT root.event_id, root.outcome, root.attributed,
       chain.event_id, chain.outcome, chain.depth, chain.path, chain.ids
  FROM root, chain
 ORDER BY chain.depth DESC
 LIMIT 1";

/// How many supersession links [`OUTCOME_IN_FORCE_SQL`] follows at most (its
/// `chain.depth < 4096`). A walk that reaches it is unknown, not an answer.
pub const CHAIN_DEPTH_BOUND: i64 = 4096;

/// A case's outcome in force ([`OUTCOME_IN_FORCE_SQL`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutcomeInForce {
    /// The signed decision that decided the case: where the chain starts.
    pub decision_event_id: String,
    pub decision_outcome: String,
    /// Whether that decision is attributed (signed and verified here).
    pub decision_attributed: bool,
    /// The outcome in force: the decision itself (depth 0) or the last link
    /// of its supersession chain.
    pub event_id: String,
    pub outcome: String,
    /// How many supersession links were followed.
    pub depth: i64,
    /// Every outcome on the walk, the decision and each link, is
    /// approval-class: the chain never passed through a refusal or any
    /// other non-approval. False when the stored
    /// path does not split into exactly one outcome per link (an action
    /// containing the separator).
    pub chain_all_approval: bool,
    /// A supersession refused as a second successor of a link on this chain
    /// whose action is not approval-class (its event id), when there is one:
    /// the forum relayed two successors of one
    /// decision that disagree in class, and either side may have kept
    /// either, so the case is never applied. The
    /// same holds, since 2026-12-21, for a supersession, parked or refused, that names such a
    /// refused sibling whatever the sibling's class: the forum may have kept
    /// the sibling as the first successor, and then this one decides the
    /// outcome there.
    pub sibling_conflict: Option<String>,
    /// Which outcomes approve this case ([`ApprovalRule`]).
    #[serde(skip)]
    pub rule: ApprovalRule,
}

impl OutcomeInForce {
    /// The outcome in force is approval-class.
    pub fn is_approval(&self) -> bool {
        self.rule.approves(&self.outcome)
    }

    /// The case was decided by a signed, attributed approval (whatever is in
    /// force now).
    pub fn decided_by_approval(&self) -> bool {
        self.decision_attributed && self.rule.approves(&self.decision_outcome)
    }

    /// The case may be applied: it was decided by a signed, attributed
    /// approval, and every link of its chain is approval-class, so an
    /// approval has been in force throughout (I1). An approval that came
    /// back into force through a supersession of a refusal does not
    /// qualify, whatever state the case is in: a supersession never applies
    /// anything (before, only the root and the
    /// last link were read, so a reinstatement while `applying` was applied
    /// and the same chain from `approved` or `failed` was not).
    ///
    /// A walk that reached [`CHAIN_DEPTH_BOUND`] may have stopped short of the
    /// chain's end, so its outcome is unknown and never permits
    /// (before, a chain of more than 4,096 links was judged
    /// at link 4,096, so a rejection beyond it was ignored).
    pub fn permits_application(&self) -> bool {
        self.decided_by_approval()
            && self.is_approval()
            && self.chain_all_approval
            && self.sibling_conflict.is_none()
            && self.depth < CHAIN_DEPTH_BOUND
    }

    /// Why an application stops here, when it is the forum's conflicting
    /// supersessions, else `None`.
    pub fn conflict_reason(&self) -> Option<String> {
        self.sibling_conflict.as_ref().map(|refused| {
            format!(
                "the forum relayed conflicting supersessions: a link of this case's chain (outcome in force {}) has a \
                 second successor refused here, and {refused} is that sibling (not approval-class) or a supersession \
                 of it; either side may have kept either sibling, so nothing is applied; re-propose the subject",
                self.event_id
            )
        })
    }
}

/// Reason prefix of a supersession refused because the decision it names
/// already has a recorded successor.
const SECOND_SUCCESSOR: &str = "second_successor:";

/// The action a stored signed event names (its content's `action`), or
/// `None` when it cannot be read. Read leniently: the event was verified
/// when it was refused.
fn event_action(event_json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(event_json).ok()?;
    let content: serde_json::Value = serde_json::from_str(v.get("content")?.as_str()?).ok()?;
    Some(content.get("action")?.as_str()?.trim().to_string())
}

/// The first supersession refused as a second successor of one of `ids`
/// on `case_id` whose action is not approval-class (an unreadable action
/// counts: fail safe), by when it was received.
fn conflicting_sibling(
    c: &rusqlite::Connection,
    case_id: &str,
    ids: &[&str],
    rule: ApprovalRule,
) -> rusqlite::Result<Option<String>> {
    let mut st = c.prepare_cached(
        "SELECT superseding_event_id, superseded_event_id, event_json FROM enrichment_supersession_inbox
         WHERE case_id = ?1 AND state = 'refused' AND substr(reason, 1, length(?2)) = ?2
         ORDER BY received_at_ms, superseding_event_id",
    )?;
    let rows = st.query_map(rusqlite::params![case_id, SECOND_SUCCESSOR], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut refused_on_chain = Vec::new();
    for row in rows {
        let (id, target, json) = row?;
        let on_chain = ids.iter().any(|link| link.eq_ignore_ascii_case(&target));
        let approval = event_action(&json).is_some_and(|a| rule.approves(&a));
        if on_chain && !approval {
            return Ok(Some(id));
        }
        if on_chain {
            refused_on_chain.push(id);
        }
    }
    // An approval-class sibling refused here may be the forum's FIRST
    // successor; a supersession of it (parked for ever here, since the
    // sibling is never recorded, or refused) then decides the outcome on the
    // forum, so it counts as a conflict too, whatever its own class.
    if refused_on_chain.is_empty() {
        return Ok(None);
    }
    let mut st = c.prepare_cached(
        "SELECT superseding_event_id, superseded_event_id FROM enrichment_supersession_inbox
         WHERE case_id = ?1
         ORDER BY received_at_ms, superseding_event_id",
    )?;
    let rows = st.query_map([case_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (id, target) = row?;
        if refused_on_chain
            .iter()
            .any(|sibling| sibling.eq_ignore_ascii_case(&target))
        {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// A link of a decision chain held by another party (the forum), already
/// verified and admitted by the caller: the first-order decision (`target`
/// `None`) or a supersession naming `target`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainLink {
    pub event_id: String,
    /// The decision or supersession this link supersedes; `None` for the
    /// first-order decision.
    pub target: Option<String>,
    /// The signed action, as signed.
    pub action: String,
    pub signed_at_s: i64,
}

/// The outcome in force of a chain someone else holds (the forum's view of
/// one case), computed by THE statement ([`OUTCOME_IN_FORCE_SQL`]) and the
/// same [`OutcomeInForce`] rules, over a private in-memory copy of the case
/// tables that holds exactly `links` (point-of-use confirmation, added
/// 2026-12-21). Nothing is written to the store: the copy is a
/// scratch database that is dropped on return. `links` must hold exactly
/// one first-order decision and every link at most one successor (the
/// caller refuses anything else first); `None` when there is no first-order
/// decision. Every link counts as signed and attributed: the caller passes
/// only links it verified and admitted. `body` is the case's stored body,
/// which says what an approval of it approves ([`ApprovalRule`]).
pub fn outcome_in_force_of_chain(
    case_id: &str,
    body: &serde_json::Value,
    links: &[ChainLink],
) -> rusqlite::Result<Option<OutcomeInForce>> {
    let roots: Vec<&ChainLink> = links.iter().filter(|l| l.target.is_none()).collect();
    let [root] = roots.as_slice() else {
        return Ok(None);
    };
    let c = rusqlite::Connection::open_in_memory()?;
    c.execute_batch(super::CREATE_SCHEMA)?;
    super::apply_additive_migrations(&c)?;
    c.execute(
        "INSERT INTO enrichment_proposals (case_id, proposal_json, status) VALUES (?1, ?2, 'applying')",
        [case_id, &body.to_string()],
    )?;
    c.execute(
        "INSERT INTO enrichment_decisions
             (case_id, outcome, attributed, writeback_triggered, decision_event_id,
              decision_created_at_s, activity_urn, decided_at_ms)
         VALUES (?1, ?2, 1, 0, ?3, ?4, 'urn:visionclaw:forum-view', 0)",
        rusqlite::params![
            case_id,
            root.action,
            root.event_id.to_ascii_lowercase(),
            root.signed_at_s
        ],
    )?;
    for (n, link) in links.iter().enumerate() {
        let Some(target) = &link.target else { continue };
        c.execute(
            "INSERT INTO enrichment_supersessions
                 (superseding_event_id, case_id, superseded_event_id, superseded_outcome, signer,
                  action, signed_at_s, recorded_at_ms, authority, effect, case_status)
             VALUES (?1, ?2, ?3, '', 'forum-view', ?4, ?5, ?6, 'forum-view', 'recorded', 'applying')",
            rusqlite::params![
                link.event_id.to_ascii_lowercase(),
                case_id,
                target.to_ascii_lowercase(),
                link.action,
                link.signed_at_s,
                n as i64
            ],
        )?;
    }
    outcome_in_force_tx(&c, case_id)
}

/// Which outcomes approve `case_id`, from its stored body.
fn approval_rule_tx(c: &rusqlite::Connection, case_id: &str) -> rusqlite::Result<ApprovalRule> {
    use rusqlite::OptionalExtension;
    let body: Option<String> = c
        .query_row(
            "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1",
            [case_id],
            |r| r.get(0),
        )
        .optional()?;
    let body = body
        .and_then(|b| serde_json::from_str(&b).ok())
        .unwrap_or_default();
    Ok(ApprovalRule::of(case_id, &body))
}

/// THE read of a case's outcome in force, inside the caller's transaction
/// (or on a plain connection for a read). `None` when the case records no
/// signed decision.
pub fn outcome_in_force_tx(
    c: &rusqlite::Connection,
    case_id: &str,
) -> rusqlite::Result<Option<OutcomeInForce>> {
    use rusqlite::OptionalExtension;
    let rule = approval_rule_tx(c, case_id)?;
    let row = c
        .query_row(OUTCOME_IN_FORCE_SQL, [case_id], |r| {
            let path: String = r.get(6)?;
            let depth: i64 = r.get(5)?;
            let outcomes: Vec<&str> = path.split('\u{1f}').collect();
            Ok((
                OutcomeInForce {
                    decision_event_id: r.get(0)?,
                    decision_outcome: r.get(1)?,
                    decision_attributed: r.get::<_, i64>(2)? != 0,
                    event_id: r.get(3)?,
                    outcome: r.get(4)?,
                    depth,
                    // One outcome per link, or the path is not trusted (N4).
                    chain_all_approval: i64::try_from(outcomes.len()).ok() == Some(depth + 1)
                        && outcomes.iter().all(|o| rule.approves(o)),
                    sibling_conflict: None,
                    rule,
                },
                r.get::<_, String>(7)?,
            ))
        })
        .optional()?;
    let Some((mut f, ids)) = row else {
        return Ok(None);
    };
    let ids: Vec<&str> = ids.split('\u{1f}').collect();
    f.sibling_conflict = conflicting_sibling(c, case_id, &ids, rule)?;
    Ok(Some(f))
}

/// The case may be applied now ([`OutcomeInForce::permits_application`]).
fn permits_application(c: &rusqlite::Connection, case_id: &str) -> rusqlite::Result<bool> {
    Ok(outcome_in_force_tx(c, case_id)?.is_some_and(|f| f.permits_application()))
}

/// Why an application that may no longer proceed stops: the forum's
/// conflicting supersessions when that is why, else
/// `fallback`.
fn stop_reason(
    c: &rusqlite::Connection,
    case_id: &str,
    fallback: String,
) -> rusqlite::Result<String> {
    Ok(outcome_in_force_tx(c, case_id)?
        .and_then(|f| f.conflict_reason())
        .unwrap_or(fallback))
}

/// Whether `p` names a supersession refused here as a second successor on
/// its case.
fn names_refused_sibling_tx(
    c: &rusqlite::Connection,
    p: &ParkedSupersession,
) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM enrichment_supersession_inbox
                       WHERE case_id = ?1 AND superseding_event_id = ?2 AND state = 'refused'
                         AND substr(reason, 1, length(?3)) = ?3)",
        rusqlite::params![
            &p.case_id,
            p.superseded_event_id.to_ascii_lowercase(),
            SECOND_SUCCESSOR
        ],
        |r| r.get(0),
    )
}

/// When the forum's conflicting supersessions now stop `case_id`,
/// move an unapplied elevation case `approved` or
/// `failed → superseded` saying so (the table's supersession rows); an
/// `applying` one stops at its next step. A legacy row whose body names a
/// pull request is left for boot to track.
fn stop_on_conflict_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    by: &str,
) -> rusqlite::Result<()> {
    if !is_elevation_case_id(case_id) || body_pr_url_tx(tx, case_id)?.is_some() {
        return Ok(());
    }
    if let Some(why) = outcome_in_force_tx(tx, case_id)?.and_then(|f| f.conflict_reason()) {
        for from in [CaseState::Approved, CaseState::Failed] {
            if conditional_update(tx, case_id, from, CaseState::Superseded)? {
                log_transition(
                    tx,
                    case_id,
                    Some(from.as_str()),
                    CaseState::Superseded.as_str(),
                    Cause::Supersession.as_str(),
                    Some(&why),
                    Some(by),
                )?;
                break;
            }
        }
    }
    Ok(())
}

/// The pull-request URL an earlier version wrote into the case body, if any
/// (non-empty).
fn body_pr_url_tx(c: &rusqlite::Connection, case_id: &str) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    let body: Option<String> = c
        .query_row(
            "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1",
            [case_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body
        .and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok())
        .and_then(|b| {
            b.get("pr_url")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .map(str::to_string)
        })
        .filter(|u| !u.is_empty()))
}

// ---------------------------------------------------------------------------
// This process (I5)
// ---------------------------------------------------------------------------

/// This process as a claim records it: a random id, and (for the audit log
/// only) the instant it first opened the store. Boot reconciliation fails an
/// `applying` case only when another process claimed it (independent review
/// 4, M1: before, it failed every `applying` case, including one this
/// process had just claimed for a decision caught up at boot). Whose claim
/// it is is judged by the random id alone, never by the clock
/// (a claim dated after this process's start used to count as
/// live, so a clock that stepped backwards left an interrupted case
/// `applying` until a restart under a sane clock).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMarker {
    pub id: String,
    pub started_at_ms: i64,
}

static PROCESS: OnceLock<ProcessMarker> = OnceLock::new();

impl ProcessMarker {
    /// This process. Fixed the first time the store is opened (or asked).
    pub fn current() -> &'static ProcessMarker {
        PROCESS.get_or_init(|| ProcessMarker::fresh(now_ms()))
    }

    /// A new marker: tests use one to stand for another process.
    pub fn fresh(started_at_ms: i64) -> Self {
        Self {
            id: format!("{:016x}", rand::random::<u64>()),
            started_at_ms,
        }
    }

    /// What a claim by this process records as its detail.
    pub fn claim_detail(&self) -> String {
        format!(
            "claimed by process {} (started at {} ms)",
            self.id, self.started_at_ms
        )
    }
}

/// A decision row to insert, with the signed event kept for re-admission.
struct DecisionRow<'a> {
    d: &'a StoredDecision,
    event_json: Option<String>,
}

/// Insert `row` and, with `transition`, move its case `pending → <outcome>`,
/// inside `tx`. Order: a replay of a recorded event id is `(id, false)`; a
/// signed decision older than the newest signed one on the case is stale; the
/// insert; the conditional transition, whose failure leaves the insert
/// uncommitted (`CaseNotOpen`).
fn insert_decision_tx(
    tx: &rusqlite::Transaction<'_>,
    row: &DecisionRow<'_>,
    transition: bool,
) -> rusqlite::Result<std::result::Result<(i64, bool, bool), EnrichmentStoreError>> {
    use rusqlite::OptionalExtension;
    let d = row.d;
    if let Some(ref event_id) = d.decision_event_id {
        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM enrichment_decisions WHERE decision_event_id = ?1",
                [event_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(Ok((id, false, false)));
        }
    }
    if let Some(at) = d.decision_created_at_s {
        let newest: Option<i64> = tx.query_row(
            "SELECT MAX(decision_created_at_s) FROM enrichment_decisions
             WHERE case_id = ?1 AND decision_event_id IS NOT NULL",
            [&d.case_id],
            |r| r.get(0),
        )?;
        if let Some(newest) = newest.filter(|n| at < *n) {
            return Ok(Err(EnrichmentStoreError::StaleDecision(format!(
                "the decision on case {} is dated {at}, before the newest signed decision \
                 already recorded ({newest})",
                d.case_id
            ))));
        }
    }
    tx.execute(
        "INSERT INTO enrichment_decisions
             (case_id, outcome, attributed, broker_pubkey, reasoning,
              writeback_triggered, writeback_committed, activity_urn,
              proposal_urn, owner_did, decided_at_ms,
              decision_event_id, decision_created_at_s,
              approver_label, no_human_signer, request_signer, decision_event_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        rusqlite::params![
            &d.case_id,
            &d.outcome,
            d.attributed as i64,
            &d.broker_pubkey,
            &d.reasoning,
            d.writeback_triggered as i64,
            d.writeback_committed as i64,
            &d.activity_urn,
            &d.proposal_urn,
            &d.owner_did,
            d.decided_at_ms,
            &d.decision_event_id,
            d.decision_created_at_s,
            &d.approver_label,
            d.no_human_signer as i64,
            &d.request_signer,
            &row.event_json,
        ],
    )?;
    let id = tx.last_insert_rowid();
    let mut approved = false;
    if transition {
        let to = CaseState::parse(approval_rule_tx(tx, &d.case_id)?.status_for(&d.outcome))
            .unwrap_or(CaseState::Reviewed);
        if !conditional_update(tx, &d.case_id, CaseState::Pending, to)? {
            return Ok(Err(EnrichmentStoreError::CaseNotOpen {
                case_id: d.case_id.clone(),
                status: current_status(tx, &d.case_id)?.unwrap_or_else(|| "missing".into()),
            }));
        }
        log_transition(
            tx,
            &d.case_id,
            Some(CaseState::Pending.as_str()),
            to.as_str(),
            Cause::Decision.as_str(),
            None,
            d.decision_event_id
                .as_deref()
                .or(Some(d.activity_urn.as_str())),
        )?;
        approved = to == CaseState::Approved;
    }
    Ok(Ok((id, true, approved)))
}

/// `applying → superseded` because the approval left force while the case
/// was being applied, inside `tx`; the supersessions recorded against the
/// application in flight (`pending-review` with case status `applying`)
/// become `application-stopped`. True when it moved.
fn stop_application_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    reason: &str,
) -> rusqlite::Result<bool> {
    if !conditional_update(tx, case_id, CaseState::Applying, CaseState::Superseded)? {
        return Ok(false);
    }
    let in_force = outcome_in_force_tx(tx, case_id)?.map(|f| f.event_id);
    log_transition(
        tx,
        case_id,
        Some(CaseState::Applying.as_str()),
        CaseState::Superseded.as_str(),
        Cause::Supersession.as_str(),
        Some(reason),
        in_force.as_deref(),
    )?;
    tx.execute(
        "UPDATE enrichment_supersessions SET effect = 'application-stopped', case_status = 'superseded'
         WHERE case_id = ?1 AND effect = 'pending-review' AND case_status = 'applying'",
        [case_id],
    )?;
    Ok(true)
}

/// Why an `applying` row with no signed approval is closed: only an earlier
/// version could leave one (this code claims only on a signed, attributed
/// approval), so it is moved by the legacy rule
/// (before, it was logged as superseded by a supersession that never
/// happened).
const LEGACY_UNSIGNED_APPLYING: &str = "an earlier version left this case applying with no signed approval \
     recorded (an unsigned write-back approval, or none), so it can never be applied here. It may have \
     opened a pull request: check the corpus repository, then re-propose";

/// The case was decided by a signed, attributed approval (whatever is in
/// force now).
fn decided_by_signed_approval_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
) -> rusqlite::Result<bool> {
    Ok(outcome_in_force_tx(tx, case_id)?.is_some_and(|f| f.decided_by_approval()))
}

/// `applying → expired` under the legacy cause for a row with no signed
/// approval, inside `tx`. True when it moved.
fn close_legacy_unsigned_applying_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
) -> rusqlite::Result<bool> {
    if !conditional_update(tx, case_id, CaseState::Applying, CaseState::Expired)? {
        return Ok(false);
    }
    log_transition(
        tx,
        case_id,
        Some(CaseState::Applying.as_str()),
        CaseState::Expired.as_str(),
        Cause::Legacy.as_str(),
        Some(LEGACY_UNSIGNED_APPLYING),
        None,
    )?;
    Ok(true)
}

/// The end of a failed application, inside `tx`: `applying → failed` with
/// the reason while an approval is in force, else `applying → superseded`
/// (I1: a `failed` case always has an approval in force to retry), or, for
/// a legacy row with no signed approval at all, `applying → expired` under
/// the legacy cause.
fn finish_failed_application_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    reason: &str,
) -> rusqlite::Result<std::result::Result<bool, EnrichmentStoreError>> {
    if current_status(tx, case_id)?.as_deref() != Some(CaseState::Applying.as_str()) {
        return Ok(Ok(false));
    }
    if !decided_by_signed_approval_tx(tx, case_id)? {
        return Ok(Ok(close_legacy_unsigned_applying_tx(tx, case_id)?));
    }
    if !permits_application(tx, case_id)? {
        let why = stop_reason(
            tx,
            case_id,
            format!("the application ended ({reason}) after its approval was superseded"),
        )?;
        return Ok(Ok(stop_application_tx(tx, case_id, &why)?));
    }
    if !conditional_update(tx, case_id, CaseState::Applying, CaseState::Failed)? {
        return Ok(Ok(false));
    }
    log_transition(
        tx,
        case_id,
        Some(CaseState::Applying.as_str()),
        CaseState::Failed.as_str(),
        Cause::ApplicationFailed.as_str(),
        Some(reason),
        None,
    )?;
    Ok(Ok(true))
}

/// [`is_to_propose_anew`] in the transaction, for a case known to be closed.
fn is_to_propose_anew_tx(tx: &rusqlite::Transaction<'_>, case_id: &str) -> rusqlite::Result<bool> {
    use rusqlite::OptionalExtension;
    let marked: Option<Option<bool>> = tx
        .query_row(
            "SELECT json_extract(proposal_json, '$.' || ?2) FROM enrichment_proposals
             WHERE case_id = ?1 AND json_valid(proposal_json)",
            [case_id, TO_PROPOSE_ANEW],
            |r| r.get(0),
        )
        .optional()?;
    Ok(marked.flatten() == Some(true))
}

/// The case can still be applied here: an approval in force from a signed,
/// attributed decision whose signed event was kept (re-admission needs it).
fn applicable_approval_tx(tx: &rusqlite::Transaction<'_>, case_id: &str) -> rusqlite::Result<bool> {
    let Some(f) = outcome_in_force_tx(tx, case_id)? else {
        return Ok(false);
    };
    if !f.permits_application() || is_to_propose_anew_tx(tx, case_id)? {
        return Ok(false);
    }
    tx.query_row(
        "SELECT decision_event_json IS NOT NULL FROM enrichment_decisions WHERE decision_event_id = ?1",
        [&f.decision_event_id],
        |r| r.get(0),
    )
}

/// A pull request is recorded for the case: on its transition into
/// `elevating`, or (`body_has_pr`) in its body.
fn has_recorded_pull_request_tx(
    tx: &rusqlite::Transaction<'_>,
    case_id: &str,
    body_has_pr: bool,
) -> rusqlite::Result<bool> {
    if body_has_pr {
        return Ok(true);
    }
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM enrichment_case_transitions
                       WHERE case_id = ?1 AND to_status = 'elevating' AND detail IS NOT NULL)",
        [case_id],
        |r| r.get(0),
    )
}

impl SqliteEnrichmentRepository {
    /// Run `f` inside one `BEGIN IMMEDIATE` transaction: the write lock is
    /// taken before the first read, so a read-then-write never meets
    /// `SQLITE_BUSY_SNAPSHOT` from another connection's commit;
    /// a concurrent writer waits for the busy timeout instead.
    async fn immediate<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(
                &rusqlite::Transaction<'_>,
            ) -> rusqlite::Result<std::result::Result<T, EnrichmentStoreError>>
            + Send
            + 'static,
    {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
                match f(&tx)? {
                    Ok(v) => {
                        tx.commit()?;
                        Ok(Ok(v))
                    }
                    // Dropping `tx` rolls back.
                    Err(e) => Ok(Err(e)),
                }
            })
            .await
            .map_err(map_db_err)?
    }

    // -- opening ------------------------------------------------------------

    /// Open a case: insert its row as `pending`, never replace one. A row
    /// under `p.case_id` already existing (in any status) is refused with
    /// [`EnrichmentStoreError::CaseExists`] and left untouched. The body is
    /// stored as given; the owning actor inserts first and stamps the request
    /// id once the request is published ([`Self::stamp_request`]).
    pub async fn open_case(&self, p: &EnrichmentProposal) -> Result<()> {
        let case_id = p.case_id.clone();
        let category = p.category.clone();
        let source_iri = p.source_iri.clone();
        let body = serde_json::to_string(&p.proposal_json).map_err(map_json_err)?;
        self.immediate(move |tx| {
            if let Some(status) = current_status(tx, &case_id)? {
                return Ok(Err(EnrichmentStoreError::CaseExists { case_id, status }));
            }
            tx.execute(
                "INSERT INTO enrichment_proposals
                     (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', unixepoch(), unixepoch())",
                rusqlite::params![&case_id, &category, &source_iri, &body],
            )?;
            log_transition(
                tx,
                &case_id,
                None,
                CaseState::Pending.as_str(),
                "opened",
                None,
                None,
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// The decide core's stub for a case it has not seen (only the ingest
    /// write-back route may decide such a case): inserted as `pending` only if
    /// no row exists, in the same statement. True when inserted. Until
    /// 2026-12-21 this was an upsert after a separate read,
    /// which could overwrite a case body opened in between.
    pub async fn insert_stub_if_absent(&self, p: &EnrichmentProposal) -> Result<bool> {
        let case_id = p.case_id.clone();
        let category = p.category.clone();
        let source_iri = p.source_iri.clone();
        let body = serde_json::to_string(&p.proposal_json).map_err(map_json_err)?;
        self.immediate(move |tx| {
            let inserted = tx.execute(
                "INSERT INTO enrichment_proposals
                     (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', unixepoch(), unixepoch())
                 ON CONFLICT(case_id) DO NOTHING",
                rusqlite::params![&case_id, &category, &source_iri, &body],
            )? == 1;
            if inserted {
                log_transition(
                    tx,
                    &case_id,
                    None,
                    "pending",
                    "opened",
                    Some("decide stub"),
                    None,
                )?;
            }
            Ok(Ok(inserted))
        })
        .await
    }

    /// Record the id of the signed kind-31402 that opened a pending case,
    /// once. True when stamped; false when the case is not pending or already
    /// records a request (the binding never moves).
    pub async fn stamp_request(&self, case_id: &str, request_event_id: &str) -> Result<bool> {
        self.stamp_request_as(case_id, request_event_id, None).await
    }

    /// [`Self::stamp_request`] for a request the relay has not confirmed it
    /// holds ([`REQUEST_UNCONFIRMED`]), in the same
    /// transaction: the case is bound to the request (a decision on it is
    /// admitted if the relay did store it), does not count against the
    /// open-case budget, and is re-checked against the relay each cycle.
    pub async fn stamp_unconfirmed_request(
        &self,
        case_id: &str,
        request_event_id: &str,
        reason: &str,
    ) -> Result<bool> {
        self.stamp_request_as(case_id, request_event_id, Some(reason))
            .await
    }

    async fn stamp_request_as(
        &self,
        case_id: &str,
        request_event_id: &str,
        unconfirmed: Option<&str>,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let request_event_id = request_event_id.to_ascii_lowercase();
        let unconfirmed = unconfirmed.map(|r| unconfirmed_marker(r, now_ms(), 0));
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let row: Option<(String, String)> = tx
                .query_row(
                    "SELECT status, proposal_json FROM enrichment_proposals WHERE case_id = ?1",
                    [&case_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((status, body)) = row else {
                return Ok(Ok(false));
            };
            let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&body) else {
                return Ok(Err(EnrichmentStoreError::Serialization(format!(
                    "case {case_id} has an unreadable body"
                ))));
            };
            if status != "pending" || body.get("request_event_id").is_some_and(|v| !v.is_null()) {
                return Ok(Ok(false));
            }
            body["request_event_id"] = serde_json::json!(request_event_id);
            if let Some(marker) = unconfirmed {
                body[REQUEST_UNCONFIRMED] = marker;
            }
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'pending'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// One re-check of an unconfirmed request found the relay unreachable
    /// (or refusing for now, or the request could not be re-sent): count it,
    /// keeping the reason. The number of re-checks so far, or `None` when the
    /// case is no longer a pending, unconfirmed case (decided, expired,
    /// closed or confirmed meanwhile).
    pub async fn note_unconfirmed_check(&self, case_id: &str, reason: &str) -> Result<Option<u32>> {
        self.note_unconfirmed_check_at(case_id, reason, now_ms())
            .await
    }

    /// [`Self::note_unconfirmed_check`] at `now_ms`. The marker's `since_ms`
    /// (when the request first went unconfirmed) is kept, so the bound can be
    /// measured in time (before, every check
    /// rewrote it); only a `since_ms` ahead of `now_ms` (a clock that
    /// stepped back) is brought back to `now_ms`, so the bound is never
    /// pushed out of reach.
    pub async fn note_unconfirmed_check_at(
        &self,
        case_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<Option<u32>> {
        let case_id = case_id.to_string();
        let reason = reason.to_string();
        self.update_pending_body(case_id, move |body| {
            let marker = body.get(REQUEST_UNCONFIRMED)?;
            let checks = marker.get("checks")?.as_u64()? as u32 + 1;
            let since = marker
                .get("since_ms")
                .and_then(|t| t.as_i64())
                .unwrap_or(now_ms)
                .min(now_ms);
            body[REQUEST_UNCONFIRMED] = unconfirmed_marker(&reason, since, checks);
            Some(checks)
        })
        .await
    }

    /// The relay holds the request (it said so, or answered `duplicate:` to
    /// the re-sent event): the case is an ordinary open case from now on.
    /// True when the marker was removed.
    pub async fn confirm_request(&self, case_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        Ok(self
            .update_pending_body(case_id, |body| {
                body.as_object_mut()?
                    .remove(REQUEST_UNCONFIRMED)
                    .map(|_| ())
            })
            .await?
            .is_some())
    }

    /// Rewrite the body of a `pending` case with `f`, inside one
    /// transaction; `f` returns `None` to leave it as it is. The status is
    /// never changed here.
    async fn update_pending_body<T, F>(&self, case_id: String, f: F) -> Result<Option<T>>
    where
        T: Send + 'static,
        F: FnOnce(&mut serde_json::Value) -> Option<T> + Send + 'static,
    {
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let body: Option<String> = tx
                .query_row(
                    "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1 AND status = 'pending'",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(mut body) = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()) else {
                return Ok(Ok(None));
            };
            let Some(out) = f(&mut body) else { return Ok(Ok(None)) };
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'pending'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(Some(out)))
        })
        .await
    }

    // -- plain transitions --------------------------------------------------

    /// Move `case_id` from `from` to `to` iff the pair is a plain transition
    /// of [`TRANSITIONS`] and the case is in `from`. True when it moved.
    ///
    /// Decisions, supersessions, claims, a pull request opened, an
    /// application failed and the legacy reconciliation are not plain: they
    /// move a case only through [`Self::record_signed_decision`] (or an
    /// unsigned administrative write on a non-elevation case),
    /// [`Self::record_supersession`], [`Self::claim_application`],
    /// [`Self::mark_elevating`], [`Self::mark_application_failed`] and
    /// [`Self::reconcile_legacy_cases`], each of which reads the outcome in
    /// force in its own transaction; they are refused here with
    /// [`EnrichmentStoreError::IllegalTransition`], as is any pair not in the
    /// table. A refusal needs its reason, and a retry an approval in force
    /// from a signed, attributed decision (I1).
    pub async fn transition(
        &self,
        case_id: &str,
        from: CaseState,
        to: CaseState,
        reason: Option<&str>,
        detail: Option<&str>,
    ) -> Result<bool> {
        let illegal = |why: &str| EnrichmentStoreError::IllegalTransition {
            from: from.as_str().into(),
            to: to.as_str().into(),
            why: why.into(),
        };
        let cause = transition_cause(from, to).ok_or_else(|| illegal("not in the table"))?;
        match cause {
            Cause::Decision => return Err(illegal("a decision moves a case only when recorded")),
            Cause::Supersession => {
                return Err(illegal("a supersession moves a case only when recorded"))
            }
            Cause::Claim => return Err(illegal("an application is claimed by claim_application")),
            Cause::Waiting => return Err(illegal("an application is held by hold_application")),
            Cause::PullRequestOpened => {
                return Err(illegal("a pull request is recorded by mark_elevating"))
            }
            Cause::ApplicationFailed => {
                return Err(illegal(
                    "a failed application is recorded by mark_application_failed",
                ))
            }
            Cause::Legacy => {
                return Err(illegal(
                    "legacy rows are moved by reconcile_legacy_cases at boot",
                ))
            }
            Cause::PublishRefused if reason.is_none() => {
                return Err(illegal("the reason is required"))
            }
            _ => {}
        }
        let case_id = case_id.to_string();
        let reason = reason.map(str::to_string);
        let detail = detail.map(str::to_string);
        let moved = self
            .immediate(move |tx| {
                // A retry needs an approval that can still be applied here:
                // in force, and its signed event kept
                // for re-admission.
                if cause == Cause::Retry && !applicable_approval_tx(tx, &case_id)? {
                    return Ok(Ok(false));
                }
                if !conditional_update(tx, &case_id, from, to)? {
                    return Ok(Ok(false));
                }
                log_transition(
                    tx,
                    &case_id,
                    Some(from.as_str()),
                    to.as_str(),
                    cause.as_str(),
                    reason.as_deref(),
                    detail.as_deref(),
                )?;
                Ok(Ok(true))
            })
            .await?;
        if moved && to == CaseState::Approved {
            ring();
        }
        Ok(moved)
    }

    /// Tests only: put a pending case in the state the removed age limit left
    /// rows in (owner, 2026-12-28). Such rows are still read, keep their status
    /// and can be proposed again.
    #[cfg(test)]
    pub(crate) async fn expire_if_pending(&self, case_id: &str) -> Result<bool> {
        self.transition(case_id, CaseState::Pending, CaseState::Expired, None, None)
            .await
    }

    /// The text of a case is not published, and its subject is to be proposed
    /// as a new case: `pending → expired` before anybody decided, or
    /// `applying → failed` (`superseded` if its approval has left force, and
    /// then nothing is proposed). A decision stays on record, and the case is
    /// never retried ([`TO_PROPOSE_ANEW`]). True when it moved.
    pub async fn close_to_propose_anew(&self, case_id: &str, reason: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let reason = reason.to_string();
        self.immediate(move |tx| {
            let from = current_status(tx, &case_id)?;
            let moved = match from.as_deref().and_then(CaseState::parse) {
                Some(CaseState::Applying) => {
                    match finish_failed_application_tx(tx, &case_id, &reason)? {
                        Ok(moved) => moved,
                        Err(e) => return Ok(Err(e)),
                    }
                }
                Some(from @ CaseState::Pending) => {
                    conditional_update(tx, &case_id, from, CaseState::Expired)?;
                    log_transition(
                        tx,
                        &case_id,
                        Some(from.as_str()),
                        CaseState::Expired.as_str(),
                        Cause::Expiry.as_str(),
                        Some(&reason),
                        None,
                    )?;
                    true
                }
                _ => false,
            };
            if moved {
                tx.execute(
                    "UPDATE enrichment_proposals
                     SET proposal_json = json_set(proposal_json, '$.' || ?2, json('true'))
                     WHERE case_id = ?1 AND status IN ('expired', 'failed')",
                    rusqlite::params![&case_id, TO_PROPOSE_ANEW],
                )?;
            }
            Ok(Ok(moved))
        })
        .await
    }

    /// `pending → publish_failed` with the reason: the request was not
    /// published, or the forum answered that it did not take the case.
    pub async fn mark_publish_failed(&self, case_id: &str, reason: &str) -> Result<bool> {
        self.transition(
            case_id,
            CaseState::Pending,
            CaseState::PublishFailed,
            Some(reason),
            None,
        )
        .await
    }

    /// `applying → elevating`, keeping the pull-request URL durably. The pull
    /// request exists, so it is always recorded; when a supersession took the
    /// approval out of force while it was being opened (see I2), the
    /// transition says so, and that supersession stays `pending-review`.
    pub async fn mark_elevating(&self, case_id: &str, pr_url: &str) -> Result<bool> {
        self.mark_elevating_noted(case_id, pr_url, None).await
    }

    /// Note on an `elevating` case's body that the forum accepted receipt
    /// `stage` for it (`vault apply`, ADR-2234), so a later run does not post
    /// it again. True when noted (or already noted); false when the case is
    /// not `elevating`.
    pub async fn note_receipt_stage(&self, case_id: &str, stage: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let stage = stage.to_string();
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let body: Option<String> = tx
                .query_row(
                    "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1 AND status = 'elevating'",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(mut body) = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()) else {
                return Ok(Ok(false));
            };
            let key = crate::services::vault_apply::RECEIPT_STAGES_KEY;
            let mut stages: Vec<serde_json::Value> = body.get(key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if !stages.iter().any(|s| s.as_str() == Some(stage.as_str())) {
                stages.push(serde_json::Value::String(stage.clone()));
            }
            body[key] = serde_json::Value::Array(stages);
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'elevating'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Bind a `pending` vault case to `request_event_id`, a newer request for
    /// the same case (the same change: its content hashes to the case id)
    /// that the forum's decision cites, re-posted while the case was
    /// undecided (`vault apply`, ADR-2234). The
    /// request it replaces is kept in the body (`rebound_from_requests`), and
    /// the stored `proposal` becomes the one the case is now bound to, so
    /// nothing is judged by the older request (its `stale_after`, or none).
    /// True when rebound; false when the case is not `pending`.
    pub async fn rebind_pending_request(
        &self,
        case_id: &str,
        request_event_id: &str,
        proposal: serde_json::Value,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let request_event_id = request_event_id.to_ascii_lowercase();
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let body: Option<String> = tx
                .query_row(
                    "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1 AND status = 'pending'",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(mut body) = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()) else {
                return Ok(Ok(false));
            };
            let mut from: Vec<serde_json::Value> =
                body.get("rebound_from_requests").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if let Some(old) = body.get("request_event_id").filter(|v| !v.is_null()).cloned() {
                from.push(old);
            }
            body["rebound_from_requests"] = serde_json::Value::Array(from);
            body["request_event_id"] = serde_json::json!(request_event_id);
            body["proposal"] = proposal.clone();
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'pending'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Note on an `applying` vault case, before its page is written, what
    /// `vault apply` is about to write (ADR-2234; key
    /// [`crate::services::vault_apply::WRITE_INTENT_KEY`]). It is the
    /// applier's own record of what it wrote: a page that already cites the
    /// decision is taken as applied only when its stamp attests this digest
    /// and the page is still the page written, or a later governed change was
    /// made to exactly that page.
    /// True when noted; false when the case is not `applying`.
    pub async fn note_write_intent(
        &self,
        case_id: &str,
        intent: &crate::services::vault_apply::WriteIntent,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let intent = serde_json::to_value(intent).map_err(map_json_err)?;
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let body: Option<String> = tx
                .query_row(
                    "SELECT proposal_json FROM enrichment_proposals WHERE case_id = ?1 AND status = 'applying'",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(mut body) = body.and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok()) else {
                return Ok(Ok(false));
            };
            body[crate::services::vault_apply::WRITE_INTENT_KEY] = intent.clone();
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'applying'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// [`Self::mark_elevating`] with `note` as the transition's reason when
    /// the approval is still in force (e.g. "confirmed by API
    /// only").
    pub async fn mark_elevating_noted(
        &self,
        case_id: &str,
        pr_url: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let pr_url = pr_url.to_string();
        let note = note.map(str::to_string);
        self.immediate(move |tx| {
            let reason = if permits_application(tx, &case_id)? {
                note.as_deref()
            } else {
                Some(
                    "the approval was superseded while the pull request was being opened; it stays \
                     open for a person to close or review",
                )
            };
            if !conditional_update(tx, &case_id, CaseState::Applying, CaseState::Elevating)? {
                return Ok(Ok(false));
            }
            log_transition(
                tx,
                &case_id,
                Some(CaseState::Applying.as_str()),
                CaseState::Elevating.as_str(),
                Cause::PullRequestOpened.as_str(),
                reason,
                Some(&pr_url),
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// `applying → failed`, keeping the reason; or, when the approval is no
    /// longer in force (a supersession arrived while it was being applied),
    /// `applying → superseded`, because a failed case must have an approval
    /// in force for a retry to mean anything (I1). True when it moved.
    pub async fn mark_application_failed(&self, case_id: &str, reason: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let reason = reason.to_string();
        self.immediate(move |tx| finish_failed_application_tx(tx, &case_id, &reason))
            .await
    }

    /// An application that cannot go on now and has not failed: an `applying`
    /// case goes back to `approved`, an `approved` one stays, and the reason is
    /// the last entry of its log. The approval is untouched and the approval
    /// bell is not rung: the owning actor tries again in its own time. A case
    /// that keeps waiting for the same reason adds nothing to its log: a claim
    /// that led back to it is taken out again. An `applying` case whose approval
    /// has left force ends as in [`Self::mark_application_failed`]. True when
    /// something was recorded.
    pub async fn hold_application(&self, case_id: &str, reason: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let reason = reason.to_string();
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            let status = current_status(tx, &case_id)?;
            let from = match status.as_deref().and_then(CaseState::parse) {
                Some(from @ (CaseState::Approved | CaseState::Applying)) => from,
                _ => return Ok(Ok(false)),
            };
            if !permits_application(tx, &case_id)? {
                return match from {
                    CaseState::Applying => finish_failed_application_tx(tx, &case_id, &reason),
                    _ => Ok(Ok(false)),
                };
            }
            let claim: Option<i64> = tx
                .query_row(
                    "SELECT id FROM enrichment_case_transitions
                     WHERE case_id = ?1 AND to_status = 'applying'
                       AND id = (SELECT MAX(id) FROM enrichment_case_transitions
                                 WHERE case_id = ?1)",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let waited: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT cause, reason FROM enrichment_case_transitions
                     WHERE case_id = ?1 AND id IS NOT ?2 ORDER BY id DESC LIMIT 1",
                    rusqlite::params![&case_id, claim],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            conditional_update(tx, &case_id, from, CaseState::Approved)?;
            let same = (Cause::Waiting.as_str().to_string(), Some(reason.clone()));
            if waited == Some(same) {
                tx.execute(
                    "DELETE FROM enrichment_case_transitions WHERE id = ?1",
                    [claim],
                )?;
                return Ok(Ok(false));
            }
            log_transition(
                tx,
                &case_id,
                Some(from.as_str()),
                CaseState::Approved.as_str(),
                Cause::Waiting.as_str(),
                Some(&reason),
                None,
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Immediately before the pull request is requested (I2): true iff the
    /// case is still `applying` and an approval is still in force. When a
    /// supersession has taken the approval out of force meanwhile, the
    /// application stops here: `applying → superseded`, and the
    /// supersession's effect becomes `application-stopped`.
    pub async fn confirm_in_force(&self, case_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        self.immediate(move |tx| {
            if current_status(tx, &case_id)?.as_deref() != Some(CaseState::Applying.as_str()) {
                return Ok(Ok(false));
            }
            if permits_application(tx, &case_id)? {
                return Ok(Ok(true));
            }
            // A legacy row with no signed approval at all: the legacy rule,
            // not a supersession that never happened.
            if !decided_by_signed_approval_tx(tx, &case_id)? {
                close_legacy_unsigned_applying_tx(tx, &case_id)?;
                return Ok(Ok(false));
            }
            let why = stop_reason(
                tx,
                &case_id,
                "the approval was superseded while it was being applied; no pull request was requested".into(),
            )?;
            stop_application_tx(tx, &case_id, &why)?;
            Ok(Ok(false))
        })
        .await
    }

    /// Boot (I5): fail `case_id` as interrupted iff it is `applying` under a
    /// claim another process took (or under no logged claim at all: a row
    /// from before the transition log). A claim this process took is a live
    /// application and is left alone. Whose claim it is is judged by the
    /// process id alone, whatever the clocks say; two
    /// processes on one data directory are unsupported (ADR-2233). True
    /// when it moved.
    pub async fn fail_if_interrupted(
        &self,
        case_id: &str,
        marker: &ProcessMarker,
        reason: &str,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let reason = reason.to_string();
        let mine = marker.claim_detail();
        self.immediate(move |tx| {
            use rusqlite::OptionalExtension;
            if current_status(tx, &case_id)?.as_deref() != Some(CaseState::Applying.as_str()) {
                return Ok(Ok(false));
            }
            let claim: Option<Option<String>> = tx
                .query_row(
                    "SELECT detail FROM enrichment_case_transitions
                     WHERE case_id = ?1 AND cause = 'claim' AND to_status = 'applying'
                     ORDER BY id DESC LIMIT 1",
                    [&case_id],
                    |r| r.get(0),
                )
                .optional()?;
            let live = claim.flatten().as_deref() == Some(mine.as_str());
            if live {
                return Ok(Ok(false));
            }
            finish_failed_application_tx(tx, &case_id, &reason)
        })
        .await
    }

    /// `elevating → elevated` (merged) or `→ abandoned` (closed unmerged).
    pub async fn resolve_pull_request(&self, case_id: &str, merged: bool) -> Result<bool> {
        let to = if merged {
            CaseState::Elevated
        } else {
            CaseState::Abandoned
        };
        self.transition(case_id, CaseState::Elevating, to, None, None)
            .await
    }

    /// A deliberate retry: `failed → approved`, only while an approval from a
    /// signed, attributed decision is in force (I1) and its signed event was
    /// kept, so it can be admitted again. The owning actor then
    /// applies it again, re-admitting that decision; the claim checks the
    /// outcome in force once more. [`Self::retry_refusal`] says why not.
    pub async fn retry_application(&self, case_id: &str, by: &str) -> Result<bool> {
        self.transition(
            case_id,
            CaseState::Failed,
            CaseState::Approved,
            Some(&format!("retry requested by {by}")),
            None,
        )
        .await
    }

    /// Claim an approved case for application (`approved → applying`) for
    /// this process, iff an approval from a signed, attributed decision is
    /// in force (I1) and no parked supersession that names one of its
    /// recorded decisions is waiting to be settled (so order of arrival never
    /// lets an application slip past a supersession). The claim records this
    /// process ([`ProcessMarker`], I5). False otherwise.
    pub async fn claim_application(&self, case_id: &str) -> Result<bool> {
        self.claim_application_as(case_id, ProcessMarker::current())
            .await
    }

    /// [`Self::claim_application`] recording `marker` as the claiming
    /// process (tests stand another process in with it).
    pub async fn claim_application_as(
        &self,
        case_id: &str,
        marker: &ProcessMarker,
    ) -> Result<bool> {
        let case_id = case_id.to_string();
        let detail = marker.claim_detail();
        self.immediate(move |tx| {
            if !permits_application(tx, &case_id)? {
                return Ok(Ok(false));
            }
            let blocked: bool = tx.query_row(
                "SELECT EXISTS(
                     SELECT 1 FROM enrichment_supersession_inbox i
                     WHERE i.case_id = ?1 AND i.state = 'awaiting-target'
                       AND (i.superseded_event_id IN (
                                SELECT decision_event_id FROM enrichment_decisions
                                WHERE case_id = ?1 AND decision_event_id IS NOT NULL)
                            OR i.superseded_event_id IN (
                                SELECT superseding_event_id FROM enrichment_supersessions
                                WHERE case_id = ?1)))",
                [&case_id],
                |r| r.get(0),
            )?;
            if blocked
                || !conditional_update(tx, &case_id, CaseState::Approved, CaseState::Applying)?
            {
                return Ok(Ok(false));
            }
            log_transition(
                tx,
                &case_id,
                Some("approved"),
                "applying",
                Cause::Claim.as_str(),
                None,
                Some(&detail),
            )?;
            Ok(Ok(true))
        })
        .await
    }

    /// Why a retry of `case_id` would be refused, or `None` when it may be
    /// retried: `(code, reason)` with code `case_not_failed`,
    /// `no_signed_approval`, `approval_superseded` (the outcome in force is
    /// not an approval, or one reinstated after a refusal),
    /// `approval_not_readmittable` (the approval was recorded
    /// before signed events were kept, so it can never be admitted again)
    /// `to_be_proposed_anew` ([`Self::close_to_propose_anew`])
    /// or `case_reproposed` (a later
    /// generation exists, so retrying would apply the same subject twice).
    /// The retry route and the lifecycle views read this; the store
    /// re-checks the outcome in force in the retry's own transaction.
    pub async fn retry_refusal(&self, case_id: &str) -> Result<Option<(&'static str, String)>> {
        let case = self.get(case_id).await?;
        let Some(case) = case else {
            return Ok(Some(("case_not_failed", format!("no case {case_id}"))));
        };
        if case.status != CaseState::Failed.as_str() {
            return Ok(Some((
                "case_not_failed",
                format!(
                    "case {case_id} is '{}', not a failed application",
                    case.status
                ),
            )));
        }
        if is_to_propose_anew(&case) {
            return Ok(Some((
                "to_be_proposed_anew",
                format!("the text of case {case_id} is not published; a new case asks for a new decision"),
            )));
        }
        match self.outcome_in_force(case_id).await? {
            Some(f) if f.permits_application() => {}
            Some(f) if f.decided_by_approval() => {
                let why = if let Some(conflict) = f.conflict_reason() {
                    conflict
                } else if f.is_approval() {
                    format!(
                        "the forum superseded the approval {} with a refusal, and a later supersession \
                         ({}, after {} supersession(s)) brought an approval back into force; a reinstated \
                         approval is never applied automatically, so it cannot be retried: re-propose the subject",
                        f.decision_event_id, f.event_id, f.depth
                    )
                } else {
                    format!(
                        "the forum superseded the approval {}: the outcome in force is '{}' ({}, after {} supersession(s)); \
                         it cannot be applied, so it cannot be retried",
                        f.decision_event_id, f.outcome, f.event_id, f.depth
                    )
                };
                return Ok(Some(("approval_superseded", why)));
            }
            _ => {
                return Ok(Some((
                    "no_signed_approval",
                    format!("case {case_id} records no signed, attributed approval"),
                )))
            }
        }
        if let Some((event_id, None)) = self.signed_approval_event(case_id).await? {
            return Ok(Some((
                "approval_not_readmittable",
                format!(
                    "the approval {event_id} was recorded before signed events were kept with their \
                     decisions, so it can never be admitted again here and a retry would only fail \
                     again; re-propose the subject"
                ),
            )));
        }
        let (base, mine) = generation_of(case_id);
        let prefix = ELEVATION_CASE_PREFIXES
            .iter()
            .find(|p| case_id.starts_with(*p))
            .copied()
            .unwrap_or_default();
        if let Some(later) = self
            .cases_with_prefix(prefix)
            .await?
            .into_iter()
            .find(|p| generation_of(&p.case_id).0 == base && generation_of(&p.case_id).1 > mine)
        {
            return Ok(Some((
                "case_reproposed",
                format!(
                    "case {case_id} was re-proposed as {}; retry that case instead",
                    later.case_id
                ),
            )));
        }
        Ok(None)
    }

    /// The outcome in force for `case_id` ([`OUTCOME_IN_FORCE_SQL`]).
    pub async fn outcome_in_force(&self, case_id: &str) -> Result<Option<OutcomeInForce>> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| outcome_in_force_tx(c, &case_id))
            .await
            .map_err(map_db_err)
    }

    // -- boot: legacy rows ------------------------

    /// Boot, before any claim: give every row an earlier version left with no
    /// way out one, under `prefix`. Returns the transitions taken.
    ///
    /// * `approved` with a `pr_url` in its body: an earlier version opened the
    ///   pull request and left the case `approved`; it is carried into
    ///   `elevating` with that URL, so the poll resolves it and a re-proposal
    ///   cannot open a second one.
    /// * `approved` with no applicable approval (no signed, attributed
    ///   approval in force, or one recorded before signed events were kept
    ///   with their decisions, so it can never be admitted again): `expired`
    ///   with the reason, so a deliberate re-proposal may open the next
    ///   generation. Before, such a row (the write-back route's approvals on
    ///   `main`) blocked its subject for ever.
    /// * `elevating` with no pull request recorded anywhere: `failed`, so a
    ///   person checks the corpus repository and retries or re-proposes; and
    ///   when a supersession recorded before boot took its signed approval
    ///   out of force, on to `superseded` in the same transaction (the
    ///   table's `failed → superseded`), so no `failed` case has a refusal
    ///   in force.
    /// * `applying` with no signed, attributed approval (an earlier version's
    ///   unsigned write-back approval, or none): `expired` under this cause,
    ///   the same rule as the `approved` row above
    ///   (before, the interrupted-application step logged it as a
    ///   supersession that never happened).
    ///
    /// Each move is one conditional transition re-checked in its own
    /// transaction. This code never writes a `pr_url` into a body, never
    /// records an approval without its event, and never enters `elevating`
    /// without a URL, so no case this process applies is touched (I5).
    pub async fn reconcile_legacy_cases(&self, prefix: &str) -> Result<Vec<CaseTransition>> {
        let mut moved = Vec::new();
        for case in self.cases_with_prefix(prefix).await? {
            let state = CaseState::parse(&case.status);
            if !matches!(
                state,
                Some(CaseState::Approved) | Some(CaseState::Elevating) | Some(CaseState::Applying)
            ) {
                continue;
            }
            let case_id = case.case_id.clone();
            let t = self
                .immediate(move |tx| {
                    use rusqlite::OptionalExtension;
                    let row: Option<(String, String)> = tx
                        .query_row(
                            "SELECT status, proposal_json FROM enrichment_proposals WHERE case_id = ?1",
                            [&case_id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    let Some((status, body)) = row else { return Ok(Ok(Vec::new())) };
                    let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                    let body_pr = body
                        .get("pr_url")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                    let (from, to, reason, detail) = match CaseState::parse(&status) {
                        Some(CaseState::Approved) if body_pr.is_some() => (
                            CaseState::Approved,
                            CaseState::Elevating,
                            "an earlier version opened this pull request and left the case \
                             approved; it is tracked from here, and no second one is opened"
                                .to_string(),
                            body_pr,
                        ),
                        Some(CaseState::Approved) if !applicable_approval_tx(tx, &case_id)? => (
                            CaseState::Approved,
                            CaseState::Expired,
                            "approved by an earlier version without a signed approval this server \
                             kept (approved through the unsigned write-back route, or signed before \
                             signed events were kept with their decisions), so it can never be \
                             applied here. An earlier version may have opened a pull request for it \
                             on a shared branch (ontology/elevation-elevatio or \
                             ontology/decision-elevation-decision): check the corpus repository \
                             before re-proposing; a deliberate re-proposal opens the next generation"
                                .to_string(),
                            None,
                        ),
                        Some(CaseState::Applying) if !decided_by_signed_approval_tx(tx, &case_id)? => (
                            CaseState::Applying,
                            CaseState::Expired,
                            LEGACY_UNSIGNED_APPLYING.to_string(),
                            None,
                        ),
                        Some(CaseState::Elevating) if !has_recorded_pull_request_tx(tx, &case_id, body_pr.is_some())? => (
                            CaseState::Elevating,
                            CaseState::Failed,
                            "an earlier version left this case elevating with no pull request \
                             recorded; check the corpus repository for one, then retry or re-propose"
                                .to_string(),
                            None,
                        ),
                        _ => return Ok(Ok(Vec::new())),
                    };
                    if !conditional_update(tx, &case_id, from, to)? {
                        return Ok(Ok(Vec::new()));
                    }
                    log_transition(
                        tx,
                        &case_id,
                        Some(from.as_str()),
                        to.as_str(),
                        Cause::Legacy.as_str(),
                        Some(&reason),
                        detail.as_deref(),
                    )?;
                    let mut taken = vec![CaseTransition {
                        case_id: case_id.clone(),
                        from_status: Some(from.as_str().into()),
                        to_status: to.as_str().into(),
                        cause: Cause::Legacy.as_str().into(),
                        reason: Some(reason),
                        detail,
                        at_ms: now_ms(),
                    }];
                    // A `failed` case has an approval in force to retry
                    // (I1). A legacy `elevating` row whose signed approval a
                    // supersession took out of force before boot goes on to
                    // where the table sends a superseded failed case
                    // (the neighbour).
                    if to == CaseState::Failed
                        && decided_by_signed_approval_tx(tx, &case_id)?
                        && !permits_application(tx, &case_id)?
                    {
                        let why = stop_reason(
                            tx,
                            &case_id,
                            "a supersession recorded before boot took this legacy case's approval out of \
                             force, so it cannot be retried; check the corpus repository for a pull request, \
                             then re-propose"
                                .into(),
                        )?;
                        if conditional_update(tx, &case_id, CaseState::Failed, CaseState::Superseded)? {
                            let in_force = outcome_in_force_tx(tx, &case_id)?.map(|f| f.event_id);
                            log_transition(
                                tx,
                                &case_id,
                                Some(CaseState::Failed.as_str()),
                                CaseState::Superseded.as_str(),
                                Cause::Supersession.as_str(),
                                Some(&why),
                                in_force.as_deref(),
                            )?;
                            taken.push(CaseTransition {
                                case_id: case_id.clone(),
                                from_status: Some(CaseState::Failed.as_str().into()),
                                to_status: CaseState::Superseded.as_str().into(),
                                cause: Cause::Supersession.as_str().into(),
                                reason: Some(why),
                                detail: in_force,
                                at_ms: now_ms(),
                            });
                        }
                    }
                    Ok(Ok(taken))
                })
                .await?;
            moved.extend(t);
        }
        Ok(moved)
    }

    // -- decisions ----------------------------------------------------------

    /// Record a signed decision, built only from the sealed
    /// [`VerifiedDecision`] (attribution, signer, roster label, request, the
    /// signed event kept for re-admission), and move its case
    /// `pending → <outcome>` in the same transaction. `(id, inserted)`; a
    /// replay of a recorded event is `(id, false)` and changes nothing.
    pub async fn record_signed_decision(
        &self,
        v: &VerifiedDecision,
        prov: DecisionProvenance,
    ) -> Result<(i64, bool)> {
        let d = StoredDecision {
            case_id: v.case_id.clone(),
            outcome: v.action.clone(),
            attributed: true,
            broker_pubkey: Some(v.signer.clone()),
            reasoning: Some(v.reasoning.clone()).filter(|r| !r.trim().is_empty()),
            // Set from the case's own rule in the transaction below.
            writeback_triggered: false,
            writeback_committed: false,
            activity_urn: prov.activity_urn,
            proposal_urn: prov.proposal_urn,
            owner_did: prov.owner_did,
            decided_at_ms: prov.decided_at_ms,
            decision_event_id: Some(v.event_id.to_ascii_lowercase()),
            decision_created_at_s: Some(v.created_at.min(i64::MAX as u64) as i64),
            approver_label: Some(v.approver_label.as_str().to_string()),
            no_human_signer: v.no_human_signer,
            request_signer: Some(v.request_signer.clone()),
        };
        let event_json = serde_json::to_string(&v.event).map_err(map_json_err)?;
        let (id, inserted, approved) = self
            .immediate(move |tx| {
                let mut d = d.clone();
                d.writeback_triggered = approval_rule_tx(tx, &d.case_id)?.approves(&d.outcome);
                insert_decision_tx(
                    tx,
                    &DecisionRow {
                        d: &d,
                        event_json: Some(event_json),
                    },
                    true,
                )
            })
            .await?;
        if approved {
            ring();
        }
        Ok((id, inserted))
    }

    /// Record a decision that carries no signed event. It is never
    /// attributed and carries no event id, whatever `d` says. Only an
    /// [`UnsignedDecision::Administrative`] write moves the case, and never an
    /// elevation case (an unsigned write
    /// approved a `vc-decelev-` case and boot reconciliation opened a corpus
    /// pull request from it).
    pub async fn record_unsigned_decision(
        &self,
        d: &StoredDecision,
        kind: UnsignedDecision,
    ) -> Result<(i64, bool)> {
        let transition = kind == UnsignedDecision::Administrative;
        if transition && is_elevation_case_id(&d.case_id) {
            return Err(EnrichmentStoreError::ElevationNeedsSignedDecision(
                d.case_id.clone(),
            ));
        }
        let mut d = d.clone();
        d.attributed = false;
        d.decision_event_id = None;
        d.decision_created_at_s = None;
        let (id, inserted, approved) = self
            .immediate(move |tx| {
                insert_decision_tx(
                    tx,
                    &DecisionRow {
                        d: &d,
                        event_json: None,
                    },
                    transition,
                )
            })
            .await?;
        if approved {
            ring();
        }
        Ok((id, inserted))
    }

    /// Flip `writeback_committed = 1` on the decision of a case with this
    /// activity URN after the Oxigraph derived write returned `Ok`, and stamp
    /// the merged-enrichment instant once (REC-10).
    pub async fn mark_writeback_committed(
        &self,
        case_id: &str,
        activity_urn: &str,
        committed_at_ms: i64,
    ) -> Result<()> {
        let case_id = case_id.to_string();
        let activity_urn = activity_urn.to_string();
        self.immediate(move |tx| {
            tx.execute(
                "UPDATE enrichment_decisions
                 SET writeback_committed = 1,
                     writeback_committed_at_ms = COALESCE(writeback_committed_at_ms, ?3)
                 WHERE case_id = ?1 AND activity_urn = ?2",
                rusqlite::params![&case_id, &activity_urn, committed_at_ms],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Record what happened when a signed decision was forwarded to the forum
    /// (`published`, `skipped`, or `refused: <reason>`), against that decision
    /// (a roster key that is not a forum admin has
    /// its decisions applied here while the forum refuses them).
    pub async fn record_forum_forward(&self, decision_event_id: &str, outcome: &str) -> Result<()> {
        let event_id = decision_event_id.to_ascii_lowercase();
        let outcome = outcome.to_string();
        self.immediate(move |tx| {
            tx.execute(
                "UPDATE enrichment_decisions SET forum_forward = ?2 WHERE decision_event_id = ?1",
                rusqlite::params![&event_id, &outcome],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    // -- supersessions ------------------------------------------------------

    /// Record a verified supersession and act on it, in ONE transaction.
    ///
    /// The superseded event must be a signed decision recorded on the case or
    /// a supersession recorded on it (a chain).
    /// The effect compares the outcome in force ([`OUTCOME_IN_FORCE_SQL`],
    /// followed by the chain's links) before and after, and acts by the state
    /// the case is in (the table in the module documentation):
    ///
    /// * the same class: [`SupersessionEffect::Recorded`];
    /// * an approval no longer in force: `approved → superseded` or
    ///   `failed → superseded` ([`SupersessionEffect::ApplicationStopped`]);
    ///   `applying` is stopped at the application's next step; `elevating`
    ///   and `elevated` are [`SupersessionEffect::PendingReview`] (applied;
    ///   never reversed here, owner decision); a non-elevation `approved`
    ///   case already written back is `PendingReview`; anything else is
    ///   `Recorded`;
    /// * an approval coming into force: `PendingReview`; a supersession never
    ///   applies anything.
    ///
    /// A parked copy of the same event is removed in the same transaction.
    pub async fn record_supersession(&self, s: &StoredSupersession) -> Result<SupersessionOutcome> {
        let mut s = s.clone();
        let outcome = self
            .immediate(move |tx| {
                use rusqlite::OptionalExtension;
                let replay: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM enrichment_supersessions WHERE superseding_event_id = ?1)",
                    [&s.superseding_event_id],
                    |r| r.get(0),
                )?;
                if replay {
                    tx.execute(
                        "DELETE FROM enrichment_supersession_inbox WHERE superseding_event_id = ?1",
                        [&s.superseding_event_id],
                    )?;
                    return Ok(Ok(SupersessionOutcome::Replay));
                }
                let target_decision: Option<(String, String, Option<String>)> = tx
                    .query_row(
                        "SELECT case_id, outcome, broker_pubkey FROM enrichment_decisions
                         WHERE decision_event_id = ?1",
                        [&s.superseded_event_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let target = match target_decision {
                    Some(t) => Some(t),
                    None => tx
                        .query_row(
                            "SELECT case_id, action, signer FROM enrichment_supersessions
                             WHERE superseding_event_id = ?1",
                            [&s.superseded_event_id],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?)),
                        )
                        .optional()?,
                };
                let Some((target_case, target_outcome, target_signer)) = target else {
                    return Ok(Err(EnrichmentStoreError::SupersessionTarget(format!(
                        "decision {} is not recorded here",
                        s.superseded_event_id
                    ))));
                };
                if target_case != s.case_id {
                    return Ok(Err(EnrichmentStoreError::SupersessionTarget(format!(
                        "decision {} belongs to case {target_case}, not {}",
                        s.superseded_event_id, s.case_id
                    ))));
                }
                // One successor per decision: the first
                // received stands; any later one, whatever its signed date,
                // is refused and changes nothing.
                let first: Option<String> = tx
                    .query_row(
                        "SELECT superseding_event_id FROM enrichment_supersessions
                         WHERE case_id = ?1 AND superseded_event_id = ?2
                         ORDER BY recorded_at_ms ASC, superseding_event_id ASC LIMIT 1",
                        rusqlite::params![&s.case_id, &s.superseded_event_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(first) = first {
                    return Ok(Err(EnrichmentStoreError::SecondSuccessor(format!(
                        "second_successor: decision {} on case {} already has a recorded successor {first}; \
                         a decision has one successor here, the first received, as on the forum, so {} is \
                         not recorded and changes nothing",
                        s.superseded_event_id, s.case_id, s.superseding_event_id
                    ))));
                }
                // The outcome in force before and after, from THE statement
                // (I1); the new row is inserted first so the "after" read
                // follows the chain through it.
                let was_approval = outcome_in_force_tx(tx, &s.case_id)?.is_some_and(|f| f.is_approval());
                let status = current_status(tx, &s.case_id)?.unwrap_or_else(|| "missing".into());
                s.superseded_outcome = target_outcome;
                s.superseded_signer = target_signer;
                s.effect = SupersessionEffect::Recorded;
                s.case_status = status.clone();
                tx.execute(
                    "INSERT INTO enrichment_supersessions
                         (superseding_event_id, case_id, superseded_event_id, superseded_outcome,
                          superseded_signer, signer, approver_label, action, reasoning,
                          signed_at_s, recorded_at_ms, authority, effect, case_status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    rusqlite::params![
                        &s.superseding_event_id,
                        &s.case_id,
                        &s.superseded_event_id,
                        &s.superseded_outcome,
                        &s.superseded_signer,
                        &s.signer,
                        &s.approver_label,
                        &s.action,
                        &s.reasoning,
                        s.signed_at_s,
                        s.recorded_at_ms,
                        &s.authority,
                        s.effect.as_str(),
                        &s.case_status,
                    ],
                )?;
                let is_approval = outcome_in_force_tx(tx, &s.case_id)?.is_some_and(|f| f.is_approval());
                let state = CaseState::parse(&status);
                let stopped = |tx: &rusqlite::Transaction<'_>, from: CaseState| -> rusqlite::Result<bool> {
                    if !conditional_update(tx, &s.case_id, from, CaseState::Superseded)? {
                        return Ok(false);
                    }
                    log_transition(
                        tx,
                        &s.case_id,
                        Some(from.as_str()),
                        CaseState::Superseded.as_str(),
                        Cause::Supersession.as_str(),
                        None,
                        Some(&s.superseding_event_id),
                    )?;
                    Ok(true)
                };
                let effect = if was_approval == is_approval {
                    SupersessionEffect::Recorded
                } else if !was_approval {
                    // An approval coming into force is never applied by a
                    // supersession (owner decision): a person reviews it.
                    SupersessionEffect::PendingReview
                } else {
                    match state {
                        Some(CaseState::Approved) => {
                            // A non-elevation case is applied by its
                            // write-back at the decision; an elevation case
                            // only by entering `elevating`.
                            let written_back = !is_elevation_case_id(&s.case_id)
                                && tx.query_row(
                                    "SELECT EXISTS(SELECT 1 FROM enrichment_decisions
                                                   WHERE case_id = ?1 AND writeback_committed = 1)",
                                    [&s.case_id],
                                    |r| r.get::<_, bool>(0),
                                )?;
                            // A legacy row whose body names the pull request
                            // an earlier version opened is in effect
                            // `elevating` until boot moves it there: pending
                            // review, not "nothing applied", so the pull
                            // request stays tracked.
                            let legacy_pr = body_pr_url_tx(tx, &s.case_id)?.is_some();
                            if !written_back && !legacy_pr && stopped(tx, CaseState::Approved)? {
                                SupersessionEffect::ApplicationStopped
                            } else {
                                SupersessionEffect::PendingReview
                            }
                        }
                        Some(CaseState::Failed) if stopped(tx, CaseState::Failed)? => {
                            SupersessionEffect::ApplicationStopped
                        }
                        // In flight: stopped at the application's next step
                        // (confirm_in_force / mark_application_failed).
                        Some(CaseState::Applying) => SupersessionEffect::PendingReview,
                        // Applied: never reversed here (owner decision).
                        Some(CaseState::Elevating) | Some(CaseState::Elevated) => {
                            SupersessionEffect::PendingReview
                        }
                        // Nothing was or will be applied.
                        _ => SupersessionEffect::Recorded,
                    }
                };
                s.effect = effect;
                if effect == SupersessionEffect::ApplicationStopped {
                    s.case_status = CaseState::Superseded.as_str().into();
                }
                tx.execute(
                    "UPDATE enrichment_supersessions SET effect = ?2, case_status = ?3
                     WHERE superseding_event_id = ?1",
                    rusqlite::params![&s.superseding_event_id, s.effect.as_str(), &s.case_status],
                )?;
                tx.execute(
                    "DELETE FROM enrichment_supersession_inbox WHERE superseding_event_id = ?1",
                    [&s.superseding_event_id],
                )?;
                Ok(Ok(SupersessionOutcome::Recorded(s)))
            })
            .await?;
        Ok(outcome)
    }

    /// Park a supersession whose target is not recorded yet
    /// (`awaiting-target`). True when newly parked; a copy already parked or
    /// refused is left as it is.
    ///
    /// One that names a supersession refused here as a second successor (it
    /// waits for ever, because that sibling is never recorded) stops an
    /// unapplied case in the same transaction, as [`Self::refuse_supersession`]
    /// does for the sibling itself (before, it
    /// neither blocked the claim nor moved the case, and the forum, which may
    /// have kept the sibling, could have that supersession in force).
    pub async fn park_supersession(&self, p: &ParkedSupersession) -> Result<bool> {
        let p = p.clone();
        self.immediate(move |tx| {
            let parked = tx.execute(
                "INSERT INTO enrichment_supersession_inbox
                     (superseding_event_id, case_id, superseded_event_id, event_json,
                      signed_at_s, received_at_ms, state, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'awaiting-target', ?7)
                 ON CONFLICT(superseding_event_id) DO NOTHING",
                rusqlite::params![
                    &p.superseding_event_id,
                    &p.case_id,
                    &p.superseded_event_id,
                    &p.event_json,
                    p.signed_at_s,
                    p.received_at_ms,
                    &p.reason,
                ],
            )? == 1;
            if parked && names_refused_sibling_tx(tx, &p)? {
                stop_on_conflict_tx(tx, &p.case_id, &p.superseding_event_id)?;
            }
            Ok(Ok(parked))
        })
        .await
    }

    /// Keep a supersession that was verified and refused, with the reason,
    /// so it is surfaced rather than only logged. Replaces a parked copy.
    ///
    /// A second successor (reason `second_successor:`) whose action is not
    /// approval-class, of a link on the case's chain, means the forum relayed
    /// two successors that disagree in class: in
    /// the same transaction an `approved` or `failed` elevation case moves
    /// to `superseded` saying so (the table's supersession rows), and an
    /// `applying` one stops at its next step, so neither order of arrival
    /// can apply an approval the forum may have overturned. A legacy row
    /// whose body names a pull request is left for boot to track (N3). The
    /// same stop follows a refused supersession that names a sibling refused
    /// as a second successor.
    pub async fn refuse_supersession(&self, p: &ParkedSupersession, reason: &str) -> Result<()> {
        let p = p.clone();
        let reason = reason.to_string();
        self.immediate(move |tx| {
            tx.execute(
                "INSERT INTO enrichment_supersession_inbox
                     (superseding_event_id, case_id, superseded_event_id, event_json,
                      signed_at_s, received_at_ms, state, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'refused', ?7)
                 ON CONFLICT(superseding_event_id) DO UPDATE SET
                     state = 'refused', reason = excluded.reason",
                rusqlite::params![
                    &p.superseding_event_id,
                    &p.case_id,
                    &p.superseded_event_id,
                    &p.event_json,
                    p.signed_at_s,
                    p.received_at_ms,
                    &reason,
                ],
            )?;
            // A second successor, or a supersession of a sibling
            // refused as one: either may put a conflict on the chain.
            if reason.starts_with(SECOND_SUCCESSOR) || names_refused_sibling_tx(tx, &p)? {
                stop_on_conflict_tx(tx, &p.case_id, &p.superseding_event_id)?;
            }
            Ok(Ok(()))
        })
        .await
    }

    // -- reads of the lifecycle ---------------------------------------------

    /// Every logged transition of a case, oldest first.
    pub async fn transitions_for(&self, case_id: &str) -> Result<Vec<CaseTransition>> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut st = c.prepare_cached(
                    "SELECT case_id, from_status, to_status, cause, reason, detail, at_ms
                     FROM enrichment_case_transitions WHERE case_id = ?1 ORDER BY id",
                )?;
                let rows = st.query_map([&case_id], |r| {
                    Ok(CaseTransition {
                        case_id: r.get(0)?,
                        from_status: r.get(1)?,
                        to_status: r.get(2)?,
                        cause: r.get(3)?,
                        reason: r.get(4)?,
                        detail: r.get(5)?,
                        at_ms: r.get(6)?,
                    })
                })?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// The latest transition of a case into `state`, if any.
    pub async fn latest_transition_into(
        &self,
        case_id: &str,
        state: CaseState,
    ) -> Result<Option<CaseTransition>> {
        Ok(self
            .transitions_for(case_id)
            .await?
            .into_iter()
            .rev()
            .find(|t| t.to_status == state.as_str()))
    }

    /// The pull-request URL of a case: the one recorded when it entered
    /// `elevating`, or (a row from before the transition log) the body's
    /// `pr_url`.
    pub async fn pull_request_of(&self, case_id: &str) -> Result<Option<String>> {
        if let Some(t) = self
            .latest_transition_into(case_id, CaseState::Elevating)
            .await?
        {
            if t.detail.is_some() {
                return Ok(t.detail);
            }
        }
        Ok(self.get(case_id).await?.and_then(|p| {
            p.proposal_json
                .get("pr_url")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        }))
    }

    /// The signed event of the decision that decided the case (the start of
    /// [`OUTCOME_IN_FORCE_SQL`]'s chain) when it is a signed, attributed
    /// approval, as stored when it was recorded: `(event id, event JSON)`;
    /// the JSON is `None` when it was recorded before signed events were
    /// kept. `None` when the case was decided otherwise. Whether that
    /// approval is still in force is the claim's question, not this one's.
    pub async fn signed_approval_event(
        &self,
        case_id: &str,
    ) -> Result<Option<(String, Option<String>)>> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let Some(f) = outcome_in_force_tx(c, &case_id)? else {
                    return Ok(None);
                };
                if !f.decided_by_approval() {
                    return Ok(None);
                }
                let json: Option<String> = c.query_row(
                    "SELECT decision_event_json FROM enrichment_decisions WHERE decision_event_id = ?1",
                    [&f.decision_event_id],
                    |r| r.get(0),
                )?;
                Ok(Some((f.decision_event_id, json)))
            })
            .await
            .map_err(map_db_err)
    }

    /// The supersession inbox, newest first; `state` narrows to
    /// `awaiting-target` or `refused`.
    pub async fn supersession_inbox(&self, state: Option<&str>) -> Result<Vec<ParkedSupersession>> {
        let state = state.map(str::to_string);
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut st = c.prepare_cached(
                    "SELECT superseding_event_id, case_id, superseded_event_id, event_json,
                            signed_at_s, received_at_ms, state, reason
                     FROM enrichment_supersession_inbox
                     WHERE (?1 IS NULL OR state = ?1)
                     ORDER BY received_at_ms DESC, superseding_event_id",
                )?;
                let rows = st.query_map([&state], |r| {
                    Ok(ParkedSupersession {
                        superseding_event_id: r.get(0)?,
                        case_id: r.get(1)?,
                        superseded_event_id: r.get(2)?,
                        event_json: r.get(3)?,
                        signed_at_s: r.get(4)?,
                        received_at_ms: r.get(5)?,
                        state: r.get(6)?,
                        reason: r.get(7)?,
                    })
                })?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Parked supersessions whose target is now recorded (as a signed
    /// decision or a supersession on the same case), in the order they were
    /// received (before, oldest SIGNED first, so a
    /// signer-chosen date decided which of two siblings was kept): the ones
    /// to settle before any claim.
    pub async fn settleable_supersessions(&self) -> Result<Vec<ParkedSupersession>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut st = c.prepare_cached(
                    "SELECT i.superseding_event_id, i.case_id, i.superseded_event_id, i.event_json,
                            i.signed_at_s, i.received_at_ms, i.state, i.reason
                     FROM enrichment_supersession_inbox i
                     WHERE i.state = 'awaiting-target'
                       AND (EXISTS(SELECT 1 FROM enrichment_decisions d
                                   WHERE d.case_id = i.case_id
                                     AND d.decision_event_id = i.superseded_event_id)
                            OR EXISTS(SELECT 1 FROM enrichment_supersessions s
                                      WHERE s.case_id = i.case_id
                                        AND s.superseding_event_id = i.superseded_event_id))
                     ORDER BY i.received_at_ms, i.superseding_event_id",
                )?;
                let rows = st.query_map([], |r| {
                    Ok(ParkedSupersession {
                        superseding_event_id: r.get(0)?,
                        case_id: r.get(1)?,
                        superseded_event_id: r.get(2)?,
                        event_json: r.get(3)?,
                        signed_at_s: r.get(4)?,
                        received_at_ms: r.get(5)?,
                        state: r.get(6)?,
                        reason: r.get(7)?,
                    })
                })?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// What forwarding each signed decision of a case to the forum did:
    /// `(decision_event_id, forum_forward)`.
    pub async fn forum_forwards_for(&self, case_id: &str) -> Result<Vec<(String, String)>> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut st = c.prepare_cached(
                    "SELECT decision_event_id, forum_forward FROM enrichment_decisions
                     WHERE case_id = ?1 AND decision_event_id IS NOT NULL
                       AND forum_forward IS NOT NULL",
                )?;
                let rows = st.query_map([&case_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Signed decisions whose forwarding to the forum did not succeed, newest
    /// first: `(case_id, decision_event_id, forum_forward)`.
    pub async fn forum_forward_refusals(&self) -> Result<Vec<(String, String, String)>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut st = c.prepare_cached(
                    "SELECT case_id, decision_event_id, forum_forward FROM enrichment_decisions
                     WHERE decision_event_id IS NOT NULL AND forum_forward IS NOT NULL
                       AND forum_forward <> 'published'
                     ORDER BY decided_at_ms DESC, id DESC",
                )?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }
}

// ---------------------------------------------------------------------------
// Test seeding
// ---------------------------------------------------------------------------

#[cfg(test)]
impl SqliteEnrichmentRepository {
    /// Tests only: from now on the store refuses to change `case_id`.
    pub async fn refuse_changes_to(&self, case_id: &str) -> Result<()> {
        assert!(!case_id.contains('\''));
        let refuse = format!(
            "CREATE TRIGGER refused BEFORE UPDATE ON enrichment_proposals \
             WHEN OLD.case_id = '{case_id}' \
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
        );
        self.immediate(move |tx| {
            tx.execute_batch(&refuse)?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: move every logged transition of `case_id` `by_ms` into the
    /// past, so a test can stand a day of history in for a day of waiting.
    pub async fn backdate_transitions(&self, case_id: &str, by_ms: i64) -> Result<()> {
        let case_id = case_id.to_string();
        self.immediate(move |tx| {
            tx.execute(
                "UPDATE enrichment_case_transitions SET at_ms = at_ms - ?2 WHERE case_id = ?1",
                rusqlite::params![&case_id, by_ms],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: write a case row in any status, replacing one. Production
    /// opens cases with [`Self::open_case`] and moves them only through the
    /// transitions above.
    pub async fn create_or_update(&self, p: &EnrichmentProposal) -> Result<()> {
        let p = p.clone();
        let body = serde_json::to_string(&p.proposal_json).map_err(map_json_err)?;
        self.immediate(move |tx| {
            tx.execute(
                "INSERT INTO enrichment_proposals
                     (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, unixepoch(), unixepoch())
                 ON CONFLICT(case_id) DO UPDATE SET
                     category = excluded.category, source_iri = excluded.source_iri,
                     proposal_json = excluded.proposal_json, status = excluded.status,
                     updated_at = unixepoch()",
                rusqlite::params![&p.case_id, &p.category, &p.source_iri, &body, &p.status],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: insert a case row whose body is the text `raw`, exactly as
    /// given (an unreadable body, as a damaged store can hold).
    pub async fn insert_raw_case(&self, case_id: &str, status: &str, raw: &str) -> Result<()> {
        let (case_id, status, raw) = (case_id.to_string(), status.to_string(), raw.to_string());
        self.immediate(move |tx| {
            tx.execute(
                "INSERT INTO enrichment_proposals
                     (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                 VALUES (?1, NULL, NULL, ?2, ?3, unixepoch(), unixepoch())",
                rusqlite::params![&case_id, &raw, &status],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: make `case_id` a case opened at the start of the clock.
    pub async fn age_case(&self, case_id: &str) -> Result<()> {
        let case_id = case_id.to_string();
        self.immediate(move |tx| {
            tx.execute(
                "UPDATE enrichment_proposals SET created_at = 1 WHERE case_id = ?1",
                [&case_id],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: keep `p` in the inbox as refused for `reason` and leave
    /// its case as it is, as an earlier version did.
    pub async fn insert_raw_refusal(&self, p: &ParkedSupersession, reason: &str) -> Result<()> {
        let (p, reason) = (p.clone(), reason.to_string());
        self.immediate(move |tx| {
            tx.execute(
                "INSERT INTO enrichment_supersession_inbox
                     (superseding_event_id, case_id, superseded_event_id, event_json,
                      signed_at_s, received_at_ms, state, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'refused', ?7)",
                rusqlite::params![
                    &p.superseding_event_id,
                    &p.case_id,
                    &p.superseded_event_id,
                    &p.event_json,
                    p.signed_at_s,
                    p.received_at_ms,
                    &reason
                ],
            )?;
            Ok(Ok(()))
        })
        .await
    }

    /// Tests only: insert a decision row as given (attributed or not, any
    /// event id) and move a pending case to its outcome. Production records
    /// decisions with [`Self::record_signed_decision`] and
    /// [`Self::record_unsigned_decision`].
    pub async fn record_decision(&self, d: &StoredDecision) -> Result<i64> {
        let d = d.clone();
        let (id, _, approved) = self
            .immediate(move |tx| {
                insert_decision_tx(
                    tx,
                    &DecisionRow {
                        d: &d,
                        event_json: None,
                    },
                    true,
                )
            })
            .await?;
        if approved {
            ring();
        }
        Ok(id)
    }

    /// Tests only: [`Self::record_decision`] reporting whether it inserted.
    pub async fn record_decision_once(&self, d: &StoredDecision) -> Result<(i64, bool)> {
        let d = d.clone();
        let (id, inserted, _) = self
            .immediate(move |tx| {
                insert_decision_tx(
                    tx,
                    &DecisionRow {
                        d: &d,
                        event_json: None,
                    },
                    true,
                )
            })
            .await?;
        Ok((id, inserted))
    }

    /// Tests only: insert a decision row as given without moving the case.
    pub async fn record_unapplied_decision(&self, d: &StoredDecision) -> Result<(i64, bool)> {
        let d = d.clone();
        let (id, inserted, _) = self
            .immediate(move |tx| {
                insert_decision_tx(
                    tx,
                    &DecisionRow {
                        d: &d,
                        event_json: None,
                    },
                    false,
                )
            })
            .await?;
        Ok((id, inserted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::signed_decision::test_support::verified;
    use crate::services::signed_decision::ApproverLabel;
    use nostr_sdk::prelude::Keys;
    use std::sync::Arc;

    async fn repo_at(dir: &std::path::Path) -> SqliteEnrichmentRepository {
        SqliteEnrichmentRepository::open(&dir.join("enrichment.sqlite3"))
            .await
            .unwrap()
    }

    fn case(case_id: &str, status: CaseState) -> EnrichmentProposal {
        EnrichmentProposal {
            case_id: case_id.into(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: serde_json::json!({ "request_event_id": "a".repeat(64), "content": "d" }),
            status: status.as_str().into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    /// A signed, attributed approval row on `case_id`, recorded without
    /// moving the case; `with_event` keeps a signed event with it (so it can
    /// be applied here), as every approval this code records does.
    async fn seed_approval(
        repo: &SqliteEnrichmentRepository,
        case_id: &str,
        event_id: &str,
        with_event: bool,
    ) {
        let d = StoredDecision {
            case_id: case_id.into(),
            outcome: "approve".into(),
            attributed: true,
            activity_urn: format!("urn:visionclaw:execution:{event_id}"),
            decision_event_id: Some(event_id.into()),
            decision_created_at_s: Some(1),
            ..Default::default()
        };
        let json = with_event.then(|| "{}".to_string());
        repo.immediate(move |tx| {
            insert_decision_tx(
                tx,
                &DecisionRow {
                    d: &d,
                    event_json: json,
                },
                false,
            )
        })
        .await
        .unwrap();
    }

    /// A signed, attributed approval row on `case_id`, recorded without
    /// moving the case (the state the claim and the retry require).
    async fn seed_signed_approval(
        repo: &SqliteEnrichmentRepository,
        case_id: &str,
        event_id: &str,
    ) {
        repo.record_unapplied_decision(&StoredDecision {
            case_id: case_id.into(),
            outcome: "approve".into(),
            attributed: true,
            activity_urn: format!("urn:visionclaw:execution:{event_id}"),
            decision_event_id: Some(event_id.into()),
            decision_created_at_s: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    }

    fn sup(case_id: &str, target: &str, id: &str, action: &str, at: i64) -> StoredSupersession {
        StoredSupersession {
            superseding_event_id: id.into(),
            case_id: case_id.into(),
            superseded_event_id: target.into(),
            superseded_outcome: String::new(),
            superseded_signer: None,
            signer: "b".repeat(64),
            approver_label: Some("human".into()),
            action: action.into(),
            reasoning: None,
            signed_at_s: at,
            recorded_at_ms: 0,
            authority: "forum-higher-role".into(),
            effect: SupersessionEffect::Recorded,
            case_status: String::new(),
        }
    }

    /// The state machine, exhaustively: for every pair of states, every API
    /// that can change a status is tried on a case in the first state, aiming
    /// at the second: the plain API, a signed decision, a supersession (then
    /// the application's own check), the claim, the pull request recorded,
    /// the failed application and the boot legacy reconciliation. Exactly
    /// the pairs in [`TRANSITIONS`] move, each under its own cause; every
    /// other attempt leaves the case where it was.
    #[tokio::test]
    async fn every_pair_of_states_moves_exactly_as_the_table_allows() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let mut n = 0;
        for from in CaseState::ALL {
            for to in CaseState::ALL {
                n += 1;
                // A terminator, so that the id is a prefix of no other.
                let id = format!("vc-elev-pair-{n}-x");
                // The legacy sweep picks its own destination, so shape the row
                // so that the only legacy move it could make is `from → to`.
                let legacy_target = matches!(
                    to,
                    CaseState::Expired | CaseState::Elevating | CaseState::Failed
                );
                let with_pr = (from == CaseState::Approved && to == CaseState::Elevating)
                    || (from == CaseState::Elevating && to != CaseState::Failed);
                let applicable = !(from == CaseState::Approved && to == CaseState::Expired);
                let mut row = case(&id, from);
                if with_pr {
                    row.proposal_json["pr_url"] = serde_json::json!("https://x/pull/0");
                }
                repo.create_or_update(&row).await.unwrap();
                // `applying → expired` is the legacy move of a row with no
                // signed approval: seed none for it.
                if !(from == CaseState::Applying && to == CaseState::Expired) {
                    seed_approval(&repo, &id, &format!("{n:0>64}"), applicable).await;
                }
                let mut tried = Vec::new();
                // The plain API, with a reason and a detail supplied.
                tried.push(
                    repo.transition(&id, from, to, Some("why"), Some("https://x/pull/1"))
                        .await
                        .unwrap_or(false),
                );
                // A signed decision whose outcome maps to `to`.
                let verb = match to {
                    CaseState::Approved => Some("approve"),
                    CaseState::Rejected => Some("reject"),
                    CaseState::Reviewed => Some("amend"),
                    _ => None,
                };
                if let Some(verb) = verb {
                    let v = verified(&agent, &human, ApproverLabel::Human, &id, verb);
                    tried.push(
                        repo.record_signed_decision(
                            &v,
                            DecisionProvenance {
                                activity_urn: format!("urn:visionclaw:execution:pair-{n}"),
                                ..Default::default()
                            },
                        )
                        .await
                        .is_ok(),
                    );
                }
                if to == CaseState::Superseded {
                    let target = format!("{n:0>64}");
                    let _ = repo
                        .record_supersession(&sup(&id, &target, &format!("s{n:0>63}"), "reject", 2))
                        .await;
                    // An application in flight stops at its next step.
                    let _ = repo.confirm_in_force(&id).await;
                    tried.push(false);
                }
                if to == CaseState::Applying {
                    tried.push(repo.claim_application(&id).await.unwrap());
                }
                // Not after a decision or retry has moved it: that cause is checked below.
                if to == CaseState::Approved && !tried.contains(&true) {
                    tried.push(repo.hold_application(&id, "why").await.unwrap());
                }
                if to == CaseState::Elevating {
                    tried.push(repo.mark_elevating(&id, "https://x/pull/2").await.unwrap());
                }
                if to == CaseState::Failed {
                    tried.push(repo.mark_application_failed(&id, "why").await.unwrap());
                }
                if legacy_target {
                    tried.push(!repo.reconcile_legacy_cases(&id).await.unwrap().is_empty());
                }
                let now = repo.get(&id).await.unwrap().unwrap().status;
                match transition_cause(from, to) {
                    Some(cause) => {
                        assert_eq!(
                            now,
                            to.as_str(),
                            "{from} -> {to} is allowed but did not happen"
                        );
                        let last = repo.transitions_for(&id).await.unwrap().pop().unwrap();
                        assert_eq!(
                            last.cause,
                            cause.as_str(),
                            "{from} -> {to} under the wrong cause"
                        );
                    }
                    None => {
                        assert_eq!(
                            now,
                            from.as_str(),
                            "{from} -> {to} is not allowed but happened"
                        );
                        assert!(
                            !tried.iter().any(|t| *t) || from == to,
                            "{from} -> {to}: {tried:?}"
                        );
                    }
                }
            }
        }
        assert_eq!(n, 144);
        // The unconfirmed marker as a row of THIS TEST'S model,
        // not a `CaseState`: `pending` with the
        // marker is its own row, so the table test sees its moves. Its
        // model: it leaves to `pending` (the relay confirmed the request), to
        // a decision's outcome, to `expired`, or to `publish_failed` (the
        // relay refused the request, or the bound); nothing enters it except
        // the stamping of an unbound pending case (below); and it counts
        // against the open-case budget, as `pending` does.
        const UNCONFIRMED: &str = "pending+unconfirmed";
        let marker_moves: [&str; 6] = [
            "pending",
            "approved",
            "rejected",
            "reviewed",
            "expired",
            "publish_failed",
        ];
        let row_of = |p: &EnrichmentProposal| {
            if unconfirmed_checks(p).is_some() {
                UNCONFIRMED.to_string()
            } else {
                p.status.clone()
            }
        };
        let rows: Vec<&str> = CaseState::ALL
            .iter()
            .map(|s| s.as_str())
            .chain([UNCONFIRMED])
            .collect();
        for from in rows.iter().copied() {
            for to in rows.iter().copied() {
                if from != UNCONFIRMED && to != UNCONFIRMED {
                    continue; // the 144 above
                }
                n += 1;
                let id = format!("vc-elev-pair-{n}-x");
                let mut row = case(&id, CaseState::parse(from).unwrap_or(CaseState::Pending));
                if from == UNCONFIRMED {
                    // Past the window, one check short of the minimum: one
                    // more unreachable answer closes it at the bound.
                    row.proposal_json[REQUEST_UNCONFIRMED] = serde_json::json!({
                        "reason": "relay timed out", "since_ms": 0,
                        "checks": crate::actors::case_application::UNCONFIRMED_CHECK_LIMIT - 1,
                    });
                }
                repo.create_or_update(&row).await.unwrap();
                if from != UNCONFIRMED && from != "pending" {
                    seed_approval(&repo, &id, &format!("{n:0>64}"), true).await;
                }
                // Every call that writes the marker or moves a pending case.
                let _ = repo
                    .stamp_unconfirmed_request(&id, &"e".repeat(64), "relay timed out")
                    .await;
                match to {
                    "pending" => {
                        let _ = repo.confirm_request(&id).await.unwrap();
                    }
                    "approved" | "rejected" | "reviewed" => {
                        let verb = match to {
                            "approved" => "approve",
                            "rejected" => "reject",
                            _ => "amend",
                        };
                        let v = verified(&agent, &human, ApproverLabel::Human, &id, verb);
                        let _ = repo
                            .record_signed_decision(
                                &v,
                                DecisionProvenance {
                                    activity_urn: format!("urn:visionclaw:execution:pair-{n}"),
                                    ..Default::default()
                                },
                            )
                            .await;
                    }
                    "expired" => {
                        let _ = repo.expire_if_pending(&id).await.unwrap();
                    }
                    "publish_failed" => {
                        use crate::services::acsp::client::RequestCheck;
                        crate::actors::case_application::recheck_unconfirmed(&repo, &id, |_r| async move {
                            RequestCheck::Unreachable("connection refused".into())
                        })
                        .await
                        .unwrap();
                    }
                    UNCONFIRMED => {
                        let _ = repo
                            .note_unconfirmed_check(&id, "connection refused")
                            .await
                            .unwrap();
                    }
                    _ => {
                        // Every other target: the attempts the 144 make.
                        let t = CaseState::parse(to).unwrap();
                        let _ = repo
                            .transition(
                                &id,
                                CaseState::Pending,
                                t,
                                Some("why"),
                                Some("https://x/pull/1"),
                            )
                            .await;
                        let _ = repo.claim_application(&id).await.unwrap();
                        let _ = repo.mark_elevating(&id, "https://x/pull/2").await.unwrap();
                        let _ = repo.mark_application_failed(&id, "why").await.unwrap();
                        let _ = repo.reconcile_legacy_cases(&id).await.unwrap();
                    }
                }
                let now = repo.get(&id).await.unwrap().unwrap();
                let allowed =
                    from == UNCONFIRMED && (marker_moves.contains(&to) || to == UNCONFIRMED);
                let expected = if allowed { to } else { from };
                assert_eq!(row_of(&now), expected, "{from} -> {to}");
                // The budget, by the model: a pending row counts, with the
                // marker or without.
                assert_eq!(
                    counts_against_budget(&now),
                    matches!(row_of(&now).as_str(), "pending" | UNCONFIRMED),
                    "{from} -> {to}: budget"
                );
            }
        }
        assert_eq!(n, 169);
        // The one entry into the marker: stamping an unbound pending case.
        let mut unbound = case("vc-elev-pair-unbound-x", CaseState::Pending);
        unbound.proposal_json = serde_json::json!({ "content": "d" });
        repo.create_or_update(&unbound).await.unwrap();
        assert!(repo
            .stamp_unconfirmed_request("vc-elev-pair-unbound-x", &"f".repeat(64), "timed out")
            .await
            .unwrap());
        assert_eq!(
            row_of(&repo.get("vc-elev-pair-unbound-x").await.unwrap().unwrap()),
            UNCONFIRMED
        );
        // I4, statically: every state has an exit or is terminal, and every
        // terminal state permits re-proposal except `elevated`.
        for st in CaseState::ALL {
            let exits = TRANSITIONS.iter().any(|(f, _, _)| *f == st);
            assert!(
                exits || st.is_terminal(),
                "{st} has no exit and is not terminal"
            );
            assert_eq!(exits, !st.is_terminal(), "{st}: terminal yet has an exit");
            if st.is_terminal() {
                assert_eq!(st.may_repropose_after(), st != CaseState::Elevated, "{st}");
            }
        }
    }

    /// A wait keeps an approval in force, and brings none back.
    #[tokio::test]
    async fn an_application_whose_approval_left_force_ends_instead_of_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let (id, approval) = ("vc-elev-w", format!("{:0>64}", 1));
        let row = case(id, CaseState::Applying);
        repo.create_or_update(&row).await.unwrap();
        seed_approval(&repo, id, &approval, true).await;
        let refusal = sup(id, &approval, &format!("s{:0>63}", 1), "reject", 2);
        repo.record_supersession(&refusal).await.unwrap();
        assert!(repo.hold_application(id, "why").await.unwrap());
        assert_eq!(repo.get(id).await.unwrap().unwrap().status, "superseded");
        assert!(!repo.hold_application(id, "why").await.unwrap());
        let log = repo.transitions_for(id).await.unwrap();
        assert!(log.iter().all(|t| t.cause != "waiting"), "{log:?}");
    }

    /// The plain API refuses the transitions that only a recorded decision,
    /// supersession or claim may make, and the ones that lack their reason or
    /// URL.
    #[tokio::test]
    async fn the_plain_api_refuses_decisions_claims_and_missing_reasons() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-p", CaseState::Pending))
            .await
            .unwrap();
        for (f, t) in [
            (CaseState::Pending, CaseState::Approved),
            (CaseState::Approved, CaseState::Applying),
            (CaseState::Approved, CaseState::Superseded),
            (CaseState::Pending, CaseState::PublishFailed),
            (CaseState::Applying, CaseState::Failed),
            (CaseState::Applying, CaseState::Elevating),
            (CaseState::Applying, CaseState::Approved),
            (CaseState::Elevated, CaseState::Pending),
        ] {
            assert!(
                matches!(
                    repo.transition("vc-elev-p", f, t, None, None).await,
                    Err(EnrichmentStoreError::IllegalTransition { .. })
                ),
                "{f} -> {t}"
            );
        }
    }

    /// Finding 1, at the store: an unsigned administrative write never moves
    /// an elevation case (any generation, either prefix), and a case approved
    /// without a signed decision (as `main` could leave one) can never be
    /// claimed for application. A non-elevation case still closes.
    #[tokio::test]
    async fn an_unsigned_write_never_moves_an_elevation_case_towards_application() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let admin = |id: &str| StoredDecision {
            case_id: id.into(),
            outcome: "approve".into(),
            attributed: true, // ignored: an unsigned record is never attributed
            broker_pubkey: Some("c".repeat(64)),
            writeback_triggered: true,
            activity_urn: format!("urn:visionclaw:execution:admin-{id}"),
            decision_event_id: Some("d".repeat(64)), // ignored too
            approver_label: Some("unsigned-administrative".into()),
            ..Default::default()
        };
        for id in [
            "vc-elev-x",
            "vc-elev-x--2",
            "vc-decelev-y",
            "vc-decelev-y--3",
        ] {
            repo.open_case(&case(id, CaseState::Pending)).await.unwrap();
            assert!(
                matches!(
                    repo.record_unsigned_decision(&admin(id), UnsignedDecision::Administrative)
                        .await,
                    Err(EnrichmentStoreError::ElevationNeedsSignedDecision(_))
                ),
                "{id}"
            );
            assert_eq!(repo.get(id).await.unwrap().unwrap().status, "pending");
            assert!(repo.decisions_for(id).await.unwrap().is_empty());
        }
        repo.open_case(&case("kanban-z", CaseState::Pending))
            .await
            .unwrap();
        let (_, inserted) = repo
            .record_unsigned_decision(&admin("kanban-z"), UnsignedDecision::Administrative)
            .await
            .unwrap();
        assert!(inserted);
        let row = &repo.decisions_for("kanban-z").await.unwrap()[0];
        assert!(!row.attributed && row.decision_event_id.is_none());
        assert_eq!(
            repo.get("kanban-z").await.unwrap().unwrap().status,
            "approved"
        );
        // An elevation case approved by an unsigned row (older data): no claim.
        repo.create_or_update(&case("vc-decelev-old", CaseState::Approved))
            .await
            .unwrap();
        repo.record_unapplied_decision(&StoredDecision {
            attributed: false,
            decision_event_id: None,
            ..admin("vc-decelev-old")
        })
        .await
        .unwrap();
        assert!(!repo.claim_application("vc-decelev-old").await.unwrap());
        assert!(repo
            .signed_approval_event("vc-decelev-old")
            .await
            .unwrap()
            .is_none());
    }

    /// Finding 2, at the store: a parked supersession naming a decision that
    /// is now recorded blocks the claim until it is settled.
    #[tokio::test]
    async fn a_waiting_supersession_blocks_the_claim() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-w", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-w", &"1".repeat(64)).await;
        let parked = ParkedSupersession {
            superseding_event_id: "2".repeat(64),
            case_id: "vc-elev-w".into(),
            superseded_event_id: "1".repeat(64),
            event_json: "{}".into(),
            signed_at_s: 5,
            received_at_ms: 1,
            state: AWAITING_TARGET.into(),
            reason: None,
        };
        assert!(repo.park_supersession(&parked).await.unwrap());
        assert!(
            !repo.park_supersession(&parked).await.unwrap(),
            "parked once"
        );
        assert_eq!(repo.settleable_supersessions().await.unwrap().len(), 1);
        assert!(
            !repo.claim_application("vc-elev-w").await.unwrap(),
            "claimed past a waiting supersession"
        );
        let SupersessionOutcome::Recorded(s) = repo
            .record_supersession(&sup(
                "vc-elev-w",
                &"1".repeat(64),
                &"2".repeat(64),
                "reject",
                5,
            ))
            .await
            .unwrap()
        else {
            panic!("not recorded")
        };
        assert_eq!(s.effect, SupersessionEffect::ApplicationStopped);
        assert!(
            repo.supersession_inbox(None).await.unwrap().is_empty(),
            "the parked copy stays"
        );
        assert!(!repo.claim_application("vc-elev-w").await.unwrap());
        // A parked supersession whose target is not recorded blocks nothing.
        repo.create_or_update(&case("vc-elev-v", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-v", &"3".repeat(64)).await;
        repo.park_supersession(&ParkedSupersession {
            superseding_event_id: "4".repeat(64),
            case_id: "vc-elev-v".into(),
            superseded_event_id: "9".repeat(64),
            ..parked
        })
        .await
        .unwrap();
        assert!(repo.claim_application("vc-elev-v").await.unwrap());
    }

    /// Finding 8: a supersession of a supersession on the same case is
    /// accepted and ordered by signed time; a same-class supersession no
    /// longer uses up the only slot, so a later reject still stops an
    /// unapplied approval; an approval coming back into force is surfaced
    /// for review, not applied.
    #[tokio::test]
    async fn a_chain_of_supersessions_follows_the_forum() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-c", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-c", &"1".repeat(64)).await;
        let outcome = |o: SupersessionOutcome| match o {
            SupersessionOutcome::Recorded(s) => s.effect,
            SupersessionOutcome::Replay => panic!("replay"),
        };
        // Same class (the signer re-approves with better reasoning).
        let e = outcome(
            repo.record_supersession(&sup(
                "vc-elev-c",
                &"1".repeat(64),
                &"2".repeat(64),
                "approve",
                2,
            ))
            .await
            .unwrap(),
        );
        assert_eq!(e, SupersessionEffect::Recorded);
        // A higher role rejects the re-approval: a supersession of a supersession.
        let e = outcome(
            repo.record_supersession(&sup(
                "vc-elev-c",
                &"2".repeat(64),
                &"3".repeat(64),
                "reject",
                3,
            ))
            .await
            .unwrap(),
        );
        assert_eq!(e, SupersessionEffect::ApplicationStopped);
        assert_eq!(
            repo.get("vc-elev-c").await.unwrap().unwrap().status,
            "superseded"
        );
        // A second successor of the decision arriving late is refused,
        // whatever its date.
        assert!(matches!(
            repo.record_supersession(&sup(
                "vc-elev-c",
                &"1".repeat(64),
                &"5".repeat(64),
                "reject",
                2
            ))
            .await,
            Err(EnrichmentStoreError::SecondSuccessor(_))
        ));
        // The reject is itself superseded by an approval: pending review only.
        let e = outcome(
            repo.record_supersession(&sup(
                "vc-elev-c",
                &"3".repeat(64),
                &"4".repeat(64),
                "approve",
                4,
            ))
            .await
            .unwrap(),
        );
        assert_eq!(e, SupersessionEffect::PendingReview);
        assert_eq!(
            repo.get("vc-elev-c").await.unwrap().unwrap().status,
            "superseded"
        );
        assert_eq!(
            repo.supersessions(Some("vc-elev-c")).await.unwrap().len(),
            3
        );
    }

    /// Finding 7: a failed application is a named state with its reason,
    /// retryable once; the pull-request URL of `elevating` survives a
    /// restart; and a retry needs the signed approval.
    #[tokio::test]
    async fn a_failed_application_is_named_retryable_and_the_url_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        {
            let repo = repo_at(dir.path()).await;
            repo.create_or_update(&case("vc-elev-f", CaseState::Approved))
                .await
                .unwrap();
            // Kept with its signed event, as every approval this code records
            // is: a retry needs it.
            seed_approval(&repo, "vc-elev-f", &"1".repeat(64), true).await;
            assert!(repo.claim_application("vc-elev-f").await.unwrap());
            assert!(repo
                .mark_application_failed("vc-elev-f", "no GitHub token")
                .await
                .unwrap());
            let t = repo
                .latest_transition_into("vc-elev-f", CaseState::Failed)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(t.reason.as_deref(), Some("no GitHub token"));
            assert!(repo
                .retry_application("vc-elev-f", "operator")
                .await
                .unwrap());
            assert!(
                !repo
                    .retry_application("vc-elev-f", "operator")
                    .await
                    .unwrap(),
                "retried twice"
            );
            assert!(repo.claim_application("vc-elev-f").await.unwrap());
            assert!(repo
                .mark_elevating("vc-elev-f", "https://github.com/o/r/pull/9")
                .await
                .unwrap());
            // A failed case with no signed approval cannot be retried.
            repo.create_or_update(&case("vc-elev-g", CaseState::Failed))
                .await
                .unwrap();
            assert!(!repo
                .retry_application("vc-elev-g", "operator")
                .await
                .unwrap());
            repo.close().await;
        }
        let repo = repo_at(dir.path()).await;
        assert_eq!(
            repo.pull_request_of("vc-elev-f").await.unwrap().as_deref(),
            Some("https://github.com/o/r/pull/9")
        );
        let causes: Vec<_> = repo
            .transitions_for("vc-elev-f")
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.cause)
            .collect();
        assert_eq!(
            causes,
            [
                "claim",
                "application_failed",
                "retry",
                "claim",
                "pull_request_opened"
            ]
        );
        assert!(repo.resolve_pull_request("vc-elev-f", true).await.unwrap());
        assert_eq!(
            repo.get("vc-elev-f").await.unwrap().unwrap().status,
            "elevated"
        );
    }

    /// S1: two connections to one file (the decision subscription and the
    /// actors each open their own) writing at once. Every write is one
    /// BEGIN IMMEDIATE transaction under a busy timeout, so none fails with
    /// `SQLITE_BUSY_SNAPSHOT` and every decision and supersession lands.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_connections_writing_at_once_lose_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = Arc::new(repo_at(dir.path()).await);
        let b = Arc::new(repo_at(dir.path()).await);
        for i in 0..40 {
            a.open_case(&case(&format!("vc-elev-s{i}"), CaseState::Pending))
                .await
                .unwrap();
        }
        let (agent, human) = (Keys::generate(), Keys::generate());
        let mut tasks = Vec::new();
        for i in 0..40 {
            let repo = if i % 2 == 0 { a.clone() } else { b.clone() };
            let v = verified(
                &agent,
                &human,
                ApproverLabel::Human,
                &format!("vc-elev-s{i}"),
                "approve",
            );
            tasks.push(tokio::spawn(async move {
                repo.record_signed_decision(
                    &v,
                    DecisionProvenance {
                        activity_urn: format!("urn:visionclaw:execution:s{i}"),
                        ..Default::default()
                    },
                )
                .await
                .map(|_| v.event_id.clone())
            }));
        }
        let mut ids: Vec<String> = Vec::new();
        for t in tasks {
            ids.push(t.await.unwrap().expect("a write failed across connections"));
        }
        let mut tasks = Vec::new();
        for (i, id) in ids.into_iter().enumerate() {
            let repo = if i % 2 == 0 { b.clone() } else { a.clone() };
            tasks.push(tokio::spawn(async move {
                repo.record_supersession(&sup(
                    &format!("vc-elev-s{i}"),
                    &id,
                    &format!("{i:0>64}"),
                    "reject",
                    i64::MAX / 2,
                ))
                .await
            }));
        }
        for t in tasks {
            t.await
                .unwrap()
                .expect("a supersession failed across connections");
        }
        assert_eq!(a.supersessions(None).await.unwrap().len(), 40);
        assert_eq!(b.count(Some("superseded")).await.unwrap(), 40);
    }

    // -- data already on disk ------------------------

    /// Build a database with an older `CREATE_SCHEMA` and rows as that
    /// version left them, then open it with this one.
    async fn legacy_db(schema: &str, dir: &std::path::Path) -> SqliteEnrichmentRepository {
        let path = dir.join("enrichment.sqlite3");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(schema).unwrap();
            c.execute_batch(
                r##"
                INSERT INTO enrichment_proposals (case_id, category, source_iri, proposal_json, status)
                VALUES
                 ('vc-elev-old-label', 'knowledge_enrichment', NULL,
                  '{"target_path":"pages/old.md","content":"# old","label":"old label"}', 'pending'),
                 ('vc-decelev-old-decision', 'decision-elevation', 'urn:x',
                  '{"decision_urn":"urn:x","file_path":"d/x.md","draft":"# x","summary":"x","opened_at_s":1}', 'pending'),
                 ('vc-decelev-tracked', 'decision-elevation', 'urn:t',
                  '{"decision_urn":"urn:t","file_path":"d/t.md","draft":"# t","summary":"t","opened_at_s":1,"pr_url":"https://github.com/o/r/pull/3"}', 'elevating'),
                 ('vc-decelev-admin', 'decision-elevation', 'urn:a',
                  '{"decision_urn":"urn:a","file_path":"d/a.md","draft":"# a","summary":"a","opened_at_s":1}', 'approved'),
                 ('vc-decelev-merged', 'decision-elevation', 'urn:m',
                  '{"decision_urn":"urn:m","file_path":"d/m.md","draft":"# m","summary":"m","opened_at_s":1}', 'published');
                INSERT INTO enrichment_decisions
                  (case_id, outcome, attributed, broker_pubkey, writeback_triggered, activity_urn, decided_at_ms)
                VALUES ('vc-decelev-admin', 'approve', 0, 'cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc', 1, 'urn:visionclaw:execution:admin', 1);
                "##,
            )
            .unwrap();
        }
        SqliteEnrichmentRepository::open(&path).await.unwrap()
    }

    async fn the_data_on_disk_is_kept_and_has_a_way_out(schema: &str) {
        let dir = tempfile::tempdir().unwrap();
        let repo = legacy_db(schema, dir.path()).await;
        // The rows are intact and unchanged: nothing is rewritten.
        let all = repo.list(None, 100, 0).await.unwrap();
        assert_eq!(all.len(), 5);
        let st = |id: &str| all.iter().find(|p| p.case_id == id).unwrap().status.clone();
        assert_eq!(st("vc-elev-old-label"), "pending");
        assert_eq!(st("vc-decelev-merged"), "published");
        assert_eq!(CaseState::parse("published"), Some(CaseState::Elevated));
        // Pending cases with no request id are recognised…
        let unbound: Vec<_> = all
            .iter()
            .filter(|p| is_unbound_pending(p))
            .map(|p| p.case_id.as_str())
            .collect();
        assert_eq!(unbound.len(), 2, "{unbound:?}");
        // …and a deliberate re-proposal opens the next generation for both
        // prefixes (a `vc-decelev` id from `main` was blocked for ever).
        assert_eq!(next_generation("vc-elev-old-label", &all), Ok(2));
        assert_eq!(next_generation("vc-decelev-old-decision", &all), Ok(2));
        // The tracked pull request is still read from the old body.
        assert_eq!(
            repo.pull_request_of("vc-decelev-tracked")
                .await
                .unwrap()
                .as_deref(),
            Some("https://github.com/o/r/pull/3")
        );
        // The case `main` approved with no signed decision is never applied.
        assert!(!repo.claim_application("vc-decelev-admin").await.unwrap());
        assert_eq!(
            repo.get("vc-decelev-admin").await.unwrap().unwrap().status,
            "approved"
        );
        // The new tables and columns are in place, and a new case runs.
        repo.open_case(&case("vc-elev-new", CaseState::Pending))
            .await
            .unwrap();
        assert_eq!(repo.transitions_for("vc-elev-new").await.unwrap().len(), 1);
        assert!(repo.supersession_inbox(None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_database_from_main_opens_and_its_cases_can_be_reproposed() {
        the_data_on_disk_is_kept_and_has_a_way_out(include_str!("testdata/schema_main.sql")).await;
    }

    #[tokio::test]
    async fn a_database_from_628fd90ac_opens_and_its_cases_can_be_reproposed() {
        the_data_on_disk_is_kept_and_has_a_way_out(include_str!("testdata/schema_628fd90ac.sql"))
            .await;
    }

    // -- a supersession in every state ------------

    /// What a reject superseding the approval does to a case in each state
    /// (the table in the module documentation), and that afterwards nothing
    /// can be claimed or retried.
    #[tokio::test]
    async fn r4_h1_a_supersession_acts_by_the_state_it_finds_the_case_in() {
        use SupersessionEffect as E;
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let cases = [
            (CaseState::Pending, E::Recorded, CaseState::Pending),
            (
                CaseState::Approved,
                E::ApplicationStopped,
                CaseState::Superseded,
            ),
            (CaseState::Applying, E::PendingReview, CaseState::Applying),
            (
                CaseState::Failed,
                E::ApplicationStopped,
                CaseState::Superseded,
            ),
            (CaseState::Elevating, E::PendingReview, CaseState::Elevating),
            (CaseState::Elevated, E::PendingReview, CaseState::Elevated),
            (CaseState::Abandoned, E::Recorded, CaseState::Abandoned),
            (CaseState::Expired, E::Recorded, CaseState::Expired),
            (
                CaseState::PublishFailed,
                E::Recorded,
                CaseState::PublishFailed,
            ),
            (CaseState::Superseded, E::Recorded, CaseState::Superseded),
        ];
        for (i, (state, effect, after)) in cases.into_iter().enumerate() {
            let id = format!("vc-elev-h1-{i}");
            repo.create_or_update(&case(&id, state)).await.unwrap();
            let target = format!("{i:0>64}");
            seed_signed_approval(&repo, &id, &target).await;
            let SupersessionOutcome::Recorded(s) = repo
                .record_supersession(&sup(&id, &target, &format!("f{i:0>63}"), "reject", 2))
                .await
                .unwrap()
            else {
                panic!("replay")
            };
            assert_eq!(
                (s.effect, repo.get(&id).await.unwrap().unwrap().status),
                (effect, after.as_str().to_string()),
                "{state}"
            );
            assert!(
                !repo.claim_application(&id).await.unwrap(),
                "{state}: claimed"
            );
            assert!(
                !repo.retry_application(&id, "admin").await.unwrap(),
                "{state}: retried"
            );
        }
        // An application in flight stops at its next step, and the
        // supersession it was waiting on is then `application-stopped`.
        assert!(!repo.confirm_in_force("vc-elev-h1-2").await.unwrap());
        assert_eq!(
            repo.get("vc-elev-h1-2").await.unwrap().unwrap().status,
            "superseded"
        );
        let rows = repo.supersessions(Some("vc-elev-h1-2")).await.unwrap();
        assert_eq!(
            (rows[0].effect, rows[0].case_status.as_str()),
            (E::ApplicationStopped, "superseded")
        );
        // The same when the application fails instead: superseded, not a
        // retryable `failed`.
        repo.create_or_update(&case("vc-elev-h1-x", CaseState::Applying))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-h1-x", &"7".repeat(64)).await;
        repo.record_supersession(&sup(
            "vc-elev-h1-x",
            &"7".repeat(64),
            &"8".repeat(64),
            "reject",
            2,
        ))
        .await
        .unwrap();
        assert!(repo
            .mark_application_failed("vc-elev-h1-x", "no GitHub token")
            .await
            .unwrap());
        assert_eq!(
            repo.get("vc-elev-h1-x").await.unwrap().unwrap().status,
            "superseded"
        );
        // And when the pull request was already requested: recorded, with why.
        repo.create_or_update(&case("vc-elev-h1-y", CaseState::Applying))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-h1-y", &"5".repeat(64)).await;
        repo.record_supersession(&sup(
            "vc-elev-h1-y",
            &"5".repeat(64),
            &"6".repeat(64),
            "reject",
            2,
        ))
        .await
        .unwrap();
        assert!(repo
            .mark_elevating("vc-elev-h1-y", "https://x/pull/5")
            .await
            .unwrap());
        let t = repo
            .latest_transition_into("vc-elev-h1-y", CaseState::Elevating)
            .await
            .unwrap()
            .unwrap();
        assert!(t.reason.unwrap().contains("superseded"));
        // A non-elevation case already written back: pending review, as before.
        repo.create_or_update(&case("kanban-h1", CaseState::Approved))
            .await
            .unwrap();
        repo.record_unapplied_decision(&StoredDecision {
            case_id: "kanban-h1".into(),
            outcome: "approve".into(),
            attributed: true,
            writeback_committed: true,
            activity_urn: "urn:visionclaw:execution:k".into(),
            decision_event_id: Some("4".repeat(64)),
            decision_created_at_s: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
        let SupersessionOutcome::Recorded(s) = repo
            .record_supersession(&sup(
                "kanban-h1",
                &"4".repeat(64),
                &"3".repeat(64),
                "reject",
                2,
            ))
            .await
            .unwrap()
        else {
            panic!("replay")
        };
        assert_eq!(s.effect, E::PendingReview);
    }

    /// H1, data 723b5d747 left: a `failed` case whose approval a recorded
    /// supersession overturned (that version recorded it `pending-review`
    /// and left the case `failed`). The retry route refuses it as
    /// `approval_superseded`, the store refuses the transition, the views
    /// say it is not retryable, and a re-proposal remains the way out.
    #[tokio::test]
    async fn r4_h1_the_retry_route_refuses_a_failed_case_whose_approval_is_not_in_force() {
        use crate::handlers::enrichment_proposals_handler::{
            case_history_body, lifecycle_status_body, retry_application_body,
        };
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-old-failed", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-old-failed", &"1".repeat(64)).await;
        repo.record_supersession(&sup(
            "vc-elev-old-failed",
            &"1".repeat(64),
            &"2".repeat(64),
            "reject",
            2,
        ))
        .await
        .unwrap();
        // As the old version left it.
        repo.create_or_update(&case("vc-elev-old-failed", CaseState::Failed))
            .await
            .unwrap();
        let (code, body) = retry_application_body(&repo, "vc-elev-old-failed", "admin").await;
        assert_eq!(
            (code.as_u16(), body["code"].as_str()),
            (409, Some("approval_superseded")),
            "{body}"
        );
        assert!(!repo
            .retry_application("vc-elev-old-failed", "admin")
            .await
            .unwrap());
        assert_eq!(
            repo.get("vc-elev-old-failed")
                .await
                .unwrap()
                .unwrap()
                .status,
            "failed"
        );
        let history = case_history_body(&repo, "vc-elev-old-failed")
            .await
            .unwrap();
        assert_eq!(
            (
                history["retry"]["retryable"].as_bool(),
                history["retry"]["code"].as_str()
            ),
            (Some(false), Some("approval_superseded"))
        );
        let status = lifecycle_status_body(&repo).await.unwrap();
        let row = status["failed"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["case_id"] == "vc-elev-old-failed")
            .unwrap()
            .clone();
        assert_eq!(
            (
                row["retryable"].as_bool(),
                row["retry_refusal"]["code"].as_str()
            ),
            (Some(false), Some("approval_superseded"))
        );
        let all = repo.list(None, 10, 0).await.unwrap();
        assert_eq!(next_generation("vc-elev-old-failed", &all), Ok(2));
    }

    /// L2: the chain is followed by its links; a supersession dated ahead
    /// never takes an honest one out of force. The
    /// sibling dated ahead is refused outright (one successor per link).
    #[tokio::test]
    async fn r4_l2_the_outcome_in_force_follows_the_chain_not_the_latest_date() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-l2", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-l2", &"1".repeat(64)).await;
        // A higher role rejects the approval (signed at 10)…
        repo.record_supersession(&sup(
            "vc-elev-l2",
            &"1".repeat(64),
            &"2".repeat(64),
            "reject",
            10,
        ))
        .await
        .unwrap();
        // …and the original signer's re-approval of the same decision,
        // dated 600 s ahead, arrives afterwards: a second successor, refused.
        assert!(matches!(
            repo.record_supersession(&sup(
                "vc-elev-l2",
                &"1".repeat(64),
                &"3".repeat(64),
                "approve",
                610
            ))
            .await,
            Err(EnrichmentStoreError::SecondSuccessor(_))
        ));
        let f = repo.outcome_in_force("vc-elev-l2").await.unwrap().unwrap();
        assert_eq!(
            (f.event_id.as_str(), f.outcome.as_str(), f.depth),
            ("2".repeat(64).as_str(), "reject", 1)
        );
        // A link deeper in the chain wins over an earlier-dated one higher up.
        repo.record_supersession(&sup(
            "vc-elev-l2",
            &"2".repeat(64),
            &"4".repeat(64),
            "approve",
            5,
        ))
        .await
        .unwrap();
        let f = repo.outcome_in_force("vc-elev-l2").await.unwrap().unwrap();
        assert_eq!((f.event_id, f.depth), ("4".repeat(64), 2));
    }

    /// M1, safeguard two: boot reconciliation fails only an `applying` case
    /// another process claimed; a claim of this process is a live
    /// application (judged by the process id alone).
    #[tokio::test]
    async fn r4_m1_only_a_claim_from_before_this_process_started_is_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let earlier = ProcessMarker::fresh(now_ms() - 60_000);
        for id in ["vc-elev-m1-mine", "vc-elev-m1-old", "vc-elev-m1-legacy"] {
            repo.create_or_update(&case(id, CaseState::Approved))
                .await
                .unwrap();
            seed_signed_approval(
                &repo,
                id,
                &format!("{:0>64}", id.len() + id.chars().last().unwrap() as usize),
            )
            .await;
        }
        assert!(repo
            .claim_application_as("vc-elev-m1-old", &earlier)
            .await
            .unwrap());
        assert!(repo.claim_application("vc-elev-m1-mine").await.unwrap());
        // A row from before the transition log: `applying`, no claim logged.
        repo.create_or_update(&case("vc-elev-m1-legacy", CaseState::Applying))
            .await
            .unwrap();
        // This process boots after the earlier one's claim.
        let me = ProcessMarker::fresh(now_ms() + 1);
        // Seen from `me`, all three are interrupted: the old claim, the
        // legacy row, and the claim this test's own process took, which
        // carries another process id and predates `me`'s start.
        let n = crate::actors::case_application::fail_interrupted_as(&repo, "vc-elev-m1-", &me)
            .await
            .unwrap();
        assert_eq!(n, 3);
        for id in ["vc-elev-m1-old", "vc-elev-m1-legacy", "vc-elev-m1-mine"] {
            assert_eq!(
                repo.get(id).await.unwrap().unwrap().status,
                "failed",
                "{id}"
            );
        }
        // …whereas the process itself never fails its own claim.
        repo.create_or_update(&case("vc-elev-m1-live", CaseState::Approved))
            .await
            .unwrap();
        seed_signed_approval(&repo, "vc-elev-m1-live", &"9".repeat(64)).await;
        assert!(repo
            .claim_application_as("vc-elev-m1-live", &me)
            .await
            .unwrap());
        assert_eq!(
            crate::actors::case_application::fail_interrupted_as(&repo, "vc-elev-m1-", &me)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            repo.get("vc-elev-m1-live").await.unwrap().unwrap().status,
            "applying"
        );
        let claim = repo
            .latest_transition_into("vc-elev-m1-live", CaseState::Applying)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.detail, Some(me.claim_detail()));
    }

    /// M1, safeguard one: a drive is refused until boot reconciliation has
    /// finished. The catch-up scenario with only this safeguard: the
    /// decision is recorded at boot, the early drive claims nothing,
    /// reconciliation then finds nothing applying, and the drive after it
    /// claims the case.
    #[tokio::test]
    async fn r4_m1_no_drive_claims_before_boot_reconciliation_has_finished() {
        use crate::actors::case_application::{reconcile_at_boot, DriveGate};
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let mut gate = DriveGate::default();
        repo.create_or_update(&case("vc-elev-gate", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-gate", &"6".repeat(64), true).await;
        // The bell rings at boot: the drive asks the gate first.
        let early = if gate.may_drive() {
            repo.claim_application("vc-elev-gate").await.unwrap()
        } else {
            false
        };
        assert!(!early, "a drive claimed before reconciliation");
        let report = reconcile_at_boot(&repo, "vc-elev-gate").await.unwrap();
        assert_eq!(report.interrupted, 0);
        assert_eq!(gate.reconciled(true), None);
        assert!(gate.may_drive());
        assert!(repo.claim_application("vc-elev-gate").await.unwrap());
    }

    // -- every old status has a way out ----------

    /// The statuses `main` (and, with `superseded`, 7a5624582) wrote, each
    /// under both prefixes, with the variants the reviewer replayed: with and
    /// without a request id, a signed (pre-JSON) approval, an unsigned
    /// approval, a recorded `pr_url`.
    fn every_old_status_rows(with_superseded: bool) -> String {
        let mut sql = String::new();
        let signed = |case: &str, n: usize| {
            format!(
                "INSERT INTO enrichment_decisions (case_id, outcome, attributed, broker_pubkey, \
                 writeback_triggered, writeback_committed, activity_urn, decided_at_ms, \
                 decision_event_id, decision_created_at_s) VALUES ('{case}', 'approve', 1, '{}', 1, 0, \
                 'urn:visionclaw:execution:legacy-{case}', 1, '{n:0>64}', 1);\n",
                "b".repeat(64)
            )
        };
        let unsigned = |case: &str| {
            format!(
                "INSERT INTO enrichment_decisions (case_id, outcome, attributed, broker_pubkey, \
                 writeback_triggered, writeback_committed, activity_urn, decided_at_ms) VALUES \
                 ('{case}', 'approve', 0, '{}', 1, 1, 'urn:visionclaw:execution:unsigned-{case}', 1);\n",
                "c".repeat(64)
            )
        };
        let mut n = 0;
        for p in ELEVATION_CASE_PREFIXES {
            let mut row = |name: &str, status: &str, body: serde_json::Value| {
                sql.push_str(&format!(
                    "INSERT INTO enrichment_proposals (case_id, category, source_iri, proposal_json, status) \
                     VALUES ('{p}{name}', 'knowledge_enrichment', NULL, '{}', '{status}');\n",
                    body.to_string().replace('\'', "''")
                ));
            };
            let bound = serde_json::json!({ "request_event_id": "e".repeat(64), "content": "# d", "draft": "# d", "target_path": "pages/x.md", "file_path": "d/x.md" });
            let unbound = serde_json::json!({ "content": "# d", "draft": "# d", "target_path": "pages/x.md", "file_path": "d/x.md" });
            let with_pr = serde_json::json!({ "content": "# d", "draft": "# d", "file_path": "d/x.md", "pr_url": "https://github.com/o/r/pull/31" });
            row("pending-bound", "pending", bound.clone());
            row("pending-unbound", "pending", unbound.clone());
            row("approved-unsigned", "approved", unbound.clone());
            row("approved-signed", "approved", bound.clone());
            row("approved-pr", "approved", with_pr.clone());
            row("rejected", "rejected", bound.clone());
            row("reviewed", "reviewed", bound.clone());
            row("expired", "expired", unbound.clone());
            row("published", "published", with_pr.clone());
            row("elevating-pr", "elevating", with_pr.clone());
            row("elevating-nopr", "elevating", bound.clone());
            row("elevated", "elevated", bound.clone());
            row("abandoned", "abandoned", bound.clone());
            row("applying", "applying", bound.clone());
            row("publish-failed", "publish_failed", unbound.clone());
            if with_superseded {
                row("superseded", "superseded", bound.clone());
            }
            sql.push_str(&unsigned(&format!("{p}approved-unsigned")));
            for name in ["approved-signed", "approved-pr", "applying"] {
                n += 1;
                sql.push_str(&signed(&format!("{p}{name}"), n));
            }
        }
        sql
    }

    /// Boot, as both actors run it for their prefix (the store part).
    async fn boot(repo: &SqliteEnrichmentRepository) {
        for p in ELEVATION_CASE_PREFIXES {
            crate::actors::case_application::reconcile_at_boot(repo, p)
                .await
                .unwrap();
        }
    }

    async fn every_old_row_can_leave_or_is_deliberately_terminal(
        schema: &str,
        with_superseded: bool,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enrichment.sqlite3");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(schema).unwrap();
            c.execute_batch(&every_old_status_rows(with_superseded))
                .unwrap();
        }
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        boot(&repo).await;
        let all = repo.list(None, 500, 0).await.unwrap();
        assert_eq!(all.len(), if with_superseded { 32 } else { 30 });
        let mut stuck = Vec::new();
        for p in &all {
            let state = CaseState::parse(&p.status)
                .unwrap_or_else(|| panic!("{} has an unreadable status {}", p.case_id, p.status));
            let base = generation_of(&p.case_id).0;
            let way_out = match state {
                // Deliberately terminal and permanent: merged into the corpus.
                CaseState::Elevated => next_generation(base, &all).is_err(),
                s if s.is_terminal() || s == CaseState::Failed => {
                    next_generation(base, &all).is_ok()
                }
                CaseState::Pending => {
                    // Bound: a decision or expiry; unbound: re-proposable now.
                    recorded_request_id(p).is_some() || next_generation(base, &all).is_ok()
                }
                // A pull request the poll can resolve.
                CaseState::Elevating => repo.pull_request_of(&p.case_id).await.unwrap().is_some(),
                // An approval that can still be applied here: a signed,
                // attributed approval whose event was kept.
                CaseState::Approved => repo
                    .signed_approval_event(&p.case_id)
                    .await
                    .unwrap()
                    .is_some_and(|(_, json)| json.is_some()),
                CaseState::Applying => false,
                _ => unreachable!(),
            };
            if !way_out {
                stuck.push(format!("{} ({})", p.case_id, p.status));
            }
        }
        assert!(
            stuck.is_empty(),
            "rows with no way out after boot: {stuck:?}"
        );
    }

    #[tokio::test]
    async fn r4_m2_every_row_a_main_database_holds_can_leave_or_is_deliberately_terminal() {
        every_old_row_can_leave_or_is_deliberately_terminal(
            include_str!("testdata/schema_main.sql"),
            false,
        )
        .await;
    }

    #[tokio::test]
    async fn r4_m2_every_row_a_7a5624582_database_holds_can_leave_or_is_deliberately_terminal() {
        every_old_row_can_leave_or_is_deliberately_terminal(
            include_str!("testdata/schema_7a5624582.sql"),
            true,
        )
        .await;
    }

    // -- refusals, expiry and claims (2026-12-21) ---------------------------------

    /// F2: approve, a higher role's reject, then a re-approval superseding
    /// that reject. The approval is back in force, but a chain that passed
    /// through a refusal is never applied automatically, from ANY state: the
    /// reviewer's sequence while `applying` stops at the application's next
    /// step exactly as it does from `approved` or `failed`, and every case
    /// ends `superseded` and may be re-proposed.
    #[tokio::test]
    async fn r6_f2_an_approval_reinstated_by_a_supersession_is_never_applied_from_any_state() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        for (i, state) in [CaseState::Applying, CaseState::Approved, CaseState::Failed]
            .into_iter()
            .enumerate()
        {
            let id = format!("vc-elev-f2-{i}");
            repo.create_or_update(&case(&id, CaseState::Approved))
                .await
                .unwrap();
            let a = format!("a{i:0>63}");
            seed_approval(&repo, &id, &a, true).await;
            match state {
                CaseState::Applying => assert!(repo.claim_application(&id).await.unwrap()),
                CaseState::Failed => {
                    assert!(repo.claim_application(&id).await.unwrap());
                    assert!(repo
                        .mark_application_failed(&id, "no GitHub token")
                        .await
                        .unwrap());
                }
                _ => {}
            }
            let (s1, s2) = (format!("b{i:0>63}"), format!("c{i:0>63}"));
            repo.record_supersession(&sup(&id, &a, &s1, "reject", 2))
                .await
                .unwrap();
            repo.record_supersession(&sup(&id, &s1, &s2, "approve", 3))
                .await
                .unwrap();
            let f = repo.outcome_in_force(&id).await.unwrap().unwrap();
            assert_eq!(
                (f.outcome.as_str(), f.depth),
                ("approve", 2),
                "{state}: the re-approval is in force"
            );
            assert!(
                !f.permits_application(),
                "{state}: a reinstated approval permits application"
            );
            // The application's next step stops it (a no-op outside `applying`).
            assert!(
                !repo.confirm_in_force(&id).await.unwrap(),
                "{state}: the pull request would be requested"
            );
            assert_eq!(
                repo.get(&id).await.unwrap().unwrap().status,
                "superseded",
                "{state}"
            );
            assert!(
                !repo.claim_application(&id).await.unwrap(),
                "{state}: claimed"
            );
            assert!(
                !repo.retry_application(&id, "admin").await.unwrap(),
                "{state}: retried"
            );
            let all = repo.list(None, 50, 0).await.unwrap();
            assert_eq!(
                next_generation(&id, &all),
                Ok(2),
                "{state}: not re-proposable"
            );
            // Nothing that was waiting on the application is left pending review.
            for s in repo.supersessions(Some(&id)).await.unwrap() {
                assert_ne!(
                    (s.effect, s.case_status.as_str()),
                    (SupersessionEffect::PendingReview, "applying"),
                    "{state}: {} left pending review against an application that stopped",
                    s.superseding_event_id
                );
            }
        }
    }

    /// F3: a second successor of a decision that already has one is refused
    /// at intake, whatever its signed date, so a BACKDATED sibling can no
    /// longer take an honest later supersession out of force (before, the
    /// earliest-signed sibling was followed). Nothing is recorded for it.
    #[tokio::test]
    async fn r6_f3_a_second_successor_of_one_decision_is_refused_whatever_its_date() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-f3", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-f3", &"1".repeat(64), true).await;
        assert!(repo.claim_application("vc-elev-f3").await.unwrap());
        // A higher role's reject, signed at 500.
        repo.record_supersession(&sup(
            "vc-elev-f3",
            &"1".repeat(64),
            &"2".repeat(64),
            "reject",
            500,
        ))
        .await
        .unwrap();
        // The original approver's sibling approval of the same decision,
        // backdated to 101 (valid: no earlier than the decision it names).
        let r = repo
            .record_supersession(&sup(
                "vc-elev-f3",
                &"1".repeat(64),
                &"3".repeat(64),
                "approve",
                101,
            ))
            .await;
        let e = r.expect_err("a second successor of one decision was recorded");
        assert!(e.to_string().contains("successor"), "{e}");
        assert_eq!(
            repo.supersessions(Some("vc-elev-f3")).await.unwrap().len(),
            1
        );
        let f = repo.outcome_in_force("vc-elev-f3").await.unwrap().unwrap();
        assert_eq!((f.event_id, f.outcome.as_str()), ("2".repeat(64), "reject"));
        // So the application stops at its next step.
        assert!(!repo.confirm_in_force("vc-elev-f3").await.unwrap());
        // Dated after the first successor: refused just the same.
        assert!(repo
            .record_supersession(&sup(
                "vc-elev-f3",
                &"1".repeat(64),
                &"4".repeat(64),
                "approve",
                900
            ))
            .await
            .is_err());
        // A successor of the successor (the chain) is still recorded.
        assert!(repo
            .record_supersession(&sup(
                "vc-elev-f3",
                &"2".repeat(64),
                &"5".repeat(64),
                "approve",
                600
            ))
            .await
            .is_ok());
    }

    /// F5: whether an `applying` claim is live is judged by the random
    /// process id alone. A claim another process took is interrupted at this
    /// process's boot even when this process's clock reads earlier than the
    /// claim (a clock that stepped backwards); before, it was left `applying`
    /// ("live") until a restart under a sane clock.
    #[tokio::test]
    async fn r6_f5_a_claim_by_another_process_is_interrupted_whatever_the_clock_says() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-f5", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-f5", &"5".repeat(64), true).await;
        let before = ProcessMarker::fresh(now_ms());
        assert!(repo
            .claim_application_as("vc-elev-f5", &before)
            .await
            .unwrap());
        // The next process starts under a clock 60 s behind the claim.
        let behind = ProcessMarker::fresh(now_ms() - 60_000);
        let n = crate::actors::case_application::fail_interrupted_as(&repo, "vc-elev-f5", &behind)
            .await
            .unwrap();
        assert_eq!(n, 1, "the interrupted claim was taken for a live one");
        assert_eq!(
            repo.get("vc-elev-f5").await.unwrap().unwrap().status,
            "failed"
        );
        // A claim this process took is still never failed.
        repo.create_or_update(&case("vc-elev-f5-mine", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-f5-mine", &"6".repeat(64), true).await;
        assert!(repo
            .claim_application_as("vc-elev-f5-mine", &behind)
            .await
            .unwrap());
        assert_eq!(
            crate::actors::case_application::fail_interrupted_as(&repo, "vc-elev-f5-mine", &behind)
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            repo.get("vc-elev-f5-mine").await.unwrap().unwrap().status,
            "applying"
        );
    }

    /// F7: a failed case whose approval was recorded before signed events
    /// were kept can never be re-admitted, so the retry route reports it as
    /// not retryable, telling the person to re-propose; the store refuses
    /// the transition too. Before, it was offered, and each retry ran
    /// `failed → approved → applying → failed`.
    #[tokio::test]
    async fn r6_f7_a_failed_case_whose_approval_cannot_be_readmitted_is_not_retryable() {
        use crate::handlers::enrichment_proposals_handler::{
            case_history_body, retry_application_body,
        };
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-f7", CaseState::Failed))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-f7", &"7".repeat(64), false).await;
        let (code, body) = retry_application_body(&repo, "vc-elev-f7", "admin").await;
        assert_eq!(
            (code.as_u16(), body["code"].as_str()),
            (409, Some("approval_not_readmittable")),
            "{body}"
        );
        assert!(
            body["error"].as_str().unwrap().contains("re-propose"),
            "{body}"
        );
        assert!(!repo.retry_application("vc-elev-f7", "admin").await.unwrap());
        assert_eq!(
            repo.get("vc-elev-f7").await.unwrap().unwrap().status,
            "failed"
        );
        let history = case_history_body(&repo, "vc-elev-f7").await.unwrap();
        assert_eq!(history["retry"]["retryable"].as_bool(), Some(false));
        let all = repo.list(None, 10, 0).await.unwrap();
        assert_eq!(next_generation("vc-elev-f7", &all), Ok(2));
    }

    /// F8: a legacy `applying` row with no signed approval (an earlier
    /// version's unsigned write-back approval) is moved at boot by the
    /// legacy rule and logged under the legacy cause, not as a supersession
    /// that never happened.
    #[tokio::test]
    async fn r6_f8_a_legacy_applying_row_without_a_signed_approval_is_logged_as_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        for (id, unsigned) in [("vc-elev-f8-none", false), ("vc-elev-f8-unsigned", true)] {
            repo.create_or_update(&case(id, CaseState::Applying))
                .await
                .unwrap();
            if unsigned {
                repo.record_unapplied_decision(&StoredDecision {
                    case_id: id.into(),
                    outcome: "approve".into(),
                    attributed: false,
                    activity_urn: format!("urn:visionclaw:execution:wb-{id}"),
                    ..Default::default()
                })
                .await
                .unwrap();
            }
        }
        crate::actors::case_application::reconcile_at_boot(&repo, "vc-elev-f8-")
            .await
            .unwrap();
        let all = repo.list(None, 10, 0).await.unwrap();
        for id in ["vc-elev-f8-none", "vc-elev-f8-unsigned"] {
            let last = repo.transitions_for(id).await.unwrap().pop().unwrap();
            assert_eq!(last.from_status.as_deref(), Some("applying"), "{id}");
            assert_eq!(
                last.cause,
                Cause::Legacy.as_str(),
                "{id}: logged as {last:?}"
            );
            assert!(last.reason.unwrap().contains("signed approval"), "{id}");
            assert!(repo.supersessions(Some(id)).await.unwrap().is_empty());
            assert_eq!(next_generation(id, &all), Ok(2), "{id}");
        }
    }

    /// F6: boot reconciliation that cannot read the store says so, and the
    /// drive gate stays shut, retrying with a back-off, until a
    /// reconciliation succeeds; the retry then does the work the failed one
    /// could not (here: an interrupted application is failed). Before, the
    /// failure was logged, the gate opened, and neither the legacy moves nor
    /// interrupted applications were handled for the life of the process.
    #[tokio::test]
    async fn r6_f6_the_drive_gate_opens_only_after_a_boot_reconciliation_succeeds() {
        use crate::actors::case_application::{
            reconcile_at_boot_as, DriveGate, RECONCILE_BACKOFF_MAX,
        };
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-f6", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-f6", &"6".repeat(64), true).await;
        let before = ProcessMarker::fresh(now_ms());
        assert!(repo
            .claim_application_as("vc-elev-f6", &before)
            .await
            .unwrap());
        let me = ProcessMarker::fresh(now_ms());
        let raw = rusqlite::Connection::open(dir.path().join("enrichment.sqlite3")).unwrap();
        raw.execute_batch("ALTER TABLE enrichment_proposals RENAME TO enrichment_proposals_away")
            .unwrap();
        let mut gate = DriveGate::default();
        let first = reconcile_at_boot_as(&repo, "vc-elev-f6", &me).await;
        assert!(
            first.is_err(),
            "a reconciliation that could not read the store reported success"
        );
        assert_eq!(
            gate.reconciled(first.is_ok()),
            Some(std::time::Duration::from_secs(2))
        );
        assert!(!gate.may_drive());
        let second = reconcile_at_boot_as(&repo, "vc-elev-f6", &me).await;
        assert_eq!(
            gate.reconciled(second.is_ok()),
            Some(std::time::Duration::from_secs(4))
        );
        assert!(!gate.may_drive());
        for _ in 0..20 {
            assert!(gate.reconciled(false).unwrap() <= RECONCILE_BACKOFF_MAX);
        }
        raw.execute_batch("ALTER TABLE enrichment_proposals_away RENAME TO enrichment_proposals")
            .unwrap();
        let third = reconcile_at_boot_as(&repo, "vc-elev-f6", &me)
            .await
            .unwrap();
        assert_eq!(third.interrupted, 1);
        assert_eq!(gate.reconciled(true), None);
        assert!(gate.may_drive());
        assert_eq!(
            repo.get("vc-elev-f6").await.unwrap().unwrap().status,
            "failed"
        );
    }

    /// A link whose signed action contains U+001F cannot make
    /// a chain read as all approvals: the path splits into more parts than
    /// the chain has links, and that is never approval-class.
    #[tokio::test]
    async fn r8_n4_a_separator_inside_an_action_does_not_defeat_the_chain_rule() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-n4", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-n4", &"1".repeat(64), true).await;
        assert!(repo.claim_application("vc-elev-n4").await.unwrap());
        repo.record_supersession(&sup(
            "vc-elev-n4",
            &"1".repeat(64),
            &"2".repeat(64),
            "approve\u{1f}approve",
            2,
        ))
        .await
        .unwrap();
        repo.record_supersession(&sup(
            "vc-elev-n4",
            &"2".repeat(64),
            &"3".repeat(64),
            "approve",
            3,
        ))
        .await
        .unwrap();
        let f = repo.outcome_in_force("vc-elev-n4").await.unwrap().unwrap();
        assert!(!f.chain_all_approval, "{f:?}");
        assert!(
            !repo.confirm_in_force("vc-elev-n4").await.unwrap(),
            "applied past a crafted middle link"
        );
    }

    /// A refused supersession as the relay intake keeps it: the signed
    /// event's content names the action.
    fn refused_sibling(
        case_id: &str,
        target: &str,
        id: &str,
        action: &str,
        received_at_ms: i64,
    ) -> ParkedSupersession {
        ParkedSupersession {
            superseding_event_id: id.into(),
            case_id: case_id.into(),
            superseded_event_id: target.into(),
            event_json: serde_json::json!({
                "id": id,
                "kind": 31403,
                "content": serde_json::json!({ "action": action, "reasoning": "r" }).to_string(),
            })
            .to_string(),
            signed_at_s: 5,
            received_at_ms,
            state: AWAITING_TARGET.into(),
            reason: None,
        }
    }

    /// Record `second` as a successor of `target` the way the relay intake
    /// does: the store refuses it as a second successor, and the intake keeps
    /// the refusal with its reason.
    async fn refuse_as_second(
        repo: &SqliteEnrichmentRepository,
        case_id: &str,
        target: &str,
        second: &str,
        action: &str,
    ) {
        let why = match repo
            .record_supersession(&sup(case_id, target, second, action, 7))
            .await
        {
            Err(EnrichmentStoreError::SecondSuccessor(why)) => why,
            other => panic!("{case_id}: {second} was not refused as a second successor: {other:?}"),
        };
        repo.refuse_supersession(
            &refused_sibling(case_id, target, second, action, now_ms()),
            &why,
        )
        .await
        .unwrap();
    }

    /// Two successors of one decision that disagree in class
    /// never apply, whichever of them was recorded: the approval-class one
    /// kept and the refusal refused as a second successor (the fail-open
    /// direction the reviewer replayed) stops the case from `approved`,
    /// `applying` and `failed`, and it ends `superseded`, saying the forum
    /// relayed conflicting supersessions; two approval-class siblings still
    /// apply.
    #[tokio::test]
    async fn r8_n2_siblings_that_disagree_in_class_never_apply_whichever_was_kept() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        for (i, state) in [CaseState::Approved, CaseState::Applying, CaseState::Failed]
            .into_iter()
            .enumerate()
        {
            let id = format!("vc-elev-n2-{i}");
            repo.create_or_update(&case(&id, CaseState::Approved))
                .await
                .unwrap();
            let a = format!("a{i:0>63}");
            seed_approval(&repo, &id, &a, true).await;
            if state != CaseState::Approved {
                assert!(repo.claim_application(&id).await.unwrap());
            }
            if state == CaseState::Failed {
                assert!(repo
                    .mark_application_failed(&id, "no GitHub token")
                    .await
                    .unwrap());
            }
            // P (approve) arrived first and is recorded; R (reject) second.
            let (p, r) = (format!("b{i:0>63}"), format!("c{i:0>63}"));
            repo.record_supersession(&sup(&id, &a, &p, "approve", 9))
                .await
                .unwrap();
            refuse_as_second(&repo, &id, &a, &r, "reject").await;
            let f = repo.outcome_in_force(&id).await.unwrap().unwrap();
            assert!(
                !f.permits_application(),
                "{state}: siblings that disagree permit application: {f:?}"
            );
            assert!(
                !repo.confirm_in_force(&id).await.unwrap(),
                "{state}: the pull request would be requested"
            );
            assert!(
                !repo.claim_application(&id).await.unwrap(),
                "{state}: claimed"
            );
            assert!(
                !repo.retry_application(&id, "admin").await.unwrap(),
                "{state}: retried"
            );
            assert_eq!(
                repo.get(&id).await.unwrap().unwrap().status,
                "superseded",
                "{state}"
            );
            let last = repo.transitions_for(&id).await.unwrap().pop().unwrap();
            assert!(
                last.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("conflicting supersessions")),
                "{state}: {last:?}"
            );
            let all = repo.list(None, 50, 0).await.unwrap();
            assert_eq!(
                next_generation(&id, &all),
                Ok(2),
                "{state}: not re-proposable"
            );
        }
        // Control: two approval-class successors (the second refused) apply.
        repo.create_or_update(&case("vc-elev-n2-ok", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-n2-ok", &"d".repeat(64), true).await;
        repo.record_supersession(&sup(
            "vc-elev-n2-ok",
            &"d".repeat(64),
            &"e".repeat(64),
            "approve",
            9,
        ))
        .await
        .unwrap();
        refuse_as_second(
            &repo,
            "vc-elev-n2-ok",
            &"d".repeat(64),
            &"f".repeat(64),
            "approve",
        )
        .await;
        assert!(repo.claim_application("vc-elev-n2-ok").await.unwrap());
        assert!(repo.confirm_in_force("vc-elev-n2-ok").await.unwrap());
    }

    /// Parked supersessions are settled in the order they were
    /// received, not by the date their signer chose. R (signed at 500)
    /// arrived before P (backdated to 101).
    #[tokio::test]
    async fn r8_n2_parked_supersessions_settle_in_received_order() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-n2p", CaseState::Approved))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-n2p", &"1".repeat(64), true).await;
        let mut r = refused_sibling(
            "vc-elev-n2p",
            &"1".repeat(64),
            &"2".repeat(64),
            "reject",
            1_000,
        );
        r.signed_at_s = 500;
        let mut p = refused_sibling(
            "vc-elev-n2p",
            &"1".repeat(64),
            &"3".repeat(64),
            "approve",
            2_000,
        );
        p.signed_at_s = 101;
        assert!(repo.park_supersession(&r).await.unwrap());
        assert!(repo.park_supersession(&p).await.unwrap());
        let order: Vec<String> = repo
            .settleable_supersessions()
            .await
            .unwrap()
            .into_iter()
            .map(|s| s.superseding_event_id)
            .collect();
        assert_eq!(
            order,
            vec!["2".repeat(64), "3".repeat(64)],
            "settled by signed date, not received order"
        );
    }

    /// A supersession of a LEGACY `approved` row that carries a
    /// pull-request URL in its body, arriving before the boot-time legacy
    /// move, does not close it as "nothing applied": it stays `approved`,
    /// pending review, and boot then tracks the pull request (`elevating`).
    #[tokio::test]
    async fn r8_n3_a_supersession_before_boot_keeps_a_legacy_pull_request_tracked() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let mut row = case("vc-elev-n3", CaseState::Approved);
        row.proposal_json["pr_url"] = serde_json::json!("https://github.com/o/r/pull/7");
        repo.create_or_update(&row).await.unwrap();
        // A pre-JSON signed approval, as an earlier version recorded it.
        seed_approval(&repo, "vc-elev-n3", &"1".repeat(64), false).await;
        let SupersessionOutcome::Recorded(s) = repo
            .record_supersession(&sup(
                "vc-elev-n3",
                &"1".repeat(64),
                &"2".repeat(64),
                "reject",
                5,
            ))
            .await
            .unwrap()
        else {
            panic!("not recorded")
        };
        assert_eq!(
            s.effect,
            SupersessionEffect::PendingReview,
            "the pull request was declared never opened"
        );
        assert_eq!(
            repo.get("vc-elev-n3").await.unwrap().unwrap().status,
            "approved"
        );
        repo.reconcile_legacy_cases("vc-elev-n3").await.unwrap();
        assert_eq!(
            repo.get("vc-elev-n3").await.unwrap().unwrap().status,
            "elevating"
        );
        assert_eq!(
            repo.pull_request_of("vc-elev-n3").await.unwrap().as_deref(),
            Some("https://github.com/o/r/pull/7")
        );
    }

    /// A legacy `elevating` row with no pull
    /// request, superseded by a refusal before boot, does not end `failed`
    /// with a refusal in force: the legacy move takes it on to `superseded`
    /// (the table's `failed → superseded`), so I1 holds in letter too.
    #[tokio::test]
    async fn r8_n3_a_legacy_elevating_row_superseded_before_boot_ends_superseded() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-n3e", CaseState::Elevating))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-n3e", &"1".repeat(64), true).await;
        repo.record_supersession(&sup(
            "vc-elev-n3e",
            &"1".repeat(64),
            &"2".repeat(64),
            "reject",
            5,
        ))
        .await
        .unwrap();
        repo.reconcile_legacy_cases("vc-elev-n3e").await.unwrap();
        assert_eq!(
            repo.get("vc-elev-n3e").await.unwrap().unwrap().status,
            "superseded"
        );
        let moves: Vec<(Option<String>, String, String)> = repo
            .transitions_for("vc-elev-n3e")
            .await
            .unwrap()
            .into_iter()
            .map(|t| (t.from_status, t.to_status, t.cause))
            .collect();
        assert_eq!(
            moves,
            vec![
                (
                    Some("elevating".into()),
                    "failed".into(),
                    "legacy_reconciliation".into()
                ),
                (
                    Some("failed".into()),
                    "superseded".into(),
                    "supersession".into()
                ),
            ]
        );
        // With an approval still in force, the legacy row stays `failed`.
        repo.create_or_update(&case("vc-elev-n3f", CaseState::Elevating))
            .await
            .unwrap();
        seed_approval(&repo, "vc-elev-n3f", &"3".repeat(64), true).await;
        repo.reconcile_legacy_cases("vc-elev-n3f").await.unwrap();
        assert_eq!(
            repo.get("vc-elev-n3f").await.unwrap().unwrap().status,
            "failed"
        );
    }

    /// One unreadable body under a prefix no longer fails
    /// the whole read, so boot reconciliation succeeds (the gate opens and
    /// upkeep runs); the row is skipped and reported.
    #[tokio::test]
    async fn r8_one_malformed_body_does_not_fail_the_whole_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-m-good", CaseState::Pending))
            .await
            .unwrap();
        repo.insert_raw_case("vc-elev-m-bad", "pending", "{not json")
            .await
            .unwrap();
        let rows = repo
            .cases_with_prefix("vc-elev-m-")
            .await
            .expect("one bad row failed the read");
        assert_eq!(
            rows.iter().map(|p| p.case_id.as_str()).collect::<Vec<_>>(),
            vec!["vc-elev-m-good"]
        );
        crate::actors::case_application::reconcile_at_boot(&repo, "vc-elev-m-")
            .await
            .expect("boot failed");
    }

    /// An unconfirmed case counts against the open-case
    /// budget again (bounded in time by the re-check bound), so the budget
    /// is an upper bound on the cases the forum can see.
    #[tokio::test]
    async fn r8_n1_an_unconfirmed_case_counts_against_the_open_case_budget() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let mut row = case("vc-elev-n1", CaseState::Pending);
        row.proposal_json = serde_json::json!({ "content": "d" });
        repo.open_case(&row).await.unwrap();
        assert!(repo
            .stamp_unconfirmed_request("vc-elev-n1", &"1".repeat(64), "relay timed out")
            .await
            .unwrap());
        let p = repo.get("vc-elev-n1").await.unwrap().unwrap();
        assert_eq!(unconfirmed_checks(&p), Some(0));
        assert!(
            counts_against_budget(&p),
            "an unconfirmed case is outside the budget"
        );
    }

    /// A re-check keeps the instant the request first went
    /// unconfirmed (`since_ms`), so the bound can be measured in time.
    #[tokio::test]
    async fn r8_n1_a_recheck_keeps_when_the_request_went_unconfirmed() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let mut row = case("vc-elev-n1s", CaseState::Pending);
        row.proposal_json = serde_json::json!({ "content": "d" });
        repo.open_case(&row).await.unwrap();
        repo.stamp_unconfirmed_request("vc-elev-n1s", &"1".repeat(64), "relay timed out")
            .await
            .unwrap();
        let since = |p: EnrichmentProposal| {
            p.proposal_json[REQUEST_UNCONFIRMED]["since_ms"]
                .as_i64()
                .unwrap()
        };
        let first = since(repo.get("vc-elev-n1s").await.unwrap().unwrap());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert_eq!(
            repo.note_unconfirmed_check("vc-elev-n1s", "connection refused")
                .await
                .unwrap(),
            Some(1)
        );
        let p = repo.get("vc-elev-n1s").await.unwrap().unwrap();
        assert_eq!(since(p.clone()), first, "the re-check moved since_ms");
        assert_eq!(
            p.proposal_json[REQUEST_UNCONFIRMED]["reason"],
            "connection refused"
        );
    }
}
