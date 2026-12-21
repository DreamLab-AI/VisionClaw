//! The one durable state machine of a governance case.
//!
//! Every write to the case, decision, supersession and transition tables of
//! `enrichment.sqlite3` is in this module, and every change of a case's
//! `status` is one conditional `UPDATE … WHERE status = <from>` inside one
//! `BEGIN IMMEDIATE` transaction, logged in `enrichment_case_transitions` in
//! the same transaction. A source-scanning test
//! (`no_sql_outside_the_lifecycle_module_writes_the_case_tables`) fails if any
//! other file writes those tables.
//!
//! Until the third independent review (2026-12-21) the lifecycle of an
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
//! | `pending` | `expired` | expiry | [`SqliteEnrichmentRepository::expire_if_pending`] |
//! | `pending` | `publish_failed` | publish refused | [`SqliteEnrichmentRepository::mark_publish_failed`] |
//! | `approved` | `superseded` | supersession | [`SqliteEnrichmentRepository::record_supersession`] |
//! | `approved` | `applying` | claim | [`SqliteEnrichmentRepository::claim_application`] |
//! | `applying` | `elevating` | pull request opened | [`SqliteEnrichmentRepository::mark_elevating`] (the URL is kept) |
//! | `applying` | `failed` | application failed | [`SqliteEnrichmentRepository::mark_application_failed`] (the reason is kept) |
//! | `elevating` | `elevated`, `abandoned` | pull request resolved | [`SqliteEnrichmentRepository::resolve_pull_request`] |
//! | `failed` | `approved` | retry | [`SqliteEnrichmentRepository::retry_application`] |
//!
//! `rejected`, `reviewed`, `expired`, `publish_failed`, `superseded`,
//! `elevated` and `abandoned` are terminal. `failed` is not: a deliberate
//! retry moves it back to `approved`. A re-proposal never reopens a case; it
//! opens the next generation (`<base>--<n>`).
//!
//! What may move an elevation case (`vc-elev-…`, `vc-decelev-…`) out of
//! `pending` towards application is only a decision row that is signed and
//! attributed, built from the sealed [`VerifiedDecision`]; a claim needs that
//! row too, and the application re-admits the stored signed event.

use std::sync::OnceLock;

use rusqlite::TransactionBehavior;
use serde::Serialize;

use super::{
    map_db_err, map_json_err, status_for_outcome, EnrichmentProposal, EnrichmentStoreError,
    Result, SqliteEnrichmentRepository, StoredDecision, StoredSupersession, SupersessionEffect,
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
    /// Unanswered past the open-case TTL.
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
    /// generation after a case in this state. `pending` with no recorded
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
    /// The open-case TTL ran out.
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
        }
    }
}

/// THE transition table: every allowed `(from, to)` pair and its cause.
/// Nothing else moves a case.
pub const TRANSITIONS: [(CaseState, CaseState, Cause); 12] = [
    (CaseState::Pending, CaseState::Approved, Cause::Decision),
    (CaseState::Pending, CaseState::Rejected, Cause::Decision),
    (CaseState::Pending, CaseState::Reviewed, Cause::Decision),
    (CaseState::Pending, CaseState::Expired, Cause::Expiry),
    (CaseState::Pending, CaseState::PublishFailed, Cause::PublishRefused),
    (CaseState::Approved, CaseState::Superseded, Cause::Supersession),
    (CaseState::Approved, CaseState::Applying, Cause::Claim),
    (CaseState::Applying, CaseState::Elevating, Cause::PullRequestOpened),
    (CaseState::Applying, CaseState::Failed, Cause::ApplicationFailed),
    (CaseState::Elevating, CaseState::Elevated, Cause::PullRequestResolved),
    (CaseState::Elevating, CaseState::Abandoned, Cause::PullRequestResolved),
    (CaseState::Failed, CaseState::Approved, Cause::Retry),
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
pub fn is_elevation_case_id(case_id: &str) -> bool {
    ELEVATION_CASE_PREFIXES
        .iter()
        .any(|p| case_id.starts_with(p))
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

/// SQL predicate: the decision row's outcome is approval-class
/// ([`status_for_outcome`] gives `approved`).
const APPROVE_CLASS: &str =
    "lower(trim(outcome)) IN ('approve', 'approved', 'accept', 'accepted', 'promote')";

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

fn current_status(tx: &rusqlite::Transaction<'_>, case_id: &str) -> rusqlite::Result<Option<String>> {
    use rusqlite::OptionalExtension;
    tx.query_row(
        "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
        [case_id],
        |r| r.get(0),
    )
    .optional()
}

/// Whether the case records a signed, attributed approval-class decision.
fn has_signed_approval(tx: &rusqlite::Transaction<'_>, case_id: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM enrichment_decisions
                           WHERE case_id = ?1 AND decision_event_id IS NOT NULL
                             AND attributed = 1 AND {APPROVE_CLASS})"
        ),
        [case_id],
        |r| r.get(0),
    )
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
        let to = CaseState::parse(status_for_outcome(&d.outcome)).unwrap_or(CaseState::Reviewed);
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
            d.decision_event_id.as_deref().or(Some(d.activity_urn.as_str())),
        )?;
        approved = to == CaseState::Approved;
    }
    Ok(Ok((id, true, approved)))
}

impl SqliteEnrichmentRepository {
    /// Run `f` inside one `BEGIN IMMEDIATE` transaction: the write lock is
    /// taken before the first read, so a read-then-write never meets
    /// `SQLITE_BUSY_SNAPSHOT` from another connection's commit (independent
    /// review 3, S1); a concurrent writer waits for the busy timeout instead.
    async fn immediate<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<std::result::Result<T, EnrichmentStoreError>>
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
            log_transition(tx, &case_id, None, CaseState::Pending.as_str(), "opened", None, None)?;
            Ok(Ok(()))
        })
        .await
    }

    /// The decide core's stub for a case it has not seen (only the ingest
    /// write-back route may decide such a case): inserted as `pending` only if
    /// no row exists, in the same statement. True when inserted. Until the
    /// third independent review this was an upsert after a separate read,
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
                log_transition(tx, &case_id, None, "pending", "opened", Some("decide stub"), None)?;
            }
            Ok(Ok(inserted))
        })
        .await
    }

    /// Record the id of the signed kind-31402 that opened a pending case,
    /// once. True when stamped; false when the case is not pending or already
    /// records a request (the binding never moves).
    pub async fn stamp_request(&self, case_id: &str, request_event_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let request_event_id = request_event_id.to_ascii_lowercase();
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
            if status != "pending"
                || body
                    .get("request_event_id")
                    .is_some_and(|v| !v.is_null())
            {
                return Ok(Ok(false));
            }
            body["request_event_id"] = serde_json::json!(request_event_id);
            tx.execute(
                "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'pending'",
                rusqlite::params![&case_id, body.to_string()],
            )?;
            Ok(Ok(true))
        })
        .await
    }

    // -- plain transitions --------------------------------------------------

    /// Move `case_id` from `from` to `to` iff the pair is a plain transition
    /// of [`TRANSITIONS`] and the case is in `from`. True when it moved.
    ///
    /// Decisions, supersessions and claims are not plain: they move a case
    /// only through [`Self::record_signed_decision`] (or an unsigned
    /// administrative write on a non-elevation case),
    /// [`Self::record_supersession`] and [`Self::claim_application`], and are
    /// refused here with [`EnrichmentStoreError::IllegalTransition`], as is
    /// any pair not in the table. A pull request opened needs its URL
    /// (`detail`), a failure or refusal its reason, and a retry a signed,
    /// attributed approval on the case.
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
            Cause::PullRequestOpened if detail.is_none() => {
                return Err(illegal("the pull-request URL is required"))
            }
            Cause::ApplicationFailed | Cause::PublishRefused if reason.is_none() => {
                return Err(illegal("the reason is required"))
            }
            _ => {}
        }
        let case_id = case_id.to_string();
        let reason = reason.map(str::to_string);
        let detail = detail.map(str::to_string);
        let moved = self
            .immediate(move |tx| {
                if cause == Cause::Retry && !has_signed_approval(tx, &case_id)? {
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

    /// `pending → expired`, and nothing else. False when the case had moved.
    pub async fn expire_if_pending(&self, case_id: &str) -> Result<bool> {
        self.transition(case_id, CaseState::Pending, CaseState::Expired, None, None)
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

    /// `applying → elevating`, keeping the pull-request URL durably.
    pub async fn mark_elevating(&self, case_id: &str, pr_url: &str) -> Result<bool> {
        self.transition(
            case_id,
            CaseState::Applying,
            CaseState::Elevating,
            None,
            Some(pr_url),
        )
        .await
    }

    /// `applying → failed`, keeping the reason.
    pub async fn mark_application_failed(&self, case_id: &str, reason: &str) -> Result<bool> {
        self.transition(case_id, CaseState::Applying, CaseState::Failed, Some(reason), None)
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

    /// A deliberate retry: `failed → approved`, only when the case records a
    /// signed, attributed approval. The owning actor then applies it again,
    /// re-admitting that decision.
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

    /// Claim an approved case for application (`approved → applying`), iff it
    /// records a signed, attributed approval and no parked supersession that
    /// names one of its recorded decisions is waiting to be settled (so order
    /// of arrival never lets an application slip past a supersession). False
    /// otherwise.
    pub async fn claim_application(&self, case_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        self.immediate(move |tx| {
            if !has_signed_approval(tx, &case_id)? {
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
            if blocked || !conditional_update(tx, &case_id, CaseState::Approved, CaseState::Applying)? {
                return Ok(Ok(false));
            }
            log_transition(tx, &case_id, Some("approved"), "applying", Cause::Claim.as_str(), None, None)?;
            Ok(Ok(true))
        })
        .await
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
            writeback_triggered: status_for_outcome(&v.action) == "approved",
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
    /// elevation case (independent review 3, finding 1: an unsigned write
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
    /// (independent review 3, S2: a roster key that is not a forum admin has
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
    /// a supersession recorded on it (a chain, independent review 3, finding
    /// 8). The case's outcome in force is the latest by signed time among
    /// its signed decision and its recorded supersessions; the effect compares
    /// the outcome in force before and after:
    ///
    /// * the same class: [`SupersessionEffect::Recorded`];
    /// * an approval no longer in force, on a case still `approved` with
    ///   nothing written back: `approved → superseded`
    ///   ([`SupersessionEffect::ApplicationStopped`]);
    /// * any other change: [`SupersessionEffect::PendingReview`]; an applied
    ///   change is never reversed here (owner decision), and an approval
    ///   coming into force is not applied by a supersession.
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
                // The outcomes in force: the signed decision and every
                // recorded supersession, ordered by signed time then id.
                let mut chain: Vec<(i64, String, String)> = Vec::new();
                {
                    let mut st = tx.prepare(
                        "SELECT decision_created_at_s, decision_event_id, outcome
                         FROM enrichment_decisions
                         WHERE case_id = ?1 AND decision_event_id IS NOT NULL",
                    )?;
                    let rows = st.query_map([&s.case_id], |r| {
                        Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get(1)?, r.get(2)?))
                    })?;
                    for r in rows {
                        chain.push(r?);
                    }
                    let mut st = tx.prepare(
                        "SELECT signed_at_s, superseding_event_id, action
                         FROM enrichment_supersessions WHERE case_id = ?1",
                    )?;
                    let rows = st.query_map([&s.case_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                    for r in rows {
                        chain.push(r?);
                    }
                }
                let in_force = |c: &[(i64, String, String)]| {
                    c.iter()
                        .max_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)))
                        .map(|x| status_for_outcome(&x.2) == "approved")
                };
                let was_approval = in_force(&chain).unwrap_or(false);
                chain.push((s.signed_at_s, s.superseding_event_id.clone(), s.action.clone()));
                let is_approval = in_force(&chain).unwrap_or(false);
                let written: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM enrichment_decisions
                                   WHERE case_id = ?1 AND writeback_committed = 1)",
                    [&s.case_id],
                    |r| r.get(0),
                )?;
                let status = current_status(tx, &s.case_id)?.unwrap_or_else(|| "missing".into());
                let effect = if was_approval == is_approval {
                    SupersessionEffect::Recorded
                } else if was_approval
                    && !written
                    && conditional_update(tx, &s.case_id, CaseState::Approved, CaseState::Superseded)?
                {
                    log_transition(
                        tx,
                        &s.case_id,
                        Some("approved"),
                        "superseded",
                        Cause::Supersession.as_str(),
                        None,
                        Some(&s.superseding_event_id),
                    )?;
                    SupersessionEffect::ApplicationStopped
                } else {
                    SupersessionEffect::PendingReview
                };
                s.superseded_outcome = target_outcome;
                s.superseded_signer = target_signer;
                s.effect = effect;
                s.case_status = if effect == SupersessionEffect::ApplicationStopped {
                    "superseded".into()
                } else {
                    status
                };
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
    pub async fn park_supersession(&self, p: &ParkedSupersession) -> Result<bool> {
        let p = p.clone();
        self.immediate(move |tx| {
            Ok(Ok(tx.execute(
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
            )? == 1))
        })
        .await
    }

    /// Keep a supersession that was verified and refused, with the reason,
    /// so it is surfaced rather than only logged. Replaces a parked copy.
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

    /// The signed event of the case's signed, attributed approval-class
    /// decision, as stored when it was recorded: `(event id, event JSON)`.
    /// `None` when the case records none, or recorded it before signed
    /// events were kept.
    pub async fn signed_approval_event(&self, case_id: &str) -> Result<Option<(String, Option<String>)>> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                use rusqlite::OptionalExtension;
                c.query_row(
                    &format!(
                        "SELECT decision_event_id, decision_event_json FROM enrichment_decisions
                         WHERE case_id = ?1 AND decision_event_id IS NOT NULL
                           AND attributed = 1 AND {APPROVE_CLASS}
                         ORDER BY decision_created_at_s DESC, id DESC LIMIT 1"
                    ),
                    [&case_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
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
    /// decision or a supersession on the same case), oldest signed first: the
    /// ones to settle before any claim.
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
                     ORDER BY i.signed_at_s, i.superseding_event_id",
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

    /// Tests only: insert a decision row as given (attributed or not, any
    /// event id) and move a pending case to its outcome. Production records
    /// decisions with [`Self::record_signed_decision`] and
    /// [`Self::record_unsigned_decision`].
    pub async fn record_decision(&self, d: &StoredDecision) -> Result<i64> {
        let d = d.clone();
        let (id, _, approved) = self
            .immediate(move |tx| insert_decision_tx(tx, &DecisionRow { d: &d, event_json: None }, true))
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
            .immediate(move |tx| insert_decision_tx(tx, &DecisionRow { d: &d, event_json: None }, true))
            .await?;
        Ok((id, inserted))
    }

    /// Tests only: insert a decision row as given without moving the case.
    pub async fn record_unapplied_decision(&self, d: &StoredDecision) -> Result<(i64, bool)> {
        let d = d.clone();
        let (id, inserted, _) = self
            .immediate(move |tx| insert_decision_tx(tx, &DecisionRow { d: &d, event_json: None }, false))
            .await?;
        Ok((id, inserted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use crate::services::signed_decision::test_support::verified;
    use crate::services::signed_decision::ApproverLabel;
    use nostr_sdk::prelude::Keys;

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
    /// moving the case (the state the claim and the retry require).
    async fn seed_signed_approval(repo: &SqliteEnrichmentRepository, case_id: &str, event_id: &str) {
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
    /// at the second. Exactly the pairs in [`TRANSITIONS`] move; every other
    /// attempt leaves the case where it was.
    #[tokio::test]
    async fn every_pair_of_states_moves_exactly_as_the_table_allows() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let mut n = 0;
        for from in CaseState::ALL {
            for to in CaseState::ALL {
                n += 1;
                let id = format!("vc-elev-pair-{n}");
                repo.create_or_update(&case(&id, from)).await.unwrap();
                seed_signed_approval(&repo, &id, &format!("{n:0>64}")).await;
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
                        repo.record_signed_decision(&v, DecisionProvenance {
                            activity_urn: format!("urn:visionclaw:execution:pair-{n}"),
                            ..Default::default()
                        })
                        .await
                        .is_ok(),
                    );
                }
                if to == CaseState::Superseded {
                    let target = format!("{n:0>64}");
                    let _ = repo
                        .record_supersession(&sup(&id, &target, &format!("s{n:0>63}"), "reject", 2))
                        .await;
                    tried.push(false);
                }
                if to == CaseState::Applying {
                    tried.push(repo.claim_application(&id).await.unwrap());
                }
                let now = repo.get(&id).await.unwrap().unwrap().status;
                let allowed = transition_cause(from, to).is_some();
                if allowed {
                    assert_eq!(now, to.as_str(), "{from} -> {to} is allowed but did not happen");
                } else {
                    assert_eq!(now, from.as_str(), "{from} -> {to} is not allowed but happened");
                    assert!(!tried.iter().any(|t| *t) || from == to, "{from} -> {to}: {tried:?}");
                }
            }
        }
        assert_eq!(n, 144);
        // Every allowed transition is logged with its cause.
        let logged = repo.transitions_for("vc-elev-pair-2").await.unwrap();
        assert_eq!(logged.last().unwrap().to_status, "approved");
        assert_eq!(logged.last().unwrap().cause, "decision");
    }

    /// The plain API refuses the transitions that only a recorded decision,
    /// supersession or claim may make, and the ones that lack their reason or
    /// URL.
    #[tokio::test]
    async fn the_plain_api_refuses_decisions_claims_and_missing_reasons() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-p", CaseState::Pending)).await.unwrap();
        for (f, t) in [
            (CaseState::Pending, CaseState::Approved),
            (CaseState::Approved, CaseState::Applying),
            (CaseState::Approved, CaseState::Superseded),
            (CaseState::Pending, CaseState::PublishFailed),
            (CaseState::Applying, CaseState::Failed),
            (CaseState::Applying, CaseState::Elevating),
            (CaseState::Elevated, CaseState::Pending),
        ] {
            assert!(matches!(
                repo.transition("vc-elev-p", f, t, None, None).await,
                Err(EnrichmentStoreError::IllegalTransition { .. })
            ), "{f} -> {t}");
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
        for id in ["vc-elev-x", "vc-elev-x--2", "vc-decelev-y", "vc-decelev-y--3"] {
            repo.open_case(&case(id, CaseState::Pending)).await.unwrap();
            assert!(matches!(
                repo.record_unsigned_decision(&admin(id), UnsignedDecision::Administrative).await,
                Err(EnrichmentStoreError::ElevationNeedsSignedDecision(_))
            ), "{id}");
            assert_eq!(repo.get(id).await.unwrap().unwrap().status, "pending");
            assert!(repo.decisions_for(id).await.unwrap().is_empty());
        }
        repo.open_case(&case("kanban-z", CaseState::Pending)).await.unwrap();
        let (_, inserted) = repo
            .record_unsigned_decision(&admin("kanban-z"), UnsignedDecision::Administrative)
            .await
            .unwrap();
        assert!(inserted);
        let row = &repo.decisions_for("kanban-z").await.unwrap()[0];
        assert!(!row.attributed && row.decision_event_id.is_none());
        assert_eq!(repo.get("kanban-z").await.unwrap().unwrap().status, "approved");
        // An elevation case approved by an unsigned row (older data): no claim.
        repo.create_or_update(&case("vc-decelev-old", CaseState::Approved)).await.unwrap();
        repo.record_unapplied_decision(&StoredDecision { attributed: false, decision_event_id: None, ..admin("vc-decelev-old") })
            .await
            .unwrap();
        assert!(!repo.claim_application("vc-decelev-old").await.unwrap());
        assert!(repo.signed_approval_event("vc-decelev-old").await.unwrap().is_none());
    }

    /// Finding 2, at the store: a parked supersession naming a decision that
    /// is now recorded blocks the claim until it is settled.
    #[tokio::test]
    async fn a_waiting_supersession_blocks_the_claim() {
        let dir = tempfile::tempdir().unwrap();
        let repo = repo_at(dir.path()).await;
        repo.create_or_update(&case("vc-elev-w", CaseState::Approved)).await.unwrap();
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
        assert!(!repo.park_supersession(&parked).await.unwrap(), "parked once");
        assert_eq!(repo.settleable_supersessions().await.unwrap().len(), 1);
        assert!(!repo.claim_application("vc-elev-w").await.unwrap(), "claimed past a waiting supersession");
        let SupersessionOutcome::Recorded(s) = repo
            .record_supersession(&sup("vc-elev-w", &"1".repeat(64), &"2".repeat(64), "reject", 5))
            .await
            .unwrap()
        else {
            panic!("not recorded")
        };
        assert_eq!(s.effect, SupersessionEffect::ApplicationStopped);
        assert!(repo.supersession_inbox(None).await.unwrap().is_empty(), "the parked copy stays");
        assert!(!repo.claim_application("vc-elev-w").await.unwrap());
        // A parked supersession whose target is not recorded blocks nothing.
        repo.create_or_update(&case("vc-elev-v", CaseState::Approved)).await.unwrap();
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
        repo.create_or_update(&case("vc-elev-c", CaseState::Approved)).await.unwrap();
        seed_signed_approval(&repo, "vc-elev-c", &"1".repeat(64)).await;
        let outcome = |o: SupersessionOutcome| match o {
            SupersessionOutcome::Recorded(s) => s.effect,
            SupersessionOutcome::Replay => panic!("replay"),
        };
        // Same class (the signer re-approves with better reasoning).
        let e = outcome(repo.record_supersession(&sup("vc-elev-c", &"1".repeat(64), &"2".repeat(64), "approve", 2)).await.unwrap());
        assert_eq!(e, SupersessionEffect::Recorded);
        // A higher role rejects the re-approval: a supersession of a supersession.
        let e = outcome(repo.record_supersession(&sup("vc-elev-c", &"2".repeat(64), &"3".repeat(64), "reject", 3)).await.unwrap());
        assert_eq!(e, SupersessionEffect::ApplicationStopped);
        assert_eq!(repo.get("vc-elev-c").await.unwrap().unwrap().status, "superseded");
        // An earlier-signed supersession arriving late is recorded but not in force.
        let e = outcome(repo.record_supersession(&sup("vc-elev-c", &"1".repeat(64), &"5".repeat(64), "reject", 2)).await.unwrap());
        assert_eq!(e, SupersessionEffect::Recorded);
        // The reject is itself superseded by an approval: pending review only.
        let e = outcome(repo.record_supersession(&sup("vc-elev-c", &"3".repeat(64), &"4".repeat(64), "approve", 4)).await.unwrap());
        assert_eq!(e, SupersessionEffect::PendingReview);
        assert_eq!(repo.get("vc-elev-c").await.unwrap().unwrap().status, "superseded");
        assert_eq!(repo.supersessions(Some("vc-elev-c")).await.unwrap().len(), 4);
    }

    /// Finding 7: a failed application is a named state with its reason,
    /// retryable once; the pull-request URL of `elevating` survives a
    /// restart; and a retry needs the signed approval.
    #[tokio::test]
    async fn a_failed_application_is_named_retryable_and_the_url_is_durable() {
        let dir = tempfile::tempdir().unwrap();
        {
            let repo = repo_at(dir.path()).await;
            repo.create_or_update(&case("vc-elev-f", CaseState::Approved)).await.unwrap();
            seed_signed_approval(&repo, "vc-elev-f", &"1".repeat(64)).await;
            assert!(repo.claim_application("vc-elev-f").await.unwrap());
            assert!(repo.mark_application_failed("vc-elev-f", "no GitHub token").await.unwrap());
            let t = repo.latest_transition_into("vc-elev-f", CaseState::Failed).await.unwrap().unwrap();
            assert_eq!(t.reason.as_deref(), Some("no GitHub token"));
            assert!(repo.retry_application("vc-elev-f", "operator").await.unwrap());
            assert!(!repo.retry_application("vc-elev-f", "operator").await.unwrap(), "retried twice");
            assert!(repo.claim_application("vc-elev-f").await.unwrap());
            assert!(repo.mark_elevating("vc-elev-f", "https://github.com/o/r/pull/9").await.unwrap());
            // A failed case with no signed approval cannot be retried.
            repo.create_or_update(&case("vc-elev-g", CaseState::Failed)).await.unwrap();
            assert!(!repo.retry_application("vc-elev-g", "operator").await.unwrap());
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
        assert_eq!(causes, ["claim", "application_failed", "retry", "claim", "pull_request_opened"]);
        assert!(repo.resolve_pull_request("vc-elev-f", true).await.unwrap());
        assert_eq!(repo.get("vc-elev-f").await.unwrap().unwrap().status, "elevated");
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
            a.open_case(&case(&format!("vc-elev-s{i}"), CaseState::Pending)).await.unwrap();
        }
        let (agent, human) = (Keys::generate(), Keys::generate());
        let mut tasks = Vec::new();
        for i in 0..40 {
            let repo = if i % 2 == 0 { a.clone() } else { b.clone() };
            let v = verified(&agent, &human, ApproverLabel::Human, &format!("vc-elev-s{i}"), "approve");
            tasks.push(tokio::spawn(async move {
                repo.record_signed_decision(&v, DecisionProvenance {
                    activity_urn: format!("urn:visionclaw:execution:s{i}"),
                    ..Default::default()
                })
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
                repo.record_supersession(&sup(&format!("vc-elev-s{i}"), &id, &format!("{i:0>64}"), "reject", i64::MAX / 2))
                    .await
            }));
        }
        for t in tasks {
            t.await.unwrap().expect("a supersession failed across connections");
        }
        assert_eq!(a.supersessions(None).await.unwrap().len(), 40);
        assert_eq!(b.count(Some("superseded")).await.unwrap(), 40);
    }

    /// The single writer: no SQL outside this module inserts into, updates or
    /// deletes from the case, decision, supersession or transition tables.
    #[test]
    fn no_sql_outside_the_lifecycle_module_writes_the_case_tables() {
        let pattern = regex::Regex::new(
            r"(?i)\b(insert\s+(or\s+\w+\s+)?into|update|delete\s+from|replace\s+into)\s+(enrichment_proposals|enrichment_decisions|enrichment_supersessions|enrichment_supersession_inbox|enrichment_case_transitions)\b",
        )
        .unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let me = root.join("src/adapters/sqlite_enrichment_repository/lifecycle.rs");
        let mut offenders = Vec::new();
        let mut stack = vec![root.join("src"), root.join("tests")];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && p != me {
                    let text = std::fs::read_to_string(&p).unwrap_or_default();
                    for (i, line) in text.lines().enumerate() {
                        if pattern.is_match(line) {
                            offenders.push(format!("{}:{}: {}", p.display(), i + 1, line.trim()));
                        }
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "writes outside the state machine:\n{}", offenders.join("\n"));
    }

    // -- data already on disk (independent review 3) ------------------------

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
        let unbound: Vec<_> = all.iter().filter(|p| is_unbound_pending(p)).map(|p| p.case_id.as_str()).collect();
        assert_eq!(unbound.len(), 2, "{unbound:?}");
        // …and a deliberate re-proposal opens the next generation for both
        // prefixes (a `vc-decelev` id from `main` was blocked for ever).
        assert_eq!(next_generation("vc-elev-old-label", &all), Ok(2));
        assert_eq!(next_generation("vc-decelev-old-decision", &all), Ok(2));
        // The tracked pull request is still read from the old body.
        assert_eq!(
            repo.pull_request_of("vc-decelev-tracked").await.unwrap().as_deref(),
            Some("https://github.com/o/r/pull/3")
        );
        // The case `main` approved with no signed decision is never applied.
        assert!(!repo.claim_application("vc-decelev-admin").await.unwrap());
        assert_eq!(repo.get("vc-decelev-admin").await.unwrap().unwrap().status, "approved");
        // The new tables and columns are in place, and a new case runs.
        repo.open_case(&case("vc-elev-new", CaseState::Pending)).await.unwrap();
        assert_eq!(repo.transitions_for("vc-elev-new").await.unwrap().len(), 1);
        assert!(repo.supersession_inbox(None).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_database_from_main_opens_and_its_cases_can_be_reproposed() {
        the_data_on_disk_is_kept_and_has_a_way_out(include_str!("testdata/schema_main.sql")).await;
    }

    #[tokio::test]
    async fn a_database_from_628fd90ac_opens_and_its_cases_can_be_reproposed() {
        the_data_on_disk_is_kept_and_has_a_way_out(include_str!("testdata/schema_628fd90ac.sql")).await;
    }
}
