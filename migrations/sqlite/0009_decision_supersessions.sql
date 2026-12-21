-- 0009_decision_supersessions — independent review 2 (2026-12-21), finding 3.
--
-- The forum's governance contract lets the original signer of a decision, or
-- a human holding a strictly higher governance role, supersede it with a new
-- kind-31403 carrying an `e` tag marked `supersedes`. VisionClaw used to drop
-- such an event silently. It now records each verified supersession here: who
-- signed it, when, which recorded decision it supersedes, how its authority
-- was established (`original-signer`, or `forum-higher-role` for a different
-- roster key the forum relay admitted after its own role check), and what
-- VisionClaw did about it (`effect`):
--
--   application-stopped  the superseded approval had not been applied (case
--                        `approved`, nothing written back, no pull request);
--                        the case moved to `superseded` and nothing is applied;
--   pending-review       VisionClaw had already applied the superseded
--                        decision (or had refused what the forum now
--                        approves); nothing is undone, a human must review;
--   recorded             the outcome class is unchanged; nothing to stop.
--
-- Applies to the enrichment database (`data/enrichment.sqlite3`). The
-- authoritative embedded copy is `sqlite_enrichment_repository::CREATE_SCHEMA`;
-- this file is the human-authoring source and must be kept in step with it.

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
