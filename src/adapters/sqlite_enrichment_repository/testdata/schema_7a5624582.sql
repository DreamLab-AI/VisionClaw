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
