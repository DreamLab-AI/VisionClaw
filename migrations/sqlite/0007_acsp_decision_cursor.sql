-- 0007_acsp_decision_cursor — golden thread (2026-12-20).
--
-- The ACSP decision subscription used to start at "now", so a kind-31403 a
-- human signed while VisionClaw was down was never seen. This table keeps, per
-- subscription (the case-id prefix an actor listens on), the `created_at` and
-- id of the newest decision event processed. On start-up the subscription asks
-- the relay for events from that time less a small overlap, and de-duplicates
-- by event id (the dispatch journal and the unique index on
-- `enrichment_decisions.decision_event_id`).
--
-- Applies to the enrichment database (`data/enrichment.sqlite3`). The
-- authoritative embedded copy is `sqlite_enrichment_repository::CREATE_SCHEMA`
-- (self-bootstrapping, ADR-11 §D1); this file is the human-authoring source and
-- must be kept in step with it.

CREATE TABLE IF NOT EXISTS acsp_decision_cursor (
    subscription  TEXT    PRIMARY KEY,
    created_at_s  INTEGER NOT NULL,
    event_id      TEXT    NOT NULL,
    updated_at    INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0007_acsp_decision_cursor');
