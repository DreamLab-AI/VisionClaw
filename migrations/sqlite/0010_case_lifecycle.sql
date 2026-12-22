-- 0010_case_lifecycle — independent review 3 (2026-12-21).
--
-- One durable state machine for a governance case
-- (`src/adapters/sqlite_enrichment_repository/lifecycle.rs`). Every change of
-- `enrichment_proposals.status` is one conditional UPDATE in a BEGIN IMMEDIATE
-- transaction and is logged here in the same transaction, with its cause, the
-- reason of a failure or refusal and its detail (the pull-request URL of
-- `elevating`, the decision event of a decision).
--
-- Applies to the enrichment database (`data/enrichment.sqlite3`). The
-- embedded copy in `CREATE_SCHEMA` is what runs; this file is the authoring
-- source. The two decision columns are added by `apply_additive_migrations`
-- (ALTER TABLE cannot say IF NOT EXISTS).

CREATE TABLE IF NOT EXISTS enrichment_case_transitions (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    case_id      TEXT    NOT NULL,
    from_status  TEXT,
    to_status    TEXT    NOT NULL,
    cause        TEXT    NOT NULL,
    reason       TEXT,
    detail       TEXT,
    at_ms        INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS enrichment_case_transition_idx
    ON enrichment_case_transitions(case_id, id);

-- Supersessions that could not be recorded on arrival: waiting for the
-- decision they name (`awaiting-target`), or verified and refused
-- (`refused`, with the reason).
CREATE TABLE IF NOT EXISTS enrichment_supersession_inbox (
    superseding_event_id TEXT    PRIMARY KEY,
    case_id              TEXT    NOT NULL,
    superseded_event_id  TEXT    NOT NULL,
    event_json           TEXT    NOT NULL,
    signed_at_s          INTEGER NOT NULL,
    received_at_ms       INTEGER NOT NULL,
    state                TEXT    NOT NULL,
    reason               TEXT
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS enrichment_supersession_inbox_case_idx
    ON enrichment_supersession_inbox(case_id, state);

-- ALTER TABLE enrichment_decisions ADD COLUMN decision_event_json TEXT;
-- ALTER TABLE enrichment_decisions ADD COLUMN forum_forward TEXT;

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0010_case_lifecycle');
