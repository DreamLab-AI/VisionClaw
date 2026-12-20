-- 0008_decision_approver_label — owner rulings (2026-12-20).
--
-- "my key approves with stratum agent backup": the approver roster
-- (VISIONCLAW_DECISION_APPROVERS) labels each key `human` or `custodial` (a
-- key an agent holds on the owner's behalf). Every decision records the label
-- of the key that decided it, so a custodial decision is never shown as a
-- human's. "fine to have full agent signoff while in dev": a custodial key may,
-- where policy allows, approve a proposal signed by a custodial key or the
-- service's own agent key; such a decision has no human signer and is marked
-- so, and the partial index serves the list of them kept for review.
--
-- Applies to the enrichment database (`data/enrichment.sqlite3`). The
-- authoritative embedded copy is `sqlite_enrichment_repository::CREATE_SCHEMA`
-- plus `apply_additive_migrations` (SQLite cannot `ADD COLUMN IF NOT EXISTS`,
-- so the columns are added there behind a `PRAGMA table_info` check); this
-- file is the human-authoring source and must be kept in step with it.

ALTER TABLE enrichment_decisions ADD COLUMN approver_label TEXT;
ALTER TABLE enrichment_decisions ADD COLUMN no_human_signer INTEGER NOT NULL DEFAULT 0;
ALTER TABLE enrichment_decisions ADD COLUMN request_signer TEXT;

CREATE INDEX IF NOT EXISTS enrichment_decision_no_human_idx
    ON enrichment_decisions(decided_at_ms)
    WHERE no_human_signer = 1;

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0008_decision_approver_label');
