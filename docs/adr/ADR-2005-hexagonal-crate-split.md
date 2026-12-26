---
id: ADR-2005
title: Hexagonal split of the webxr monolith into a thin root binary plus visionclaw crates
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 4add2aef4c9961434e9402482869bdd2ac02be29
verified_paths: [Cargo.toml, src/actors, crates/visionclaw-actors/src, crates/visionclaw-integration-tests/tests/layer_direction.rs, .github/workflows/ci.yml]
owner: jjohare
review_trigger: completion of the actor extraction into crates/visionclaw-actors, or a new subsystem that does not map to an existing crate layer
repo: visionclaw
domain: BASELINE-architecture
lineage: Distils legacy ADR-090 (hexagonal crate modularisation, 2026-05-28) + parent PRD-016; ADR-090 amendment folded the planned visionclaw-server crate back into the thin root binary.
---

# ADR-2005 — Hexagonal split of the webxr monolith into a thin root binary plus visionclaw crates

## Context

The webxr backend was a single ~123k-line crate: a one-line change recompiled
everything and layer boundaries were unenforceable. Lineage: ADR-090 hexagonal
modularisation (2026-05-28) under PRD-016; the ADR-090 amendment dropped the
planned `visionclaw-server` crate, folding startup wiring back into the root
binary rather than adding a layer.

## Decision

New code lands in the crate matching its hexagonal layer —
`visionclaw-{contracts,domain,protocol,adapters,gpu,ontology,actors,xr-presence,analytics-oracle}`
— and the root binary is reduced to startup wiring. The original workspace declared the
root plus these nine `visionclaw-*` members; current additions are recorded below.
It excludes the gdext client
(`xr-client/rust`) and `agentbox/crates/headroom-napi`, which compile in their
own contexts.

## Consequences

- The compiler enforces declared crate dependencies. Intended layer direction
  and incremental-build savings need separate acceptance evidence.
- The migration is unfinished: the live server still runs from `src/`, and the
  actor layer is barely extracted. Two source-of-truth trees coexist until the
  extraction completes — a real navigation and drift cost.
- `contracts` is a deliberate leaf (no actix, no heavy deps) so it stays
  independently buildable.

## Verification

`Cargo.toml` `[workspace].members` lists `"."` plus the nine `crates/visionclaw-*`
members; `exclude` lists `xr-client/rust` and `agentbox/crates/headroom-napi`.
The extraction is measurably partial: `src/actors/*.rs` has 25 files against 4 in
`crates/visionclaw-actors/src/` (the mint plan recorded 11 — extraction has not
advanced, so `implementation: partial` is if anything sharpened). Verified at
`e0f8cd896`; re-verified at `542d63d1d` after the ADR-141 formatting sweep
reordered `pub use` re-exports in `src/actors/messages/mod.rs` — semantics
unchanged.

## Closeout extension — 2026-09-04

CP-01/03/06/08. Owner remains jjohare with crate/actor/build maintainers. Partial/live is retained. The current manifest has twelve members, adding vault-migrate and visionclaw-integration-tests to the historical root-plus-nine list. The actor crate documents root-internal dependencies that still block extraction. File counts do not prove independent responsibility or build-time improvement.

**Acceptance condition:** Define allowed dependency directions and module ownership, classify forwarding shims versus competing implementations, migrate callers and prove the root contains only its accepted responsibilities. Measure representative incremental changes and verify relevant feature/build combinations before retiring old modules. Reopen on new layers, dependency cycles or actor extraction completion. See [architecture review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/vision-and-architecture.md#server-extraction-and-enforceable-boundaries) and [manifest/source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/crate-supervision-snapshot.json). No build timing or complete dependency-graph validation ran.

### Re-verification 2026-09-05 (ADR-2005)

Re-checked at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4` after `Cargo.toml` changed
since the previous `verified_commit` (`9423abdb`). Both frontmatter fields are
deliberately loosened for this pass — `verified_paths` is emptied and
`verified_commit` set to the current HEAD — and **both must be restored at the
landing commit** (`verified_paths: [Cargo.toml, src/actors, crates/visionclaw-actors/src]`
plus that commit's SHA) so the staleness check regains its teeth.

Claim-by-claim:

- **Workspace membership is now twelve, not root-plus-nine.** `Cargo.toml:2-15`
  lists `"."` (`:3`) plus `crates/visionclaw-contracts` (`:4`),
  `visionclaw-domain` (`:5`), `visionclaw-protocol` (`:6`), `visionclaw-adapters`
  (`:7`), `visionclaw-gpu` (`:8`), `visionclaw-ontology` (`:9`),
  `visionclaw-actors` (`:10`), `visionclaw-xr-presence` (`:11`),
  `visionclaw-analytics-oracle` (`:12`), `vault-migrate` (`:13`) and
  `visionclaw-integration-tests` (`:14`). The two additions are the ones the
  2026-09-04 closeout extension already recorded — this re-verification confirms
  them against the manifest rather than the prose.
- **Exclusions unchanged.** `Cargo.toml:19` — `exclude = ["xr-client/rust",
  "agentbox/crates/headroom-napi"]`, matching the Decision text.
- **Actor extraction is still partial, and the two counts in the Verification
  section measure different things.** `src/actors/*.rs` is **25** files, unchanged.
  `crates/visionclaw-actors/src/` holds **4** top-level `.rs` files —
  `lib.rs`, `protected_settings_actor.rs`, `supervisor.rs`, `voice_commands.rs` —
  and **11** files counted recursively, because `messages/` contributes the
  remaining seven. The Verification section's "4" is the top-level figure and the
  mint plan's "11" is the recursive one; they were never in conflict, and the
  recursive figure has not moved. Only three of those files are actor
  implementations, so the live tree still runs its actors from `src/`.
- **`contracts` remains a deliberate leaf.** `Cargo.toml` retains the comment that
  `visionclaw-contracts` is independently buildable via
  `cargo build --manifest-path crates/visionclaw-contracts/Cargo.toml`.
- **New observation, not previously recorded.** `crates/graph-cognition-extract/`
  exists on disk but is empty (no `src`, no `Cargo.toml`) and is **not** a
  workspace member — an orphan directory that the member census should either
  adopt or delete.

`implementation_status: partial` and `activation_status: live` are retained: the
manifest grew, the extraction did not.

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

**The frontmatter loosening flagged in the previous section is now reversed.**
That pass emptied `verified_paths` and pinned `verified_commit` to a
then-uncommitted tree, and said both "must be restored at the landing commit".
Done: `verified_paths` is back to `[Cargo.toml, src/actors,
crates/visionclaw-actors/src]` and `verified_commit` is the landing SHA
`b0bc275f6`, so the staleness gate has its teeth back.

**Governed changes since `b00c28a0d`:** `Cargo.toml`, sixteen files under
`src/actors`, and two message files in `crates/visionclaw-actors/src` — landed by
`346fff7af` (actor trim), `da2f5cac7` (GPU consolidation) and `35c2448a8` (dead
module removal).

**Workspace shape re-counted at HEAD.** `[workspace].members` has **12** entries:
`"."` plus nine `crates/visionclaw-*` and two others — `crates/vault-migrate` and
`crates/visionclaw-integration-tests` (`Cargo.toml:2-15`). This matches the
2026-09-04 closeout's count exactly; the Decision's "root plus these nine
`visionclaw-*` members" is still literally true, with the two non-`visionclaw-*`
additions being the "current additions recorded below". `exclude` is unchanged at
`["xr-client/rust", "agentbox/crates/headroom-napi"]` (`Cargo.toml:19`).

**The extraction ratio moved — by shrinking the root, not by extracting.** The
Verification block above cites "25 files against 4". At HEAD:

- `ls src/actors/*.rs | wc -l` → **23** (was 25). Two files were **deleted**:
  `src/actors/lifecycle.rs` and `src/actors/supervisor.rs`
  (`git diff --name-status` shows `D` for both), removed as dead supervision
  machinery under ADR-2045.
- `ls crates/visionclaw-actors/src/*.rs | wc -l` → **4**, unchanged. The only
  changes in that crate are two message files
  (`messages/analytics_messages.rs`, `messages/mod.rs`), both `M`.

So no actor was extracted this sprint. The gap narrowed from 25:4 to 23:4 purely
by deleting dead code in the root. `implementation_status: partial` is not merely
retained — it is confirmed by direct file-level evidence, and the `review_trigger`
(completion of the actor extraction) is no closer.

**Consequences text still accurate:** two source-of-truth trees still coexist, the
live server still runs from `src/`, and `contracts` remains a deliberate leaf
(`crates/visionclaw-contracts/Cargo.toml:19` still asserts it pulls no actix and
no neo4rs).

**Still open, unchanged:** allowed dependency directions are not machine-enforced,
no forwarding-shim-versus-competing-implementation classification exists, and no
incremental-build timing ran. File counts remain a proxy for extraction progress,
not proof of independent responsibility.

**Commands run:** `git diff --name-status b00c28a0d..HEAD -- src/actors
crates/visionclaw-actors/src`; `git diff --stat` on the same;
`ls src/actors/*.rs | wc -l`; `ls crates/visionclaw-actors/src/*.rs | wc -l`;
`find src/actors -name '*.rs' | wc -l` → 59 recursive; a Python parse of
`[workspace].members` → 12 entries.

## Landing re-verification — 2026-09-06 (2cf222406)

Governed paths changed in the Wave 3 landing commit: crates/visionclaw-actors messages: the never-sent `RefreshMetadata` message and its re-exports deleted (ADR-2097), plus `SupervisorActor` now the sole home of that type (ADR-2045 complete); the crate split and dependency direction are unchanged — ADR-2095 in fact relied on it, placing the typed ngm constructor in visionclaw-domain because adapters cannot depend on the server. Decision unaffected; `verified_commit` moved to the landing commit. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.

## EA-04 source qualification — 2026-09-07

At `e299114056c0bf3ff7ccc22f7a68efe65068e183`, request journalling remains in `src/services/acsp/client.rs`; the decision actor delegates its conditional application claim through `DecisionElevationStore` to `SqliteEnrichmentRepository`. No actor was moved into a crate, no workspace member or Cargo dependency changed, and no dependency-boundary enforcement was introduced. The extraction decision and partial status remain unchanged. The new persistence does not prove independent responsibility or incremental build improvement. Validation: the shared root library suite with `--no-default-features --features solid-pod-embed` passed1,369 tests with six ignored; no release-profile or build-timing claim follows.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `e29911405`:** `Cargo.toml` (+7: the
`[profile.dev-runtime]` profile, no member change);
`src/actors/decision_elevation_actor.rs` (elevation confidence `0.5` → `None`,
FR2.4/EXP-AC-002 — absence is now representable instead of fabricated);
`src/actors/voice_interface_actor.rs` (one doc comment, Kokoro → PocketTts);
`src/actors/elevation_actor.rs` (+368: pending-case rehydration and
reconciliation planning plus their unit tests), and rustfmt of that file in this
commit.

**Decision unaffected.** The decision governs *which crate new code lands in*,
not what root-crate actors do internally. No actor moved between crates, no
workspace member was added or removed, and the nine `visionclaw-*` members plus
the root binary are unchanged. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** the workspace is now thirteen members — `crates/vault-migrate` was deleted (ADR-2112/ADR-2113) and `crates/vault-core` + `crates/vault` added at `Cargo.toml:13-14`, so the count in the 2026-09-04 review above reads "twelve" and names `vault-migrate`; both are superseded by this note. In `src/actors/`, `elevation_actor.rs` drafts frontmatter-only OKF pages instead of a `json-ld` fence, the blocked `ProcessOntologyData` message (and its `LogseqPage` import) was deleted from `messages/ontology_messages.rs`, and `optimized_settings_actor.rs` dropped the legacy `logseq` path alias (ADR-2115). `crates/visionclaw-actors/src/messages/ontology_messages.rs` lost one doc-comment line.

**Decision unaffected.** No actor crossed a crate boundary and the thin-root-plus-crates shape is intact; removing `ProcessOntologyData` deletes one of the root-internal dependencies that blocked extraction rather than adding one. `.github/workflows/ci.yml` was corrected in the same commit to build `vault-core` and `vault` in place of the deleted crate. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at 853c4a069 (Sovereign Corpus landing)

**Governed changes since `a32abac57`:** `Cargo.toml` adds the root dependency on `crates/vault-core`; `crates/visionclaw-actors/src/messages/ontology_messages.rs` changes one comment ("Logseq-based" → "validation/report surface"). **Decision unaffected.** `vault-core` is a leaf domain crate with no dependency on server layers, so the hexagonal direction of dependencies holds. `verified_commit` moved to the landing commit. Gates at that commit: vault 294 + vault-core 111 + golden parity 15/15; server lib 1,444; corpus_local_sync 4, vault_gate_test 18, jsonld_validator_test 3; client tsc clean; fmt and clippy -D warnings clean on the crates.

## Re-verification — 2026-10-02 at 805219679 (space/Earth domain registry)

**Governed changes since `853c4a069`:** `src/actors/gpu/force_compute_actor.rs:1175` and `src/actors/gpu/gpu_resource_actor.rs:228` replace their hard-coded six-code domain → class-ID tables with `vault_core::domains::domain_class_id` (ADR-2118). The charge rule is the same (known domain 0.6 / 0.3, unknown 1.2 / 2.5). `Cargo.toml` and `crates/visionclaw-actors/src` are unchanged. **Decision unaffected.** The root already depends on `vault-core` (`Cargo.toml:51`). That crate's `[dependencies]` are serde/regex/sha2-class leaves with no server-layer crate, so the dependency direction holds. No actor crossed a crate boundary and the member count is unchanged. `verified_commit` moved to the landing commit. No build or test gate ran for this re-anchor; it is a source reading only.

## Re-verification — 2026-10-02 at 8bdece469 (DAG rank provenance, ADR-2035)

**Governed change since `805219679`:** `src/actors/gpu/force_compute_actor.rs` replaces `is_directed_hierarchy_relation` with `hierarchy_pairs`, which ranks only edges for which `Edge::asserts_subsumption` holds. **Decision unaffected, and the change follows it.** The subsumption rule is domain knowledge, so it lives on the domain model in `crates/visionclaw-domain/src/models/edge.rs` with the new `RDFS_SUBCLASS_OF_IRI` and `DOMAIN_MEMBER_EDGE_TYPE` constants; the actor in the root binary only consumes it. No crate was added or moved, and `Cargo.toml` and `crates/visionclaw-actors/src` are unchanged. Tests: `cargo test --lib -- dag_rank_tests …` (69 pass), `cargo test -p visionclaw-domain` (275 pass).

## Re-verification — 2026-10-02 at c0906ed6e201dd09b3e9baab642c0b0b67adca88

`c0906ed6e` adds actor messages (`UpdateChainPayments`, `GetChainPayments`) and their handlers inside `src/actors`, and a pure projection module in `src/services`. Nothing moves between crates, and the split this record tracks is neither advanced nor reversed. The decision holds unchanged.

## Re-verification — 2026-10-03 at fdcbc9120fda25fd93fdaee744d68d2c00713d6b

`1d3e14a30` and `fdcbc9120` change `Cargo.toml` (the solid-pod-rs pin, feature `mrc20`, a `[patch.crates-io]` for `nostr-bbs-core`; ADR-2111, S4 amendment). Workspace members are unchanged, nothing moves between crates, and `src/actors` and `crates/visionclaw-actors/src` are untouched. The decision holds unchanged.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`1e55daebb` (`Cargo.toml`: the `nostr-bbs-core` git patch is removed and the crates.io pin used) leaves `[workspace].members` unchanged. In `780eb3edb`, `src/actors/elevation_actor.rs` and `decision_elevation_actor.rs` change only their panel-key lookup. The new loader is in the root `src/services/acsp/`, beside the ACSP client it serves. That adds nothing to the extraction backlog and moves nothing across a crate boundary. `implementation: partial` stands. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `Cargo.toml` adds the workspace member `crates/visionclaw-memory-cloud` (pure logic, no server-layer dependency), root dependencies `tokio-postgres 0.7.18`, `deadpool-postgres 0.14.2` and the new crate, and a `[profile.dev.package.visionclaw-memory-cloud] opt-level = 3` override. Line citations into `Cargo.toml` after line 15 shift by +1, after line 128 by +8 and after line 310 by +14. **Decision unaffected, and the change follows it.** The new crate holds only pure logic (serde, sha2, thiserror) and depends on no server layer; I/O stays in the root binary's service and handler. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:** `crates/visionclaw-actors/src/messages/client_messages.rs` adds `RelayToUserSessions` (actix and std only, alongside `SendToClientText`). The root re-exports it (`src/actors/messages/{client_messages,mod}.rs`), and `src/actors/client_coordinator_actor.rs` adds `ClientManager::relay_text_to_pubkey`, its handler and a probe-actor test. **Decision unaffected, and the change follows it.** The new message is domain-safe, so it lives in the domain crate. The coordinator still reaches sessions only through `ClientRecipients`, so no `handlers::*` import enters the actor layer. `implementation: partial` stands. Verified by source reading plus `cargo check --lib --tests` and `cargo test --lib -- session_relay relay_reaches_only client_coordinator` (11 pass).

## Re-verification — 2026-10-07 (089f196d6)

`client_coordinator_actor.rs` changed in how broadcasts handle a full client mailbox: the frame is skipped for that client and it stays registered, and only a closed mailbox is evicted (`settle_broadcast_result`). The crate boundaries this record governs are unchanged. The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-actors/src/messages/analytics_messages.rs`: `SetNodeSSSP` carries a `SharedNodeSssp` alias of the same type; doc list indentation; `crates/visionclaw-actors/src/protected_settings_actor.rs`: a test builds `ProtectedSettings` with a struct literal; `crates/visionclaw-actors/src/supervisor.rs`: a needless borrow and an unused test import removed; `src/actors/agent_beam_actor.rs`: `map_or(true, ..)` becomes `is_none_or(..)`; `src/actors/agent_monitor_actor.rs`: a redundant closure removed; `src/actors/client_coordinator_actor.rs`: the V3 encoder call passes its five class-id sets as one `NodeClassIds` (same sets, same bytes); struct-literal `ClientFilter` in tests; `src/actors/client_filter.rs`: tests build `ClientFilter`/`Metadata` with struct literals; `src/actors/elevation_actor.rs`: a test helper builds `Node` with a struct literal; `src/actors/event_coordination.rs`: an unused test import removed; `src/actors/gpu/analytics_supervisor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/analytics_telemetry.rs`: `>= before + 1` becomes `> before` in a test; `src/actors/gpu/anomaly_detection_actor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/clustering_actor.rs`: coherence clamp written as `clamp` with the old NaN -> 0.1 mapping kept explicitly; test struct literals; `src/actors/gpu/constraint_actor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/context_bus.rs`: a `match` on `send` becomes `unwrap_or_default()` (0 when no receivers, as before); `src/actors/gpu/force_compute_actor.rs`: `initialize_graph` is passed borrowed slices; utilisation uses `clamp(0, 100)`; doc paragraph breaks; `src/actors/gpu/gpu_manager_actor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/gpu_resource_actor.rs`: `initialize_graph` is passed borrowed slices (same data uploaded); `src/actors/gpu/graph_analytics_supervisor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/ontology_constraint_actor.rs`: the unused report-based `apply_ontology_constraints`/`report_axioms_to_domain` pair deleted; the live `ApplyMaterializedAxioms` -> `ingest_domain_axioms` path is unchanged; `src/actors/gpu/pagerank_actor.rs`: `% 2 == 0` becomes `is_multiple_of(2)`; `src/actors/gpu/physics_supervisor.rs`: `Default` delegating to `new()` added; a needless `return` removed; `src/actors/gpu/resource_supervisor.rs`: `Default` delegating to `new()` added; `src/actors/gpu/semantic_forces_actor.rs`: `SemanticConfig`'s field-wise `Default` becomes `#[derive(Default)]` (same field defaults); `src/actors/gpu/shared.rs`: mean computation time uses `checked_div(..).unwrap_or(0)`; doc paragraph break; `src/actors/gpu/shortest_path_actor.rs`: the shared SSSP map field uses the `SharedNodeSssp` alias; `src/actors/gpu/stress_majorization_actor.rs`: `Default` delegating to `new()` added; a range check written with `contains`; `src/actors/graph_service_supervisor.rs`: `UpdateSimulationParams` is boxed in the two message enums and unboxed when forwarded; auto-trigger scheduling passes the fn pointer directly; `src/actors/graph_state_actor.rs`: `iter_mut` over `(_, v)` becomes `values_mut()`; `src/actors/messages/analytics_messages.rs`: re-exports `SharedNodeSssp`; `src/actors/messages/mod.rs`: re-exports `SharedNodeSssp`; `src/actors/messages/physics_messages.rs`: a `clone()` of a `Copy` id removed; `src/actors/mod.rs`: `PhysicsState`'s field-wise `Default` becomes `#[derive(Default)]`; `src/actors/multi_mcp_visualization_actor.rs`: two large enum fields are boxed (serde serialises the box transparently); `src/actors/ontology_actor.rs`: doc paragraph break; `src/actors/optimized_settings_actor.rs`: `if let Ok(_)` becomes `.is_ok()`; `src/actors/physics_orchestrator_actor.rs`: tests build `SimulationParams` with struct literals; `src/actors/presence_actor.rs`: a test helper's return type uses a local alias; `src/actors/semantic_processor_actor.rs`: readability uses `clamp(0, 100)`; struct-literal defaults. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `Cargo.toml`: adds `subtle = "2.6.1"` as a direct dependency for the constant-time `X-Agent-Key` comparison (`utils::agent_key`).
- `crates/visionclaw-actors/src/supervisor.rs`: deletes the uncalled `should_restart` and the never-read `ActorState.session_id` / `RestartAttempt.supervisor_name` fields.
- `src/actors/agent_beam_actor.rs`: deletes the uncalled `gluon_deferral_note`.
- `src/actors/agent_monitor_actor.rs`: deletes the never-read `last_poll` field.
- `src/actors/gpu/clustering_actor.rs`: deletes the uncalled `generate_cluster_color`.
- `src/actors/gpu/force_compute_actor.rs`: deletes the never-read `last_step_start` and two actor-address fields that were always `None`.
- `src/actors/gpu/gpu_resource_actor.rs`: deletes the unused `MAX_NODES` / `MAX_GPU_FAILURES` constants and the never-read `last_failure_reset`.
- `src/actors/gpu/pagerank_actor.rs`: deletes an uncalled private `compute_pagerank` helper; the message-handler path is unchanged.
- `src/actors/gpu/semantic_forces_actor.rs`: deletes a duplicate, uncalled FFI extern block and its private `#[repr(C)]` mirrors (call sites use `gpu::kernel_bridge`), the uncalled `config_to_gpu` / `calculate_type_centroids`, four never-read fields and the unused `TypeCentroids`; the relationship-buffer upload passes the canonical type directly instead of through an unsafe slice cast.
- `src/actors/gpu/stress_majorization_actor.rs`: deletes two uncalled private methods.
- `src/actors/graph_service_supervisor.rs`: deletes the uncalled `buffer_message` and the never-read `message_buffer_size`.
- `src/actors/messages/physics_messages.rs`: `ReloadRelationshipBuffer.buffer` carries the canonical `gpu::semantic_forces::DynamicForceConfigGPU` (identical `#[repr(C)]` layout).
- `src/actors/ontology_actor.rs`: deletes three uncalled private methods.
- `src/actors/optimized_settings_actor.rs`: deletes never-read fields, enum variants and a cache-entry hash nobody read; redis-only items are gated `#[cfg(feature = "redis")]` instead of allowed.
- `src/actors/physics_orchestrator_actor.rs`: deletes two uncalled private methods.
- `src/actors/semantic_processor_actor.rs`: deletes four never-read fields.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

The merge adds `src/actors/gpu/physics_restore.rs` (boot and supervisor-restart physics push), `socket_flow_handler/heartbeat.rs` and `transport.rs`, and the new message types `SetPhysicsSettingsSource`, `CloseClientSession` and `TransportCloser`. It also adds stall eviction to `client_coordinator_actor.rs` (`record_congestion` `:315`, `evict_stalled` `:329`) and wires `broadcastFps` through `force_compute_actor.rs` and `optimized_settings_actor.rs`. All of this is actor-layer or handler code in the root crate, which already held these modules. The only root-binary change is one `on_connect` registration (`src/main.rs:1234`). No new workspace member was added and nothing moved across a crate boundary. The coordinator still sees the socket actor only through type-erased `ClientRecipients` (ADR-090 A6-S4), now built by `ClientRecipients::new(..)` with a fourth recipient for `CloseClientSession`. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 at d38d430e6
Commit d38d430e6 adds restart re-wiring inside existing actors (`physics_supervisor.rs` announces replacement `ForceComputeActor`s; the orchestrator and client coordinator subscribe). New messages live in `src/actors/messages/physics_messages.rs`. No crate boundary or layer moved. Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 adds a pure workspace crate, `crates/visionclaw-tri-layout` (no dependencies, MIT), which the server and the XR client both link. It moves the display projection out of `force_compute_actor.rs` into `src/actors/gpu/display_projection.rs` (registered in `gpu/mod.rs`). New domain logic lives in a crate and the root keeps the actor glue, as this record asks. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at 67ba41c98
Merge of feat/tri-separation (ground-plane triangle layout, ADR-2135) with main's restart re-wiring (d38d430e6). Both sides' notes above apply unchanged; the merge combines independent hunks. Decision holds.

## Re-verification — 2026-10-07 at ebb9cd174
fix/ws-heartbeat-60s only moves doc comments back onto their own handlers in `gpu_manager_actor.rs` and `physics_supervisor.rs` and documents the new subscription handlers. No layer or crate boundary changes. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`display_projection.rs` and `force_compute_actor.rs` drop the separation parameter: the triangle is always on at `visionclaw_tri_layout::SEPARATION`. The projection still sits in the server's GPU adapter and takes its geometry from the shared crate. Crate boundaries are unchanged. Decision holds. Server lib 1,568 passed, clippy `-D warnings` clean. Citations at 31bc3d3a1: `src/actors/gpu/display_projection.rs:110` (`display_mode`: triangle whenever populations are known), `:204` (`TriangleFrame::separated()`), `:324` (no-overlap test); `src/actors/gpu/force_compute_actor.rs:2046`, `:2987` (`LayoutParams::new(axis, dual)`); `crates/visionclaw-tri-layout/src/lib.rs:101` (`SEPARATION`).

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

The H4 tracker rewrite stays inside the root binary's `src/actors/messaging/` (`message_tracker.rs:85` `MessageTracker`, `:184` deadline check; nothing is resent, retry machinery removed). `src/actors/gpu/force_compute_actor.rs` adds acks for `UpdateGPUGraphData` (`:3279`, ack `:3309`) and `UploadConstraintsToGPU` (`:3513`, ack `:3542`); `src/actors/physics_orchestrator_actor.rs` gains test-only probes and tests. No module moves between the root binary and the `visionclaw-*` crates. Decision holds. Server lib 1,575 passed, clippy `--all-targets -D warnings` clean.

## Amendment — 2026-10-19

Re-verified at `b4a175412`. The decision (new code in the crate matching its layer, thin root, gdext and headroom excluded) stands, `implementation_status: partial` stands, and the Verification section's membership and file counts have moved. Governing doc updated in the same change: `docs/BASELINE-architecture.md` ("Crate layout", whose census still said twelve and 23).

**Workspace at HEAD: sixteen members** (`Cargo.toml:2-19`): the root plus `visionclaw-contracts`, `-domain`, `-protocol`, `-wire`, `-adapters`, `-gpu`, `-ontology`, `-actors`, `-xr-presence`, `-analytics-oracle`, `-integration-tests`, `-memory-cloud`, `-tri-layout`, `vault-core` and `vault`. Additions since the nine-crate census: `vault-core` and `vault` (replacing `vault-migrate`), `visionclaw-integration-tests`, `visionclaw-memory-cloud` (ADR-2133), `visionclaw-tri-layout` (ADR-2135) and `visionclaw-wire` (ADR-2143 A5). `exclude` is unchanged (`Cargo.toml:23`). `crates/graph-cognition-extract` no longer exists. `codescape/` is deliberately not a member (isolation rule in `AGENTS.md`).

**Extraction ratio: widened.** `src/actors/*.rs` is **25** files (was 23 at the last count, 25 at the first), 63 recursively; `crates/visionclaw-actors/src` is 4 top-level files (`lib.rs`, `protected_settings_actor.rs`, `supervisor.rs`, `voice_commands.rs`), 11 recursively. `protected_settings_actor.rs` and `voice_commands.rs` exist in both trees. Recent actor-layer code (`position_stream.rs`, `agent_demo_director.rs`) was added to the root, consistent with the record's own "extraction unfinished" consequence but not with any progress on it.

**Dependency direction holds.** No crate depends on `visionclaw-server`; the inter-crate edges are `actors`, `adapters`, `ontology`, `gpu` and `protocol` on `domain` (plus `gpu` on `analytics-oracle`, `protocol` on `wire`); `contracts` stays a leaf with serde, serde_json, chrono and uuid only (`crates/visionclaw-contracts/Cargo.toml:27-31`). The "intended layer direction" is still enforced only by those Cargo edges, with no machine check of the rule that the root may not be imported by crates beyond what Cargo already forbids.

## Re-checked at 8e380aad3 (2026-10-20)

Governed change since 2107637d6: `Cargo.toml` solid-pod-rs crates 0.5.0-alpha.13 → alpha.17 (db7ea58de); no workspace member, feature or crate boundary changed. Decision intact.

Re-verified 2026-10-30 at c75004696: `Cargo.toml` adds the member `crates/visionclaw-jev`, so the workspace is now **seventeen** members (`Cargo.toml:2-20`); `exclude` moved to `Cargo.toml:24` and is unchanged in content. The new crate depends on external crates only (serde, serde_json, async-trait, log, futures-util, tokio, reqwest; `crates/visionclaw-jev/Cargo.toml:12-19`), so no layer edge is added and nothing depends on `visionclaw-server` from it. The earlier note that no workspace member changed is superseded by this count; `docs/BASELINE-architecture.md` census updated in the same change. The decision and `partial` status hold.

Re-verified 2026-10-30 at 17e3cdda0: `Cargo.toml` changed only in `[profile.dev-runtime]` (ADR-2156); workspace members and crate split unchanged, claim holds.

Re-verified 2026-10-31 at db37a3313: governed change since 8775359e3 is `layer_direction.rs` only (the `rooted` case now asserts exactly one violation; a stale-row case removes `visionclaw-xr-presence` and asserts one). Checker logic and the `ALLOWED` table are unchanged, and the close-out's allow-list wording is corrected in the same change. Re-run: `git diff 8775359e37a394d1558bb8b5317d37a92973288e..db37a331370b967dba0b8ce3ed6bedeb92e576c2 -- crates/visionclaw-integration-tests/tests/layer_direction.rs`. Decision and `partial` status hold.

## Close-out 2026-10-31

**Closed: the machine check of dependency direction.** `crates/visionclaw-integration-tests/tests/layer_direction.rs` runs `cargo metadata --no-deps --offline` over the workspace and fails on (1) any workspace-internal edge (normal, build or dev) outside a per-crate allow-list, (2) any member depending on `visionclaw-server`, and (3) any member absent from the allow-list, so a new crate must declare its layer in the same change. The allow-list is the graph recorded in the 2026-10-19 amendment plus the two `vault` edges it omitted (`vault → vault-core` and `vault → visionclaw-jev`; the latter was added by `a457c0d52`, an incoming edge the 2026-10-30 note above, "so no layer edge is added", did not mention, so that note was wrong on that point): `adapters`, `ontology` and `actors` on `domain`; `protocol` on `domain` and `wire`; `gpu` on `domain` and `analytics-oracle`; `vault` on `vault-core` and `jev`; everything else a leaf. `gpu → analytics-oracle` is a dev-dependency only; the checker treats normal, build and dev edges alike, so a future normal edge there would also pass. A second test feeds the checker a synthetic upward edge, a root import and an unclassified member and asserts each is flagged. CI: the `rust-cpu` job's hermetic integration step now runs `--test layer_direction` (`.github/workflows/ci.yml`). `docs/BASELINE-architecture.md` ("Crate layout") records it.

**Commands run:** `cargo test -p visionclaw-integration-tests --test layer_direction` → 2 passed, 0 failed.

**Duplicated `protected_settings_actor.rs` / `voice_commands.rs`: not deleted.** Neither copy is dead. The root copies (148 and 276 lines) are the live ones (`crate::actors::protected_settings_actor` in `src/app_state.rs`; `crate::actors::voice_commands` in `speech_service`, `voice_tag_manager`, `speech_voice_integration`). The crate copies (349 and 422 lines) have no consumer outside the crate, but they are larger, different implementations with their own tests, not forwarding shims. Choosing which wins is the extraction decision itself, so it stays open.

**Remains (status stays `partial`):** the actor move (`src/actors` 25 top-level files against 4 in the crate), reconciling the two diverged copies above, and incremental-build timing. The dependency direction is now enforced; module ownership is not.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** ADR-2140 item 1 removes the `SetLayoutMode` message and handler and the actor's mode override, and adds `migrate_layout_mode` to `physics_restore.rs`. All of it is actor-layer code in the root crate, which already held these modules; `Cargo.toml` and `crates/visionclaw-actors/src` are unchanged (`git diff --stat` over them is empty), no crate was added and nothing crossed a boundary. **Decision holds.** Line citations in this record that name `force_compute_actor.rs` have moved; the functions they name are unchanged. Re-run: `git diff --stat 75b72416b 93302275e -- src/actors/gpu/force_compute_actor.rs src/actors/gpu/physics_restore.rs src/actors/messages/mod.rs src/actors/messages/physics_messages.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Scoped re-verification — 2026-11-01, ADR-2168

The manifest adds a registry compiler dependency and its default feature. Workspace members, exclusions and existing layer dependencies are unchanged; this does not close the broader extraction boundary.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Scoped patch re-verification — 2026-11-01

Only the Ontomark compiler minimum and registry lock move from 0.6.2 to 0.6.3
in this record's governed paths through `efbd7f6f080df06ecb580254bddabcee59d4fbf8`.
The manifest feature graph and consumer implementation are unchanged. Registry
vault/core tests, strict Clippy, the actual local-module tests and the server
library compile check pass; prior runtime and activation limits remain.

Merged-tree verification: the governed paths at `1385320196d744c474ff8266f664cc95ca6c7c7e` differ from
`f1fa1862c00ad627af8f45249d51b94c3a1c238f` only in the compiler minimum version.
The incoming actor changes retain their preceding review and evidence above;
this patch does not claim a fresh full review of the grab implementation.

The subsequent incoming `d6c091f0f` changes settle-speed/damping choices inside
`src/actors/gpu/force_compute_actor.rs`. Review of its 32-line actor diff confirms
no crate boundary, member or dependency edge changes; the actor extraction remains
partial. The combined `fcb924be9` server library compile check passes. This scoped
layer assessment does not accept or re-test the new physical behaviour.

## Re-verification — 2026-11-01
Re-verified at `d5c46cdd8`: the change is `StepTiming` kernel sub-phases in `force_compute_actor.rs` and stage marks in `execution.rs` (root crate only; no workspace edge added). `cargo test -p visionclaw-integration-tests --test layer_direction` passed (2 of 2). Note: root-crate `utils::unified_gpu_compute` now calls `actors::gpu::force_compute_actor::kernel_stage_*`, a module-level edge this crate-level test does not model.

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `force_compute_actor.rs` gains the `hold_springs` field on `StepOverrides`, one `set_hold_springs` call before the physics step and tests. No crate boundary, member or dependency edge changes; the actor extraction remains partial. Re-stamped from `fcb924be9` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- src/actors/gpu/force_compute_actor.rs` → `1 file changed, 64 insertions(+)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

`cargo test -p visionclaw-integration-tests --test layer_direction` passed (2 of 2). The governed change to `force_compute_actor.rs` is the hold-spring plumbing (`hold_springs` on `StepOverrides`, one setter call) and the `StepTiming` kernel sub-phases; no crate boundary, member or dependency edge changes. Root-crate `utils::unified_gpu_compute` calling `actors::gpu::force_compute_actor::kernel_stage_*` stays a module-level edge the crate-level test does not model. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- Cargo.toml src/actors crates/visionclaw-actors/src crates/visionclaw-integration-tests/tests/layer_direction.rs .github/workflows/ci.yml` → `1 file changed, 149 insertions(+), 2 deletions(-)`.

## Re-stamp — 2026-11-01 (constraint scheduling, `e2afd65d6`)

Re-read against `force_compute_actor.rs` at `e2afd65d6`: the change is a `constraints_dirty` flag, `replace_constraint_cache`, `sync_constraints` and tests. No crate boundary, member or dependency edge changes; the actor extraction remains partial. `cargo test --lib`: 1794 passed. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- src/actors/gpu/force_compute_actor.rs`.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` adds one root-binary actor module (`src/actors/agent_roster_feed.rs`, re-exported in `src/actors/mod.rs`) and removes the bots store from `graph_state_actor.rs`. It changes message shapes in `messages/agent_messages.rs` and forwarding in `graph_service_supervisor.rs`, `agent_beam_actor.rs` and `agent_monitor_actor.rs`. All of it stays inside the root binary's actor layer. No crate boundary moves and no new path dependency is added. The split this record decides is unchanged.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `agent_roster_feed.rs` `apply` takes the producers' targets and `set_target` is gone; `DONE_RUN_MS` and the timer retirement are deleted (`MAX_HELD_FINISHED` bounds held agents); `agent_beam_actor.rs` passes the targets in; `agent_monitor_actor.rs` changes a comment. Layering is unchanged: `cargo test -p visionclaw-integration-tests --test layer_direction` 2 passed. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

## Re-verification — 2026-10-31 (`ff849f2ba`)

Re-stamped at the merge of `phys/integrate` and `viz/edge-tracking` (`ff849f2ba`). The governed-path delta since `e2afd65d6` is the ADR-sprint work recorded in ADR-2169, 2172, 2173, 2174 and the 2026-11-01 consolidation commits. The delta was read from the diff, not re-run against this record's acceptance tests. Re-run: `git diff e2afd65d6..ff849f2ba -- $(verified_paths)`.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `ff849f2ba` are additive: `Cargo.toml`: a workspace member and path dependency for `crates/visionclaw-splat`; no profile, feature or other dependency changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff ff849f2ba..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path changes since the last stamp, all in `6b811f7a1`: `physics_orchestrator_actor.rs` (`held_nodes` becomes a node-to-holder map; the hold bookkeeping moves into `track_hold_owner`), `messages/physics_messages.rs` (`NodeInteractionMessage` gains `holder`) and `gpu/physics_supervisor.rs` (one redundant `return` removed). These are changes inside the actors that stay in the root; no crate boundary, dependency direction or `layer_direction.rs` rule is touched. **Decision unaffected:** the split, its enforced direction and the `partial` status stand.

Re-run: `git diff 5c94c3cbd..81e711267 -- Cargo.toml src/actors crates/visionclaw-actors/src crates/visionclaw-integration-tests/tests/layer_direction.rs .github/workflows/ci.yml`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): this branch removed `ProtectedSettingsActor` from both `src/actors/` and `crates/visionclaw-actors/` (the duplicate the crate split left), `SetNodeSSSP` from both message modules, and the networking deps from `Cargo.toml`; `semantic_processor_actor.rs` reads an optional `last_modified`. The crate boundaries are unchanged. Not re-stamped: other governed paths changed before this branch and need their own re-verification. **Decision unaffected.**

## Amendment — 2026-11-06 (re-verified at `809a859aa`)

The Close-out's "Remains" item names two diverged copies, `protected_settings_actor.rs` and `voice_commands.rs`, and says the root `protected_settings_actor` is live in `src/app_state.rs`. That no longer holds. `7a0674e79` deleted `ProtectedSettingsActor` from both trees. The crate's top level is now `lib.rs`, `supervisor.rs`, `voice_commands.rs` and `messages/` (`crates/visionclaw-actors/src/lib.rs:17-19`). `src/actors/mod.rs` no longer declares the module. Only `voice_commands.rs` is still duplicated; its root copy is the live one (`speech_service`, `voice_tag_manager` and `speech_voice_integration` import `crate::actors::voice_commands`). `src/actors` has 25 `.rs` files at the top level, `mod.rs` included.

Other governed changes since `81e711267`, all inside the root actor layer, none moving a crate boundary:
- the visibility sweep (`client_coordinator_actor.rs`, `client_filter.rs`, the analytics supervisors and `pagerank_actor.rs`);
- `UpdateClientFilter.server_remove` in the crate's message copy (`crates/visionclaw-actors/src/messages/client_messages.rs:87-89`);
- the removal of `SetNodeSSSP` from both message modules and of the networking dependencies from `Cargo.toml`.

No `crates/*/Cargo.toml` changed. **Decision and `partial` status hold.** The remaining extraction work is the actor move, reconciling `voice_commands.rs`, and build timing. Re-run: `git diff --stat 81e711267..809a859aa -- <verified_paths>`. I checked this by reading that diff; `layer_direction` was not re-run for this stamp.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `809a859aa`:
- `crates/visionclaw-integration-tests/tests/layer_direction.rs` (`c405f13b0`): `("visionclaw-splat", &[])` joins `ALLOWED` (`:35`). The splat crate, already a workspace member (`Cargo.toml:20`), is declared a leaf with no workspace dependencies.
- `src/actors/agent_roster_feed.rs` (`bd170e81a`, `cargo fmt --all`): line wrapping only. With whitespace and trailing commas stripped, the file is byte-identical at both commits.
- `.github/workflows/ci.yml` (`9f2e75fa3`): `push` and `pull_request` gain a `paths:` filter, and every job gains `timeout-minutes`. The filter includes `crates/**` and `Cargo.toml`, so any change that could move a crate boundary still triggers `rust-cpu`. That job runs `layer_direction` (`:154`).

No actor moved between crates. **Decision and `partial` status hold.** Re-run: `git diff 809a859aa..7bd25427e -- <verified_paths>`. Checked by reading that diff; `layer_direction` was not re-run for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The actor changes implement ADR-2192 inside the existing root tree: per-client filter counts and deterministic caps; separate ontology/user constraint caches with one device writer; stored constraint policy routed through the GPU manager and physics supervisor; and archive-before-persist migration of the retired strength setting. The message types change accordingly. No actor is extracted into the actor crate, the crate membership and layer-direction test are unchanged, and the extraction remains partial. Cargo dependency versions move, while CI removes its push trigger and retains pull-request/on-demand definitions. Source review does not repeat the earlier compilation or runtime receipts.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. `.github/workflows/ci.yml` (`d1d3fa0d5`) gates the advisory `client-quality` job to `workflow_dispatch` (`:254`). `rust-cpu` (`:92`) and its `--test layer_direction` step (`:138`) are unchanged, and the pull-request filter still includes `crates/**` and `Cargo.toml` (`:48`, `:52`), so a crate-boundary change still triggers the machine check. Decision intact.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). The member list above is a historical count; current members are in `Cargo.toml`. The new crate is a leaf tool with no dependency on the server layers. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `Cargo.toml` gains the path dependency `visionclaw-backup = { path = "crates/visionclaw-backup" }` and a comment line (two lines, after the `visionclaw-ontology` entry); `Cargo.lock` gains one dependency line for the root package and no registry package. Line numbers after `:57` of `Cargo.toml` move down by two. The `[workspace].members` list holds 19 entries (`.` plus 18 crates), `visionclaw-backup` among them. The root crate now depends on `visionclaw-backup`, a leaf with no workspace dependency (it imports only external crates). Checked by running `cargo test -p visionclaw-integration-tests --test layer_direction`: it failed because the backup crate had no declared layer (a defect of this branch), and passes now that `layer_direction.rs` lists `visionclaw-backup` as a leaf. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

Re-verified 2026-11-17 at c143ef890: `src/actors/decision_elevation_actor.rs` (decision-case spec extracted into `case_spec_for`, category now `knowledge_enrichment`), `elevation_actor.rs` (a contract test) and `task_orchestrator_actor.rs` (a `Stopped` task state is swept like `Completed`/`Failed`); this record makes no claim about it.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff c143ef890..b188b0397` over the governed paths). The split is still partial and nothing moved between crates. Counts and anchors this record gave have moved: `src/actors/*.rs` is now **26** files (was 23 at the count above) because `graph_readiness.rs` (boot gate, `AppState`-owned, no process-wide state) and, under `src/actors/gpu/`, `edge_csr.rs` (imports only `visionclaw_domain`) were added; `[workspace].members` is unchanged (the only manifest changes are the `rusqlite` 0.31 to 0.43 and `tokio-rusqlite` 0.5 to 0.10 pins in `Cargo.toml:100-101`, mechanical, RUSTSEC-2026-0459). The `visionclaw-backup` leaf now pins `rusqlite 0.43` to match, so the 2026-11-16 note's "reuses rusqlite 0.31.0" no longer describes `Cargo.lock`. No crate manifest gains a dependency edge (the only manifest edits are the version pins), so the layer direction is unchanged. `cargo test -p visionclaw-integration-tests --test layer_direction` was not run (no build in this pass). Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `b188b0397`: `src/actors/event_coordination.rs` is deleted (CD-F1: `initialize_event_coordinator` had no caller) and `src/actors/mod.rs` drops its two lines. The 2026-clippy paragraph above that mentions an unused test import in that file is historical. No crate boundary, port or adapter in this record moved. Re-run: `git diff b188b0397..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff 745a46f12..66326c866` over the governed paths). Governed changes since `745a46f12`: `Cargo.toml` (dependency bumps (`validator` 0.20, `utoipa` 6, `utoipa-swagger-ui` 10, `lru` 0.16.3, the four `solid-pod-rs` crates to 0.5.0-alpha.26, `horned-functional` removed), `shared-corpus-layout` in the default features, and the workspace members listed there. ) and `src/actors/elevation_actor.rs` (one `vault::parse` call takes a `Rules` argument; no import or crate boundary moved). **Counts moved:** the workspace now has **19** members (the 12 this record counted, plus `visionclaw-wire`, `visionclaw-integration-tests`, `visionclaw-memory-cloud`, `visionclaw-tri-layout`, `visionclaw-jev`, `visionclaw-splat`, `visionclaw-backup`); `exclude` is unchanged (`xr-client/rust`, `agentbox/crates/headroom-napi`). `layer_direction.rs` and `ci.yml` are unchanged since the stamp. The split is still partial; the decision holds.

## Re-verification — 2026-12-20 (`94038d579`)

Governed changes in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `Cargo.toml` bumps `nostr-bbs-core` to 1.0.0-beta.23; `src/actors/elevation_actor.rs` records the signed kind-31402's event id on a newly opened case (`request_event_id`) and builds its `PanelDefinition` and `ActionRequest` from the forum crate's types; `src/actors/decision_elevation_actor.rs` builds the same two types from the crate. No crate boundary or workspace member moves; the root crate gains `src/services/signed_decision.rs`. The decision holds.

## Re-verification — 2026-12-20 (`6a498d9a7`)

The governed actor changes are configuration and wiring only: the elevation and decision-elevation actors pass the enrichment store to the decision subscription as its cursor (`9261a2fad`); `agent_monitor_actor.rs` and `task_orchestrator_actor.rs` handle an unconfigured Management API or MCP host (`6a498d9a7`). No crate boundary moves. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `Cargo.toml` adds a direct `nostr = 0.43.1` dependency (default features off; `std`, `nip44`, `nip46`) to switch on NIP-46 in the version `nostr-sdk` 0.43 already locks; `Cargo.lock` gains only an edge from `nostr` 0.43.1 to the already-present `aes`. Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): the elevation actors' `CaseDecision` record carries the responder's roster label, a no-human-signer mark and the request signer into the stored row (`decision_record`); the relay intake labels the responder from the roster and refuses a custodial key answering this service's own request unless agent-only sign-off is allowed. Gate, PR and status logic are untouched. The crate split is untouched. The decision holds.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/actors/elevation_actor.rs` (`dfc130782`): the approve path no longer opens an ontology pull request when its decision record is refused by the store; no crate boundary or dependency changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs`, `src/actors/decision_elevation_actor.rs` (`df0b05275`, `75ff68f60`): the actors open cases insert-only, bind approvals to the request they cite, and read the production profile from the one determination in `src/config/security_profile.rs`. They stay in the root crate; no crate boundary moves.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`54c63b4d7`)

Governed change in `7a5624582..54c63b4d7` (branch `fix/golden-thread-2026-12-20`, one state machine for an elevation case after an independent review; ADR-2233 note of the same date):

- `src/actors/case_application.rs` (new, `pub(crate)`), `src/actors/elevation_actor.rs`, `src/actors/decision_elevation_actor.rs`, `src/actors/mod.rs`: the two elevation actors share one application module and drive from the store. Both stay in the root crate's `src/actors`, which this decision leaves in the root binary; no crate boundary or layer direction changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/case_application.rs`, `src/actors/elevation_actor.rs`, `src/actors/decision_elevation_actor.rs` (`e673cf23c`), `src/services/github_pr_service.rs` (`b7b9efd49`): the boot reconciliation, drive gate and pre-request check stay in the root crate's actor layer, reading the store through the existing adapter; the pull-request service stays a root-crate service. No crate boundary, dependency or `Cargo.toml` changes (`crates/` untouched).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`1c2640eda`)

Governed change in `ed5a5dcea..1c2640eda` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/case_application.rs`, `src/actors/elevation_actor.rs`, `src/actors/decision_elevation_actor.rs` (`d3c1d94e5`, `1c2640eda`): the re-check of unconfirmed requests, the expiry shared by boot and the cycle, and the drive gate's back-off stay in the root crate's actor layer, reading the store through the existing adapter. The class-elevation actor's boot-only reconciliation planner is deleted. No crate boundary, dependency or `Cargo.toml` changes (`crates/` untouched).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`937e89d51`)

Governed change in `459064b4a..937e89d51` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date): `src/actors/case_application.rs`, `src/actors/decision_elevation_actor.rs` and `src/actors/elevation_actor.rs` change inside the existing root actors only. The unconfirmed-request bound is measured in time and checks, a closure at the bound publishes the existing expiry receipt, and each actor starts its decision subscription only after boot reconciliation has succeeded (`spawn_decision_subscription`, the existing spawning code moved, not new code). No module moves between crates, no crate or workspace member is added, and the root binary's startup wiring is unchanged. The decision holds.

## Re-verification — 2026-12-21 (`3fd54f7dd`)

Governed change in `937e89d51..3fd54f7dd` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date): `src/actors/case_application.rs`, `src/actors/decision_elevation_actor.rs` and `src/actors/elevation_actor.rs` change inside the existing root actors only. Boot reconciliation now starts the relay intake and waits for its paged catch-up of missed decisions before the drive gate opens (`case_application::await_catch_up`; the intake in `src/services/acsp/client.rs`). No module moves between crates, no crate or workspace member is added, and the root binary's startup wiring is unchanged. The decision holds.

## Re-verification — 2026-12-21 (`9c55d0fc4`)

Governed change in `3fd54f7dd..9c55d0fc4` (an independent review; ADR-2233 note of the same date): `src/actors/case_application.rs`, `src/actors/decision_elevation_actor.rs` and `src/actors/elevation_actor.rs` change inside the existing root actors only. The boot gate no longer waits for the relay intake; each case is confirmed with the forum immediately before it is applied (`case_application::confirm_at_point_of_use`, over the new root-crate module `src/services/acsp/forum_confirmation.rs`). No module moves between crates, no crate or workspace member is added, and the root binary's startup wiring is unchanged. The decision holds.

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `src/actors/case_application.rs`, both elevation actors and `src/services/acsp/*` change for an independent review's conditions (failure classes, the drive's configuration gate, the merge poll's in-flight flag); a new root-library module `src/services/vault_apply.rs` holds the governed `vault apply` (ADR-2234, proposed) in the root library because the admission, the case lifecycle store and the forum confirmation it must reuse live there. No crate boundary moved and no crate was added; the `vault` crate gains an optional dependency on the root library behind its `apply` feature, so its default build is unchanged. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `src/actors/case_application.rs` releases a case of the new `not-held` class by a read; a new root-library module `src/services/vault_verify.rs` (the event checks of `vault verify`) sits beside `vault_apply.rs` because the admission and the forum confirmation it reuses live there. No crate boundary moved and no crate was added; the `vault` crate's optional dependency on the server library is unchanged and gains an optional `env_logger`. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `90bac7b14..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `visionclaw-actors`: `BroadcastMessage` names its audience and `AuthenticateClient` carries the session's read access (ADR-2136); the callers under `src/actors` follow.

No crate or dependency direction changed. The decision holds.

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `Cargo.toml` names `async-wsocket` and `tokio-tungstenite` 0.26 as direct dependencies of the server, for the headset relay connection (ADR-2233). Both were already locked through `nostr-sdk`, so no crate or version is new. **The decision holds.**

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `Cargo.toml` turns on `actix-web`'s `experimental-introspection` feature for tests only (a dev-dependency; no version or lock change). `src/actors/presence_actor.rs` gains a member cap, passed down to the `visionclaw-xr-presence` aggregate it already used. No crate boundary or dependency edge changes. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `Cargo.toml`: two direct dependencies nostr-sdk already locked (`async-wsocket`, `tokio-tungstenite` 0.26, for pinned signer relays) and a test-only actix feature that lists routes. No member, profile or feature default changed.
- `src/actors/presence_actor.rs`: a room has a member cap, and a dead session no longer holds a place (ADR-2157). No layer boundary moved.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

**Its machine check fails, and this note does not change its list.** `layer_direction.rs` reports three edges. Two were there at `57e2960d6`: `vault` depends on the server crate (the `apply` feature, ADR-2234) and `visionclaw-domain` on `vault-core` (one visibility rule, ADR-2221). The third is new and test-only: `visionclaw-backup` uses `visionclaw-adapters` in its restore tests (`bd1b49b28`). Whether to allow these edges or remove them is open; the CI job that runs the check fails until then.

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `Cargo.toml` adds a direct `rustix = "1.1"` (feature `fs`) dependency, already in the lock file through other crates, for the page exchange of `vault apply`; `src/actors/case_application.rs` asks a new rule beside the enrichment store which signed verbs approve a case, and marks a `not-held` case as needing a person after 24 h. The new root-library module `src/services/vault_files.rs` (the vault lock and the page write) sits beside its one caller, `vault_apply.rs`. No crate was added and no crate boundary moved. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `Cargo.toml`: a direct `rustix` dependency (feature `fs`), already in the lock file, for the page exchange of `vault apply`.
- `crates/visionclaw-integration-tests/tests/layer_direction.rs`: the check passes again, with two stated exceptions; see below.
- `src/actors/case_application.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.

**The machine check passes.** `layer_direction.rs` had reported three edges:

- `visionclaw-backup` to `visionclaw-adapters` (test-only, `bd1b49b28`) is removed. The recovery drill writes its own provenance records, and the test that uses the server's writer moved to the server package, `tests/backup_provenance.rs`.
- `visionclaw-domain` to `vault-core` (`5b7317396`, ADR-2221) is allowed. `vault-core` is a leaf, so the edge points down. It gives the domain the one visibility rule; a second copy could drift and publish a page.
- `vault` to `visionclaw-server` (`710c29e15`, ADR-2234) is allowed only as an optional dependency that no default feature turns on, which the check now tests. `vault apply` runs the server's own decision admission, case lifecycle and forum confirmation, and those live in the root crate's actors, handlers, services and SQLite adapter.

**Open item.** The last two are allowances, not a settled layout. Removing the `vault` edge needs those parts of the root crate moved to a lower crate, which belongs with the unfinished actor extraction. The owner may still rule against either.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Note — 2026-12-22: where the backup test lives

The note for `94ec690d8` says the test that uses the server's provenance writer moved to the server package. It is back in `visionclaw-backup`, reading a fixture that the adapters crate checks against its writer. No crate edge returns, and `layer_direction.rs` passes.

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `src/actors/case_application.rs` holds and retries a case of the new forum class `not-yet-consistent`. No crate, dependency or crate boundary changed. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `src/actors/case_application.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

Three actors in `src/actors` pass a speaker with each transcript. No code moves between crates and no dependency direction changes. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `src/actors/case_application.rs`: formatting only; comments only.
- `src/actors/decision_elevation_actor.rs`: formatting only; comments only.
- `src/actors/elevation_actor.rs`: a spoken line now names its speaker, a spoken request is authorised first and answered to that user only; no module moved between crates; comments, and example names in one test, only; formatting only; comments only.
- `src/actors/elevation_voice.rs`: a module comment on who decides whether speech may open or rank a case.
- `src/actors/mod.rs`: comments only.
- `src/actors/voice_interface_actor.rs`: as in `elevation_actor.rs`, for spoken settings changes; no module moved between crates.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Note — 2026-12-23: the uncalled application modules are gone

`src/application` no longer has `knowledge_graph`, `physics`, `settings` or `events`, and the second physics port
(`src/ports/physics_simulator.rs`) and its adapter are deleted. No handler constructed any of their query or directive
types except one settings load, which now awaits `SettingsRepository::load_all_settings` directly. The live physics port
is `GpuPhysicsAdapter`. The layer rule is unchanged: `application/graph`, `application/ontology` and `physics_service`
still reach storage and actors through ports.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`:

- `src/application`: the uncalled command and query layers are deleted (amendment above).
- `src/actors`: two actors nothing used are deleted, and the graph supervisor reports a lost child (ADR-2045).
- `crates/visionclaw-actors/src`: `supervisor.rs`, used only by its own tests, is deleted.
- `Cargo.toml`: unused dependencies go. The workspace members and exclusions are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). No crate gained a dependency on another layer; the workspace's `layer_direction` test passes.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `client_coordinator_actor.rs`, `client_filter.rs`, `graph_state_actor.rs`, `graph_service_supervisor.rs`: what each socket is streamed, when a stalled one is closed, and an unread position snapshot removed. All stay in the root crate.
- `crates/visionclaw-actors/src/messages/`: `HeldTopology` and `StoredLinkedPageScope` added, the unread snapshot's messages removed. They are plain data, so they belong in this crate; `src/actors/messages/` re-exports them.

No crate, dependency or module moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. Governed changes since `2a820b9ce`:

- `src/actors/`: the physics freeze and the single `wake`, the per-client node sets described above, the clustering and anomaly actors translating GPU slots to node ids once, and the supervisor announcing a graph only after it is replaced.
- `crates/visionclaw-actors/src/messages/`: the position snapshot's messages are gone; `AnomalyParams.radius`, `PerformGPUClustering.automatic`, `HeldTopology` and `StoredLinkedPageScope` are new or changed. All are plain data.

No crate, workspace member or dependency between crates moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/actors/presence_actor.rs`: a newer session of a key replaces the older, and poses go out on the room's timer (ADR-2237). It stays in the root crate and still uses the validators and the codec of `visionclaw-xr-presence`; that crate's admission port now answers through a boxed future from `std`, with no new dependency. No crate, workspace member or dependency between crates moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (node holds while physics is off)

`force_compute_actor.rs` changes in one comment only. No crate boundary or dependency changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`0f46c4fe4`, a loaded graph is grouped once)

The supervisor schedules one community run after a graph load, and the clustering actor remembers the last chosen run. No crate boundary or dependency changes.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

The GPU actors lose the unused buffer pool, APSP module and async transfer code. No crate boundary or dependency changes.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`force_compute_actor.rs` builds the pinned mask from the hold registry. No crate boundary or dependency changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how. Grouping on load (`579dacf5e`) adds messages inside the existing actors and no new layer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

`src/actors` gains one internal message, `InitialLayout`, from the GPU actor to the orchestrator (ADR-2241). No crate boundary or dependency changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (review of the initial layout)

Since `ba2996527` the actors change in one branch of the orchestrator (a failed initial layout is reported as off, ADR-2241) and in tests. No crate boundary or dependency changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. `presence_actor.rs` comes from the presence branch (ADR-2236, ADR-2237) and adds no layer.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`src/actors` gains `room_roster.rs`, which keeps who sits in a room beside the room's actor there; `presence_actor.rs` learns of people at desks. The types both sides share went into `visionclaw-xr-presence`, as this record asks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

The new `saved_layout.rs` sits with the actor that owns the positions. `KnowledgeGraphRepository` gained `is_empty`, implemented in the adapter. The dependency directions are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

`saved_layout.rs` and the engine changed inside their own modules. The store gained three methods in the adapter that owns it. The dependency directions are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `pagerank_actor.rs` no longer forwards the ignored `use_optimized` choice and a doc comment in `shared.rs` names the surviving step method. The crate split is unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. The store's record of classes given lives in the adapter that owns the store. The dependency directions are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`58f052b09`, merge of the shared room with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `GraphManager.tsx`, in separate places: main moved the layout request into a hook, this branch mounts the room marks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `82e88b6c4`.

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`Cargo.toml` gains `rmp-serde` for the server crate. No crate is added and no dependency between layers changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server crate's tests gave 2,735 passed, 0 failed, 90 ignored.

## Re-verified 2026-12-24 (`0ab0f13a1`, a reload keeps places)

A graph reloaded from the store now gives each node that was already there the position it had (ADR-2252, point 12). Compact ids, their order, node types, labels and what is read from the store are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`33dd85962`, tests of what a reload keeps)

Tests only, from the independent review, and main taken in (headset hands, #114). No behaviour covered here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`409ab3248`, main taken in: a reload keeps places)

The one-engine start and the reload that keeps places (#111) meet here. The merge needed no code by hand.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e9925de04`, merge of ADR-2262 with main)

Main changed `graph_state_actor.rs` (a reload keeps the nodes' places); this branch changed the speech files. No file outside the records was changed by both, and neither moves code between crates.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed.

## Re-verified 2026-12-24 (`b385bc506`, main taken in: headset voice)

Main with the headset's voice service (#115) taken in. It shares no code with the layout engine; the merge needed no code by hand.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The only change to `Cargo.toml` since is the comment on `secp256k1`, which now names what still uses it (the proposal spine); no dependency, feature or profile changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`43bfc6b29`, main with the store's log reuse off)

Main with the patched Oxigraph (#113) taken in; it changes how the store reuses its logs, and nothing this record describes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`92c7738ce`, main taken in: detect once)

`src/actors/gpu/physics_bounds.rs` gains bounds on the detector settings (main, #116). No code moves between crates and no new dependency between layers appears.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`src/actors/presence_actor.rs` now encodes the room frame through `visionclaw_xr_presence::room_frame` instead of by hand. The crate split is what makes that possible, and the dependency already existed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`src/actors/agent_roster_feed.rs` and `agent_beam_actor.rs`: agents known only by their hub actions are named with the keep-alives (ADR-2266). No file moved, no crate boundary changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`agent_roster_feed.rs`: a keep-alive for an agent known only by its actions says how long it has been silent (ADR-2266). No crate boundary changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`81bb5b6fa`, main with room sign-in and single detection)

Main brought room sign-in (ADR-2264) and one community detection per graph (ADR-2061). Pins and holds follow their page as before. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`59841d38d`, the review's findings of #117 taken in)

Main and the fixes from the review of pins that follow their page are in: a pin that ends frees its index, holds end with physics off too. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a132c701d`, main taken in, tests wait for their reply)

Main with pins that follow their page (#117) is in, and two tests of the client coordinator wait for their reply. What this record describes has not changed.

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

## Re-verified 2026-12-24 (`4b0d4a351`, main taken in)

Main with the linear, repeatable community detection (#118) is in; it does not touch node numbers. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1ea005d09`, main taken in: a node keeps its number)

Main with numbers that stay across a reload (#120) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

## Re-verified 2026-12-24 (`eec9d8291`, main taken in: numbers that stay, one search on the host)

Main with #120 and #121 is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`31a4379bc`, main and #122 taken in)

Main with #120 and #121, and #122, are in. What this record describes has not changed.

## Re-verified 2026-12-24 (`7427bc7c9`, merge of the headset tidy-up with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `docs/PROTOCOL-registry.md`, in separate rows; both sides' text is kept.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `b40706b0b`.

## Re-verified 2026-12-24 (`a1f28619c`, review of the headset tidy-up)

`agent_roster_feed.rs` (`fb67c6e86`): the keep-alives of agents known only by their actions carry state, name and silence, never the intent (ADR-2266, decision 6). Main with the Codescape pin is merged in.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`34ec1e7d4`, re-verified after #125)

Main taken in after #125, which changes the headset client only.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`261b92922`, re-verified after #122, #125 and #127)

Main taken in after #122, #125 and #127; no code of this record changed on both sides.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`agent_roster_feed.rs`: a blocked agent stays blocked until its next action, said by the payload key `blocked` (ADR-2266, decision 8). No crate boundary moves.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

Main is merged in. `agent_roster_feed.rs`: a blocked agent stays blocked until its next action (ADR-2266, decision 8), as described above at `b7f975fce`. No crate boundary moves.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

Main is merged in, with the analytics that move with their pages. This branch changes no file of the record beyond what is described above.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`8f76116aa`, with #132)

The cited code holds.

## Re-verified 2026-12-24 (`b34a12f82`, main with #135)

Main merged; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`099481758`, the second candidate)

The cited code holds with the five parts together.

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4c186ac6e`, The ontology routes wait for the pages)

They answer 503 while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`08b332c60`, Retries for node sets)

Pauses and counts only; no decision changed.

## Re-verified 2026-12-24 (`46d704421`, Groups stay steady from run to run)

Decisions are plain functions now and drags are tested against the engine; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a1e524607`, Steady decisions)

The settings file and tests; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`48e882542`, Steady decisions)

The settings file and tests; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`3d3eed729`, The fifth candidate)

Merged branches; the decisions are those of their records.

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`c3c477cb8`, figures of agents that nobody measured)

The Management API monitor and the roster feed stay in `src/actors/`; they changed what they say of an agent's figures, not where they live.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`fdf71aa55`, agentbox's status reply)

`task_orchestrator_actor.rs` stays in `src/actors/`; only its reading of the Management API's status changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0c28f6cf4`, a silent source of agents)

The orchestrator lost a status query that nobody sent, and the monitor in `src/actors/` now tells what its polls brought. No actor moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52a604146`, agents that leave and sources that stop)

The monitor in `src/actors/` shares its rule for an empty list with the MCP client. No actor moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`76a417af1`, The seventh bundle: agent figures and agent status)

The two merges leave what these records decide unchanged.

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`c5ea33d1b`, Seventh bundle: engine retries added)

Agent figures, agent status and engine retries together; checked by reading the diff.

## Re-verified 2026-12-25 (`844e6761b`, A replaced engine actor is asked at once, and the log says less)

The stored address goes to debug; the document says what the log has; the test covers a GPU actor the supervisor replaced.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`23297be8c`, Seventh bundle: engine retries follow-up)

Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5425a9347`, an agent is ordered once)

The task orchestrator has a typed error for a creation, exported beside its messages, and tries again only where no connection was made. No crate boundary moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`b53b1db1d`, Restamp the decision records for the seventh bundle)

Steer says what it does.

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5c1bbf186`, Whatever wakes a layout gives a stopped one a new attempt)

A layout that ran away or whose engine kept failing stays stopped until something is changed. Two ways to
change something did not reach it: a write of the damping alone, and parameters that reached the
orchestrator before the card. Now every wake lets it start again from its last good positions, and new
positions (a reset, an upload, another graph) are kept. The card's actor is told when the orchestrator
gives up, so there is one count, and with physics switched off the status says paused. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`18d6610f7`, A layout that ran away gets its good positions back before it steps again)

When the card was busy at the moment of recovery, the halt was cleared and the layout went on from the bad
positions. The recovery now stays due until it is done.
A changed setting starts the count of failed steps and of bad frames again; a moved pin does not, or frequent
wakes would keep the breaker from tripping. The desktop says "Standing still" where nobody paused anything.
A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b00545810`, A start without a driver does no harm, and every changed setting gives a stopped layout its full attempts)

Where the CUDA toolkit is installed without a driver, its stub library cannot put an error into words, and
formatting one panicked: the layout actor was restarted for ever and engineMissing stayed false. The first call
now prints its error by name.
From the review: a poisoned lock is not a busy one, so a recovery cannot be put off for ever; the orchestrator
and the GPU actor share one answer to "does this setting change the layout"; a changed repulsion mode or edge
weighting starts the count of bad frames again; a step between the arrival of new positions and their upload
does not put the old ones over them.
Not run on a card yet: the two card tests of a layout that ran away.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`cde58896a`, Eighth bundle: reviewed parts together)

engine-breaks 030047862 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

In `graph_service_supervisor.rs` one comment changed. No crate gained or lost a dependency.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`dafad6819`, DAG and maturity layering read what the graph stores)

DAG Layering took its levels from links of type hierarchy, which no sync writes, so it moved nothing on a
real graph. It now uses the ranks the radial layout has, from the subclass links. Maturity Layering knew
three of the vocabulary's words; established, draft, stub and deprecated had no stage. Both forces are off
by default. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b741917a7`, No height tells of a hidden page, and the order of the graph decides no level)

From the review. The level at height 0 comes from the public levels only. Cycles are opened by a walk in the
order of the node ids, which no hidden page changes. Publishing or withdrawing a page, a new maturity and a
changed relation of a link give the running layout the graph again. The warning about levels that do not fit
comes only when the bounds act. The measurement runs off, on, on, off.
GET /api/semantic-forces/hierarchy-levels derives the levels for every caller from one snapshot of what they
see; GetHierarchyLevels through three actors is gone (ADR-2238 says where to read it).
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8b8ea8053`, The two references of the hierarchy force, recorded anew)

semantic_dag agrees with its reference on the processor. semantic_production has none: its change equals that
of semantic_dag node by node. Both approved by an independent reader by checksum.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`physics_bounds.rs` re-exports the ranges from the domain crate, where they moved; `physics_restore.rs` repairs a refused row. The dependency runs downwards, as decided.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`physics_restore.rs`: what the start did with the physics row in `app_state.rs` is done there, still through the settings port. No layer gained a dependency.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. The governed files were changed on one side only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e61beea4c`, orders that outlive their panel)

The task orchestrator tells a task that has ended from one that could not be stopped. No crate boundary moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`8441fb4d5`, a refused stop says what the task API says)

The change is in the handler, the orchestrator actor and the Management API client of the root crate; no crate boundary or dependency moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c34365721`, Ninth bundle: reviewed parts together)

names c1857c582, headset-eight 5b63fba11, stores-wait 1daa805e0, orders cb26b7226

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 2 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

106 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- New layer code still lands in the root crate, for example `src/layout/scc.rs` and `src/utils/communities.rs`.
- The root is far from start-up wiring only: about 258,000 lines in `src/`. The header says partial, which is right.

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Workspace declares the root plus the nine named visionclaw-* crates, with later additions recorded (`Cargo.toml:2-22`)
- Workspace excludes xr-client/rust and agentbox/crates/headroom-napi (`Cargo.toml:26`)
- contracts is a deliberate leaf (no actix, no heavy deps), independently buildable (`crates/visionclaw-contracts/Cargo.toml:27-41`)
- Close-out 2026-10-31: dependency direction is machine-checked against a per-crate allow-list; every member must declare its layer; runs in CI (`crates/visionclaw-integration-tests/tests/layer_direction.rs:36-64`, `.github/workflows/ci.yml:139`)
- Amendment 2026-12-22: no member depends on visionclaw-server, except vault as an optional dependency no default feature turns on (`crates/vault/Cargo.toml:20`, `layer_direction.rs:91-118`)
- Amendment 2026-12-22: visionclaw-domain may depend on vault-core, which is a leaf (`crates/visionclaw-domain/Cargo.toml:22`, `layer_direction.rs:41`)
- Remaining work stated by the record: actor move, reconciling the duplicated voice_commands.rs, incremental-build timing (`src/actors/voice_commands.rs`, `crates/visionclaw-actors/src/voice_commands.rs`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors` and `crates/visionclaw-actors/src` changed: some messages and handlers without a sender are gone (ADR-2192, ADR-2238). No crate, dependency or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand, with about 1,500 lines less in the root crate.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors`, `crates/visionclaw-actors/src`: the message `ComputeShortestPaths` and its four handlers are gone with the one route that sent it, and so is the port type only it used. No crate, dependency or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand.

## After the review, 2026-12-26 at `f10325026`

A connection's end now tells the orchestrator as well as the GPU actor (`ReleaseHolder` passes through `graph_service_supervisor.rs`), and `main` brought the withdrawn shortest-path route. No crate, dependency or allowed direction changed. The clauses hold; the points under **Differs** stand.

## The estate's libraries, 2026-12-26 at `868a4db1a`

`Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. No workspace crate, dependency between them or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand.

## Merged with the vault follow-ups, 2026-12-26 at `36170d76e`

The library versions and the follow-ups of `vault apply` met in a merge: the first changes versions in `Cargo.toml`, the second moves the reader of git from `vault` into `vault-core`. No allowed direction changed. The clauses hold; the points under **Differs** stand.

## Elevations declare a risk tier, 2026-12-26 at `163c0f5f8`

The two elevation actors in `src/actors` take one constant from `src/services/acsp/events.rs`, which they used already; `src/adapters/decision_elevation_store.rs` now takes it too. No crate dependency changed and the clauses hold; the points under **Differs** stand.

## Who is answerable for a draft, 2026-12-26 at `f14d41e59`

Two changes met in a merge: the risk tier of the elevation cases, and the library versions. `src/actors/elevation_actor.rs` now also hands the server's public key to the function that drafts a page, and takes the name of the drafting program from `src/services/decision_elevation.rs`; both are in the server crate already. No crate dependency changed. The clauses hold; the points under **Differs** stand.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

`src/actors/pull_request_poll.rs` is new: the poll of the pull requests, which both elevation actors carried as a copy. It uses the adapter, the forum client and the GitHub service the actors used. No crate dependency or allowed direction changed. The clauses hold; the points under **Differs** stand.

## The poll after its review, 2026-12-26 at `502303799`

`src/actors/pull_request_poll.rs`: the forum and the list of approvers are read for each case, inside the same calls. No dependency or direction changed. The clauses hold; the points under **Differs** stand.

## A helper for tests, 2026-12-26 at `5c07a8e91`

`src/actors/pull_request_poll.rs`: only its test changed, which lets the store's own module make a case refuse a change. The clauses hold; the points under **Differs** stand.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`src/actors/gpu/`: `ConstraintActor` is gone, with its messages through the GPU manager and the physics supervisor. No dependency or direction changed. The clauses hold; the points under **Differs** stand.

## Re-verified 2026-12-25 (`103423c7e`, the sight of the elevation actor)

The elevation actor's view of the graph is a module of its own beside it. No crate boundary moved.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

What everybody may see is looked at in the actor's own files in `src/actors/`, and the domain crate gained one read of the names it holds; no crate boundary moved.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

The changes are inside `src/actors/` and the store module; no crate boundary moved.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The new struct `ForceSettings` lives in the domain crate and the server re-exports it, like `SimulationParams`; `domain_charge.rs` is gone. No new dependency between crates.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. No crate is added or split.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

`voice_interface_actor.rs` answers and no longer starts an agent (ADR-2262, decision 15). No crate is added or split, and the actor stays where it was.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`Cargo.toml` gains `unicode-security` (with `unicode-script`) and the `v7` feature of `uuid`. Both serve the root crate; the split is unchanged.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

Three unused voice modules are deleted (ADR-2238). They were in the root crate. `ConversationContext` loses the field that only they filled, here and in `visionclaw-actors`.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

No manifest of a workspace crate changed, `Cargo.toml` of the root gains only `unicode-security` and a `uuid` feature, and the new `ForceSettings` lies in `visionclaw-domain`, which the server re-exports; so no dependency or allowed direction changed (read in the manifests, the layer test was not run). The clause that new code lands in the crate of its layer does not hold for this change: `src/actors/elevation_sight.rs:1`, `src/services/forum_task.rs:1`, `src/services/forum_result.rs:1` and `src/services/voice_task.rs:1` are new in the root crate. That adds to the points under **Differs**, which stand. The other clauses hold.

## Re-verified, 2026-12-26 at `4add2aef4`

`elevation_actor.rs` changes the reason stored for a request that is not sent again, and no longer logs the reasoning of a decision. Both elevation actors log a decision through `log_decision` in `case_application.rs`. No file moves between crates.

**Not checked clause by clause.** Checked by reading the diff against the decision.
