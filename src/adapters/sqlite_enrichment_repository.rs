// src/adapters/sqlite_enrichment_repository.rs
//! SQLite EnrichmentProposal Repository Adapter (WS-9).
//!
//! Durable lifecycle store for broker enrichment proposals + their governance
//! decisions, backing both the WS-9 decide path and the WS-12 broker inbox.
//!
//! ## Persistence choice
//!
//! `tokio-rusqlite`, mirroring [`crate::adapters::sqlite_settings_repository`]
//! verbatim. SQLite is the project's established embedded durable store
//! (ADR-11 §D1 single-binary), already in the deps (`Cargo.toml` rusqlite
//! bundled + tokio-rusqlite). Oxigraph was the alternative but is wrong for a
//! *mutable lifecycle* store (decide transitions, status filters, offset/limit
//! pagination); Oxigraph holds RDF/KG facts, and the KG *consequence* of an
//! approval is a separate fenced write to `:summary`/`:observed` performed via
//! [`crate::adapters::oxigraph_ontology_repository`]. Postgres rejected: the
//! project's own SQLite is canonical.
//!
//! Lives in its OWN file (`data/enrichment.sqlite3`), not `settings.sqlite3`,
//! so the single-writer constraint is isolated and migrations are independent.
//! Because it is a separate file, [`CREATE_SCHEMA`] self-bootstraps its own
//! `schema_migrations` table (settings.sqlite3's does not exist here).
//!
//! ## Single-writer note
//!
//! Like the settings adapter, SQLite is single-writer. `tokio-rusqlite`
//! serialises every `call` onto its own worker thread, so concurrent
//! `decide()` calls are safe. [`record_decision`](SqliteEnrichmentRepository::record_decision)
//! is one transaction (INSERT decision + UPDATE proposal) so the lifecycle
//! stays atomic — never split across two `call` closures.

use std::path::Path;
use std::sync::Arc;

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tokio_rusqlite::Connection;

/// Embedded canonical schema. Self-bootstrapping (single-binary deployments,
/// ADR-11 §D1). The on-disk file at `migrations/sqlite/0003_enrichment_proposals.sql`
/// is the human-authoring source; changes there must be mirrored here.
///
/// Unlike the settings DB, this file has no pre-existing `schema_migrations`
/// table — so it is created first.
pub const CREATE_SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store   = MEMORY;

CREATE TABLE IF NOT EXISTS schema_migrations (
    id          TEXT PRIMARY KEY,
    applied_at  INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE IF NOT EXISTS enrichment_proposals (
    case_id        TEXT    PRIMARY KEY,
    category       TEXT,
    source_iri     TEXT,
    proposal_json  TEXT    NOT NULL,
    status         TEXT    NOT NULL DEFAULT 'pending',
    created_at     INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at     INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS enrichment_status_idx
    ON enrichment_proposals(status, updated_at);

CREATE TABLE IF NOT EXISTS enrichment_decisions (
    id                   INTEGER PRIMARY KEY AUTOINCREMENT,
    case_id              TEXT    NOT NULL,
    outcome              TEXT    NOT NULL,
    attributed           INTEGER NOT NULL,
    broker_pubkey        TEXT,
    reasoning            TEXT,
    writeback_triggered  INTEGER NOT NULL,
    writeback_committed  INTEGER NOT NULL DEFAULT 0,
    -- REC-10 (PRD-023 WP-12, Insight Ingestion Loop v1): the wall-clock at which
    -- the merged-enrichment stage (the fenced Oxigraph :summary write) actually
    -- landed. NULL until the write-back commits, so Mesh Velocity
    -- (insight-to-integration time) is computable per closed loop. Additive; an
    -- on-disk store predating REC-10 gains it via `apply_additive_migrations`.
    writeback_committed_at_ms INTEGER,
    -- ADR-2006: the id of the signed kind-31403 event this decision came from.
    -- NULL for a locally minted decision (a gate-reject answers no signed
    -- event). Additive; an on-disk store predating ADR-2006 gains it via
    -- `apply_additive_migrations`.
    decision_event_id    TEXT,
    -- ADR-2006: the signed event's own `created_at` (epoch seconds), kept
    -- beside the local receipt time so subscription lag stays measurable.
    decision_created_at_s INTEGER,
    -- 0008 (owner rulings 2026-12-20): the roster label of the deciding key,
    -- 'human' or 'custodial' (an agent-held backup); NULL when unattributed or
    -- off the roster. `no_human_signer` = 1 when a custodial key approved a
    -- proposal signed by a custodial key or this service's agent key.
    -- `request_signer` is the key that signed the proposal (kind 31402).
    -- Additive; an older store gains them via `apply_additive_migrations`.
    approver_label       TEXT,
    no_human_signer      INTEGER NOT NULL DEFAULT 0,
    request_signer       TEXT,
    activity_urn         TEXT    NOT NULL,
    proposal_urn         TEXT,
    owner_did            TEXT,
    decided_at_ms        INTEGER NOT NULL,
    FOREIGN KEY(case_id) REFERENCES enrichment_proposals(case_id)
);

CREATE INDEX IF NOT EXISTS enrichment_decision_case_idx
    ON enrichment_decisions(case_id, decided_at_ms);

-- ADR-2006: the partial unique index on `decision_event_id` is created by
-- `apply_additive_migrations`, NOT here. This batch runs first, before the
-- column migration, so on a store predating ADR-2006 the index would reference
-- a column the table does not yet have and abort the whole open.

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0003_enrichment_proposals');

-- 0007 (golden thread, 2026-12-20): per-subscription cursor of the newest
-- kind-31403 decision event processed, so decisions signed while the server
-- was down are fetched on start-up (`migrations/sqlite/0007_acsp_decision_cursor.sql`).
CREATE TABLE IF NOT EXISTS acsp_decision_cursor (
    subscription  TEXT    PRIMARY KEY,
    created_at_s  INTEGER NOT NULL,
    event_id      TEXT    NOT NULL,
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0007_acsp_decision_cursor');

-- 0009 (independent review 2, 2026-12-21, finding 3): verified superseding
-- kind-31403 decisions the forum relayed against a case already decided here
-- (`migrations/sqlite/0009_decision_supersessions.sql`). VisionClaw never
-- reverses an applied change on its own; it records who overturned what, and
-- either stops an application that has not happened yet or marks the case for
-- a human's review.
CREATE TABLE IF NOT EXISTS enrichment_supersessions (
    superseding_event_id TEXT    PRIMARY KEY,
    case_id              TEXT    NOT NULL,
    superseded_event_id  TEXT    NOT NULL,
    superseded_outcome   TEXT    NOT NULL,
    superseded_signer    TEXT,
    signer               TEXT    NOT NULL,
    approver_label       TEXT,
    action               TEXT    NOT NULL,
    reasoning            TEXT,
    signed_at_s          INTEGER NOT NULL,
    recorded_at_ms       INTEGER NOT NULL,
    authority            TEXT    NOT NULL,
    effect               TEXT    NOT NULL,
    case_status          TEXT    NOT NULL,
    FOREIGN KEY(case_id) REFERENCES enrichment_proposals(case_id)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS enrichment_supersession_case_idx
    ON enrichment_supersessions(case_id, recorded_at_ms);

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0009_decision_supersessions');
"#;

/// The newest kind-31403 decision event a subscription has processed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionCursor {
    /// The event's `created_at`, seconds since the Unix epoch.
    pub created_at_s: u64,
    /// The event's id (hex).
    pub event_id: String,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, thiserror::Error)]
pub enum EnrichmentStoreError {
    #[error("db: {0}")]
    Database(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("json: {0}")]
    Serialization(String),
    /// A decision that would move a case was refused because the case is no
    /// longer `pending`: decided, claimed for application, expired, …
    #[error("case {case_id} is '{status}', not pending: a decision moves only an open case")]
    CaseNotOpen { case_id: String, status: String },
    /// A signed decision older than one already recorded on the case.
    #[error("stale decision: {0}")]
    StaleDecision(String),
    /// A case was opened under an id that already has a row. A case row is
    /// written once: a closed case is never reopened in place (independent
    /// review 2, 2026-12-21, finding 1); a new proposal for the same subject
    /// gets a new case id.
    #[error("case {case_id} already exists ('{status}'); a case is never reopened in place")]
    CaseExists { case_id: String, status: String },
    /// A supersession names a decision that is not recorded on the case, or
    /// one that has already been superseded.
    #[error("supersession refused: {0}")]
    SupersessionTarget(String),
}

pub type Result<T> = std::result::Result<T, EnrichmentStoreError>;

/// One `enrichment_proposals` row as read: case_id, category, source_iri,
/// proposal_json, status, created_at, updated_at.
type RawProposalRow = (
    String,
    Option<String>,
    Option<String>,
    String,
    String,
    i64,
    i64,
);

fn map_db_err<E: std::fmt::Display>(e: E) -> EnrichmentStoreError {
    EnrichmentStoreError::Database(e.to_string())
}

fn map_json_err<E: std::fmt::Display>(e: E) -> EnrichmentStoreError {
    EnrichmentStoreError::Serialization(e.to_string())
}

/// Idempotent additive migrations for an on-disk store created before a column
/// was added. `CREATE_SCHEMA`'s `CREATE TABLE IF NOT EXISTS` cannot alter an
/// existing table, so a pre-REC-10 `enrichment.sqlite3` needs the new
/// stage-timestamp column added explicitly. Guarded by a `PRAGMA table_info`
/// check so it is a no-op once applied (and safe to run on every `open`).
fn apply_additive_migrations(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    add_column_if_missing(
        c,
        "enrichment_decisions",
        "writeback_committed_at_ms",
        "INTEGER",
    )?;
    // ADR-2006 — signed-event correlation. The unique index is created HERE,
    // after `add_column_if_missing`, so it works for both a fresh store (the
    // column arrives from CREATE TABLE) and one predating ADR-2006 (the column
    // arrives from the ALTER above). A signed decision event is recorded at
    // most once however many times the relay delivers it; the index is partial
    // so locally minted decisions, which carry no event id, are never
    // constrained against each other.
    add_column_if_missing(c, "enrichment_decisions", "decision_event_id", "TEXT")?;
    add_column_if_missing(
        c,
        "enrichment_decisions",
        "decision_created_at_s",
        "INTEGER",
    )?;
    c.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS enrichment_decision_event_idx
             ON enrichment_decisions(decision_event_id)
             WHERE decision_event_id IS NOT NULL;",
    )?;
    // 0008 (owner rulings 2026-12-20, `migrations/sqlite/0008_decision_approver_label.sql`):
    // roster labels and the agent-only sign-off mark. The partial index serves
    // the agent-only review list.
    add_column_if_missing(c, "enrichment_decisions", "approver_label", "TEXT")?;
    add_column_if_missing(
        c,
        "enrichment_decisions",
        "no_human_signer",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    add_column_if_missing(c, "enrichment_decisions", "request_signer", "TEXT")?;
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS enrichment_decision_no_human_idx
             ON enrichment_decisions(decided_at_ms)
             WHERE no_human_signer = 1;
         INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0008_decision_approver_label');",
    )
}

/// The decision columns every full read selects, in [`row_to_decision`] order.
const DECISION_COLUMNS: &str = "case_id, outcome, attributed, broker_pubkey, reasoning,
     writeback_triggered, writeback_committed, activity_urn,
     proposal_urn, owner_did, decided_at_ms,
     decision_event_id, decision_created_at_s,
     approver_label, no_human_signer, request_signer";

/// One `enrichment_decisions` row selected with [`DECISION_COLUMNS`].
fn row_to_decision(r: &rusqlite::Row<'_>) -> rusqlite::Result<StoredDecision> {
    Ok(StoredDecision {
        case_id: r.get(0)?,
        outcome: r.get(1)?,
        attributed: r.get::<_, i64>(2)? != 0,
        broker_pubkey: r.get(3)?,
        reasoning: r.get(4)?,
        writeback_triggered: r.get::<_, i64>(5)? != 0,
        writeback_committed: r.get::<_, i64>(6)? != 0,
        activity_urn: r.get(7)?,
        proposal_urn: r.get(8)?,
        owner_did: r.get(9)?,
        decided_at_ms: r.get(10)?,
        decision_event_id: r.get(11)?,
        decision_created_at_s: r.get(12)?,
        approver_label: r.get(13)?,
        no_human_signer: r.get::<_, i64>(14)? != 0,
        request_signer: r.get(15)?,
    })
}

/// Add `column` to `table` iff it is not already present. `ALTER TABLE … ADD
/// COLUMN` cannot express `IF NOT EXISTS` in SQLite, so the presence check is
/// explicit.
fn add_column_if_missing(
    c: &rusqlite::Connection,
    table: &str,
    column: &str,
    decl: &str,
) -> rusqlite::Result<()> {
    let present = {
        let mut stmt = c.prepare(&format!("PRAGMA table_info({table})"))?;
        let mut rows = stmt.query([])?;
        let mut found = false;
        while let Some(r) = rows.next()? {
            let name: String = r.get(1)?;
            if name == column {
                found = true;
                break;
            }
        }
        found
    };
    if !present {
        c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
    }
    Ok(())
}

/// The action a proposal requested, read from its body.
///
/// A proposal IS a request to approve it, so a body that names no
/// `requested_action` requests `approve`. Nothing is inferred from the outcome —
/// that would make every decision agree with its request by construction.
pub fn requested_action_of(proposal_json: Option<&str>) -> String {
    proposal_json
        .and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok())
        .as_ref()
        .and_then(|v| v.get("requested_action"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("approve")
        .to_string()
}

/// Map a broker outcome string to the durable proposal status. Approvals (in
/// any spelling the broker uses) → `approved`; rejections → `rejected`;
/// everything else (amend/delegate/precedent/...) → `reviewed`. Mirrors the
/// broker-bridge status enum (pending|claimed|decided is the *coarse* enum the
/// bridge filters on; here we keep the fine-grained decided sub-state).
pub fn status_for_outcome(outcome: &str) -> &'static str {
    let o = outcome.trim().to_ascii_lowercase();
    match o.as_str() {
        "approve" | "approved" | "accept" | "accepted" | "promote" => "approved",
        s if s.starts_with("reject") => "rejected",
        _ => "reviewed",
    }
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// A durable enrichment proposal row.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichmentProposal {
    pub case_id: String,
    pub category: Option<String>,
    pub source_iri: Option<String>,
    pub proposal_json: serde_json::Value,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A durable governance decision row. Mirrors the handler's `RecordedDecision`
/// fields plus the `writeback_committed` truth bit that the in-memory ghost
/// never had (it always claimed `triggered` regardless of whether any write
/// landed).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoredDecision {
    pub case_id: String,
    pub outcome: String,
    pub attributed: bool,
    pub broker_pubkey: Option<String>,
    pub reasoning: Option<String>,
    pub writeback_triggered: bool,
    pub writeback_committed: bool,
    pub activity_urn: String,
    pub proposal_urn: Option<String>,
    pub owner_did: Option<String>,
    pub decided_at_ms: i64,
    /// ADR-2006 — the signed kind-31403 event id this decision came from, or
    /// `None` for a locally minted decision. This is the correlation key back to
    /// the original request; it is unique per signed decision, so a replayed or
    /// re-delivered event is recognisable rather than being recorded twice.
    #[serde(default)]
    pub decision_event_id: Option<String>,
    /// The signed event's `created_at`, in epoch **seconds**. `None` for a
    /// locally minted decision. Kept beside `decided_at_ms` (the local receipt
    /// time) so subscription lag stays measurable after a restart.
    #[serde(default)]
    pub decision_created_at_s: Option<i64>,
    /// The roster label of the deciding key: `human`, or `custodial` for a
    /// key an agent holds on the owner's behalf. `None` when unattributed or
    /// off the roster (and for rows recorded before labels existed).
    #[serde(default)]
    pub approver_label: Option<String>,
    /// True when no human signed anywhere: a custodial key approved a
    /// proposal signed by a custodial key or this service's agent key
    /// (agent-only sign-off, allowed only by policy).
    #[serde(default)]
    pub no_human_signer: bool,
    /// The key that signed the proposal (kind 31402) this decision answers.
    #[serde(default)]
    pub request_signer: Option<String>,
}

/// One case's joined loop-trace row (REC-10, Insight Ingestion Loop v1). Joins a
/// governed-write-back-queue proposal to its terminal decision (the latest
/// `decided_at_ms`) so the five-stage loop timeline is assembled from one read.
/// The decision columns are `None` for a proposal still pending in the queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoopTraceRow {
    pub case_id: String,
    pub category: Option<String>,
    /// Fine-grained proposal status (`pending` / `approved` / `rejected` / …).
    pub status: String,
    /// The proposal body. Stage timestamps that agentbox/the discovery pipeline
    /// stamps on the `ontology_propose` event ride here (`proposed_at_ms` /
    /// `queued_at_ms`); the assembler falls back to `created_at` when absent.
    pub proposal_json: serde_json::Value,
    /// Proposal-row creation instant (unix **seconds**). The moment the insight
    /// entered the governed write-back queue when no finer stamp is on the body.
    pub created_at_s: i64,
    pub updated_at_s: i64,
    /// Terminal decision fields (latest `decided_at_ms`), `None` while pending.
    pub decision_outcome: Option<String>,
    pub decided_at_ms: Option<i64>,
    pub writeback_triggered: Option<bool>,
    pub writeback_committed: Option<bool>,
    /// Merged-enrichment instant — when the fenced Oxigraph write landed (REC-10).
    pub writeback_committed_at_ms: Option<i64>,
    pub activity_urn: Option<String>,
    pub owner_did: Option<String>,
}

/// A broker decision projected for the unified provenance trace (REC-11). Carries
/// the `did:nostr` attribution (`owner_did`) the trace joins on, the PROV-O
/// activity URN, the outcome and the decision instant.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProvenanceDecisionRow {
    pub case_id: String,
    pub owner_did: Option<String>,
    pub activity_urn: String,
    pub proposal_urn: Option<String>,
    pub outcome: String,
    pub attributed: bool,
    pub decided_at_ms: i64,
    /// `human` or `custodial` (agent-held key); `None` when unattributed.
    #[serde(default)]
    pub approver_label: Option<String>,
    /// True when no human signed anywhere (agent-only sign-off).
    #[serde(default)]
    pub no_human_signer: bool,
}

/// A broker decision projected for the REC-4 KPI compute. Carries the outcome
/// and activity URN the Trust-Variance lineage traces, plus `decided_by` — the
/// identity that resolved the case.
///
/// `decided_by` is the `broker_pubkey` column read under its domain name
/// (DDD §3 "decided_by"). It is a `did:nostr` pubkey for a human 31403, and the
/// reserved non-DID actor `system:whelk-gate` for an outcome the EL++
/// consistency gate produced. DDD invariant 8 — *system actors are not humans* —
/// is enforced at the compute, not here: this read is faithful to the store.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KpiDecisionRow {
    pub outcome: String,
    pub activity_urn: String,
    pub decided_at_ms: i64,
    pub decided_by: Option<String>,
    /// The roster label of the approving key (`human` or `custodial`), or
    /// `None` for a row recorded before labels existed or without a verified
    /// signer. Every decision count splits on it: a custodial approval is never
    /// counted as a human review.
    pub approver_label: Option<String>,
    /// The approval had no human signer at all (agent-only sign-off).
    pub no_human_signer: bool,
}

/// A decided-case row as SQLite hands it back, before the proposal body is
/// parsed: `(case_id, outcome, decided_by, decided_at_ms, proposal_json,
/// approver_label, no_human_signer)`.
type RawDecidedCase = (
    String,
    String,
    Option<String>,
    i64,
    Option<String>,
    Option<String>,
    bool,
);

/// One DECIDED case, joined to the proposal that requested it — the HITL
/// Precision read (FR5.3). `requested_action` is what the agent asked for; the
/// outcome is what the human (or the gate) answered.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DecidedCaseRow {
    pub case_id: String,
    pub outcome: String,
    /// The action the proposing agent requested. Read from the proposal body's
    /// `requested_action`, defaulting to `approve`: a proposal IS a request to
    /// approve it, so an unlabelled proposal's requested action is an approval.
    pub requested_action: String,
    pub decided_by: Option<String>,
    pub decided_at_ms: i64,
    /// The terminal decision's roster label (see [`KpiDecisionRow::approver_label`]).
    pub approver_label: Option<String>,
    /// The terminal decision had no human signer (agent-only sign-off).
    pub no_human_signer: bool,
}

/// What VisionClaw did about a verified supersession (independent review 2,
/// 2026-12-21, finding 3). It never reverses an applied change by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SupersessionEffect {
    /// The superseded approval had not been applied (case `approved`, nothing
    /// written back, no pull request opened): the case moved to `superseded`,
    /// so the application never happens.
    ApplicationStopped,
    /// VisionClaw had already applied the superseded decision (written back,
    /// claimed or opened a pull request), or the forum now approves what was
    /// refused here. Nothing is undone or reopened; a human must review.
    PendingReview,
    /// The outcome class is unchanged (an approval superseded by an approval,
    /// a refusal by a refusal); nothing to stop or review.
    Recorded,
}

impl SupersessionEffect {
    /// The stored and wire form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ApplicationStopped => "application-stopped",
            Self::PendingReview => "pending-review",
            Self::Recorded => "recorded",
        }
    }

    fn from_stored(s: &str) -> Self {
        match s {
            "application-stopped" => Self::ApplicationStopped,
            "recorded" => Self::Recorded,
            _ => Self::PendingReview,
        }
    }
}

/// One verified supersession as recorded. Built by the relay intake from a
/// sealed `VerifiedSupersession`; the store re-checks the target in the same
/// transaction as the write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredSupersession {
    pub superseding_event_id: String,
    pub case_id: String,
    pub superseded_event_id: String,
    /// Filled by the store from the superseded decision row.
    pub superseded_outcome: String,
    /// Filled by the store from the superseded decision row.
    pub superseded_signer: Option<String>,
    pub signer: String,
    pub approver_label: Option<String>,
    pub action: String,
    pub reasoning: Option<String>,
    pub signed_at_s: i64,
    pub recorded_at_ms: i64,
    /// `original-signer` or `forum-higher-role`.
    pub authority: String,
    /// Filled by the store.
    pub effect: SupersessionEffect,
    /// The case status after the supersession was recorded.
    pub case_status: String,
}

impl StoredSupersession {
    /// True while a human must look at it: the forum overturned something
    /// VisionClaw had already applied, or approved what it had refused.
    pub fn pending_review(&self) -> bool {
        self.effect == SupersessionEffect::PendingReview
    }
}

/// What [`SqliteEnrichmentRepository::record_supersession`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupersessionOutcome {
    /// Newly recorded, with what was done about it.
    Recorded(StoredSupersession),
    /// The same superseding event was already recorded: nothing changed.
    Replay,
}

/// One stored case's request binding: which signed kind-31402 opened it and
/// its status. Read by the request-journal pruning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestBinding {
    pub case_id: String,
    pub status: String,
    pub request_event_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Repository
// ---------------------------------------------------------------------------

/// SQLite-backed enrichment proposal + decision store. Holds one
/// `tokio-rusqlite` connection in `Arc` so it can be cheaply cloned into
/// handlers and `AppState`. See module docs for the single-writer posture.
pub struct SqliteEnrichmentRepository {
    conn: Arc<Connection>,
}

impl SqliteEnrichmentRepository {
    /// Open (or create) the enrichment DB at `db_path` and apply [`CREATE_SCHEMA`].
    pub async fn open(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path).await.map_err(map_db_err)?;
        conn.call(|c| -> rusqlite::Result<_> {
            c.execute_batch(CREATE_SCHEMA)?;
            apply_additive_migrations(c)?;
            Ok(())
        })
        .await
        .map_err(map_db_err)?;
        Ok(Self {
            conn: Arc::new(conn),
        })
    }

    /// Construct over an already-opened connection (tests).
    pub fn from_connection(conn: Arc<Connection>) -> Self {
        Self { conn }
    }

    /// Convenience accessor for tests.
    pub fn connection(&self) -> &Arc<Connection> {
        &self.conn
    }

    /// Insert or replace a proposal row (idempotent upsert keyed on `case_id`).
    /// `created_at` is preserved on replace via COALESCE against the prior row.
    pub async fn create_or_update(&self, p: &EnrichmentProposal) -> Result<()> {
        let case_id = p.case_id.clone();
        let category = p.category.clone();
        let source_iri = p.source_iri.clone();
        let proposal_json = serde_json::to_string(&p.proposal_json).map_err(map_json_err)?;
        let status = p.status.clone();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "INSERT INTO enrichment_proposals
                         (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                     VALUES
                         (?1, ?2, ?3, ?4, ?5, unixepoch(), unixepoch())
                     ON CONFLICT(case_id) DO UPDATE SET
                         category      = excluded.category,
                         source_iri    = excluded.source_iri,
                         proposal_json = excluded.proposal_json,
                         status        = excluded.status,
                         updated_at    = unixepoch()",
                )?;
                stmt.execute(rusqlite::params![
                    &case_id,
                    &category,
                    &source_iri,
                    &proposal_json,
                    &status,
                ])?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }

    /// Force a proposal's fine-grained status to a terminal lifecycle value
    /// (GOV-2 / ADR-130 Decision 2). Distinct from [`record_decision`], which
    /// derives status from a *governance* outcome (approve/reject): this is the
    /// post-decision, post-PR terminal set the elevation actor's merge poll
    /// writes — `elevated` when the elevation PR merges, `abandoned` when it
    /// closes unmerged. A no-op if the case id is unknown (0 rows updated).
    pub async fn set_status(&self, case_id: &str, status: &str) -> Result<()> {
        let case_id = case_id.to_string();
        let status = status.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "UPDATE enrichment_proposals
                     SET status = ?2, updated_at = unixepoch()
                     WHERE case_id = ?1",
                )?;
                stmt.execute(rusqlite::params![&case_id, &status])?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }

    /// Fetch one proposal by `case_id`.
    pub async fn get(&self, case_id: &str) -> Result<Option<EnrichmentProposal>> {
        let case_id_owned = case_id.to_string();
        let row: Option<RawProposalRow> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT case_id, category, source_iri, proposal_json, status, created_at, updated_at
                     FROM enrichment_proposals WHERE case_id = ?1",
                )?;
                let mut rows = stmt.query(rusqlite::params![&case_id_owned])?;
                if let Some(r) = rows.next()? {
                    Ok(Some((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    )))
                } else {
                    Ok(None)
                }
            })
            .await
            .map_err(map_db_err)?;

        match row {
            Some((
                case_id,
                category,
                source_iri,
                proposal_json,
                status,
                created_at,
                updated_at,
            )) => {
                let proposal_json: serde_json::Value =
                    serde_json::from_str(&proposal_json).map_err(map_json_err)?;
                Ok(Some(EnrichmentProposal {
                    case_id,
                    category,
                    source_iri,
                    proposal_json,
                    status,
                    created_at,
                    updated_at,
                }))
            }
            None => Ok(None),
        }
    }

    /// List proposals, optionally filtered by status, newest-updated first.
    /// Backs the WS-12 inbox (offset/limit pagination).
    pub async fn list(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<EnrichmentProposal>> {
        let status_owned = status.map(|s| s.to_string());
        let rows: Vec<RawProposalRow> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                // `?1 IS NULL OR status = ?1` collapses the optional filter into
                // one prepared statement.
                let mut stmt = c.prepare_cached(
                    "SELECT case_id, category, source_iri, proposal_json, status, created_at, updated_at
                     FROM enrichment_proposals
                     WHERE (?1 IS NULL OR status = ?1)
                     ORDER BY updated_at DESC
                     LIMIT ?2 OFFSET ?3",
                )?;
                let mut q = stmt.query(rusqlite::params![&status_owned, limit, offset])?;
                let mut out = Vec::new();
                while let Some(r) = q.next()? {
                    out.push((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ));
                }
                Ok(out)
            })
            .await
            .map_err(map_db_err)?;

        let mut out = Vec::with_capacity(rows.len());
        for (case_id, category, source_iri, proposal_json, status, created_at, updated_at) in rows {
            let proposal_json: serde_json::Value =
                serde_json::from_str(&proposal_json).map_err(map_json_err)?;
            out.push(EnrichmentProposal {
                case_id,
                category,
                source_iri,
                proposal_json,
                status,
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Count proposals, optionally filtered by status.
    pub async fn count(&self, status: Option<&str>) -> Result<i64> {
        let status_owned = status.map(|s| s.to_string());
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT COUNT(*) FROM enrichment_proposals
                     WHERE (?1 IS NULL OR status = ?1)",
                )?;
                let mut rows = stmt.query(rusqlite::params![&status_owned])?;
                let n: i64 = if let Some(r) = rows.next()? {
                    r.get(0)?
                } else {
                    0
                };
                Ok(n)
            })
            .await
            .map_err(map_db_err)
    }

    /// Atomically claim an approved case before an external operation. False
    /// means another consumer claimed it or the case is not approved.
    pub async fn claim_application(&self, case_id: &str) -> Result<bool> {
        let case_id = case_id.to_owned();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                Ok(c.execute(
                    "UPDATE enrichment_proposals SET status = 'applying', updated_at = unixepoch()
                 WHERE case_id = ?1 AND status = 'approved'",
                    [case_id],
                )? == 1)
            })
            .await
            .map_err(map_db_err)
    }

    /// Open a case: insert its row, never replace one. A row under `p.case_id`
    /// already existing (in any status) is refused with
    /// [`EnrichmentStoreError::CaseExists`] and left untouched.
    ///
    /// Until the independent review of 2026-12-21 (second, finding 1) the
    /// actors opened cases through [`Self::create_or_update`], an upsert, so a
    /// case id proposed again after a restart overwrote its closed row with
    /// `pending`, a new request id and a new draft: a closed case was reopened
    /// in place, bypassing the pending-only rule.
    pub async fn open_case(&self, p: &EnrichmentProposal) -> Result<()> {
        let case_id = p.case_id.clone();
        let category = p.category.clone();
        let source_iri = p.source_iri.clone();
        let proposal_json = serde_json::to_string(&p.proposal_json).map_err(map_json_err)?;
        let status = p.status.clone();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = c.transaction()?;
                let existing: Option<String> = tx
                    .query_row(
                        "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
                        [&case_id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(status) = existing {
                    return Ok(Err(EnrichmentStoreError::CaseExists { case_id, status }));
                }
                tx.execute(
                    "INSERT INTO enrichment_proposals
                         (case_id, category, source_iri, proposal_json, status, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, unixepoch(), unixepoch())",
                    rusqlite::params![&case_id, &category, &source_iri, &proposal_json, &status],
                )?;
                tx.commit()?;
                Ok(Ok(()))
            })
            .await
            .map_err(map_db_err)?
    }

    /// Record the id of the signed kind-31402 that opened a pending case, once.
    /// For a case written before its request was published (the decision
    /// elevation actor persists first). True when stamped; false when the case
    /// is not pending or already records a request (the binding never moves).
    pub async fn stamp_request(&self, case_id: &str, request_event_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        let request_event_id = request_event_id.to_ascii_lowercase();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = c.transaction()?;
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
                if status != "pending" || body.get("request_event_id").is_some() {
                    return Ok(Ok(false));
                }
                body["request_event_id"] = serde_json::json!(request_event_id);
                tx.execute(
                    "UPDATE enrichment_proposals SET proposal_json = ?2, updated_at = unixepoch()
                     WHERE case_id = ?1",
                    rusqlite::params![&case_id, body.to_string()],
                )?;
                tx.commit()?;
                Ok(Ok(true))
            })
            .await
            .map_err(map_db_err)?
    }

    /// Every stored case whose id starts with `prefix`, in any status, with
    /// no limit. Boot reconciliation seeds the "already proposed" set from
    /// it, so a closed case's subject is not proposed again on restart.
    pub async fn cases_with_prefix(&self, prefix: &str) -> Result<Vec<EnrichmentProposal>> {
        let prefix = prefix.to_string();
        let rows: Vec<RawProposalRow> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT case_id, category, source_iri, proposal_json, status, created_at, updated_at
                     FROM enrichment_proposals
                     WHERE substr(case_id, 1, length(?1)) = ?1
                     ORDER BY case_id",
                )?;
                let rows = stmt.query_map([&prefix], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                })?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)?;
        rows.into_iter()
            .map(
                |(case_id, category, source_iri, proposal_json, status, created_at, updated_at)| {
                    Ok(EnrichmentProposal {
                        case_id,
                        category,
                        source_iri,
                        proposal_json: serde_json::from_str(&proposal_json).map_err(map_json_err)?,
                        status,
                        created_at,
                        updated_at,
                    })
                },
            )
            .collect()
    }

    /// Every stored case's request binding (all categories, all statuses).
    pub async fn request_bindings(&self) -> Result<Vec<RequestBinding>> {
        let rows: Vec<(String, String, String)> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT case_id, status, proposal_json FROM enrichment_proposals",
                )?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)?;
        Ok(rows
            .into_iter()
            .map(|(case_id, status, body)| RequestBinding {
                request_event_id: serde_json::from_str::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| {
                        v.get("request_event_id")
                            .and_then(|x| x.as_str())
                            .map(str::to_ascii_lowercase)
                    }),
                case_id,
                status,
            })
            .collect())
    }

    /// Time out an unanswered case: `pending` → `expired`, and nothing else.
    /// True when it expired the case. False when the case had already moved
    /// (a decision recorded between the boot read and this write keeps its
    /// status; independent review 2, 2026-12-21, finding 8).
    pub async fn expire_if_pending(&self, case_id: &str) -> Result<bool> {
        let case_id = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                Ok(c.execute(
                    "UPDATE enrichment_proposals SET status = 'expired', updated_at = unixepoch()
                     WHERE case_id = ?1 AND status = 'pending'",
                    [case_id],
                )? == 1)
            })
            .await
            .map_err(map_db_err)
    }

    /// Record a verified supersession and act on it, in ONE transaction:
    ///
    /// 1. the same superseding event already recorded: [`SupersessionOutcome::Replay`];
    /// 2. the superseded event must be a signed decision recorded on this case
    ///    and not already superseded, else [`EnrichmentStoreError::SupersessionTarget`];
    /// 3. an approval superseded by a non-approval on a case still `approved`
    ///    with nothing written back moves the case to `superseded`
    ///    ([`SupersessionEffect::ApplicationStopped`]): the claim that precedes
    ///    every application (`approved` → `applying`) can then never succeed;
    /// 4. any other change of outcome class is [`SupersessionEffect::PendingReview`];
    ///    the same class is [`SupersessionEffect::Recorded`].
    ///
    /// The `superseded_*`, `effect` and `case_status` fields of `s` are
    /// filled here from the store, whatever the caller passed.
    pub async fn record_supersession(&self, s: &StoredSupersession) -> Result<SupersessionOutcome> {
        let mut s = s.clone();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = c.transaction()?;
                let replay: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM enrichment_supersessions WHERE superseding_event_id = ?1)",
                    [&s.superseding_event_id],
                    |r| r.get(0),
                )?;
                if replay {
                    tx.commit()?;
                    return Ok(Ok(SupersessionOutcome::Replay));
                }
                let target: Option<(String, String, Option<String>, bool)> = tx
                    .query_row(
                        "SELECT case_id, outcome, broker_pubkey, writeback_committed
                         FROM enrichment_decisions WHERE decision_event_id = ?1",
                        [&s.superseded_event_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)),
                    )
                    .optional()?;
                let Some((target_case, outcome, signer, written)) = target else {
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
                let already: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM enrichment_supersessions WHERE superseded_event_id = ?1)",
                    [&s.superseded_event_id],
                    |r| r.get(0),
                )?;
                if already {
                    return Ok(Err(EnrichmentStoreError::SupersessionTarget(format!(
                        "decision {} has already been superseded",
                        s.superseded_event_id
                    ))));
                }
                let status: String = tx.query_row(
                    "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
                    [&s.case_id],
                    |r| r.get(0),
                )?;
                let was_approval = status_for_outcome(&outcome) == "approved";
                let is_approval = status_for_outcome(&s.action) == "approved";
                let effect = if was_approval == is_approval {
                    SupersessionEffect::Recorded
                } else if was_approval
                    && !written
                    && tx.execute(
                        "UPDATE enrichment_proposals SET status = 'superseded', updated_at = unixepoch()
                         WHERE case_id = ?1 AND status = 'approved'",
                        [&s.case_id],
                    )? == 1
                {
                    SupersessionEffect::ApplicationStopped
                } else {
                    SupersessionEffect::PendingReview
                };
                s.superseded_outcome = outcome;
                s.superseded_signer = signer;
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
                tx.commit()?;
                Ok(Ok(SupersessionOutcome::Recorded(s)))
            })
            .await
            .map_err(map_db_err)?
    }

    /// Recorded supersessions, newest first; `case_id` narrows to one case.
    /// `case_status` is the case's CURRENT status, not the one at recording.
    pub async fn supersessions(&self, case_id: Option<&str>) -> Result<Vec<StoredSupersession>> {
        let case_id = case_id.map(str::to_string);
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT s.superseding_event_id, s.case_id, s.superseded_event_id,
                            s.superseded_outcome, s.superseded_signer, s.signer,
                            s.approver_label, s.action, s.reasoning, s.signed_at_s,
                            s.recorded_at_ms, s.authority, s.effect,
                            COALESCE(p.status, s.case_status)
                     FROM enrichment_supersessions s
                     LEFT JOIN enrichment_proposals p ON p.case_id = s.case_id
                     WHERE (?1 IS NULL OR s.case_id = ?1)
                     ORDER BY s.recorded_at_ms DESC, s.superseding_event_id",
                )?;
                let rows = stmt.query_map([&case_id], |r| {
                    Ok(StoredSupersession {
                        superseding_event_id: r.get(0)?,
                        case_id: r.get(1)?,
                        superseded_event_id: r.get(2)?,
                        superseded_outcome: r.get(3)?,
                        superseded_signer: r.get(4)?,
                        signer: r.get(5)?,
                        approver_label: r.get(6)?,
                        action: r.get(7)?,
                        reasoning: r.get(8)?,
                        signed_at_s: r.get(9)?,
                        recorded_at_ms: r.get(10)?,
                        authority: r.get(11)?,
                        effect: SupersessionEffect::from_stored(&r.get::<_, String>(12)?),
                        case_status: r.get(13)?,
                    })
                })?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Atomically record a decision and transition the parent proposal's status.
    /// ONE transaction — INSERT decision + UPDATE proposal — mirroring the
    /// `upsert_file_sha1s` tx pattern (sqlite_settings_repository.rs:296-310).
    /// Never split into two `call` closures (single-writer atomicity).
    pub async fn record_decision(&self, d: &StoredDecision) -> Result<i64> {
        self.record_decision_once(d).await.map(|(id, _)| id)
    }

    /// [`Self::record_decision`], also reporting whether this call inserted the
    /// row (`true`) or found a decision with the same `decision_event_id`
    /// already recorded (`false`, the replay case). The check and the insert
    /// share one transaction, so of two concurrent deliveries of one signed
    /// decision exactly one sees `true`; only that one may write back.
    pub async fn record_decision_once(&self, d: &StoredDecision) -> Result<(i64, bool)> {
        self.insert_decision(d, true).await
    }

    /// Record a decision that is NOT applied: the row is written, but the
    /// proposal's status is left as it is, so the case stays open for a human
    /// to decide with a signature. The decide routes use this for a decision
    /// that arrived without a verified signed kind-31403 (a recommendation,
    /// for example from the headset, which holds no signer).
    pub async fn record_unapplied_decision(&self, d: &StoredDecision) -> Result<(i64, bool)> {
        self.insert_decision(d, false).await
    }

    /// Insert `d`; with `transition`, also move its case from `pending` to the
    /// outcome's status. Inside ONE transaction, in this order:
    ///
    /// 1. a decision with the same signed event id already recorded is a
    ///    replay: `(id, false)`, nothing changes;
    /// 2. a signed decision dated before the newest signed decision already
    ///    recorded on the case is refused ([`EnrichmentStoreError::StaleDecision`]);
    /// 3. the row is inserted and, with `transition`, the case moves ONLY if
    ///    it is `pending` (checked by rows affected); otherwise the insert is
    ///    rolled back and [`EnrichmentStoreError::CaseNotOpen`] returned.
    ///    Until the independent review of 2026-12-21 the update had no status
    ///    check, so a second distinct signed decision reopened a decided,
    ///    claimed (`applying`), expired or applied case and wrote back again.
    async fn insert_decision(&self, d: &StoredDecision, transition: bool) -> Result<(i64, bool)> {
        let case_id = d.case_id.clone();
        let outcome = d.outcome.clone();
        let attributed = d.attributed as i64;
        let broker_pubkey = d.broker_pubkey.clone();
        let reasoning = d.reasoning.clone();
        let writeback_triggered = d.writeback_triggered as i64;
        let writeback_committed = d.writeback_committed as i64;
        let activity_urn = d.activity_urn.clone();
        let proposal_urn = d.proposal_urn.clone();
        let owner_did = d.owner_did.clone();
        let decided_at_ms = d.decided_at_ms;
        let decision_event_id = d.decision_event_id.clone();
        let decision_created_at_s = d.decision_created_at_s;
        let approver_label = d.approver_label.clone();
        let no_human_signer = d.no_human_signer as i64;
        let request_signer = d.request_signer.clone();
        let status = status_for_outcome(&outcome).to_string();

        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = c.transaction()?;
                let decision_id: i64;
                {
                    // ADR-2006 — a re-delivered signed decision must not be
                    // recorded twice. The relay can replay a 31403 after a
                    // reconnect or restart, and the subscription starts at
                    // "now" without knowing what it already saw. Returning the
                    // existing row makes redelivery an exact no-op rather than
                    // a duplicate audit entry.
                    if let Some(ref event_id) = decision_event_id {
                        let existing: Option<i64> = tx
                            .query_row(
                                "SELECT id FROM enrichment_decisions
                                 WHERE decision_event_id = ?1",
                                [event_id],
                                |r| r.get(0),
                            )
                            .optional()?;
                        if let Some(id) = existing {
                            tx.commit()?;
                            return Ok(Ok((id, false)));
                        }
                    }
                    if let Some(at) = decision_created_at_s {
                        let newest: Option<i64> = tx.query_row(
                            "SELECT MAX(decision_created_at_s) FROM enrichment_decisions
                             WHERE case_id = ?1 AND decision_event_id IS NOT NULL",
                            [&case_id],
                            |r| r.get(0),
                        )?;
                        if let Some(newest) = newest.filter(|n| at < *n) {
                            return Ok(Err(EnrichmentStoreError::StaleDecision(format!(
                                "the decision on case {case_id} is dated {at}, before the \
                                 newest signed decision already recorded ({newest})"
                            ))));
                        }
                    }

                    let mut ins = tx.prepare_cached(
                        "INSERT INTO enrichment_decisions
                             (case_id, outcome, attributed, broker_pubkey, reasoning,
                              writeback_triggered, writeback_committed, activity_urn,
                              proposal_urn, owner_did, decided_at_ms,
                              decision_event_id, decision_created_at_s,
                              approver_label, no_human_signer, request_signer)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                                 ?14, ?15, ?16)",
                    )?;
                    ins.execute(rusqlite::params![
                        &case_id,
                        &outcome,
                        attributed,
                        &broker_pubkey,
                        &reasoning,
                        writeback_triggered,
                        writeback_committed,
                        &activity_urn,
                        &proposal_urn,
                        &owner_did,
                        decided_at_ms,
                        &decision_event_id,
                        decision_created_at_s,
                        &approver_label,
                        no_human_signer,
                        &request_signer,
                    ])?;
                    decision_id = tx.last_insert_rowid();

                    if transition {
                        let mut upd = tx.prepare_cached(
                            "UPDATE enrichment_proposals
                             SET status = ?2, updated_at = unixepoch()
                             WHERE case_id = ?1 AND status = 'pending'",
                        )?;
                        if upd.execute(rusqlite::params![&case_id, &status])? != 1 {
                            let current: Option<String> = tx
                                .query_row(
                                    "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
                                    [&case_id],
                                    |r| r.get(0),
                                )
                                .optional()?;
                            // Dropping `tx` rolls the insert back.
                            return Ok(Err(EnrichmentStoreError::CaseNotOpen {
                                case_id,
                                status: current.unwrap_or_else(|| "missing".into()),
                            }));
                        }
                    }
                }
                tx.commit()?;
                Ok(Ok((decision_id, true)))
            })
            .await
            .map_err(map_db_err)?
    }

    /// The newest kind-31403 decision event `subscription` has processed, or
    /// `None` when it has processed none (a first start).
    pub async fn decision_cursor(&self, subscription: &str) -> Result<Option<DecisionCursor>> {
        let subscription = subscription.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.query_row(
                    "SELECT created_at_s, event_id FROM acsp_decision_cursor
                     WHERE subscription = ?1",
                    [&subscription],
                    |r| {
                        Ok(DecisionCursor {
                            created_at_s: r.get::<_, i64>(0)?.max(0) as u64,
                            event_id: r.get(1)?,
                        })
                    },
                )
                .optional()
            })
            .await
            .map_err(map_db_err)
    }

    /// Move `subscription`'s cursor to the event (`created_at_s`, `event_id`)
    /// if that is later than the stored one, ordered by time and then by id.
    /// Never moves it back, so out-of-order delivery cannot rewind it.
    pub async fn advance_decision_cursor(
        &self,
        subscription: &str,
        created_at_s: u64,
        event_id: &str,
    ) -> Result<()> {
        let subscription = subscription.to_string();
        let event_id = event_id.to_string();
        let created_at_s = created_at_s.min(i64::MAX as u64) as i64;
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT INTO acsp_decision_cursor (subscription, created_at_s, event_id)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(subscription) DO UPDATE SET
                         created_at_s = excluded.created_at_s,
                         event_id     = excluded.event_id,
                         updated_at   = unixepoch()
                     WHERE excluded.created_at_s > acsp_decision_cursor.created_at_s
                        OR (excluded.created_at_s = acsp_decision_cursor.created_at_s
                            AND excluded.event_id > acsp_decision_cursor.event_id)",
                    rusqlite::params![&subscription, created_at_s, &event_id],
                )?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }

    /// Whether a decision carrying the signed event `event_id` is recorded.
    pub async fn decision_event_recorded(&self, event_id: &str) -> Result<bool> {
        let event_id = event_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM enrichment_decisions
                                   WHERE decision_event_id = ?1)",
                    [&event_id],
                    |r| r.get::<_, bool>(0),
                )
            })
            .await
            .map_err(map_db_err)
    }

    /// Flip `writeback_committed = 1` on the latest decision for a case + an
    /// activity URN, after the Oxigraph derived write returned `Ok`, and stamp
    /// the merged-enrichment stage timestamp (`committed_at_ms`, REC-10). Scoped
    /// by `activity_urn` so the correct decision row is marked even if a case has
    /// multiple decisions. The timestamp is only written when it is not already
    /// set, so a re-mark never rewrites the first-commit time (the Mesh Velocity
    /// integration instant stays stable).
    pub async fn mark_writeback_committed(
        &self,
        case_id: &str,
        activity_urn: &str,
        committed_at_ms: i64,
    ) -> Result<()> {
        let case_id_owned = case_id.to_string();
        let activity_owned = activity_urn.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "UPDATE enrichment_decisions
                     SET writeback_committed = 1,
                         writeback_committed_at_ms = COALESCE(writeback_committed_at_ms, ?3)
                     WHERE case_id = ?1 AND activity_urn = ?2",
                )?;
                stmt.execute(rusqlite::params![
                    &case_id_owned,
                    &activity_owned,
                    committed_at_ms
                ])?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }

    /// Decision outcomes recorded at or after `cutoff_ms`, newest first. Backs
    /// the REC-4 KPI compute (ADR-130 D5): the escalation volume is the row
    /// count and the Trust-Variance dispersion is over the `outcome` column, both
    /// windowed on `decided_at_ms`. Returns `(outcome, activity_urn, decided_at_ms)`
    /// so the KPI lineage can trace a value back to each contributing decision.
    pub async fn decisions_since(&self, cutoff_ms: i64) -> Result<Vec<KpiDecisionRow>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT outcome, activity_urn, decided_at_ms, broker_pubkey,
                            approver_label, no_human_signer
                     FROM enrichment_decisions
                     WHERE decided_at_ms >= ?1
                     ORDER BY decided_at_ms DESC, id DESC",
                )?;
                let mut q = stmt.query(rusqlite::params![cutoff_ms])?;
                let mut out = Vec::new();
                while let Some(r) = q.next()? {
                    out.push(KpiDecisionRow {
                        outcome: r.get(0)?,
                        activity_urn: r.get(1)?,
                        decided_at_ms: r.get(2)?,
                        decided_by: r.get(3)?,
                        approver_label: r.get(4)?,
                        no_human_signer: r.get::<_, i64>(5)? != 0,
                    });
                }
                Ok(out)
            })
            .await
            .map_err(map_db_err)
    }

    /// Decided cases at or after `cutoff_ms`, one row per case (its TERMINAL
    /// decision), joined to the proposal that requested it — the HITL Precision
    /// source (FR5.3, EXP-AC-005).
    ///
    /// A case re-decided (a supersession, or an admin answering twice) counts
    /// ONCE, as its latest decision: HITL Precision measures cases escalated to
    /// a human, not decision events. Rows whose parent proposal has vanished are
    /// still returned, with the default requested action.
    pub async fn decided_cases_since(&self, cutoff_ms: i64) -> Result<Vec<DecidedCaseRow>> {
        let raw: Vec<RawDecidedCase> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                // The inner MAX(decided_at_ms) per case keeps one row per case;
                // the id tiebreak keeps it deterministic when two decisions
                // share a millisecond.
                let mut stmt = c.prepare_cached(
                    "SELECT d.case_id, d.outcome, d.broker_pubkey, d.decided_at_ms,
                            p.proposal_json, d.approver_label, d.no_human_signer
                     FROM enrichment_decisions d
                     LEFT JOIN enrichment_proposals p ON p.case_id = d.case_id
                     WHERE d.decided_at_ms >= ?1
                       AND d.id = (
                           SELECT id FROM enrichment_decisions d2
                           WHERE d2.case_id = d.case_id
                           ORDER BY d2.decided_at_ms DESC, d2.id DESC
                           LIMIT 1
                       )
                     ORDER BY d.decided_at_ms DESC",
                )?;
                let mut q = stmt.query(rusqlite::params![cutoff_ms])?;
                let mut out = Vec::new();
                while let Some(r) = q.next()? {
                    out.push((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get::<_, i64>(6)? != 0,
                    ));
                }
                Ok(out)
            })
            .await
            .map_err(map_db_err)?;

        Ok(raw
            .into_iter()
            .map(
                |(
                    case_id,
                    outcome,
                    decided_by,
                    decided_at_ms,
                    proposal_json,
                    approver_label,
                    no_human_signer,
                )| DecidedCaseRow {
                    case_id,
                    outcome,
                    requested_action: requested_action_of(proposal_json.as_deref()),
                    decided_by,
                    decided_at_ms,
                    approver_label,
                    no_human_signer,
                },
            )
            .collect())
    }

    /// All decisions for a case, newest first. Backs the WS-9 decision-log read
    /// (the broker-bridge `cases/{id}/history` follow-on).
    pub async fn decisions_for(&self, case_id: &str) -> Result<Vec<StoredDecision>> {
        let case_id_owned = case_id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(&format!(
                    "SELECT {DECISION_COLUMNS}
                     FROM enrichment_decisions
                     WHERE case_id = ?1
                     ORDER BY decided_at_ms DESC, id DESC"
                ))?;
                let rows = stmt.query_map(rusqlite::params![&case_id_owned], row_to_decision)?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Every approval no human signed (`no_human_signer = 1`: a custodial key
    /// approved a proposal signed by a custodial key or this service's agent
    /// key), newest first. Backs the agent-only sign-off review list.
    pub async fn agent_only_signoffs(&self) -> Result<Vec<StoredDecision>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(&format!(
                    "SELECT {DECISION_COLUMNS}
                     FROM enrichment_decisions
                     WHERE no_human_signer = 1
                     ORDER BY decided_at_ms DESC, id DESC"
                ))?;
                let rows = stmt.query_map([], row_to_decision)?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Every decision whose `:summary` write-back was triggered and committed,
    /// and that is either attributed or an unsigned administrative write
    /// (`approver_label = 'unsigned-administrative'`, stored unattributed but
    /// written back and audited), oldest first. This is the set `regenerate`
    /// must replay after it clears the derived graph: each row carries the
    /// owner DID, activity URN, proposal URN and outcome the write used.
    ///
    /// Administrative write-backs were left out until the independent review
    /// of 2026-12-21 (second, finding 9), so a regenerate silently dropped
    /// them from `:summary` and from every count.
    pub async fn committed_writebacks(&self) -> Result<Vec<StoredDecision>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(&format!(
                    "SELECT {DECISION_COLUMNS}
                     FROM enrichment_decisions
                     WHERE writeback_committed = 1
                       AND writeback_triggered = 1
                       AND (attributed = 1 OR approver_label = 'unsigned-administrative')
                     ORDER BY decided_at_ms ASC, id ASC"
                ))?;
                let rows = stmt.query_map([], row_to_decision)?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)
    }

    /// Joined loop-trace rows (REC-10), newest proposal first, capped at `limit`.
    /// Each proposal is joined to its **terminal** decision — the one with the
    /// greatest `decided_at_ms` — so the five-stage loop is assembled from a
    /// single read. A pending proposal joins to a row with `None` decision fields.
    pub async fn loop_traces(&self, limit: i64) -> Result<Vec<LoopTraceRow>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT p.case_id, p.category, p.status, p.proposal_json,
                            p.created_at, p.updated_at,
                            d.outcome, d.decided_at_ms, d.writeback_triggered,
                            d.writeback_committed, d.writeback_committed_at_ms,
                            d.activity_urn, d.owner_did
                     FROM enrichment_proposals p
                     LEFT JOIN enrichment_decisions d
                       ON d.case_id = p.case_id
                      AND d.decided_at_ms = (
                            SELECT MAX(d2.decided_at_ms)
                            FROM enrichment_decisions d2
                            WHERE d2.case_id = p.case_id)
                     ORDER BY p.created_at DESC, p.case_id DESC
                     LIMIT ?1",
                )?;
                let mut q = stmt.query(rusqlite::params![limit])?;
                let mut out = Vec::new();
                while let Some(r) = q.next()? {
                    out.push(row_to_loop_trace(r)?);
                }
                Ok(out)
            })
            .await
            .map_err(map_db_err)?
            .into_iter()
            .map(finalise_loop_trace)
            .collect()
    }

    /// One case's joined loop-trace row (REC-10), or `None` if the case id is
    /// unknown to the governed write-back queue.
    pub async fn loop_trace_for(&self, case_id: &str) -> Result<Option<LoopTraceRow>> {
        let case_id_owned = case_id.to_string();
        let raw: Option<RawLoopTrace> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT p.case_id, p.category, p.status, p.proposal_json,
                            p.created_at, p.updated_at,
                            d.outcome, d.decided_at_ms, d.writeback_triggered,
                            d.writeback_committed, d.writeback_committed_at_ms,
                            d.activity_urn, d.owner_did
                     FROM enrichment_proposals p
                     LEFT JOIN enrichment_decisions d
                       ON d.case_id = p.case_id
                      AND d.decided_at_ms = (
                            SELECT MAX(d2.decided_at_ms)
                            FROM enrichment_decisions d2
                            WHERE d2.case_id = p.case_id)
                     WHERE p.case_id = ?1",
                )?;
                let mut q = stmt.query(rusqlite::params![&case_id_owned])?;
                if let Some(r) = q.next()? {
                    Ok(Some(row_to_loop_trace(r)?))
                } else {
                    Ok(None)
                }
            })
            .await
            .map_err(map_db_err)?;
        raw.map(finalise_loop_trace).transpose()
    }

    /// Broker decisions recorded at or after `cutoff_ms` for the unified
    /// provenance trace (REC-11), newest first. Distinct from
    /// [`decisions_since`](Self::decisions_since) (the KPI numerator read) in that
    /// it carries the `did:nostr` attribution and PROV-O URNs the trace joins on.
    pub async fn provenance_decisions_since(
        &self,
        cutoff_ms: i64,
    ) -> Result<Vec<ProvenanceDecisionRow>> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT case_id, owner_did, activity_urn, proposal_urn, outcome,
                            attributed, decided_at_ms, approver_label, no_human_signer
                     FROM enrichment_decisions
                     WHERE decided_at_ms >= ?1
                     ORDER BY decided_at_ms DESC, id DESC",
                )?;
                let mut q = stmt.query(rusqlite::params![cutoff_ms])?;
                let mut out = Vec::new();
                while let Some(r) = q.next()? {
                    let attributed: i64 = r.get(5)?;
                    out.push(ProvenanceDecisionRow {
                        case_id: r.get(0)?,
                        owner_did: r.get(1)?,
                        activity_urn: r.get(2)?,
                        proposal_urn: r.get(3)?,
                        outcome: r.get(4)?,
                        attributed: attributed != 0,
                        decided_at_ms: r.get(6)?,
                        approver_label: r.get(7)?,
                        no_human_signer: r.get::<_, i64>(8)? != 0,
                    });
                }
                Ok(out)
            })
            .await
            .map_err(map_db_err)
    }
}

/// A raw loop-trace row before `proposal_json` is parsed (the SQL text column
/// carries the JSON blob). Deserialised on the worker thread, parsed after.
struct RawLoopTrace {
    case_id: String,
    category: Option<String>,
    status: String,
    proposal_json_text: String,
    created_at_s: i64,
    updated_at_s: i64,
    decision_outcome: Option<String>,
    decided_at_ms: Option<i64>,
    writeback_triggered: Option<bool>,
    writeback_committed: Option<bool>,
    writeback_committed_at_ms: Option<i64>,
    activity_urn: Option<String>,
    owner_did: Option<String>,
}

fn row_to_loop_trace(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawLoopTrace> {
    let triggered: Option<i64> = r.get(8)?;
    let committed: Option<i64> = r.get(9)?;
    Ok(RawLoopTrace {
        case_id: r.get(0)?,
        category: r.get(1)?,
        status: r.get(2)?,
        proposal_json_text: r.get(3)?,
        created_at_s: r.get(4)?,
        updated_at_s: r.get(5)?,
        decision_outcome: r.get(6)?,
        decided_at_ms: r.get(7)?,
        writeback_triggered: triggered.map(|n| n != 0),
        writeback_committed: committed.map(|n| n != 0),
        writeback_committed_at_ms: r.get(10)?,
        activity_urn: r.get(11)?,
        owner_did: r.get(12)?,
    })
}

fn finalise_loop_trace(raw: RawLoopTrace) -> Result<LoopTraceRow> {
    let proposal_json: serde_json::Value =
        serde_json::from_str(&raw.proposal_json_text).map_err(map_json_err)?;
    Ok(LoopTraceRow {
        case_id: raw.case_id,
        category: raw.category,
        status: raw.status,
        proposal_json,
        created_at_s: raw.created_at_s,
        updated_at_s: raw.updated_at_s,
        decision_outcome: raw.decision_outcome,
        decided_at_ms: raw.decided_at_ms,
        writeback_triggered: raw.writeback_triggered,
        writeback_committed: raw.writeback_committed,
        writeback_committed_at_ms: raw.writeback_committed_at_ms,
        activity_urn: raw.activity_urn,
        owner_did: raw.owner_did,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn temp_repo() -> SqliteEnrichmentRepository {
        // tempfile-backed; mirrors sqlite_settings_repository test posture.
        let dir = std::env::temp_dir().join(format!("enrich-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!(
            "enrichment-{}.sqlite3",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        SqliteEnrichmentRepository::open(&path).await.expect("open")
    }

    fn proposal(case_id: &str) -> EnrichmentProposal {
        EnrichmentProposal {
            case_id: case_id.to_string(),
            category: Some("knowledge_enrichment".into()),
            source_iri: Some("urn:ngm:node/foo".into()),
            proposal_json: serde_json::json!({"target_path": "pages/foo.md"}),
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn decision(case_id: &str, committed: bool) -> StoredDecision {
        StoredDecision {
            case_id: case_id.to_string(),
            outcome: "approve".into(),
            attributed: true,
            broker_pubkey: Some("a".repeat(64)),
            reasoning: Some("looks good".into()),
            writeback_triggered: true,
            writeback_committed: committed,
            activity_urn: "urn:visionclaw:execution:sha256-12-abcdef012345".into(),
            proposal_urn: Some("urn:visionclaw:kg:pk:sha256-12-deadbeef0000".into()),
            owner_did: Some("did:nostr:pk".into()),
            decided_at_ms: 1_700_000_000_000,
            decision_event_id: None,
            decision_created_at_s: None,
            ..Default::default()
        }
    }

    /// A decision carrying a signed 31403 event id (ADR-2006).
    fn signed_decision(case_id: &str, event_id: &str) -> StoredDecision {
        StoredDecision {
            decision_event_id: Some(event_id.to_string()),
            decision_created_at_s: Some(1_700_000_000),
            ..decision(case_id, false)
        }
    }

    /// Independent review 2 (2026-12-21), finding 8: boot reads a pending
    /// case past the TTL, a decision is recorded, then the expiry write runs.
    /// The expiry used to overwrite the recorded decision's status; it now
    /// moves only a case that is still pending.
    #[tokio::test]
    async fn boot_expiry_never_overwrites_a_decision_recorded_after_the_read() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("vc-elev-race")).await.unwrap();
        repo.record_decision(&signed_decision("vc-elev-race", &"e".repeat(64)))
            .await
            .unwrap();
        assert!(!repo.expire_if_pending("vc-elev-race").await.unwrap());
        assert_eq!(repo.get("vc-elev-race").await.unwrap().unwrap().status, "approved");
        repo.create_or_update(&proposal("vc-elev-idle")).await.unwrap();
        assert!(repo.expire_if_pending("vc-elev-idle").await.unwrap());
        assert_eq!(repo.get("vc-elev-idle").await.unwrap().unwrap().status, "expired");
        assert!(!repo.expire_if_pending("vc-elev-idle").await.unwrap());
        assert!(!repo.expire_if_pending("vc-elev-missing").await.unwrap());
    }

    /// Finding 1: opening a case never replaces a row, in any status; the
    /// prefix scan and the request bindings see every row.
    #[tokio::test]
    async fn opening_a_case_is_insert_only_and_every_row_is_scanned() {
        let repo = temp_repo().await;
        let mut p = proposal("vc-elev-a");
        p.proposal_json = serde_json::json!({"request_event_id": "A".repeat(64), "content": "one"});
        repo.open_case(&p).await.unwrap();
        repo.set_status("vc-elev-a", "rejected").await.unwrap();
        let mut again = proposal("vc-elev-a");
        again.proposal_json = serde_json::json!({"request_event_id": "b".repeat(64), "content": "two"});
        match repo.open_case(&again).await {
            Err(EnrichmentStoreError::CaseExists { status, .. }) => assert_eq!(status, "rejected"),
            other => panic!("reopened: {other:?}"),
        }
        let kept = repo.get("vc-elev-a").await.unwrap().unwrap();
        assert_eq!(kept.status, "rejected");
        assert_eq!(kept.proposal_json["content"], "one");
        repo.open_case(&proposal("vc-elev-b")).await.unwrap();
        repo.open_case(&proposal("other-c")).await.unwrap();
        let ids: Vec<String> = repo
            .cases_with_prefix("vc-elev-")
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.case_id)
            .collect();
        assert_eq!(ids, vec!["vc-elev-a", "vc-elev-b"]);
        let bindings = repo.request_bindings().await.unwrap();
        let a = bindings.iter().find(|b| b.case_id == "vc-elev-a").unwrap();
        assert_eq!(a.request_event_id.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(a.status, "rejected");
        assert!(bindings.iter().find(|b| b.case_id == "vc-elev-b").unwrap().request_event_id.is_none());
        // A request is stamped once, on a pending case only.
        assert!(repo.stamp_request("vc-elev-b", &"C".repeat(64)).await.unwrap());
        assert!(!repo.stamp_request("vc-elev-b", &"d".repeat(64)).await.unwrap());
        assert!(!repo.stamp_request("vc-elev-a", &"d".repeat(64)).await.unwrap());
        assert_eq!(
            repo.get("vc-elev-b").await.unwrap().unwrap().proposal_json["request_event_id"],
            "c".repeat(64)
        );
    }

    /// Finding 3: what a supersession does, by outcome class and by whether
    /// the superseded decision was applied.
    #[tokio::test]
    async fn a_supersession_stops_only_an_unapplied_approval_and_never_reopens() {
        let repo = temp_repo().await;
        let sup = |case: &str, target: &str, id: char, action: &str| StoredSupersession {
            superseding_event_id: id.to_string().repeat(64),
            case_id: case.into(),
            superseded_event_id: target.into(),
            superseded_outcome: String::new(),
            superseded_signer: None,
            signer: "f".repeat(64),
            approver_label: Some("human".into()),
            action: action.into(),
            reasoning: None,
            signed_at_s: 1,
            recorded_at_ms: 2,
            authority: "original-signer".into(),
            effect: SupersessionEffect::Recorded,
            case_status: String::new(),
        };
        let effect = |o: SupersessionOutcome| match o {
            SupersessionOutcome::Recorded(s) => (s.effect, s.case_status),
            SupersessionOutcome::Replay => panic!("replay"),
        };
        // Approved, nothing written: stopped, and the claim then fails.
        repo.create_or_update(&proposal("c1")).await.unwrap();
        repo.record_decision(&signed_decision("c1", &"1".repeat(64))).await.unwrap();
        let o = repo.record_supersession(&sup("c1", &"1".repeat(64), 'a', "reject")).await.unwrap();
        assert_eq!(effect(o), (SupersessionEffect::ApplicationStopped, "superseded".into()));
        assert!(!repo.claim_application("c1").await.unwrap());
        // Replayed: nothing changes.
        assert_eq!(
            repo.record_supersession(&sup("c1", &"1".repeat(64), 'a', "reject")).await.unwrap(),
            SupersessionOutcome::Replay
        );
        // Superseding an already superseded decision is refused.
        assert!(matches!(
            repo.record_supersession(&sup("c1", &"1".repeat(64), 'b', "amend")).await,
            Err(EnrichmentStoreError::SupersessionTarget(_))
        ));
        // Approved and written back: pending review, the status untouched.
        repo.create_or_update(&proposal("c2")).await.unwrap();
        let mut written = signed_decision("c2", &"2".repeat(64));
        written.activity_urn = "urn:visionclaw:execution:sha256-12-c2c2c2c2c2c2".into();
        repo.record_decision(&written).await.unwrap();
        repo.mark_writeback_committed("c2", &written.activity_urn, 5).await.unwrap();
        let o = repo.record_supersession(&sup("c2", &"2".repeat(64), 'c', "reject")).await.unwrap();
        assert_eq!(effect(o), (SupersessionEffect::PendingReview, "approved".into()));
        // A rejection superseded by an approval: the case is not reopened.
        repo.create_or_update(&proposal("c3")).await.unwrap();
        let mut rejected = signed_decision("c3", &"3".repeat(64));
        rejected.outcome = "reject".into();
        rejected.activity_urn = "urn:visionclaw:execution:sha256-12-c3c3c3c3c3c3".into();
        repo.record_decision(&rejected).await.unwrap();
        let o = repo.record_supersession(&sup("c3", &"3".repeat(64), 'd', "approve")).await.unwrap();
        assert_eq!(effect(o), (SupersessionEffect::PendingReview, "rejected".into()));
        // Same class: recorded.
        repo.create_or_update(&proposal("c4")).await.unwrap();
        let mut a4 = signed_decision("c4", &"4".repeat(64));
        a4.activity_urn = "urn:visionclaw:execution:sha256-12-c4c4c4c4c4c4".into();
        repo.record_decision(&a4).await.unwrap();
        let o = repo.record_supersession(&sup("c4", &"4".repeat(64), 'e', "approve")).await.unwrap();
        assert_eq!(effect(o), (SupersessionEffect::Recorded, "approved".into()));
        // A target on another case, or unknown, is refused.
        assert!(repo.record_supersession(&sup("c4", &"3".repeat(64), '5', "reject")).await.is_err());
        assert!(repo.record_supersession(&sup("c4", &"9".repeat(64), '6', "reject")).await.is_err());
        let all = repo.supersessions(None).await.unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all.iter().filter(|s| s.pending_review()).count(), 2);
        assert_eq!(repo.supersessions(Some("c1")).await.unwrap()[0].case_status, "superseded");
    }

    #[tokio::test]
    async fn upsert_get_and_list_roundtrip() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-1")).await.unwrap();
        let got = repo.get("case-1").await.unwrap().expect("present");
        assert_eq!(got.case_id, "case-1");
        assert_eq!(got.status, "pending");
        assert_eq!(repo.count(None).await.unwrap(), 1);
        let listed = repo.list(Some("pending"), 50, 0).await.unwrap();
        assert_eq!(listed.len(), 1);
    }

    #[tokio::test]
    async fn record_decision_transitions_status_atomically() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-2")).await.unwrap();
        let id = repo
            .record_decision(&decision("case-2", false))
            .await
            .unwrap();
        assert!(id > 0);
        let got = repo.get("case-2").await.unwrap().unwrap();
        assert_eq!(got.status, "approved", "approve outcome ⇒ approved status");
        let decisions = repo.decisions_for("case-2").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert!(!decisions[0].writeback_committed);
    }

    #[tokio::test]
    async fn an_unapplied_decision_is_recorded_and_leaves_the_case_open() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-open")).await.unwrap();
        let unattributed = StoredDecision {
            attributed: false,
            broker_pubkey: None,
            owner_did: None,
            ..decision("case-open", false)
        };
        let (id, inserted) = repo.record_unapplied_decision(&unattributed).await.unwrap();
        assert!(id > 0 && inserted);
        assert_eq!(
            repo.get("case-open").await.unwrap().unwrap().status,
            "pending"
        );
        assert_eq!(repo.decisions_for("case-open").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_decision_cursor_only_moves_forward_and_survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enrich.sqlite3");
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        assert_eq!(repo.decision_cursor("vc-elev-").await.unwrap(), None);

        repo.advance_decision_cursor("vc-elev-", 1_000, "bb")
            .await
            .unwrap();
        // Older, and equal-time with a lower id: ignored.
        repo.advance_decision_cursor("vc-elev-", 900, "ff")
            .await
            .unwrap();
        repo.advance_decision_cursor("vc-elev-", 1_000, "aa")
            .await
            .unwrap();
        let at = |t: u64, id: &str| {
            Some(DecisionCursor {
                created_at_s: t,
                event_id: id.into(),
            })
        };
        assert_eq!(
            repo.decision_cursor("vc-elev-").await.unwrap(),
            at(1_000, "bb")
        );
        // Same second, higher id: forward.
        repo.advance_decision_cursor("vc-elev-", 1_000, "cc")
            .await
            .unwrap();
        repo.advance_decision_cursor("vc-elev-", 1_200, "01")
            .await
            .unwrap();
        // Another subscription is independent.
        repo.advance_decision_cursor("vc-dec-", 5, "ee")
            .await
            .unwrap();
        drop(repo);

        let reopened = SqliteEnrichmentRepository::open(&path).await.unwrap();
        assert_eq!(
            reopened.decision_cursor("vc-elev-").await.unwrap(),
            at(1_200, "01")
        );
        assert_eq!(
            reopened.decision_cursor("vc-dec-").await.unwrap(),
            at(5, "ee")
        );
    }

    #[tokio::test]
    async fn a_recorded_decision_event_is_recognised_by_id() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-ev")).await.unwrap();
        assert!(!repo.decision_event_recorded("ev-1").await.unwrap());
        repo.record_decision(&signed_decision("case-ev", "ev-1"))
            .await
            .unwrap();
        assert!(repo.decision_event_recorded("ev-1").await.unwrap());
    }

    #[tokio::test]
    async fn mark_writeback_committed_flips_truth_bit() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-3")).await.unwrap();
        let d = decision("case-3", false);
        repo.record_decision(&d).await.unwrap();
        repo.mark_writeback_committed("case-3", &d.activity_urn, 1_700_000_003_000)
            .await
            .unwrap();
        let decisions = repo.decisions_for("case-3").await.unwrap();
        assert!(decisions[0].writeback_committed, "committed now true");
    }

    #[tokio::test]
    async fn loop_trace_joins_proposal_to_terminal_decision_with_monotonic_stamps() {
        // REC-10 (Insight Ingestion Loop v1) end-to-end over the store: a proposal
        // enters the governed write-back queue, is decided, and the merged-
        // enrichment stage commits. The joined loop-trace row must carry an
        // ascending stage timeline so Mesh Velocity is computable.
        let repo = temp_repo().await;
        // The ontology_propose event stamps its capture + queue-entry instants on
        // the proposal body; the assembler prefers them over the coarse created_at.
        let mut p = proposal("loop-1");
        p.proposal_json = serde_json::json!({
            "target_path": "pages/foo.md",
            "proposed_at_ms": 1_700_000_000_000_i64,
            "queued_at_ms":   1_700_000_001_000_i64,
        });
        repo.create_or_update(&p).await.unwrap();

        let mut d = decision("loop-1", false);
        d.decided_at_ms = 1_700_000_002_000; // stage 3
        repo.record_decision(&d).await.unwrap();
        repo.mark_writeback_committed("loop-1", &d.activity_urn, 1_700_000_003_000) // stage 4
            .await
            .unwrap();

        let row = repo
            .loop_trace_for("loop-1")
            .await
            .unwrap()
            .expect("present");
        assert_eq!(row.decision_outcome.as_deref(), Some("approve"));
        assert_eq!(row.decided_at_ms, Some(1_700_000_002_000));
        assert_eq!(row.writeback_committed, Some(true));
        assert_eq!(row.writeback_committed_at_ms, Some(1_700_000_003_000));
        // Propose ≤ queued ≤ decided ≤ merged (monotonic, proven end to end).
        let propose = row
            .proposal_json
            .get("proposed_at_ms")
            .and_then(|v| v.as_i64())
            .unwrap();
        let queued = row
            .proposal_json
            .get("queued_at_ms")
            .and_then(|v| v.as_i64())
            .unwrap();
        assert!(propose <= queued);
        assert!(queued <= row.decided_at_ms.unwrap());
        assert!(row.decided_at_ms.unwrap() <= row.writeback_committed_at_ms.unwrap());
    }

    #[tokio::test]
    async fn loop_trace_for_pending_proposal_has_no_decision() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("loop-pending"))
            .await
            .unwrap();
        let row = repo
            .loop_trace_for("loop-pending")
            .await
            .unwrap()
            .expect("present");
        assert_eq!(row.status, "pending");
        assert!(row.decided_at_ms.is_none());
        assert!(row.writeback_committed_at_ms.is_none());
    }

    #[tokio::test]
    async fn provenance_decisions_since_carries_owner_did_and_activity() {
        // REC-11: the trace-facing decision read carries the did:nostr attribution
        // and PROV-O activity URN the unified trace joins on.
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("prov-1")).await.unwrap();
        let mut d = decision("prov-1", true);
        d.owner_did = Some("did:nostr:aaaa".into());
        d.decided_at_ms = 2_000;
        repo.record_decision(&d).await.unwrap();

        let rows = repo.provenance_decisions_since(1_000).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].owner_did.as_deref(), Some("did:nostr:aaaa"));
        assert!(rows[0]
            .activity_urn
            .starts_with("urn:visionclaw:execution:"));
        assert!(rows[0].attributed);
        // A cutoff after the decision returns nothing.
        assert!(repo
            .provenance_decisions_since(3_000)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn decisions_since_windows_on_decided_at() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-w1")).await.unwrap();
        repo.create_or_update(&proposal("case-w2")).await.unwrap();
        // Two decisions inside the window, one before the cutoff.
        let mut d1 = decision("case-w1", true);
        d1.decided_at_ms = 2_000;
        d1.activity_urn = "urn:visionclaw:execution:sha256-12-aaaaaaaaaaaa".into();
        let mut d2 = decision("case-w2", true);
        d2.outcome = "reject".into();
        d2.decided_at_ms = 3_000;
        d2.activity_urn = "urn:visionclaw:execution:sha256-12-bbbbbbbbbbbb".into();
        let mut d0 = decision("case-w1", true);
        d0.decided_at_ms = 500;
        d0.activity_urn = "urn:visionclaw:execution:sha256-12-cccccccccccc".into();
        repo.record_decision(&d0).await.unwrap();
        // A second row on case-w1: recorded without moving the (now closed)
        // case, as a recommendation is.
        repo.record_unapplied_decision(&d1).await.unwrap();
        repo.record_decision(&d2).await.unwrap();

        let windowed = repo.decisions_since(1_000).await.unwrap();
        assert_eq!(
            windowed.len(),
            2,
            "only decisions at/after cutoff are returned"
        );
        // Newest first.
        assert_eq!(windowed[0].outcome, "reject");
        assert_eq!(windowed[0].decided_at_ms, 3_000);
        assert!(windowed.iter().all(|r| r.decided_at_ms >= 1_000));
        // FR5.4: the KPI read carries the decider, so the compute can exclude
        // `system:whelk-gate` from the human-outcome series.
        assert!(windowed.iter().all(|r| r.decided_by.is_some()));
    }

    #[tokio::test]
    async fn decided_cases_report_one_row_per_case_with_its_requested_action() {
        // FR5.3 (EXP-AC-005): HITL Precision counts CASES, not decision events,
        // and reads what the agent asked for from the proposal body.
        let repo = temp_repo().await;
        repo.create_or_update(&EnrichmentProposal {
            case_id: "case-r1".into(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: serde_json::json!({ "content": "body" }),
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        })
        .await
        .unwrap();

        let mut first = decision("case-r1", true);
        first.outcome = "approve".into();
        first.decided_at_ms = 1_000;
        first.activity_urn = "urn:visionclaw:execution:sha256-12-aaaaaaaaaaaa".into();
        repo.record_decision(&first).await.unwrap();
        let mut superseding = decision("case-r1", true);
        superseding.outcome = "reject".into();
        superseding.decided_at_ms = 2_000;
        superseding.activity_urn = "urn:visionclaw:execution:sha256-12-bbbbbbbbbbbb".into();
        // Since 2026-12-21 a second decision cannot move a closed case; rows
        // recorded before that (or a later recommendation) still exist, and
        // the read must still count the case once.
        repo.record_unapplied_decision(&superseding).await.unwrap();

        let decided = repo.decided_cases_since(0).await.unwrap();
        assert_eq!(decided.len(), 1, "a re-decided case counts once");
        assert_eq!(decided[0].outcome, "reject", "its TERMINAL decision");
        assert_eq!(
            decided[0].requested_action, "approve",
            "an unlabelled proposal requests its own approval"
        );
    }

    /// Both KPI reads carry the approver's roster label and the agent-only
    /// mark, so the compute can count human, custodial and no-human-signer
    /// approvals apart instead of folding them into one "human" series.
    #[tokio::test]
    async fn kpi_reads_carry_the_approver_label_and_the_no_human_signer_mark() {
        let repo = temp_repo().await;
        for (case, label, no_human) in [
            ("case-h", Some("human"), false),
            ("case-c", Some("custodial"), false),
            ("case-n", Some("custodial"), true),
            ("case-u", None, false),
        ] {
            repo.create_or_update(&proposal(case)).await.unwrap();
            let mut d = decision(case, true);
            d.activity_urn = format!("urn:visionclaw:execution:sha256-12-{case}");
            d.approver_label = label.map(str::to_string);
            d.no_human_signer = no_human;
            repo.record_decision(&d).await.unwrap();
        }

        let mut rows: Vec<_> = repo
            .decisions_since(0)
            .await
            .unwrap()
            .into_iter()
            .map(|r| (r.activity_urn, r.approver_label, r.no_human_signer))
            .collect();
        rows.sort();
        let label = |s: &str| Some(s.to_string());
        assert_eq!(
            rows,
            vec![
                ("urn:visionclaw:execution:sha256-12-case-c".into(), label("custodial"), false),
                ("urn:visionclaw:execution:sha256-12-case-h".into(), label("human"), false),
                ("urn:visionclaw:execution:sha256-12-case-n".into(), label("custodial"), true),
                ("urn:visionclaw:execution:sha256-12-case-u".into(), None, false),
            ]
        );

        let mut cases: Vec<_> = repo
            .decided_cases_since(0)
            .await
            .unwrap()
            .into_iter()
            .map(|r| (r.case_id, r.approver_label, r.no_human_signer))
            .collect();
        cases.sort();
        assert_eq!(
            cases,
            vec![
                ("case-c".into(), label("custodial"), false),
                ("case-h".into(), label("human"), false),
                ("case-n".into(), label("custodial"), true),
                ("case-u".into(), None, false),
            ]
        );
    }

    #[test]
    fn requested_action_defaults_to_approve_and_honours_an_explicit_one() {
        assert_eq!(requested_action_of(None), "approve");
        assert_eq!(requested_action_of(Some("{}")), "approve");
        assert_eq!(requested_action_of(Some("not json")), "approve");
        assert_eq!(
            requested_action_of(Some(r#"{"requested_action":"  "}"#)),
            "approve"
        );
        assert_eq!(
            requested_action_of(Some(r#"{"requested_action":"amend"}"#)),
            "amend"
        );
    }

    #[tokio::test]
    async fn set_status_marks_terminal_elevated_and_abandoned() {
        // GOV-2: after a decision, the merge poll flips the row to its terminal
        // lifecycle status directly (bypassing the outcome→status derivation).
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("term-1")).await.unwrap();
        repo.record_decision(&decision("term-1", false))
            .await
            .unwrap();
        assert_eq!(
            repo.get("term-1").await.unwrap().unwrap().status,
            "approved"
        );

        repo.set_status("term-1", "elevated").await.unwrap();
        assert_eq!(
            repo.get("term-1").await.unwrap().unwrap().status,
            "elevated"
        );

        repo.create_or_update(&proposal("term-2")).await.unwrap();
        repo.set_status("term-2", "abandoned").await.unwrap();
        assert_eq!(
            repo.get("term-2").await.unwrap().unwrap().status,
            "abandoned"
        );

        // Unknown case id ⇒ no-op, not an error.
        repo.set_status("no-such-case", "elevated").await.unwrap();
    }

    #[test]
    fn status_mapping_matches_outcomes() {
        assert_eq!(status_for_outcome("approve"), "approved");
        assert_eq!(status_for_outcome("Accepted"), "approved");
        assert_eq!(status_for_outcome("reject"), "rejected");
        assert_eq!(status_for_outcome("rejected"), "rejected");
        assert_eq!(status_for_outcome("amend"), "reviewed");
    }

    // ---- ADR-2006: signed-event correlation, duplicates, lag, restart ------

    /// The signed event id survives the round trip, so a stored decision can be
    /// traced back to the request that produced it.
    #[tokio::test]
    async fn signed_event_id_round_trips() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-sig")).await.unwrap();
        repo.record_decision(&signed_decision("case-sig", "e".repeat(64).as_str()))
            .await
            .unwrap();

        let rows = repo.decisions_for("case-sig").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].decision_event_id.as_deref(),
            Some("e".repeat(64).as_str())
        );
        assert_eq!(rows[0].decision_created_at_s, Some(1_700_000_000));
    }

    /// The reproduced hazard: the relay re-delivers a decision after a
    /// reconnect. It must be recorded once, and the second call must return the
    /// same row id rather than a new one.
    #[tokio::test]
    async fn a_redelivered_signed_decision_is_recorded_once() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-dup")).await.unwrap();
        let d = signed_decision("case-dup", "f".repeat(64).as_str());

        let first = repo.record_decision(&d).await.unwrap();
        let second = repo.record_decision(&d).await.unwrap();
        assert_eq!(first, second, "redelivery must return the existing row");
        assert_eq!(
            repo.decisions_for("case-dup").await.unwrap().len(),
            1,
            "a re-delivered decision must not create a second audit row"
        );
    }

    /// Two genuinely distinct decisions on the same case, with the same action
    /// and responder, differ only by event id, which the old tuple-based
    /// correlation could not see: both can be rows. Only the first moves the
    /// case; the second may not move it again (independent review, finding 3).
    #[tokio::test]
    async fn distinct_signed_decisions_are_distinct_rows_and_only_the_first_moves_the_case() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-two")).await.unwrap();
        repo.record_decision(&signed_decision("case-two", "a".repeat(64).as_str()))
            .await
            .unwrap();
        let second = signed_decision("case-two", "b".repeat(64).as_str());
        match repo.record_decision(&second).await {
            Err(EnrichmentStoreError::CaseNotOpen { status, .. }) => assert_eq!(status, "approved"),
            other => panic!("a second decision moved a closed case: {other:?}"),
        }
        assert_eq!(repo.decisions_for("case-two").await.unwrap().len(), 1);
        repo.record_unapplied_decision(&second).await.unwrap();
        assert_eq!(repo.decisions_for("case-two").await.unwrap().len(), 2);
    }

    /// Every closed status refuses a decision that would move the case, and
    /// the refusal leaves no row behind.
    #[tokio::test]
    async fn a_decision_moves_only_a_pending_case() {
        let repo = temp_repo().await;
        for (i, status) in ["approved", "rejected", "reviewed", "applying", "elevating", "published", "expired", "abandoned"]
            .into_iter()
            .enumerate()
        {
            let case = format!("case-closed-{i}");
            let mut p = proposal(&case);
            p.status = status.into();
            repo.create_or_update(&p).await.unwrap();
            let d = signed_decision(&case, &format!("{i:064x}"));
            match repo.record_decision(&d).await {
                Err(EnrichmentStoreError::CaseNotOpen { status: s, .. }) => assert_eq!(s, status),
                other => panic!("{status}: {other:?}"),
            }
            assert!(repo.decisions_for(&case).await.unwrap().is_empty(), "{status}: row left");
            assert_eq!(repo.get(&case).await.unwrap().unwrap().status, status);
        }
        // A missing case is not open either.
        assert!(matches!(
            repo.record_decision(&signed_decision("case-none", &"9".repeat(64))).await,
            Err(EnrichmentStoreError::CaseNotOpen { .. }) | Err(EnrichmentStoreError::Database(_))
        ));
    }

    /// A signed decision dated before the newest signed decision recorded on
    /// the case is stale, even as a row that would not move the case.
    #[tokio::test]
    async fn a_signed_decision_older_than_a_recorded_one_is_stale() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-old")).await.unwrap();
        let mut newer = signed_decision("case-old", &"1".repeat(64));
        newer.decision_created_at_s = Some(2_000);
        repo.record_unapplied_decision(&newer).await.unwrap();
        let mut older = signed_decision("case-old", &"2".repeat(64));
        older.decision_created_at_s = Some(1_999);
        assert!(matches!(
            repo.record_decision(&older).await,
            Err(EnrichmentStoreError::StaleDecision(_))
        ));
        assert_eq!(repo.get("case-old").await.unwrap().unwrap().status, "pending");
        // The same instant is not older.
        let mut same = signed_decision("case-old", &"3".repeat(64));
        same.decision_created_at_s = Some(2_000);
        repo.record_decision(&same).await.unwrap();
    }

    /// Locally minted decisions carry no event id, so the partial unique index
    /// must not constrain them against each other.
    #[tokio::test]
    async fn local_decisions_without_an_event_id_are_not_deduplicated() {
        let repo = temp_repo().await;
        repo.create_or_update(&proposal("case-local"))
            .await
            .unwrap();
        repo.record_unapplied_decision(&decision("case-local", false))
            .await
            .unwrap();
        repo.record_unapplied_decision(&decision("case-local", false))
            .await
            .unwrap();

        assert_eq!(
            repo.decisions_for("case-local").await.unwrap().len(),
            2,
            "NULL event ids are not duplicates of one another"
        );
    }

    /// Restart: a store reopened from the same file still recognises a
    /// previously recorded signed decision, so a subscription that replays from
    /// "now" cannot double-record across a process boundary.
    #[tokio::test]
    async fn duplicate_suppression_survives_a_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "adr2006-reopen-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("enrichment.sqlite3");

        let d = signed_decision("case-restart", "c".repeat(64).as_str());
        let first_id = {
            let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
            repo.create_or_update(&proposal("case-restart"))
                .await
                .unwrap();
            repo.record_decision(&d).await.unwrap()
        };

        // Reopen — a fresh process seeing the same replayed event.
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        let second_id = repo.record_decision(&d).await.unwrap();
        assert_eq!(first_id, second_id, "the reopened store must recognise it");
        assert_eq!(repo.decisions_for("case-restart").await.unwrap().len(), 1);

        drop(repo);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A store created before ADR-2006 gains the column and the index on open,
    /// and then deduplicates correctly.
    #[tokio::test]
    async fn a_pre_adr_2006_store_is_migrated_on_open() {
        let dir = std::env::temp_dir().join(format!(
            "adr2006-migrate-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("enrichment.sqlite3");

        // Build a store, then drop the ADR-2006 column to simulate the old
        // schema. SQLite supports DROP COLUMN from 3.35.
        {
            let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
            repo.conn
                .call(|c| -> rusqlite::Result<_> {
                    c.execute_batch(
                        "DROP INDEX IF EXISTS enrichment_decision_event_idx;
                         ALTER TABLE enrichment_decisions DROP COLUMN decision_created_at_s;
                         ALTER TABLE enrichment_decisions DROP COLUMN decision_event_id;",
                    )?;
                    Ok(())
                })
                .await
                .unwrap();
        }

        // Reopening applies the additive migration.
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        repo.create_or_update(&proposal("case-mig")).await.unwrap();
        let d = signed_decision("case-mig", "d".repeat(64).as_str());
        let a = repo.record_decision(&d).await.unwrap();
        let b = repo.record_decision(&d).await.unwrap();
        assert_eq!(a, b, "the migrated store must deduplicate");
        assert_eq!(repo.decisions_for("case-mig").await.unwrap().len(), 1);

        drop(repo);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_pre_0008_store_gains_the_approver_label_columns_and_keeps_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enrichment.sqlite3");
        {
            let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
            repo.create_or_update(&proposal("case-old")).await.unwrap();
            repo.record_decision(&signed_decision("case-old", &"e".repeat(64)))
                .await
                .unwrap();
            repo.conn
                .call(|c| -> rusqlite::Result<_> {
                    c.execute_batch(
                        "DROP INDEX IF EXISTS enrichment_decision_no_human_idx;
                         ALTER TABLE enrichment_decisions DROP COLUMN approver_label;
                         ALTER TABLE enrichment_decisions DROP COLUMN no_human_signer;
                         ALTER TABLE enrichment_decisions DROP COLUMN request_signer;
                         DELETE FROM schema_migrations WHERE id = '0008_decision_approver_label';",
                    )
                })
                .await
                .unwrap();
        }
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        // The old row reads back unlabelled, not as a human's.
        let old = repo.decisions_for("case-old").await.unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].approver_label, None);
        assert!(!old[0].no_human_signer);
        // New rows carry the label, the mark and the proposal signer.
        repo.create_or_update(&proposal("case-new")).await.unwrap();
        let mut d = signed_decision("case-new", &"f".repeat(64));
        d.approver_label = Some("custodial".into());
        d.no_human_signer = true;
        d.request_signer = Some("a".repeat(64));
        repo.record_decision(&d).await.unwrap();
        let rows = repo.decisions_for("case-new").await.unwrap();
        assert_eq!(rows[0].approver_label.as_deref(), Some("custodial"));
        assert!(rows[0].no_human_signer);
        assert_eq!(
            rows[0].request_signer.as_deref(),
            Some("a".repeat(64).as_str())
        );
        let listed = repo.agent_only_signoffs().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].case_id, "case-new");
        let migrated: bool = repo
            .conn
            .call(|c| {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM schema_migrations
                                   WHERE id = '0008_decision_approver_label')",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert!(migrated);
        let provenance = repo.provenance_decisions_since(0).await.unwrap();
        let new = provenance.iter().find(|p| p.case_id == "case-new").unwrap();
        assert_eq!(new.approver_label.as_deref(), Some("custodial"));
        assert!(new.no_human_signer);
    }
}
