---
id: ADR-2110
title: Instrument the VisionClaw judgment surfaces against the augmentation conditions
date: 2026-09-14
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 4add2aef4c9961434e9402482869bdd2ac02be29
verified_paths: [src/services/intent_match.rs, src/services/kpi_compute.rs, src/actors/elevation_actor.rs, src/adapters/sqlite_kpi_repository.rs, src/adapters/sqlite_enrichment_repository.rs, src/handlers/broker_inbox_handler.rs, client/src/features/control-center/governance/brokerCaseQueue.ts, client/src/features/control-center/governance/AcspCaseQueue.tsx]
owner: jjohare
review_trigger: The forum half of EXP-AC-002/004/006 landing, or the first live case queue with real decided cases
repo: visionclaw
---

# ADR-2110 — Instrument the VisionClaw judgment surfaces against the augmentation conditions

> **Current state, 2026-12-21.** **The receipt named in the 2026-10-02 activation note cannot be collected.** That case sits on the agentbox-release-ops panel, and Agentbox was retired on 19 December 2026. Moving to `live` needs a new high-tier case decided by the owner on a panel that is running. `staged` is still right. This is a recommendation, applied under the owner's general instruction; the owner may reverse it.

## Context

The broker loop is cryptographically complete and semantically hollow
(PRD-augmentation-conditions). On the VisionClaw substrate specifically: the case
card showed a two-line clipped preview and published
`operator ${outcome} via control centre` as the human's reasoning; `AgentContext`
had a non-optional `confidence` so the elevation paths passed `0.5`, which the UI
then rendered as the agent's own judgement; the `ElevationActor` held open cases
only in a process-local `HashMap`, so a kind-31403 arriving after a restart was
dropped at the map miss; declared `intent` rode the wire but was never persisted,
so no comparison with the act was possible; HITL Precision was a hardcoded
`awaiting_data_source` stub; and the EL++ consistency gate's own rejections were
attributed to the human who opened the case.

## Decision

VisionClaw owns four things in the Augmentation Conditions context (DDD §8), and
implements them as follows.

**Intent persistence and matching (FR5.1–5.2).** `kpi_agent_events.intent` stores
the envelope's `intent` verbatim; `None` persists as `NULL` and is never
synthesised from `action_type_name`. `/api/trace` reports `intent` and a
three-valued `intent_match` from the pure `services::intent_match`. The rule is
exact, case-insensitive token containment over an operation and a target: **every
component the agent actually declared must be found, and at least one must have
been declared**. `null` means "no claim was made" and is never conflated with
`false`, "the claim did not hold". *(The brief summarised this as requiring both
components; the expectation text — "`false` when a declared target differs from
the recorded one" — is narrower, and the narrower reading is implemented, so an
operation-only intent is not failed for a claim it never made.)*

**HITL Precision (FR5.3).** Warranted ÷ decided over human-decided cases, one row
per case (its terminal decision), with the denominator always reported. Warranted
= outcome family ≠ requested-action family, or `amend`/`delegate`, or
`intent_match == false` on a trajectory the case owns. `value` is
`Option<f64>` and is `None` when `decided == 0` — a ratio over an empty
denominator is undefined and the dashboard says so. The `awaiting_data_source`
branch for this KPI is deleted.

**System actors are not humans (FR5.4, DDD invariant 8).** The gate's synthetic
rejection carries `system:whelk-gate` as its decider. Such rows are excluded from
the Trust Variance human-outcome series **and from both terms** of HITL
Precision, so a window of gate rejections reports no value rather than a
precision no human earned.

**Case recovery (FR4.5).** `OPEN_CASE_TTL` is 14 days, matching
`decision_elevation_actor`. Boot reconciliation runs before the first cycle:
durable `pending` rows rehydrate into the working set, and anything past the TTL
is closed with a kind-31404 `elevation_expired` receipt plus a terminal durable
status that is not conditional on the receipt publishing. A row with no draft is
never rehydrated — fabricating one would commit text no agent authored.
*Amended 2026-12-26:* cases carry only what everybody may see. An open case from before
that rule is closed at boot and its concept is proposed anew. A case past the TTL that the
forum may not have gets no receipt unless its text can be shown to be for everybody.

**The rationale gate runs on the server (FR2.2).** A client-side gate is a
courtesy, not a rule. `apply_decision` — the one core both the service route
(`X-Agent-Key`) and the operator route (power-user session) funnel through —
refuses with **HTTP 422** and a structured `rationale_required` body any
`approve`/`reject`/`amend`/`delegate` on a `high`/`critical` case whose reasoning
is absent or under 20 trimmed characters, before anything is minted or persisted.
It **refuses; it never fills the rationale in** — `check_rationale` returns
`Result<(), RationaleRejection>`, so it is structurally incapable of supplying
the text it demands, and the 422 body carries no `reasoning` field. `low`,
`medium` and untiered stay optional. The tier consulted is the tier recorded on
the case (`risk_tier` or `tier` in its proposal body): the agent's *declared*
tier, never the forum's `effective_tier`, which VisionClaw does not receive
(follow-on 5). The Whelk gate is unaffected: it writes through `record_decision`
directly, so a system actor is never asked for a human rationale.

**Non-vacuous decision surface (FR2.3–2.4, FR6.5).** The case card renders the
full proposal payload pretty-printed and unclipped, with proposal URN, reasoning
summary, reasoning hash and generation provenance each shown only when present.
The human types their own rationale and that text is published byte-for-byte;
nothing is published when they typed nothing. On `high`/`critical` the decision
is disabled below 20 trimmed characters. The agent's self-assessment renders
BELOW the controls, where it cannot anchor the reviewer. `AgentContext.confidence`
is `Option<f32>`, so absence is representable and renders as absence. The queue
sorts oldest first and badges each case's age.

## Consequences

- HITL Precision and Trust Variance become comparable across windows for the
  first time, because the series they read is now human-only.
- Three status values now appear on the KPI summary: `computed`,
  `awaiting_data_source` (Mesh Velocity only) and `no_decided_cases`. A dashboard
  that switches on `status == "computed"` handles the third correctly by
  rendering no value, which is the intent.
- `AgentContext.confidence` is a breaking change for any out-of-tree constructor;
  all three in-tree ones are updated and the single reader prints
  "not reported" for absence.
- A reviewer on a `high` case cannot decide without typing 20 characters, and
  neither can any other caller: both decide routes enforce it. An integration
  that posted a tiered decision with no rationale now receives a 422 where it
  previously received a 200 — a deliberate break, and the reason for it is in
  the response body.
- `decisions_since` now returns `KpiDecisionRow` rather than a tuple. One caller.
- Correlating a trajectory to a case still rests on the case id appearing in
  agent-supplied URNs. The match is now segment-delimited, closing the
  cross-case attribution deepsec raised, but an explicit `case_id` column on the
  trajectory row would be better.

### Follow-on work (open, not closed by this ADR)

1. ~~The rationale gate is client-side.~~ **Closed** — the gate now runs on
   `apply_decision`, so both routes enforce it (nine tests). What remains is
   narrower and is folded into follow-on 5 below: the gate reads the *declared*
   tier, because FR3's effective tier has not landed.
2. `elevation_actor`'s approve path trusts relay-side admission of a kind-31403
   and holds no in-process admin allowlist before spending a GitHub write token
   (deepsec `acl-check`, MEDIUM). Pre-existing, identical to the finding standing
   against `decision_elevation_actor`; not widened here.
3. Expiry idempotency across repeated boots is structural (the `expired` status
   removes the row from the scan), not tested.
4. The forum halves of EXP-AC-002, EXP-AC-004 and EXP-AC-006 are open. This ADR
   closes only the VisionClaw clauses.
5. *Closed for elevations on 2026-12-26: see the last amendment.* The server rationale gate reads the case's *declared* `risk_tier`, so an agent
   that under-declares its own tier escapes it. *Restated 2026-10-02 after
   tracing the data path; the earlier text assumed the forum's tier would arrive
   on the case row.* It will not arrive there unaided:
   - VisionClaw does not ingest forum cases. Every case row is opened locally by
     `ElevationActor` (`pending_proposal`), `DecisionElevationStore::open_case`,
     or the first-contact stub in `apply_decision`, and VisionClaw publishes the
     31402. The agentbox broker bridge reads cases *from* VisionClaw
     (`/api/broker/cases`) and proxies decisions back; it brings none in.
   - None of those writers records a tier, and VisionClaw's 31400
     (`ElevationActor::panel_definition`) and 31402 (`build_action_request`: `d`,
     `priority`, `category`, `subject-*`, `title`) carry no `risk-tier` tag, no
     `risk_tier` in content and no `tp-*` triple. So in-tree the gate finds no
     tier and never fires; it bites only on a row whose body names one.
   - The forum's `effective_tier` (ADR-2011, migration 0006) lives in the relay's
     D1 `broker_cases` row, served by the auth worker at
     `GET /api/governance/cases/:id` (NIP-98, any signer); it cannot ride on the
     signed 31402. For a VisionClaw case it folds to the advertised default,
     `ESCALATION_DEFAULT_TIER = "medium"`, because nothing is declared: below
     both rationale thresholds, so the relay's own FR2.2 gate on the 31403 does
     not fire either.
   Closing this is a declaration, not a read: the operator declares the
   task-property triple on VisionClaw's panels (a policy choice that belongs to
   the owner), after which the relay computes a real tier. Mirroring that tier
   onto the case row (a NIP-98 read of the auth worker, or computing it locally
   with `nostr_bbs_core::governance::effective_tier`, published in
   1.0.0-beta.12) is then a small change in which the gate takes the higher of
   the declared and effective tiers. Until the triple is declared, that read
   would return `medium` for every case and change nothing.
6. `apply_decision` has three entry points with divergent authorisation — the
   service route (`X-Agent-Key`), the operator route (`power_user()`) and
   `/api/ingest/writeback` (the `RbacGate` default). The rationale gate now
   applies uniformly to all three because it lives in the shared core, but the
   authorisation asymmetry is untouched (deepsec `acl-check`, MEDIUM,
   pre-existing).
7. `record_decision` accepts `broker_pubkey` from the request body on a syntactic
   hex check alone — no signature binds the caller to that key, yet it becomes
   `owner_did` and drives an owner-scoped Oxigraph write (deepsec
   `other-provenance-forgery`, MEDIUM, pre-existing).
8. ~~`intent_match` compares declared targets by substring.~~ **Closed** at
   `verified_commit` — raised by the EXP-AC-005 auditor, which found that a
   declared `urn:kg:node-7` matched a recorded `urn:kg:node-70` and so let an
   agent's divergence from its own declaration score as compliant. The segment
   rule this ADR had applied to case correlation was, as the auditor observed,
   already the right pattern and simply not applied here; it now lives in one
   shared helper (`intent_match::urn_names_segment`) that `urn_names_case`
   delegates to, so the two cannot drift apart. Operation matching deliberately
   keeps containment — `update` is a genuine part of `graph_update` — so the
   rule is split, not uniformly tightened.
9. ~~The client and server rationale gates count different units.~~ **Closed**
   at `verified_commit` — raised by the EXP-AC-002 auditor: the client counted
   UTF-16 code units (`String.length`) and the server Unicode scalars
   (`chars()`), so ten astral characters enabled the publish button and
   collected a 422. The client now counts scalars. What remains open is the
   coupling itself: the two `MIN_RATIONALE_CHARS` constants are held equal by a
   comment and a test on each side, not by a shared artefact, so a change to the
   server's value alone would pass both suites and re-open the divergence in the
   other direction.

## Verification

At `verified_commit`, on the non-GPU feature set — the default set includes CUDA
`gpu`, which cannot link in this container; **no GPU-gated code is touched**:

```
$ cargo test --lib --no-default-features \
    --features ontology,persistence-oxigraph,solid-pod-embed
test result: ok. 1418 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out

$ cargo clippy --lib --no-default-features \
    --features ontology,persistence-oxigraph,solid-pod-embed
exit 0 — warning count identical to the `main` baseline (770), i.e. no new lints

$ cd client && ./node_modules/.bin/vitest run src/features/control-center/governance/
 Test Files  2 passed (2)
      Tests  24 passed (24)

$ ./node_modules/.bin/eslint src/features/control-center/governance --ext ts,tsx
(clean, exit 0)

$ ./node_modules/.bin/tsc --noEmit -p tsconfig.json
0 errors

$ .claude/skills/build-with-quality/scripts/deepsec-gate.sh --diff main
deepsec-gate: PASS — 7 finding(s) {CRITICAL:0, HIGH:0, MEDIUM:5, HIGH_BUG:1, BUG:1, LOW:0},
0 at/above HIGH; exit 0
receipt .deepsec-gate/reports/20260914T152023Z/receipt.json

# re-run after the server-side rationale gate
$ .claude/skills/build-with-quality/scripts/deepsec-gate.sh --diff main
deepsec-gate: PASS — 20 finding(s) {CRITICAL:0, HIGH:0, MEDIUM:16, HIGH_BUG:1, BUG:3, LOW:0},
0 at/above HIGH; exit 0
receipt .deepsec-gate/reports/20260914T154635Z/receipt.json
```

Both receipts are copied into `.claude/evidence/` because `.deepsec-gate/reports`
is gitignored. The second run analysed a wider slice of the diff and raised more
findings; none is at or above HIGH, and the two standing against the decide
handler are pre-existing (follow-ons 6 and 7).

The run's one finding in new code — an unbounded substring correlation between
cases and trajectories over agent-controlled URNs — was fixed before commit
(`urn_names_case`, segment-delimited, two regression tests). The rest are
pre-existing or out of scope, itemised in the evidence files.

Per-expectation evidence with commands, trimmed raw output and per-clause
verdicts: `.claude/evidence/EXP-AC-{002,004,005,006}.evidence.md`. Each carries a
scope note naming the clauses it does **not** cover.

### Iteration after audit

`verified_commit` moved from `4a9a3e06` to `b2baa2d1` after independent audits of
EXP-AC-002 and EXP-AC-005 each found a real counter-example in code this ADR had
recorded as verified (follow-ons 8 and 9 above). Both were the same class of
defect — a comparison measured in a unit its authority does not use: bytes-as-
substrings where the domain is `:`-delimited segments, and UTF-16 code units
where the server counts Unicode scalars. Neither was caught by the producer's
own tests because both suites exercised only exact matches and wholly-differing
values, never the adjacent cases (`node-7`/`node-70`, a non-BMP character) where
the unit mismatch becomes visible.

Each fix landed test-first, failing at exactly the counter-example the auditor
named; the raw failing and passing output is in the `## Iteration after audit`
sections of `.claude/evidence/EXP-AC-{002,005}.evidence.md`. Clippy on the two
touched Rust modules reports nothing; the warning count is unchanged from the
`main` baseline.

`activation_status: inactive` — nothing here is deployed. No launch, build or
docker command was run; every claim above is unit-level, from a working tree.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `b2baa2d16`:** `src/services/intent_match.rs`,
`src/services/kpi_compute.rs`, `src/actors/elevation_actor.rs` and
`src/adapters/sqlite_enrichment_repository.rs` — all four are `cargo fmt --all`
output in the CI-repair commit and nothing else. Verified, not assumed: the
whole range is that one commit, whose Rust hunks are rustfmt reflow (expression
wrapping, multi-line test tuples, trailing commas); no identifier, literal or
control-flow edge changed.

**Decision unaffected.** `verified_commit` moved to the CI-repair commit so the
staleness gate stops firing on a formatting-only diff.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/actors/elevation_actor.rs` drafts frontier-concept Class pages as frontmatter-only OKF pages (`type: Class`, `resource`, `status: draft`, a `generated` stamp, `related-to` wikilinks) under `knowledge/pages/` instead of a `json-ld` fence under `mainKnowledgeGraph/pages/` (ADR-2112); `src/handlers/broker_inbox_handler.rs` updated the same path in two test fixtures. The six other governed paths are unchanged.

**Decision unaffected.** The augmentation conditions this record governs — optional confidence, boot reconciliation, the expiry receipt — are untouched; what changed is the on-disk shape of the page an approved elevation drafts, which is ADR-2112's decision. `verified_commit` moved to the CI-repair commit.

## Activation readiness — 2026-10-02 at 7d3ea2edb

Recorded for the activation step; `activation_status` stays `inactive` until the
acceptance run below passes on a live stack.

**The dev stack is not running.** No `visionclaw_container` exists. The newest
image, `ar-ai-knowledge-graph-visionclaw:latest` (`028a067537d6`), was built
2026-09-30T19:08:52Z with no commit label.

**`./scripts/launch.sh up dev` is sufficient; `rebuild dev` is not needed.** The
dev image carries no source: `src/`, `crates/`, `Cargo.toml`, `Cargo.lock` and
`build.rs` are bind-mounted (`docker-compose.unified.yml`, visionclaw
`volumes:`), and `rust-backend-wrapper.sh` recompiles at start. Of the files
`needs_image_rebuild` treats as image-critical (`Dockerfile.unified`,
`Dockerfile.production`, `client/package.json`, `client/package-lock.json`),
none has changed since the image was built: they were last touched on 22 and 9
September, and `git log --since` the build time names none of them. Root
`Cargo.toml` and `Cargo.lock` were last changed on 25 September. The changes
since the build are crate source (`crates/vault*` in `805219679`, which drops a
feature flag and leaves the lockfile alone, and an adapter in `7b6330608`),
which the wrapper compiles, and `nginx.dev.conf` (`648c9c442`), a config-tier
file that `up dev` hot-patches into the container. The ADR-2110 code itself has
been on `main` since 14 September.

**Acceptance.** Once the stack is up, `scripts/activation/adr-2110-check.sh`
checks every clause this record governs against the live endpoints:

- the binary is newer than every mounted source file;
- `/api/trace` echoes a declared intent verbatim and scores it, including the
  `node-7`/`node-70` counter-example and an absent intent;
- the HITL Precision tile reports a denominator;
- `/api/broker/inbox` serves a `high` case with a null confidence;
- an absent, short or whitespace-padded rationale gets a 422
  `rationale_required` with nothing persisted;
- `rust.log` shows the ElevationActor's boot reconciliation.

It seeds its own labelled fixtures, removes them afterwards, and writes a dated
receipt to `.claude/evidence/activation/`. Any probe that cannot run fails the
whole check. The run does not cover the owner's live high-tier 31403 (cycle exit
test item 4). Per follow-on 5, no VisionClaw case is high-tier on the forum
today, so that event needs either a declared triple or a case that is not
VisionClaw's.

## Activation — 2026-10-02 at 3fd97572a

`scripts/activation/adr-2110-check.sh` ran against the dev stack launched by the
owner at 17:46Z (binary newer than every mounted source) and passed all six
checks: `static_no_fabricated_rationale`, `binding`, `trace_intent`,
`hitl_precision`, `broker_rationale_gate`, `elevation_boot_reconciliation`.
Receipt: `.claude/evidence/activation/ADR-2110-20261002T174806Z.json`.

`activation_status` moves `inactive` → `staged`: every clause is live on the
running stack, but the HITL Precision window still holds no human-decided case,
and the owner's live high-tier 31403 (cycle exit item 4) has not happened. It
moves to `live` on that receipt. The high-tier case for it is
`solid-pod-rs-1.0.0-beta.1-release-20261002` on the agentbox-release-ops panel,
raised 2026-10-02 (owner decision Q7).

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` changes only how `src/actors/elevation_actor.rs` obtains its panel secret, at `:199-206`. It now goes through `services::acsp::key_file::load_panel_secret`, so a 0600 key file named by `ACSP_PANEL_NOSTR_KEY_FILE` wins over the inline env value, and an unusable file disables the actor with a logged error. Case handling, the approve path and the relay-admission trust noted in Consequences item 2 are unchanged. The other seven governed paths are unchanged. The decision holds. Tests: `--lib elevation` 62 pass.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/actors/elevation_actor.rs`: a test helper builds `Node` with a struct literal; `src/adapters/sqlite_enrichment_repository.rs`: a `RawProposalRow` alias for the row tuple; `src/adapters/sqlite_kpi_repository.rs`: a doc comment rewrapped so a `+` no longer renders as a bullet. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-checked at b4a175412 (2026-10-19)

**Holds.** The only governed changes since f6a502e47 are two path-layout edits: `src/actors/elevation_actor.rs` drafts frontier-concept pages to `KNOWLEDGE_VAULT_DIR` (`knowledge/<Title>.md`, `decision_elevation.rs:55`) instead of `knowledge/pages/`, and `broker_inbox_handler.rs` test fixtures follow (that is the ADR-2112 corpus layout, not this decision). Every clause was opened in the code at HEAD:
- **FR5.1-5.2:** `kpi_agent_events.intent` is nullable `TEXT` (`sqlite_kpi_repository.rs:76`, migration `0006` at `:115`); `intent_match` at `src/services/intent_match.rs:221` with whole-segment target matching (`urn_names_segment`, `:163`) and containment for operations (`:186`); `kpi_compute::urn_names_case` delegates to it (`:244`).
- **FR5.3-5.4:** the `no_decided_cases` status carries no value (`kpi_compute.rs:553-558`); `SYSTEM_WHELK_GATE` (`:140`) is excluded as a system actor (`:145`); the gate's synthetic rejection carries it as its responder (`elevation_actor.rs:1506-1515`).
- **FR4.5:** `OPEN_CASE_TTL` 14 days (`elevation_actor.rs:68`), `EXPIRED_STATUS` `elevation_expired` (`:70`), `recovered_case` refuses a row with no draft (`:973`), `plan_elevation_reconciliation` with an exclusive boundary (`:1009`).
- **FR2.2:** `check_rationale` returns `Result<(), RationaleRejection>` (`enrichment_proposals_handler.rs:396`), `MIN_RATIONALE_CHARS` is 20 (`:320`), the code is `rationale_required` (`:324`), and `apply_decision` (`:473`) calls it at `:510`. The client constant is `brokerCaseQueue.ts:186` and the queue sorts oldest first at `:233`.
- **FR2.3-2.4:** `AgentContext.confidence` is `Option<f32>` (`crates/visionclaw-domain/src/types/ontology_tools.rs:220`, `crates/visionclaw-ontology/src/types/ontology_tools.rs:414`).
- **Follow-on 5 still stands:** `elevation_actor.rs` writes no `risk-tier` tag or tier on its 31400/31402 or case rows.

Re-verified 2026-10-30 at c75004696: `src/handlers/broker_inbox_handler.rs` gains the opt-in System One typed-decision client `crates/visionclaw-jev` (a457c0d52, 2c2236725; enabled by the Compose master flag under ADR-2148 and its 2026-10-30 amendment): `BrokerCase` has an optional `jev` triage key (`skip_serializing_if`), and `assemble_inbox` orders annotated pending/claimed cases by triage priority within the slots they already occupy. With the flag off or any fallback the projection is the pre-change one. The record's commitments (intent persisted verbatim, optional confidence never synthesised, boot reconciliation, expiry receipt) are untouched: the Jev annotation is a separate advisory key and the signed-decision and receipt paths do not read it. Drift note: the Compose default now enables this triage with cloud routing allowed (ADR-2148 amendment), so proposal content (target path, change text, rationale, source excerpt) reaches the System One backend, and the inbox order of pending cases is machine-influenced. The decision holds.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `c75004696`:
- `src/handlers/broker_inbox_handler.rs`, `bd170e81a` only (`cargo fmt --all`). With whitespace and trailing commas stripped, the file is byte-identical at both commits.
- `client/src/features/control-center/governance/AcspCaseQueue.tsx` (`688622b6e`, `417476ec2`, ADR-2189 dock). The case queue is no longer a fixed bottom-left overlay; it is a corner chip (`data-corner-item="governance"`), and its button reads **Governance**, not **ACSP**. Behaviour and data source are unchanged.

**Decision unaffected.** Re-run: `git diff c75004696..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

Re-verified 2026-11-17 at c143ef890: `elevation_actor.rs` (a forum-contract test only) and `sqlite_enrichment_repository.rs` (a read-only `committed_writebacks` query for the regenerate replay); this record makes no claim about it.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff c143ef890..b188b0397 -- src/actors/elevation_actor.rs src/adapters/sqlite_enrichment_repository.rs src/adapters/sqlite_kpi_repository.rs`. `elevation_actor.rs` adds `provenance: None` to one test fixture `Edge`. The two repositories change only for the `rusqlite` 0.43 / `tokio-rusqlite` 0.10 upgrade (closure return type, generic `map_db_err`); no query, schema or constraint changes. Decision holds.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff b188b0397..7da4c1798` over the governed paths). `src/actors/elevation_actor.rs`: one `vault::parse` call gains `Rules::PublicFlag` and a comment (an elevated draft is a knowledge page); the drafting code is unchanged. Read the diff; not run.

## Re-verification — 2026-12-20 (`94038d579`)

Governed changes in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) close two of this record's open items. **Item 6** (three entry points with divergent authorisation): `/api/ingest/writeback` now requires an authenticated caller at Admin or Owner (the operator route's level) and attributes only to that caller, refusing a disagreeing `approvedBy` with 409; the two decide routes keep their gates. **Item 7** (`broker_pubkey` from the body on a syntactic check): closed. A decision is attributed only when it carries a signed kind-31403 that verifies with `nostr-bbs-core`, binds to the signed kind-31402 and to the stored case, is not signed by the 31402's signer and is signed by a key on `VISIONCLAW_DECISION_APPROVERS` (default empty); otherwise it is recorded unattributed and writes nothing back. `src/adapters/sqlite_enrichment_repository.rs` gains `record_decision_once`, so a replayed signed decision records and writes nothing; `src/actors/elevation_actor.rs` stores the opening request's id on the case. The rationale gate applies unchanged, to the signed reasoning. Checked by `cargo test --lib -- signed_decision enrichment_proposals ingest_writeback acsp elevation` (171 passed).

## Amendment — 2026-12-20, rationale gate on signed decisions (`4b8695cb7`)

The FR2.2 gate now also runs on the forum's own terms. A signed kind-31403 is refused (`422 rationale_required`) when the request it answers has a high or critical effective tier, computed by `nostr_bbs_core::governance::effective_tier` from the request's `risk-tier` and `tp-*` tags, and the decision's reasoning fails `check_rationale` (`src/services/signed_decision.rs`). The control centre enforces the same rule in the event builder, counting trimmed Unicode scalars against the contract's `min_human_rationale_chars` (20, checked against the vendored contract manifest in tests), and says on the card what is missing. The headset no longer sends a template rationale. The scope note above, that the forum's effective tier is not received, is therefore met for signed decisions; for unsigned ones the declared-tier gate is unchanged.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): the judgment surfaces gain the approver label (`human`/`custodial`) and a no-human-signer mark on every decision (`sqlite_enrichment_repository.rs`, migration 0008; `elevation_actor.rs`), two read routes in the broker scope (`broker_inbox_handler.rs`: case history and agent-only sign-offs), and in `AcspCaseQueue.tsx` a per-case History disclosure and an "Agent-only sign-offs" view. These add to the instrumented surfaces; none removes one. KPI reads do not carry the label yet (ADR-2233). The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/services/kpi_compute.rs` and `src/adapters/sqlite_enrichment_repository.rs` (`88f218fce`): the KPI reads carry the approver label, and every decision-derived KPI counts human, custodial, no-human-signer, unlabelled and gate decisions apart. HITL Precision and Trust Variance now count human-labelled decisions only; unlabelled rows, which they used to count as human, are reported apart. The KPI definitions are otherwise unchanged; the split is additive on each tile and in each snapshot's lineage.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/adapters/sqlite_enrichment_repository.rs` (`6913b069b`): a decision moves a case only from `pending`, and a signed decision older than one recorded on the case is refused; a case therefore counts one terminal decision in the HITL reads.
- `src/services/kpi_compute.rs` (`eec89ba15`): a new signer class, `unsigned_administrative`, for ingest write-backs; it is never counted as human review.
- `src/actors/elevation_actor.rs` (`dfc130782`): no pull request when the approval is not recorded.
- `client/src/features/control-center/governance/AcspCaseQueue.tsx` (`e45ce38eb`): history rows show unsigned administrative writes and unverified rows as such.
- Each makes the augmentation measures stricter; none changes what they measure.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs`, `src/adapters/sqlite_enrichment_repository.rs`, `src/handlers/broker_inbox_handler.rs`, `client/src/features/control-center/governance/AcspCaseQueue.tsx` (`75ff68f60`, `2d60c56ee`): cases gain the status `superseded`, a supersession record and `GET /api/broker/decisions/superseded`, shown as the control centre's "Superseded" view; the agent-only view shows the effective policy. The judgment surfaces this record instruments still report the same signals.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`54c63b4d7`)

Governed change in `7a5624582..54c63b4d7` (branch `fix/golden-thread-2026-12-20`, one state machine for an elevation case after an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs`, `src/adapters/sqlite_enrichment_repository.rs` (state machine in `lifecycle.rs`), `src/handlers/broker_inbox_handler.rs`: case statuses move only through the state machine and two broker routes are added. The judgment surfaces this decision instruments (decision rows, approver labels, KPI reads, the broker queue) keep their columns and reads; the gate's refusal is still an unattributed `system:whelk-gate` row, now recorded beside the human approval. The control-centre files it governs (`AcspCaseQueue.tsx`, `brokerCaseQueue.ts`) gain a case-lifecycle tab and the case's state in its history (`54c63b4d7`); `brokerCaseQueue.ts` is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `scripts/activation/adr-2110-check.py` (`b5877b087`): the broker probe no longer seeds a case into the live `enrichment.sqlite3` or deletes rows from it, because only the case state machine writes those tables (independent review, L3). It uses a pending `high`/`critical`-tier case the inbox already serves, posts unsigned recommendations without a rationale (each must be refused 422), and reads the case history route before and after to show nothing was recorded. With no such case it fails as "not exercised" instead of seeding one. The other probes are unchanged. This amends "It seeds its own labelled fixtures" above for the broker probe only.
- `src/actors/elevation_actor.rs`, `src/adapters/sqlite_enrichment_repository.rs`, `client/src/features/control-center/governance/AcspCaseQueue.tsx` (`e673cf23c`, `7f7a147de`): the claim and the retry require the approval to be in force, boot reconciliation runs before any drive, and the control centre offers Retry only when the server allows it. The judgment surfaces this record instruments keep their columns and reads.

**Not checked clause by clause** (corrected 2026-12-26). Not run: the probe itself (it needs the dev container and a live server).

## Re-verification — 2026-12-21 (`1c2640eda`)

Governed change in `ed5a5dcea..1c2640eda` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs` (`d3c1d94e5`, `1c2640eda`): boot reconciliation and the expiry receipt are kept and extended. A pending case past the TTL now also expires in the running process on the 600 s cycle, by the same rule and with the same `elevation_expired` receipt (one function shared with boot, `case_application::expire_stale_pending`). Boot reconciliation that cannot read the store is retried after a back-off (2 s doubling to 5 minutes), and the actor claims, applies and cycles nothing until one succeeds; before, the failure was logged and the actor drove anyway. A pending case whose request the relay has not confirmed no longer counts against the open-case budget and is re-checked each cycle.
- `src/adapters/sqlite_enrichment_repository.rs` (`d1788cb06`): a new store error, `SecondSuccessor`, for a second supersession of one decision. The judgment surfaces this record instruments keep their columns and reads.

The decision holds; the expiry commitment is now met while the server runs, not only at boot. Not run: the probe itself (it needs the dev container and a live server).

## Re-verification — 2026-12-21 (`937e89d51`)

Governed change in `1c2640eda..937e89d51` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs` (`270daaa2d`, `24fcd98a8`): a pending case whose request the relay has not confirmed counts against the open-case budget again, and closes `publish_failed` only after 60 minutes and at least six relay checks, with the same `elevation_expired` receipt an expired case gets; the decision subscription starts after boot reconciliation has succeeded.
- `src/adapters/sqlite_enrichment_repository.rs` (`81cca7911`): a row whose body cannot be read is skipped by the prefix read and listed, instead of failing the read.
- `client/src/features/control-center/governance/AcspCaseQueue.tsx` (`270daaa2d`): the case detail shows an unconfirmed request (reason, since, checks); the lifecycle view lists unconfirmed requests and unreadable rows.

The judgment surfaces this record instruments keep their columns and reads. The decision holds. Not run: the probe itself (it needs the dev container and a live server).

## Re-verification — 2026-12-21 (`3fd54f7dd`)

Governed change in `937e89d51..3fd54f7dd` to `src/actors/elevation_actor.rs` (an independent review; ADR-2233 note of the same date): the boot `Reconcile` handler waits for the relay intake's catch-up of missed decisions before the drive gate opens, and the decision subscription is started there. The judgment surfaces this record instruments keep their columns and reads. The decision holds. Not run: the probe itself (it needs the dev container and a live server).

## Re-verification — 2026-12-21 (`9c55d0fc4`)

Governed change in `3fd54f7dd..9c55d0fc4` to `src/actors/elevation_actor.rs` (an independent review; ADR-2233 note of the same date): the boot gate no longer waits for the relay catch-up, the drive retries cases the forum did not confirm, `apply_case` asks the forum before the pull request, and the merge poll re-checks open pull requests with the forum. The judgment surfaces this record instruments keep their columns and reads. The decision holds. Not run: the probe itself (it needs the dev container and a live server).

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `src/actors/elevation_actor.rs` changes the drive (it claims nothing while the forum's configuration fault stands), records a "confirmed by API only" note when opening a pull request, and guards the merge poll against overlapping runs. The augmentation instrumentation this record decides is untouched. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `1d2f92230..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `sqlite_enrichment_repository.rs`: one test was added (ADR-2006); no other line changed.

The recorded judgment fields are untouched. The decision holds.

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `src/adapters/sqlite_enrichment_repository.rs` declares and re-exports the approval rule of a case; `status_for_outcome`, `requested_action_of` and the reads behind the KPIs are unchanged. The instrumentation is untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `ed35652a5..94ec690d8`:

- `src/adapters/sqlite_enrichment_repository.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/actors/elevation_actor.rs`: a transcript now names its speaker, a spoken reply goes to that user only, and speech may neither open nor rank a case (`src/services/voice_authority.rs`). Intent, precision and the KPI records are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `94ec690d8..fc5075037`:

- `src/actors/elevation_actor.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it; comments, and example names in one test, only; formatting only; comments only.
- `src/adapters/sqlite_enrichment_repository.rs`: formatting only; comments only.
- `src/handlers/broker_inbox_handler.rs`: comments only.
- `src/services/kpi_compute.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`04e751249`)

`kpi_compute.rs`: a summary is computed and saved at most once in five minutes, and reads in between get the last one; the definitions of the measures are unchanged. `broker_inbox_handler.rs`: one more read route, `GET /decisions/unsigned-writes`. `/api/trace` reports the same fields but now needs a power user, and the activation check signs its requests. The decision holds. Checked by reading the diff.

## Re-verified 2026-12-24 (`2faff63d8`, half-written work at sign-out)

`AcspCaseQueue.tsx`: a case with a reason typed but not sent is reported, without its words, as unsaved work when the person signs out. What is shown, signed and sent for a decision is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/handlers/broker_inbox_handler.rs` leaves links to pages the reader may not see out of the excerpt of the source page, and the excerpt itself when the graph cannot be read. The proposal, its reasons and the decision path are as before. The same rule now also hides classes the ontology only names by a hidden page.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b9c407c9c`, Every SQLite store waits for who writes to its new file)

A file that is not in WAL mode yet, while another connection writes to it, refused the switch at once: SQLite
does not ask the busy handler there, whatever the timeout. Two parts that open a new store together could
meet that. All five stores now set the wait and try the switch again through one helper, for ten seconds at
most. The tests hold the lock from a second connection; without the cure both fail.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b8f6cae05`, fix(client): the corner panels open above the dock)

KPIs, Status, Governance and Headset signer lay on the dock's controls and moved the other chips. All six
now share CornerPanel, one is open per side, and the KPIs say when they could not be loaded.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`f4be20865`, fix(client): a corner panel that gives way keeps what was typed)

From the review of 339843958: the reason for a decision was lost, the left panels covered the settings, and
in a narrow window panel and legend left the screen.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`a16131db8`, fix(client): what the review of the sign-in card found)

The key form stays open when an extension is found late, the texts say what is true, and an extension that does not answer no longer blocks the key.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`fc096c60d`, fix(store): a KPI database of the first version opens again)

The schema script made an index on agent_did before the migration added that column. The index is made with the columns now, as in the decisions store.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 13 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

16 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Risk and confidence also stand above the controls, in the list of the proposal's fields (`AcspCaseQueue.tsx:691`, `:716`). (VC-REVIEW-CARD-SCORES)
- HITL Precision reads each case's newest decision row, not its closing one, so a later recommendation can take its place. (VC-HITL-PRECISION-ROWS)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- FR5.1: kpi_agent_events.intent stores the envelope intent verbatim; None persists as NULL, never synthesised (`src/services/kpi_compute.rs:872-907`, `src/adapters/sqlite_kpi_repository.rs:77`)
- FR5.2: /api/trace reports intent and a three-valued intent_match; every declared component must be found and at least one declared; null is never false (`src/services/provenance_trace.rs:206-211`, `src/services/intent_match.rs:221-250`)
- Follow-on 8 amendment: targets match on whole :// segments, operations by containment, with one shared helper for case correlation (`src/services/intent_match.rs:163-175`, `src/services/kpi_compute.rs:416-418`)
- FR5.4 / invariant 8, as amended 2026-12-20: gate decisions carry system:whelk-gate and are excluded from Trust Variance and both HITL terms; only human-labelled decisions count, the other signer … (`src/services/kpi_compute.rs:142-149`, `src/actors/elevation_actor.rs:1952-1973`)
- FR4.5 as amended 2026-12-21: 14-day OPEN_CASE_TTL matching decision_elevation_actor; boot reconciliation precedes any cycle and is retried on failure; stale cases also expire on the running cycle; … (`src/actors/elevation_actor.rs:76`, `src/actors/decision_elevation_actor.rs:78`)
- FR4.5: a row with no draft is never rehydrated (`src/actors/elevation_actor.rs:1085-1110`)
- FR2.2: the shared decide core refuses with 422 rationale_required any approve/reject/amend/delegate on a high/critical case with under 20 trimmed characters, before anything is persisted; it never … **But:** an approval worded `promote` is not covered (VC-PROMOTE-WITHOUT-RATIONALE). (`src/handlers/enrichment_proposals_handler.rs:522-526`, `ingest_writeback_handler.rs:175`)
- Amendment 2026-12-20: the control centre enforces the same rule in the event builder in Unicode scalars, and the headset sends no template rationale (`client/src/features/control-center/governance/signedDecision.ts:71-83`, `brokerCaseQueue.ts:196`)
- FR2.3: the card renders the full payload pretty-printed and unclipped, with URN, reasoning summary, hash and provenance only when present (`client/src/features/control-center/governance/AcspCaseQueue.tsx:83-90`)
- The human's own rationale is published byte for byte; nothing is published when nothing was typed; high/critical is disabled below 20 characters (`AcspCaseQueue.tsx:640-641`, `signedDecision.ts:149-154`)
- AgentContext.confidence is Option<f32>; absence is representable and never fabricated (`crates/visionclaw-ontology/src/types/ontology_tools.rs:384`, `src/actors/elevation_actor.rs:1798`)
- The queue sorts oldest first and badges each case's age (`brokerCaseQueue.ts:243-250`, `AcspCaseQueue.tsx:676`)
- Notes 2026-12-20 closing follow-ons 6 and 7: write-back needs an Admin or Owner caller; a decision is attributed only through a verified signed kind-31403 (`src/handlers/ingest_writeback_handler.rs:63`, `enrichment_proposals_handler.rs:313-340`)

## Decisions and backups, 2026-12-26 at `3adb41e66`

Two points above are settled. HITL Precision reads the newest decision that an approver, an administrator or the gate made, and a recommendation only where a case has nothing else (VC-HITL-PRECISION-ROWS, `decided_cases_since`). An approval worded `promote`, and a `demote`, need a rationale at a high or critical tier like every other decision (VC-PROMOTE-WITHOUT-RATIONALE, `is_human_outcome`); a test holds the rule against the forum's own list. The other clauses that rest on `src/adapters/sqlite_enrichment_repository.rs` (the stored label and the gate's name as the decider) were read: only this one query and its tests changed. They hold. The point on the review card stands.

## After the review, 2026-12-26 at `8d64f72a5`

In `sqlite_enrichment_repository.rs` only a comment and a test changed: the figures' query ranks an unsigned administrative write above a later recommendation, and a test now says so. The clauses hold.

## Elevations declare a risk tier, 2026-12-26 at `163c0f5f8`

Follow-on 5 is closed for the cases VisionClaw opens itself (VC-ELEVATION-RISK-TIER, on the owner's word to follow the recommendation). Both elevation actors declare `critical` (`ELEVATION_RISK_TIER` in `src/services/acsp/events.rs`): in the content and the `risk-tier` tag of the signed 31402, and on the case row. So the rationale gate fires on all three entries, and the relay computes `critical` for the case instead of its default. The reason for the highest tier: an approval opens a pull request against the public corpus. Not included: a spoken command declares no tier, because what it will do is not known when it is sent; the task-property triple on the panels is still the owner's policy choice; rows opened before this carry no tier and keep the old behaviour. The other clauses that rest on the two actors were read again and hold.

## Who is answerable for a draft, 2026-12-26 at `f14d41e59`

A page drafted for a concept names the server's own `did:nostr` key as the one answerable (`generated.by`) and the program in `generated.via`. It named the program in `by`, which the corpus's check refuses (`INVALID_STAMP`), so an approved draft could not have been merged as it was. The draft that is signed for and the draft that is applied stay the same bytes. Cases opened before this keep the draft they were opened with. The clauses hold.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

The poll for merged and closed pull requests moved from `elevation_actor.rs` to `pull_request_poll.rs`, shared with the decision elevations. The words of the receipts, the statuses in the store and the skipping of an overlapping run are the same. The clauses hold.

## Re-verified 2026-12-25 (`103423c7e`, the sight of the elevation actor)

What the elevation actor proposes comes from public pages only. What this record counts and joins is as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

An elevation case can wait with its approval; the conditions of this record are checked as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

An elevation case whose text is not published ends as failed. Its recorded decision is unchanged, so the KPIs of this record count it as before, and no system actor decides anything.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/actors/elevation_actor.rs` proposes only what everybody may see, and `src/adapters/sqlite_enrichment_repository.rs` remembers whether anything can be proposed. Case recovery (FR4.5) is amended to say what the code does: an open case from before this rule is closed at the start and its concept proposed anew (`close_older`), and a case past its time gets no receipt where the forum may not have it and it cannot be shown to be for everybody (`send_receipt`). The end of an approved case is logged without its id, which is made of the name of its class. The limit of 14 days, the order at the start and the rule that a case without a draft is not taken up hold. The other clauses hold, apart from the point on the review card recorded on 2026-12-26.

## Re-verified, 2026-12-26 at `4add2aef4`

`elevation_actor.rs` changes the reason stored for a request that is not sent again, and no longer logs the reasoning of a decision. `decision_elevation_actor.rs` no longer logs it either. The reasoning is still stored and shown with the case, and the rule on its length (FR2.2) did not change. Neither did FR4.5 and FR5.4.

**Not checked clause by clause.** Checked by reading the diff against the decision.
