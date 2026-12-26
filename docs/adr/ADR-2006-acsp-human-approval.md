---
id: ADR-2006
title: Human-approval flows go through the stateless ACSP forum surface
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: e0f8cd896
owner: jjohare
review_trigger: a human-decision flow that cannot be expressed as a Nostr control panel, or reinstatement of a stateful broker transport
repo: visionclaw
domain: BASELINE-architecture
lineage: Distils legacy ADR-110 (ACSP control surfaces, 2026-06-12) + ADR-130 Decision 2 (supersede crashbug BrokerActor, cherry-pick 936-LOC kernel); marks ADR-041 broker workbench superseded-in-part.
---

# ADR-2006 — Human-approval flows go through the stateless ACSP forum surface

## Context

Agentic actors sometimes need a human decision. The earlier design routed this
through a stateful `BrokerActor` over a Neo4j transport, which crashed and
coupled decisions to the (now removed) graph DB. Its domain kernel — the case,
orchestrator and precedent-registry logic — was sound and storage-agnostic.
Lineage: ADR-110 ACSP control surfaces (2026-06-12), ADR-130 Decision 2
(supersede the actor, keep the 936-LOC kernel); ADR-041 broker workbench is
superseded in part.

## Decision

Actors needing a human decision project Nostr control panels (kinds
**31400-31405**) via the `src/services/acsp` producer into the forum governance
page, and cases surface through `GET /api/broker/inbox`. The stateful
`BrokerActor` and its Neo4j transport are superseded and deleted; only the
storage-agnostic domain kernel (`BrokerCase`, `DecisionOrchestrator`,
`PrecedentRegistry`) is retained under `src/domain/broker`.

## Consequences

- ACSP provides a forum-native signed-event surface. Its consumers still own
  pending state and durable reconciliation; removal of BrokerActor does not make
  the entire approval workflow stateless.
- The retained domain kernel stays available. Its integration into the ACSP
  consumer must be demonstrated separately; callers must not resurrect the old
  actor transport.
- Coupling to Neo4j is gone, consistent with ADR-2004.

## Verification

`src/services/acsp/mod.rs` documents the producer over kinds 31400-31405.
`src/domain/broker/` contains `broker_case.rs`, `broker_decision.rs`,
`precedent_registry.rs`, `mod.rs`. `src/handlers/broker_inbox_handler.rs`
exists. `src/actors/broker_actor.rs` is absent and there are no `neo4j`
adapters under `src/adapters/`. Verified at `e0f8cd896`.

2026-09-05 — the durable case-state authority is now named for the decision-elevation
consumer: [ADR-2101](ADR-2101-durable-decision-elevation-case-state.md) persists `DecisionElevationActor`
cases and decisions into the same `data/enrichment.sqlite3` store via
`src/adapters/decision_elevation_store.rs`, and adds boot reconciliation that resumes or
times out every non-terminal case. This closes the "current elevation processing owns
pending state" and "restart" parts of the closeout for that consumer only; amend/delegate
semantics, supersession, reviewer authority and live relay/PR receipts remain open, so this
record stays `partial`. Verified at `b0bc275f6` (working tree); `cargo test -p visionclaw-server
--lib decision` 79 passed / 0 failed.

## Closeout extension — 2026-09-04

CP-01/03/04/05/08. Owner remains jjohare with governance/actor/storage maintainers. Implementation is partial against the stateless and kernel-driven workflow claims; historical live activation of the ACSP surface is retained. Current elevation processing owns pending state, while the inbox projects enrichment storage through a local DTO. CaseDecision does not retain signed event ID/request reference. Subscription starts at now and logs lag; the handler consumes pending state before asynchronous persistence.

**Acceptance condition:** Name the durable case-state authority and prove domain invariant integration or an explicitly equivalent consumer contract. Preserve event/request correlation, define amend/delegate and supersession, and test early response, duplicate, lag, restart and persistence failure through applied/rejected receipts. Verify reviewer authority at the chosen boundary and carry gate/PR/merge results separately from human approval. Reopen on consumer, event envelope, storage or admission-policy changes. See [consumer review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/forum-decisions.md#visionclaw-acsp-consumption-and-recovery) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/acsp-consumer-snapshot.json). No live approval, relay, persistence failure or PR operation ran.

## Acceptance progress — 2026-09-05

**Implemented.** The reproduced defect — `CaseDecision` discarded `event.id`,
`event.sig` and `event.created_at`, so a decision could only be correlated by
re-deriving an identifier from `(case_id, action, responder_pubkey)`, which is
not unique — is closed.

* `src/services/acsp/client.rs`: `CaseDecision` gains `event_id` and
  `created_at`, populated by `decision_from_event` from the signed 31403, plus
  `correlation_id()` and `lag_seconds(observed_at)`.
* `src/actors/elevation_actor.rs`: `decision_record` correlates on the signed
  event id (`elevation-decide:<case>:<event_id>`), falling back to a
  tuple-plus-`local` form for a synthetic gate-reject that answers no signed
  event, and persists both new fields.
* `src/adapters/sqlite_enrichment_repository.rs`: `StoredDecision` gains
  `decision_event_id` / `decision_created_at_s`; the columns are added by
  `apply_additive_migrations` and guarded by a partial unique index
  (`WHERE decision_event_id IS NOT NULL`) so locally minted decisions are never
  constrained against each other. `record_decision` returns the existing row id
  for a re-delivered signed event instead of writing a duplicate.

An ordering bug the tests caught: the index initially lived in `CREATE_SCHEMA`,
which runs *before* the column migration, so opening a pre-ADR-2006 store
aborted. It is created in `apply_additive_migrations` instead.

**Tests.** `cargo test --lib --no-default-features enrichment_repository` — 6
new cases: signed-id round trip, re-delivery recorded once, two distinct signed
decisions both recorded, NULL ids not deduplicated against each other,
suppression surviving a reopen (restart), and a pre-ADR-2006 store migrated on
open. Whole-crate run: 1254 passed, 0 failed.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2006-acsp-correlation.txt`.

**Remains open.** The durable case-state authority is still not named, and
amend/delegate/supersession semantics are undefined. Reviewer authority at the
chosen boundary, early-response and persistence-failure receipts, and
gate/PR/merge results carried separately from human approval all remain. No
live approval, relay or PR operation ran.

## Last check

**Not checked clause by clause.** The last reading was on 2026-12-20 at `6a498d9a7`, of the changes named below only. `verified_commit` is older and is left as it was.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-20, `94038d579`.** Changes in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) make this record's human-approval rule enforced at VisionClaw's REST decide surface, not only on the relay subscription: a decision changes shared knowledge only when it carries a human-signed kind-31403 bound to the agent-signed kind-31402 it answers and to the stored case, signed by a roster approver (`VISIONCLAW_DECISION_APPROVERS`, empty by default) who is not the proposal's signer (`src/services/signed_decision.rs`, `admit_decision` and `commit_decision` in `src/handlers/enrichment_proposals_handler.rs`). The decision's event id is stored in `decision_event_id`, whose unique index makes a replay a no-op, and the signed event is forwarded to the forum unchanged. Decisions without one are recorded unattributed and write nothing. `POST /api/ontology/derived/regenerate` now replays only decisions that carry a `decision_event_id` and reports the rest as `unverified_not_replayed`. Events are built through `nostr-bbs-core` 1.0.0-beta.23 and reproduce the forum's governance contract v1 golden content for 31400, 31401, 31402, 31404 and 31405. Still open: the durable case-state authority and amend/delegate semantics, as recorded above, and the client and XR headset do not yet sign decisions, so every decision they make is unattributed until they do.
- **2026-12-20, `6a498d9a7`.** The surfaces now sign, and the gaps the note above left open are closed as follows (branch `fix/golden-thread-2026-12-20`, commits `4b8695cb7`..`aeea8cfa5`). **Web control centre** (`4b8695cb7`): a human's decision is sent as their own signed kind-31403, built as the forum's governance contract v1 defines it (`d` = case id, `e` = the id of the signed kind-31402 that opened the case, canonical JSON content with `action`, `case_id` and the typed `reasoning`) and signed by the passkey-derived key or NIP-07 extension the client already uses (`nostrAuth.signHumanEvent`, never the ADR-2205 session key). The inbox case carries `metadata.request_event_id`. The server also applies the forum's `check_rationale` at the request's effective tier. **XR headset** (`c908096d5`): the headset holds only a device secret (`XR_NOSTR_SECRET`) used for NIP-98, not the human's signer. Its decisions are recorded unattributed, the panel says so before the operator decides, and it no longer sends a pubkey or a template rationale. An unattributed decision is now a recommendation: recorded, but the case stays open (`record_unapplied_decision`) and no `broker:case_decided` is broadcast, so a human can still sign it. Before this, any unsigned decision closed the case. **Downtime** (`9261a2fad`): the decision subscription resumes from a cursor in the enrichment store (`acsp_decision_cursor`, migration 0007) less a 300-second overlap, de-duplicating by event id. **No service-signed decisions** (`aeea8cfa5`): VisionClaw no longer builds or publishes a kind-31403 of its own; it forwards only the human's signed event. What a human needs to approve: a Nostr key held as a passkey-derived key or in a NIP-07 extension, signed in to the control centre with a session that passes the broker scope's power-user gate, and listed in `VISIONCLAW_DECISION_APPROVERS`. Forwarding to the forum additionally needs the relay to accept that key's kind-31403. Tests: `cargo test --lib` 2011 passed and 1 failed (a GPU buffer-registry source scan, `utils::unified_gpu_compute::buffers::registry_tests`, untouched by this branch), plus client vitest 57/57 in the governance and session-key suites and `tsc --noEmit` clean. Not verified: the Godot GUT suite (no Godot binary), any live relay or headset. Implementation stays `partial`: the durable case-state authority and amend/delegate semantics remain open.

**Earlier wording.** This entry replaced 2 sections on 2026-12-26. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2006-acsp-human-approval.md`; a pointer elsewhere in this record to a re-verification means that text.

## Amendment — 2026-12-20 (ADR-2233: custodial approvers and headset signing)

Owner rulings of 2026-12-20, verbatim: "my key approves with stratum agent backup"; "fine to have full agent signoff while in dev"; "go with NIP-46 for the headset". Recorded in ADR-2233 and built on branch `fix/golden-thread-2026-12-20` (`4c772288d`, `aafb185d2`); not running.
- The approver roster is labelled: `<key>` is a human approver, `<key>:custodial` a key an agent holds on the owner's behalf. A custodial decision is verified like any other and is recorded and shown as custodial in the row, API, audit record, case history and write-back provenance.
- The rule that a decision's signer may not sign the proposal it answers stands. A custodial approver may not approve a proposal signed by a custodial key or this service's agent key unless agent-only sign-off is allowed: allowed by default in development, refused in production, overridable, and listed for review at `GET /api/broker/decisions/agent-only`. In development an agent's proposal can therefore be approved by an agent's key with no human involved.
- The headset no longer only records unattributed recommendations: once its device key is paired to a human's remote signer from the control centre, a headset decision is signed by that human's own signer (NIP-46, the server as client) and goes through the same signed-decision ingest. An unpaired headset is refused.

## Note — 2026-12-21: the three write surfaces with no signed decision are recorded, not gated

Three surfaces still change shared facts without the human-signed kind-31403 this record requires, and whether to gate them is the owner's decision, not yet made. Nothing about who may use them has changed. What they allow today is pinned by `tests/unsigned_write_paths_auth.rs`, run under the real `/api` gate:

- `POST /api/ingest/writeback`: Admin or Owner (`DECIDE_LEVEL`, checked in the handler after the JSON body is read, and now before the application state is looked up); attributed to the caller.
- `POST /api/decisions/record`: **any Editor or above**, no role beyond the `/api` gate's mutation level (`WriteGraph`; the scope's own `RequireAuth::authenticated()` adds nothing). Every other governed write needs Admin.
- Every mutating `/api/ontology/*` route, and `POST /api/ontology/derived` and `/derived/regenerate`: power user (Admin or Owner).

From now on every successful write through them leaves one row in the role store's `unsigned_write_audit` table, beside the role-change audit (ADR-2010): the caller, the surface, the method and path, the SHA-256 and size of the body, the status, and `signed_decision` empty (`src/middleware/unsigned_write_audit.rs`). `POST /api/ontology/query` and `/sparql` are reads and are not recorded. Whatever the owner rules, there is a record of what was written meanwhile. The decision is unchanged.

## Note — 2026-12-21: `amend` and `delegate` are accepted, and apply nothing

**Their meaning is undecided and waits for the owner.** Both are in the contract's list of verbs (`DECISION_ACTIONS`, `src/services/signed_decision.rs`), and no record says what either should do. This note states what the code does at present; it does not choose a meaning.

| Path | What `amend` and `delegate` do |
|---|---|
| Admission (`check_contract_action`) | accepted, for a signed decision and for a supersession |
| Case status (`status_for_outcome`, `classify`) | `reviewed`, which closes the case |
| Write-back to the graph | none |
| Application (`claim_application`; elevation, decision-elevation and vault cases) | refused: every path asks for `approved`. `vault apply` refuses a `reviewed` case |
| Superseding an approval | the approval is stopped if it was not yet applied |
| KPI | both count as warranted human work |

So neither can act as an approval, and no refusal was added. **The cost of leaving it:** a person who chooses `amend` or `delegate` closes the case. Nothing is amended or handed on, and nothing tells them so.

**Tests, which passed when written because they pin existing behaviour:** `amend_and_delegate_close_the_case_and_apply_nothing`, `an_amend_or_delegate_supersession_stops_the_approval`, `classify_matches_status_mapping`.

## Note — 2026-12-22: two of the three unsigned surfaces are off by default

`POST /api/ingest/writeback` and `POST /api/decisions/record` now answer 403 `unsigned_write_disabled`, naming the signed paths, unless `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1` (`src/middleware/unsigned_write_switch.rs`). A search of this repository, its clients, scripts and crates, and of the estate's other checkouts found no caller outside the retired Agentbox. Enabled, they behave and are recorded as the note of 2026-12-21 describes. `tests/unsigned_write_paths_auth.rs` checks both states.

This is a default, not the owner's ruling, and one commit holds all of it so that it can be reverted alone. The mutating `/api/ontology/*` routes are unchanged and still wait for that ruling.
