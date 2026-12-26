---
id: ADR-2016
title: GRAPH_PROVENANCE is append-only in operation; it changes otherwise only by a recorded contract refit or by erasure
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/services/data_reconciliation.rs, crates/visionclaw-adapters/src/provenance_emitter.rs, crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs, src/services/ontology_mutation_service.rs]
owner: jjohare
review_trigger: a GDPR/right-to-erasure obligation landing on provenance-recorded subjects, or introduction of a redaction/crypto-shred mechanism
repo: visionclaw
domain: DATA-authority-erasure
lineage: legacy ADR-033 (git-bead provenance), ADR-034 (needle-bead), ADR-124/ADR-128 (web-contract / gitmark blocktrails)
---

# ADR-2016 — GRAPH_PROVENANCE is append-only in operation; it changes otherwise only by a recorded contract refit or by erasure

## Context

Provenance must be a tamper-evident record: a governed event that could be
silently rewritten or deleted afterwards is not provenance. The PROV-O triad
(Entity/Activity/Agent) reifies the same identifiers used on the decision
paths, so the RDF is a queryable projection, never a fork. The constraint is
in tension with data-erasure duties: an append-only log cannot honour a delete.

## Decision

Every governed event writes a full PROV-O `prov:Entity` / `prov:Activity` /
`prov:Agent` triad (plus `wasGeneratedBy` / `wasAttributedTo`) into
`GRAPH_PROVENANCE` via **insert-only quad writes**. `DELETE`, `DROP`, and
`CLEAR` are never issued against this graph **by any runtime path**: runtime
writers insert only. (The decision was always insert-only quad writes, not
"`INSERT DATA` only"; the old title and the `0003` migration header said the
latter, and the header is left as written because an applied migration is
checksummed.) Exactly two things may otherwise change the graph: **an
operator-approved contract refit**, run offline with the application stopped on
a checkpoint copy first, whose result must equal what the current writer would
have produced (proved by its verify step) and which is recorded in the ADR that
introduced the contract (date, tool commit, store, before and after counts,
verify output) and never in the data; and **erasure** under ADR-2102. The store
holds only the current contract form, and no reader carries legacy forms. All
emission funnels through the
single `reify_activity` primitive (called via the async `emit_activity` /
`emit_activity_nonfatal` wrappers), whether invoked through
`OxigraphOntologyRepository::emit_provenance` or directly by a caller such as
`ontology_mutation_service.rs`. This forecloses in-place mutation and
destructive compaction: any future erasure of a provenance-recorded subject
must be an explicit redaction or crypto-shred mechanism — which does not yet
exist.

## Consequences

- The provenance graph grows monotonically in operation; there is no compaction and no
  built-in retention trim. It records history under the current contract and is
  not tamper-evident: a refit replaces earlier history (ADR-2219). Storage cost is unbounded over time.
- There is a real erasure gap: a right-to-be-forgotten request against a
  subject recorded here cannot be satisfied today. This interacts with the
  backup / write-master posture in ADR-2017 (no PITR, no consistent restore).
- Successful complete records support agent-scoped SPARQL (`?a a prov:Agent`).
  Insert-only emission does not guarantee record completeness after failure or
  independently prove tamper-evidence against other privileged writers.

## Verification

Re-checked at `e0f8cd896`: `provenance_emitter.rs` header states the
append-only rationale ("only `INSERT DATA` is permitted. No `DELETE`, `DROP`,
or `CLEAR`"); `reify_activity` (line 97) issues only `store.insert(QuadRef::new(...))`
calls for the Activity/Agent/Entity triad, and a grep of the file for
`remove`/`clear`/`DELETE`/`DROP`/`CLEAR` returns nothing but the header comment.
Two call sites reach `reify_activity`: `oxigraph_ontology_repository.rs:646`
(`emit_provenance`, wrapping `emit_activity`) and
`src/services/ontology_mutation_service.rs:127` (`emit_activity_nonfatal`,
called directly, bypassing `emit_provenance`) — both resolve to the same
insert-only primitive, so the append-only property holds across both paths
even though `emit_provenance` is not the sole entry point.

Re-verified at `4a9a3e0682bdc695a8ebf904e0453271443daea8` (ADR-2110). One
governed path changed since the previous `verified_commit`:
`src/services/ontology_mutation_service.rs`, where ADR-2110 made
`AgentContext.confidence` optional. The diff is a PR-body format string and a
test fixture; the file contains no SPARQL write of any kind
(`grep -n "INSERT DATA\|DELETE DATA\|DELETE WHERE\|DELETE {"` returns nothing),
and `emit_activity_nonfatal` at line 127 still resolves to the same insert-only
`reify_activity` primitive. The other three governed paths are unchanged since
the previous verification, so their evidence above carries forward unaltered.
Re-verified at `542d63d1d` after the ADR-141 formatting sweep (test-only line
wrapping in `ontology_mutation_service.rs` `provenance_wiring_tests`) — the
append-only invariant is unchanged.

## Closeout extension — 2026-09-04

**Work package:** CP-04 / CP-05 / CP-08. **Owner:** existing owner above. Dependencies are
CP-01 revision/ownership mapping and the relevant corpus or authority contract.

**Current evidence:** reify_activity inserts individual quads without an enclosing transaction. The activity type is inserted before the agent IRI is validated; later invalid input or storage failure can leave a partial record. This is source evidence, not a production fault reproduction.

See [runtime analysis](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/visionclaw-data-runtime.md),
[source hashes](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/visionclaw-data-snapshot.json)
and [backup receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/visionclaw-backup-probe.json).
Source was inspected at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`. Earlier verification at `9a2c8087385bf6db08b1aeb91004e1a60203965b`
remains historical evidence; this annex does not claim a new deployed activation
or complete verification of every older assertion.

**Acceptance still required:** Validate all terms before writing and commit a complete record atomically, or detect and repair partial records. Test a late invalid IRI and injected storage failure, correlate completed provenance with mutation receipts, and distinguish insert-only code from tamper-detection and retention guarantees.

## Consumer closeout extension — 2026-09-05

The [joined-trace review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/joined-provenance-trace.md) traces the separate SQLite-backed `GET /api/trace` consumer. It does not query this ADR's Oxigraph provenance graph. Shared-identity grouping and a two-source canary are insufficient evidence of a causally complete action. CP-01/04/08 acceptance must establish original-record correlation, resource-authorised reads, capture health, bounded time/volume and any actual pod integration. This source-only extension preserves the append-only decision and its earlier storage obligations; no endpoint or deployment acceptance ran.

## Acceptance progress — 2026-09-05

**Implemented.** `crates/visionclaw-adapters/src/provenance_emitter.rs`. The
reproduced defect — `reify_activity` inserted quads one at a time with no
enclosing transaction, and inserted the activity type *before* validating the
agent IRI, so a late invalid input or a storage failure left a partial record —
is closed by a two-phase write.

* `build_activity_quads(record)` validates **every** term first (including the
  optional `generated` and `informed_by`, which the interleaved version reached
  only after writing three quads) and returns the full quad set. It touches no
  store, so callers can validate a record without writing it.
* `commit_quads_with(store, quads, guard)` commits the whole set inside one
  `Store::transaction`. The guard is called with each quad's index immediately
  before insertion — the seam that makes the atomicity contract testable, since
  a guard failing at index *n* aborts after *n* inserts have been issued, which
  is exactly the shape of a mid-record storage failure.
* `find_incomplete_activities(store)` is the repair half: a SPARQL query for
  subjects typed `prov:Activity` missing any of `MANDATORY_ACTIVITY_PREDICATES`,
  for enumerating damaged records written by the pre-ADR-2016 emitter in a
  deployed store.

`ProvenanceError` gains `From<StorageError>` so it can be the transaction
closure's error type.

**Tests.** `cargo test -p visionclaw-adapters --lib provenance` — 20 passed,
0 failed (9 new): late invalid `generated` IRI writes nothing; late invalid
`informed_by` writes nothing; invalid `used` writes nothing; pure validation
without a store; **injected storage failure at index 4 rolls the record back**
and the same quads then commit cleanly, proving the rollback did not poison the
store; failure at index 0 is a clean no-op; atomically written records are never
reported incomplete; a simulated legacy partial record *is* detected; and every
mandatory predicate is actually written, so the constant and the emitter cannot
drift.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2016-provenance-atomicity.txt`,
`adr-2015-2016-adapters.txt`.

**Remains open.** Correlating completed provenance with mutation receipts is
only partly advanced (ADR-2006 now preserves the signed event id on the decision
side). Tamper detection and retention guarantees remain distinct from
insert-only code and are not implemented. The separate SQLite-backed
`GET /api/trace` consumer is untouched.

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed changes since `9a2c80873`:** `crates/visionclaw-adapters/src/provenance_emitter.rs`
(+588, effectively a rewrite), `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`
and `src/services/ontology_mutation_service.rs`, landed by `b47db377c` and
`1b513295a`. The rewrite is this record's own acceptance work — the two-phase
atomic write — not a change of decision.

**Append-only still holds, and is now provably so.** The module header at
`provenance_emitter.rs:32-33` still states the rule verbatim ("only `INSERT DATA`
is permitted. No `DELETE`, `DROP`, or `CLEAR`"), and
`grep -cE 'DELETE |DROP |CLEAR ' crates/visionclaw-adapters/src/provenance_emitter.rs`
returns **0** at HEAD. Emission still funnels through one primitive:
`reify_activity` (`:307`), reached by `emit_activity` (`:433`) and
`emit_activity_nonfatal` (`:446`).

**Two stale citations in the Verification block, corrected here:**

| Cited | Correct at HEAD |
|---|---|
| `reify_activity` (line 97) | **`provenance_emitter.rs:307`** |
| `src/services/ontology_mutation_service.rs:127` | **`:223`** |
| `oxigraph_ontology_repository.rs:646` | `:646` — **still exact** (`emit_provenance` wraps `emit_activity` at `:650`) |

The `reify_activity` move is large because the file more than doubled: the
partial-write defect the 2026-09-04 closeout recorded (quads inserted one at a
time, activity type written *before* the agent IRI was validated, so a late
invalid IRI or storage failure left a torn record) is closed by splitting
validation from commit — `build_activity_quads` (`:137`) validates every term
with no store access, `commit_quads_with` (`:283`) writes them in a single
`Store::transaction`, `MANDATORY_ACTIVITY_PREDICATES` (`:117`) defines
completeness, and `find_incomplete_activities` (`:332`) is the SPARQL repair
query for legacy partial records. `From<StorageError>` at `:105-109` keeps a
storage fault a typed error rather than a panic.

The two-call-site asymmetry the Verification block records is unchanged and still
worth knowing: `ontology_mutation_service.rs:223` calls
`emit_activity_nonfatal` **directly**, bypassing the repository's
`emit_provenance` wrapper.

**Commands run:** `git diff --stat 9a2c80873..HEAD -- <verified_paths>`;
`grep -n` over `provenance_emitter.rs` for `build_activity_quads|commit_quads_with|
reify_activity|find_incomplete_activities|MANDATORY_ACTIVITY_PREDICATES|emit_activity`;
`sed -n` dumps of `:32-33`, `:105-123`, `oxigraph_ontology_repository.rs:646-650`
and `ontology_mutation_service.rs:223`;
`grep -cE 'DELETE |DROP |CLEAR '` → 0;
`cargo test -p visionclaw-adapters --lib provenance` → **20 passed, 0 failed**
(56 filtered out); `cargo test -p visionclaw-adapters` → **76 passed, 0 failed**.

**Still open:** correlating completed provenance with mutation receipts
(ADR-2006) and the separate SQLite-backed `GET /api/trace` consumer were not
re-checked — they lie outside `verified_paths`.

## Landing re-verification — 2026-09-06 (2cf222406)

Governed paths changed in the Wave 3 landing commit: crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs: three `urn:ngm:class` mints routed through the typed constructor with byte-identical output (ADR-2095); the append-only provenance path is untouched. Decision unaffected; `verified_commit` moved to the landing commit. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.


## Source closeout verification — 2026-09-07

The new durable reconciliation journal supplies operation IDs, selected membership and per-store receipts. No production provenance erase adapter is wired: ADR-2016 forbids DELETE/DROP/CLEAR against the append-only provenance graph, so a concrete redaction/crypto-shred authority and subject mapping must be agreed before such an adapter can truthfully implement erasure. Synthetic adapter tests establish retry/idempotency boundaries only; they do not satisfy provenance erasure.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `4a9a3e068`:** `src/services/ontology_mutation_service.rs` now writes relation targets as a list of wikilinks (`extra_lists`) instead of a comma-joined scalar, seeding from and then removing the legacy scalar (PRD-sovereign-corpus Q5). The three other governed paths are unchanged.

**Decision unaffected.** The change is in page-frontmatter shaping, not in the provenance graph: the file still contains no `DELETE`/`DROP`/`CLEAR` against `GRAPH_PROVENANCE`, and the emitter/repository paths that own the append-only write are untouched. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at 853c4a069 (Sovereign Corpus landing)

**Governed changes since `a32abac57`:** `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`: edges that carry their OWL property IRI (typed frontmatter relations from the vault vocabulary) are written with that predicate instead of a fixed edge-type → predicate table. **Decision unaffected.** No `prov:` term, `wasGeneratedBy` or `wasAttributedTo` write was added, removed or altered (0 PROV lines in the diff); the append-only provenance triad is untouched. `verified_commit` moved to the landing commit. Gates at that commit: vault 294 + vault-core 111 + golden parity 15/15; server lib 1,444; corpus_local_sync 4, vault_gate_test 18, jsonld_validator_test 3; client tsc clean; fmt and clippy -D warnings clean on the crates.

## Re-verification — 2026-10-02 at 7b6330608 (fresh-store ingestion fix)

**Governed changes since `853c4a069`:** `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs` changes in two places. First, the assert rebuild (`:1594`) and `clear_inferred_graph` (`:695`) use `CLEAR SILENT GRAPH`, so a first ingest into a store with no assert graph reaches its `INSERT`. Second, the assert rebuild also writes `sourceDomain`/`maturity` literals per node. `provenance_emitter.rs`, `data_reconciliation.rs` and `ontology_mutation_service.rs` are unchanged. **Decision unaffected.** Both `CLEAR`s target `GRAPH_ONTOLOGY` / `GRAPH_ONTOLOGY_INFERRED`, never `GRAPH_PROVENANCE` (`:57`). No `CLEAR`, `DROP` or `DELETE` in the file names the provenance graph, and no PROV-O write changed. `verified_commit` moved to the landing commit. Source reading only; no gate ran for this re-anchor.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`: struct-literal `OwlClass` defaults, a `SelectRows` type alias, `or_default()`, a collapsed `if`, the unused `P_COMMENT` constant deleted; `src/services/ontology_mutation_service.rs`: `split(..).last()` becomes `next_back()`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`: removes an `allow(dead_code)` that masked nothing.
- `src/services/ontology_mutation_service.rs`: drops the never-read `whelk` field and its constructor parameter (callers updated).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

Governed-path change since `3b3ee7779`: `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`, +317/-220, from three commits:
- `9fd0e85cc` (VisionFlow ADR-2022 corpus history): `ontology_graph_iri_triples`, the projection shared by the `:assert` rebuild and the history diff, and `axiom_iri` made public.
- `3d1539ef7`, `57ba04beb`: the hidden-class filters (`validate_ontology_excluding`, `get_metrics_excluding`, `str_not_in`, `axiom_not_naming`) and `inference_run_id_stored`.

None of these writes to `GRAPH_PROVENANCE`. No `DELETE`, `DROP` or `CLEAR` names the provenance graph anywhere in `src/` or `crates/` (grep at HEAD). The repository's `CLEAR`/`DELETE` statements target shapes, `:inferred`, `:assert`, the derived and cache graphs only.

**Drift in "all emission funnels through the single `reify_activity` primitive".** Since `9fd0e85cc` the corpus-history step has written provenance through a second path. `services::corpus_history::apply_history` (`src/services/corpus_history.rs:357`) builds the activity with the same `provenance_emitter::build_activity_quads` that `reify_activity` uses (`provenance_emitter.rs:137`, `:307`). It then inserts the activity, assertion-version and closing quads in one store transaction of its own (`:364`), not through `reify_activity`/`emit_activity`. A version is closed by **adding** `dl:validTo`; nothing is deleted. `provenance_writer.rs`, the bi-temporal decision writer, also inserts directly, and it predates this record's last stamp. The Decision's substance therefore holds: the graph stays insert-only, and every activity triad is built by one function. Its wording does not: there is more than one insertion call site, and a future reviewer checking "single primitive" should look for `build_activity_quads` callers, not `reify_activity` alone. Corpus-history versions can only be removed by the redaction mechanism this record says does not exist yet. The module therefore versions public pages only (`corpus_history.rs` module doc, *Scope*).

**Decision holds; wording of the single-primitive clause superseded by this note.** Re-run: `git diff 3b3ee7779..7bd25427e -- <verified_paths>`. Checked by reading that diff and grepping the tree for destructive updates on the provenance graph; no test was re-run for this stamp.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/services/data_reconciliation.rs` changed only inside `checkpoint_oxigraph`, which now delegates to `visionclaw_backup::checkpoint::write` and returns the store directory of the new checkpoint. No DELETE, DROP or CLEAR is added against the provenance graph; the checkpoint only reads, and the existing source-loss restore test still passes. The append-only decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

Re-verified 2026-11-17 at c143ef890: `oxigraph_ontology_repository.rs`: `clear_derived_graph` issues `CLEAR SILENT GRAPH` (was `CLEAR GRAPH`) on the `summary`/`observed` derived graphs only, never on `GRAPH_PROVENANCE`; this record makes no claim about it.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff c143ef890..b188b0397 -- crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`. The change is read-only: the inferred-graph read becomes paged (`read_inferred_graph_page`, `DEFAULT_INFERRED_PAGE` 500, `MAX_INFERRED_PAGE` 2000, and `read_inferred_graph_all`) over `urn:ngm:graph:ontology:inferred`, plus an `OWL_DISJOINT_WITH` constant. Grepping the added and removed lines for `DELETE`, `CLEAR`, `DROP` and `PROVENANCE` finds nothing, so nothing writes to or clears `GRAPH_PROVENANCE`. Append-only holds.

## Amendment — 2026-11-25 (ADR-2219)

The rule is restated above: append-only in operation, no runtime delete path, two named exceptions (a recorded contract refit; ADR-2102 erasure). The substance is unchanged (the Decision already said "insert-only quad writes"); what changed is the title and the wording that over-claimed ("INSERT DATA only"), the `provenance_emitter.rs` header comment (corrected in the same change), and the explicit refit exception that temporal contract v2 needs. Corpus closes are now closure records inserted beside the versions they close, not a `dl:validTo` added to them; the closing record is still an insert. Governed-path change since the last stamp: `provenance_emitter.rs` (the header comment, and activity timestamps now written in the canonical wire form). `verified_commit` moved to `136db765e`. Checked by reading the diff and `cargo test -p visionclaw-adapters`.

## Re-verification — 2026-11-25 (after the temporal v2 review)

Re-verified at `41fcccb6efb6bb7f12551909f2e741a1d055f7d4`. Governed-path change since the previous stamp (`136db765e`): `provenance_emitter.rs` only, two lines: the `temporal:` prefix in `fetch_provenance_node` now reads `TEMPORAL_NS` from `temporal_vocab` and that constant is imported. No write path changed. Checked by reading the diff and by grep: `grep -cE 'DELETE |DROP |CLEAR ' crates/visionclaw-adapters/src/provenance_emitter.rs` returns 0; the header at `:32-36` states the reworded rule (append-only in operation, two named exceptions); `oxigraph_ontology_repository.rs:659` (`emit_provenance`) still wraps `emit_activity` (`:663`), and `ontology_mutation_service.rs:216` still calls `emit_activity_nonfatal`. **Line numbers moved since the 2026-09-05 table above:** `build_activity_quads` is at `:149`, `commit_quads_with` at `:304`, `reify_activity` at `:328`, `find_incomplete_activities` at `:353`, `emit_activity` at `:454`, `emit_activity_nonfatal` at `:467`, `MANDATORY_ACTIVITY_PREDICATES` at `:129`; the table's `:307` and `:223` are historical. The decision holds. Not re-run here: the root crate's mutation-service tests (they cannot be compiled in this container).

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 41fcccb6e..7da4c1798` over the governed paths). `src/services/ontology_mutation_service.rs`: the two `vault::parse` calls and the `vault::split` call gain a `Rules::PublicFlag` argument and a comment (the page is a knowledge page). `grep -nE 'INSERT DATA|DELETE|DROP|CLEAR'` over the file finds no SPARQL write, and `emit_activity_nonfatal` (`:216`) still resolves to the same insert-only primitive. Append-only holds. Read the diff and grepped; the root crate's tests were not run (they cannot be compiled in this container).

## Re-verification — 2026-12-04 (`462deb34b`)

Re-verified at `462deb34b` (`git diff 7da4c1798..462deb34b` over the governed paths). The only governed change is one module-doc line in `provenance_emitter.rs`, which now points at `temporal_rewrite` instead of the deleted `temporal_refit`. The append-only claims are untouched; ADR-2219 (amended the same day) names the single contract rewrite as the operator-approved exception.

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs` (`6e71800be`): `P_PROV_GENERATED_BY` and `P_OWNER_DID` become public constants so the derived route can reserve them; what is written, and to which graph, is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/services/ontology_mutation_service.rs` (`b7b9efd49`): the two pull-request calls name their branch from the proposal id (`PrOwner::Proposal`) instead of the agent id, so two proposals by one agent no longer share a branch (independent review, H2). Provenance emission and the append-only provenance graph are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Note — 2026-12-21: the golden thread's apply step (`710c29e15`, `1d2f92230`), and what it writes to provenance

An audit in December 2026 listed this record with ADR-2116 as waiting on the apply step (WL3). That step is now built as `vault apply` (ADR-2234, proposed; `services::vault_apply`). Facts for this record:

- **It writes no quad to `GRAPH_PROVENANCE`.** The applied change's provenance is in the page itself: one `verified` stamp with the decider, `content_digest`, `decision` (the kind-31403 id), `proposal` (the kind-31402 id) and `case`. The server's corpus ingest reads the page as any other; whether that ingest records a PROV-O activity for the change is unchanged by this commit.
- **None of this record's verified paths changed** (`git diff 7f7a147de..1d2f92230` over them is empty), so `verified_commit` is not moved. `implementation_status` stays `partial` (its acceptance items of 2026-09-04 are this record's own, untouched here); `decision_status` and `activation_status` are unchanged.
- **For the next reader:** if the owner wants the applied change also recorded in `GRAPH_PROVENANCE`, it is an insert through `build_activity_quads` (this record's amendment of 2026-11-07), citing the same two event ids; not built.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `7f7a147de..fc5075037`:

- `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`04e751249`)

`oxigraph_ontology_repository.rs`: the derived `:summary` graph is replaced in one update that clears and inserts that graph alone (`replace_derived_summary`). Nothing clears or deletes from `GRAPH_PROVENANCE`. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`oxigraph_ontology_repository.rs`: a lock (`lock_derived`) keeps a write-back and a regeneration of `:summary` apart. Nothing clears or deletes from `GRAPH_PROVENANCE`. The decision holds. Checked by reading the diff.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

A reasoner run whose closure is already stored writes nothing, so it also adds no `infer` activity: the axioms keep the run that produced them. A run that changes the closure is recorded as before. Nothing here deletes from or rewrites `GRAPH_PROVENANCE`.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

The new store methods write to `:assert` and to the migrations graph. Nothing here deletes from or rewrites `GRAPH_PROVENANCE`. A first ordinary sync appends no corpus history, because it is not a full replace.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`40ec52979`, second review)

The record of classes given is written to the migrations graph. Nothing here deletes from or rewrites `GRAPH_PROVENANCE`.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

When a page leaves the corpus, its class now goes together with the record that it was given, so the class returns with the page (ADR-2252). Nothing here deletes from or rewrites `GRAPH_PROVENANCE`.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs` has one more query that reads the provenance graph. Nothing new writes to it. A second new query reads which classes the ontology only names.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52907d530`, class IRIs made of a page's name)

In the repository file only reads changed: the lookup of named classes is gone, and the class IRIs come from the index. No write to the provenance graph changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7e56bc533`, The fifth candidate)

Merged branches; the decisions are those of their records.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`3d3eed729`, The fifth candidate)

Merged branches; the decisions are those of their records.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e79776fe9`, A read that a sync overtakes)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/ontology_mutation_service.rs` is removed (ADR-2267), so it is off the governed paths and the emission site this record names there is gone with it. `emit_activity_nonfatal` in `provenance_emitter.rs` has no production caller left. The path that remains, `DecisionService`, writes its provenance through the proposal spine; `a_recorded_decision_has_a_queryable_provenance_chain` reads it back. `oxigraph_ontology_repository.rs` changes in a comment only.

**The append-only decision holds.** Checked by reading the diff and by that test.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. This branch has removed `ontology_mutation_service.rs` (ADR-2267, see the note above); in `oxigraph_ontology_repository.rs` main adds the numbering field to graphs. Provenance is still only appended.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

In the ontology repository only a comment names another service. No write to the provenance graph changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`eb5a91882`, the class list)

The ontology repository sorts the listed classes and properties after reading them. Nothing is written differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 2 differ, 2 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

18 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Decision events do not write `prov:Agent` (`provenance_writer.rs:504-615`), so the triad is incomplete there. (VC-PROV-AGENT-MISSING) Settled 2026-12-26: versions and closures name their agent as one.
- Not every activity is built by `build_activity_quads`: `build_assertion_version` and `build_closure` build their own. (VC-PROV-AGENT-MISSING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- The refit was run on the live store and recorded in ADR-2219
- The store holds only the current contract form

**Holds**

- Inference events write the full triad (`crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs:3127-3142`)
- Runtime writers to urn:ngm:graph:provenance only insert (`provenance_emitter.rs:304-315`, `corpus_history.rs:524-535`)
- No runtime path issues DELETE, DROP or CLEAR against the provenance graph (`oxigraph_ontology_repository.rs`, `src/adapters/oxigraph_graph_repository.rs:1100-1112`)
- Exception (ADR-2219): an offline operator refit may rewrite the graph, dry run by default, verified **But:** working on a copy is the operator's procedure, not enforced. (`crates/visionclaw-adapters/src/bin/temporal-refit.rs`, `temporal_rewrite.rs:642-740`)
- Exception (ADR-2102): erasure by redaction or crypto-shredding, for which no mechanism exists yet (`src/services/data_reconciliation.rs`, `src/main.rs:400`)
- No reader carries legacy forms (by search)
- A record is validated first and written atomically (`provenance_emitter.rs:149-300`, `decision_service.rs:926`)
