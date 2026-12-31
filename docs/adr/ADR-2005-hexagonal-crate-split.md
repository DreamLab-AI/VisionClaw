---
id: ADR-2005
title: Hexagonal split of the webxr monolith into a thin root binary plus visionclaw crates
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 64a82b3018ad204d9bd535422be72c2027fdc0d7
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

## EA-04 source qualification — 2026-09-07

At `e299114056c0bf3ff7ccc22f7a68efe65068e183`, request journalling remains in `src/services/acsp/client.rs`; the decision actor delegates its conditional application claim through `DecisionElevationStore` to `SqliteEnrichmentRepository`. No actor was moved into a crate, no workspace member or Cargo dependency changed, and no dependency-boundary enforcement was introduced. The extraction decision and partial status remain unchanged. The new persistence does not prove independent responsibility or incremental build improvement. Validation: the shared root library suite with `--no-default-features --features solid-pod-embed` passed1,369 tests with six ignored; no release-profile or build-timing claim follows.

## Amendment — 2026-10-19

Re-verified at `b4a175412`. The decision (new code in the crate matching its layer, thin root, gdext and headroom excluded) stands, `implementation_status: partial` stands, and the Verification section's membership and file counts have moved. Governing doc updated in the same change: `docs/BASELINE-architecture.md` ("Crate layout", whose census still said twelve and 23).

**Workspace at HEAD: sixteen members** (`Cargo.toml:2-19`): the root plus `visionclaw-contracts`, `-domain`, `-protocol`, `-wire`, `-adapters`, `-gpu`, `-ontology`, `-actors`, `-xr-presence`, `-analytics-oracle`, `-integration-tests`, `-memory-cloud`, `-tri-layout`, `vault-core` and `vault`. Additions since the nine-crate census: `vault-core` and `vault` (replacing `vault-migrate`), `visionclaw-integration-tests`, `visionclaw-memory-cloud` (ADR-2133), `visionclaw-tri-layout` (ADR-2135) and `visionclaw-wire` (ADR-2143 A5). `exclude` is unchanged (`Cargo.toml:23`). `crates/graph-cognition-extract` no longer exists. `codescape/` is deliberately not a member (isolation rule in `AGENTS.md`).

**Extraction ratio: widened.** `src/actors/*.rs` is **25** files (was 23 at the last count, 25 at the first), 63 recursively; `crates/visionclaw-actors/src` is 4 top-level files (`lib.rs`, `protected_settings_actor.rs`, `supervisor.rs`, `voice_commands.rs`), 11 recursively. `protected_settings_actor.rs` and `voice_commands.rs` exist in both trees. Recent actor-layer code (`position_stream.rs`, `agent_demo_director.rs`) was added to the root, consistent with the record's own "extraction unfinished" consequence but not with any progress on it.

**Dependency direction holds.** No crate depends on `visionclaw-server`; the inter-crate edges are `actors`, `adapters`, `ontology`, `gpu` and `protocol` on `domain` (plus `gpu` on `analytics-oracle`, `protocol` on `wire`); `contracts` stays a leaf with serde, serde_json, chrono and uuid only (`crates/visionclaw-contracts/Cargo.toml:27-31`). The "intended layer direction" is still enforced only by those Cargo edges, with no machine check of the rule that the root may not be imported by crates beyond what Cargo already forbids.

## Close-out 2026-10-31

**Closed: the machine check of dependency direction.** `crates/visionclaw-integration-tests/tests/layer_direction.rs` runs `cargo metadata --no-deps --offline` over the workspace and fails on (1) any workspace-internal edge (normal, build or dev) outside a per-crate allow-list, (2) any member depending on `visionclaw-server`, and (3) any member absent from the allow-list, so a new crate must declare its layer in the same change. The allow-list is the graph recorded in the 2026-10-19 amendment plus the two `vault` edges it omitted (`vault → vault-core` and `vault → visionclaw-jev`; the latter was added by `a457c0d52`, an incoming edge the 2026-10-30 note above, "so no layer edge is added", did not mention, so that note was wrong on that point): `adapters`, `ontology` and `actors` on `domain`; `protocol` on `domain` and `wire`; `gpu` on `domain` and `analytics-oracle`; `vault` on `vault-core` and `jev`; everything else a leaf. `gpu → analytics-oracle` is a dev-dependency only; the checker treats normal, build and dev edges alike, so a future normal edge there would also pass. A second test feeds the checker a synthetic upward edge, a root import and an unclassified member and asserts each is flagged. CI: the `rust-cpu` job's hermetic integration step now runs `--test layer_direction` (`.github/workflows/ci.yml`). `docs/BASELINE-architecture.md` ("Crate layout") records it.

**Commands run:** `cargo test -p visionclaw-integration-tests --test layer_direction` → 2 passed, 0 failed.

**Duplicated `protected_settings_actor.rs` / `voice_commands.rs`: not deleted.** Neither copy is dead. The root copies (148 and 276 lines) are the live ones (`crate::actors::protected_settings_actor` in `src/app_state.rs`; `crate::actors::voice_commands` in `speech_service`, `voice_tag_manager`, `speech_voice_integration`). The crate copies (349 and 422 lines) have no consumer outside the crate, but they are larger, different implementations with their own tests, not forwarding shims. Choosing which wins is the extraction decision itself, so it stays open.

**Remains (status stays `partial`):** the actor move (`src/actors` 25 top-level files against 4 in the crate), reconciling the two diverged copies above, and incremental-build timing. The dependency direction is now enforced; module ownership is not.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** ADR-2140 item 1 removes the `SetLayoutMode` message and handler and the actor's mode override, and adds `migrate_layout_mode` to `physics_restore.rs`. All of it is actor-layer code in the root crate, which already held these modules; `Cargo.toml` and `crates/visionclaw-actors/src` are unchanged (`git diff --stat` over them is empty), no crate was added and nothing crossed a boundary. **Decision holds.** Line citations in this record that name `force_compute_actor.rs` have moved; the functions they name are unchanged. Re-run: `git diff --stat 75b72416b 93302275e -- src/actors/gpu/force_compute_actor.rs src/actors/gpu/physics_restore.rs src/actors/messages/mod.rs src/actors/messages/physics_messages.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `force_compute_actor.rs` gains the `hold_springs` field on `StepOverrides`, one `set_hold_springs` call before the physics step and tests. No crate boundary, member or dependency edge changes; the actor extraction remains partial. Re-stamped from `fcb924be9` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- src/actors/gpu/force_compute_actor.rs` → `1 file changed, 64 insertions(+)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

`cargo test -p visionclaw-integration-tests --test layer_direction` passed (2 of 2). The governed change to `force_compute_actor.rs` is the hold-spring plumbing (`hold_springs` on `StepOverrides`, one setter call) and the `StepTiming` kernel sub-phases; no crate boundary, member or dependency edge changes. Root-crate `utils::unified_gpu_compute` calling `actors::gpu::force_compute_actor::kernel_stage_*` stays a module-level edge the crate-level test does not model. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- Cargo.toml src/actors crates/visionclaw-actors/src crates/visionclaw-integration-tests/tests/layer_direction.rs .github/workflows/ci.yml` → `1 file changed, 149 insertions(+), 2 deletions(-)`.

## Re-stamp — 2026-11-01 (constraint scheduling, `e2afd65d6`)

Re-read against `force_compute_actor.rs` at `e2afd65d6`: the change is a `constraints_dirty` flag, `replace_constraint_cache`, `sync_constraints` and tests. No crate boundary, member or dependency edge changes; the actor extraction remains partial. `cargo test --lib`: 1794 passed. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- src/actors/gpu/force_compute_actor.rs`.

## Amendment — 2026-11-06 (re-verified at `809a859aa`)

The Close-out's "Remains" item names two diverged copies, `protected_settings_actor.rs` and `voice_commands.rs`, and says the root `protected_settings_actor` is live in `src/app_state.rs`. That no longer holds. `7a0674e79` deleted `ProtectedSettingsActor` from both trees. The crate's top level is now `lib.rs`, `supervisor.rs`, `voice_commands.rs` and `messages/` (`crates/visionclaw-actors/src/lib.rs:17-19`). `src/actors/mod.rs` no longer declares the module. Only `voice_commands.rs` is still duplicated; its root copy is the live one (`speech_service`, `voice_tag_manager` and `speech_voice_integration` import `crate::actors::voice_commands`). `src/actors` has 25 `.rs` files at the top level, `mod.rs` included.

Other governed changes since `81e711267`, all inside the root actor layer, none moving a crate boundary:
- the visibility sweep (`client_coordinator_actor.rs`, `client_filter.rs`, the analytics supervisors and `pagerank_actor.rs`);
- `UpdateClientFilter.server_remove` in the crate's message copy (`crates/visionclaw-actors/src/messages/client_messages.rs:87-89`);
- the removal of `SetNodeSSSP` from both message modules and of the networking dependencies from `Cargo.toml`.

No `crates/*/Cargo.toml` changed. **Decision and `partial` status hold.** The remaining extraction work is the actor move, reconciling `voice_commands.rs`, and build timing. Re-run: `git diff --stat 81e711267..809a859aa -- <verified_paths>`. I checked this by reading that diff; `layer_direction` was not re-run for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The actor changes implement ADR-2192 inside the existing root tree: per-client filter counts and deterministic caps; separate ontology/user constraint caches with one device writer; stored constraint policy routed through the GPU manager and physics supervisor; and archive-before-persist migration of the retired strength setting. The message types change accordingly. No actor is extracted into the actor crate, the crate membership and layer-direction test are unchanged, and the extraction remains partial. Cargo dependency versions move, while CI removes its push trigger and retains pull-request/on-demand definitions. Source review does not repeat the earlier compilation or runtime receipts.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. `.github/workflows/ci.yml` (`d1d3fa0d5`) gates the advisory `client-quality` job to `workflow_dispatch` (`:254`). `rust-cpu` (`:92`) and its `--test layer_direction` step (`:138`) are unchanged, and the pull-request filter still includes `crates/**` and `Cargo.toml` (`:48`, `:52`), so a crate-boundary change still triggers the machine check. Decision intact.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff c143ef890..b188b0397` over the governed paths). The split is still partial and nothing moved between crates. Counts and anchors this record gave have moved: `src/actors/*.rs` is now **26** files (was 23 at the count above) because `graph_readiness.rs` (boot gate, `AppState`-owned, no process-wide state) and, under `src/actors/gpu/`, `edge_csr.rs` (imports only `visionclaw_domain`) were added; `[workspace].members` is unchanged (the only manifest changes are the `rusqlite` 0.31 to 0.43 and `tokio-rusqlite` 0.5 to 0.10 pins in `Cargo.toml:100-101`, mechanical, RUSTSEC-2026-0459). The `visionclaw-backup` leaf now pins `rusqlite 0.43` to match, so the 2026-11-16 note's "reuses rusqlite 0.31.0" no longer describes `Cargo.lock`. No crate manifest gains a dependency edge (the only manifest edits are the version pins), so the layer direction is unchanged. `cargo test -p visionclaw-integration-tests --test layer_direction` was not run (no build in this pass). Decision holds.

## Note — 2026-12-22: where the backup test lives

The note for `94ec690d8` says the test that uses the server's provenance writer moved to the server package. It is back in `visionclaw-backup`, reading a fixture that the adapters crate checks against its writer. No crate edge returns, and `layer_direction.rs` passes.

## Note — 2026-12-23: the uncalled application modules are gone

`src/application` no longer has `knowledge_graph`, `physics`, `settings` or `events`, and the second physics port
(`src/ports/physics_simulator.rs`) and its adapter are deleted. No handler constructed any of their query or directive
types except one settings load, which now awaits `SettingsRepository::load_all_settings` directly. The live physics port
is `GpuPhysicsAdapter`. The layer rule is unchanged: `application/graph`, `application/ontology` and `physics_service`
still reach storage and actors through ports.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 7 clauses hold, 2 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** `src/actors` and `crates/visionclaw-actors/src` changed: some messages and handlers without a sender are gone (ADR-2192, ADR-2238). No crate, dependency or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand, with about 1,500 lines less in the root crate.
- **`977f325bd`, one route for shortest paths.** `src/actors`, `crates/visionclaw-actors/src`: the message `ComputeShortestPaths` and its four handlers are gone with the one route that sent it, and so is the port type only it used. No crate, dependency or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand.
- **`f10325026`, after the review.** A connection's end now tells the orchestrator as well as the GPU actor (`ReleaseHolder` passes through `graph_service_supervisor.rs`), and `main` brought the withdrawn shortest-path route. No crate, dependency or allowed direction changed. The clauses hold; the points under **Differs** stand.
- **`868a4db1a`, the estate's libraries.** `Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. No workspace crate, dependency between them or allowed direction changed. The clauses on the crates hold; the points under **Differs** stand.
- **`36170d76e`, merged with the vault follow-ups.** The library versions and the follow-ups of `vault apply` met in a merge: the first changes versions in `Cargo.toml`, the second moves the reader of git from `vault` into `vault-core`. No allowed direction changed. The clauses hold; the points under **Differs** stand.
- **`163c0f5f8`, elevations declare a risk tier.** The two elevation actors in `src/actors` take one constant from `src/services/acsp/events.rs`, which they used already; `src/adapters/decision_elevation_store.rs` now takes it too. No crate dependency changed and the clauses hold; the points under **Differs** stand.
- **`f14d41e59`, who is answerable for a draft.** Two changes met in a merge: the risk tier of the elevation cases, and the library versions. `src/actors/elevation_actor.rs` now also hands the server's public key to the function that drafts a page, and takes the name of the drafting program from `src/services/decision_elevation.rs`; both are in the server crate already. No crate dependency changed. The clauses hold; the points under **Differs** stand.
- **`3014b05ef`, one poll, and two points of the vault review.** `src/actors/pull_request_poll.rs` is new: the poll of the pull requests, which both elevation actors carried as a copy. It uses the adapter, the forum client and the GitHub service the actors used. No crate dependency or allowed direction changed. The clauses hold; the points under **Differs** stand.
- **`502303799`, the poll after its review.** `src/actors/pull_request_poll.rs`: the forum and the list of approvers are read for each case, inside the same calls. No dependency or direction changed. The clauses hold; the points under **Differs** stand.
- **`5c07a8e91`, a helper for tests.** `src/actors/pull_request_poll.rs`: only its test changed, which lets the store's own module make a case refuse a change. The clauses hold; the points under **Differs** stand.
- **`d244bb982`, one writer for the constraints on the card.** `src/actors/gpu/`: `ConstraintActor` is gone, with its messages through the GPU manager and the physics supervisor. No dependency or direction changed. The clauses hold; the points under **Differs** stand.
- **`d40acfde3`.** No manifest of a workspace crate changed, `Cargo.toml` of the root gains only `unicode-security` and a `uuid` feature, and the new `ForceSettings` lies in `visionclaw-domain`, which the server re-exports; so no dependency or allowed direction changed (read in the manifests, the layer test was not run). The clause that new code lands in the crate of its layer does not hold for this change: `src/actors/elevation_sight.rs:1`, `src/services/forum_task.rs:1`, `src/services/forum_result.rs:1` and `src/services/voice_task.rs:1` are new in the root crate. That adds to the points under **Differs**, which stand. The other clauses hold.
- **`4add2aef4`, a decision in the log without its reasoning.** `elevation_actor.rs` changes the reason stored for a request that is not sent again, and no longer logs the reasoning of a decision. Both elevation actors log a decision through `log_decision` in `case_application.rs`. No file moves between crates.
- **`69b3c73b4`, GPU errors, contexts and reductions.** `src/actors/gpu/anomaly_detection_actor.rs` lends its detection to `force_compute_actor.rs`, which had a second one. Both are in the root crate already. No crate dependency or allowed direction changed. The clauses hold; the points under **Differs** stand.
- **`7e3f4b48e`, dead code removed and the CI file (2026-12-28).** `src/actors` and `crates/visionclaw-actors/src` lose messages without a sender, among them the two auto-balance ones. The manifests of three workspace crates only drop dependencies or add a test feature; no dependency between crates or allowed direction changed (the layer test was not run). `.github/workflows/ci.yml` still runs `--test layer_direction`, now at `:154` and not the `:139` cited under **Holds**. New code lands in the root crate again, `src/handlers/socket_flow_handler/engine_queue.rs` and `src/settings/api/physics_commit.rs`, which adds to the points under **Differs**. The other clauses hold.
- **`19027a6b4`, expiry, evidence checks and records (read on 2026-12-28).** The changes under `src/actors` are inside the root crate. No manifest of a workspace crate changed its dependencies (`vault-core` changed its version only), so no crate dependency or allowed direction changed. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `force_compute_actor.rs`, `physics_orchestrator_actor.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`e1739aa67`, comments no longer name Agentbox (read on 2026-12-28).** Under `src/actors` only comments changed, in `agent_beam_actor.rs`, `agent_monitor_actor.rs` and `agent_roster_feed.rs`: they say "the Management API" or drop the name where they said "agentbox". No code and no manifest changed, so no crate dependency or allowed direction did; `Cargo.toml:26` still excludes `agentbox/crates/headroom-napi`, a path that is no longer in the tree. The clauses hold; the points under **Differs** stand.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `force_compute_actor.rs`: each finished step also says whether anything is under way and how fast the fastest node gets away; a node let go is followed until it is home, and the layout does not rest before; changed community settings wake the layout. Forces, ranks, constraints, the saved layout and the frozen layout are untouched; `hold_registry.rs`: a hold that ran out names its holder too, and the old number of a holder can be looked up; `mod.rs`: one message exported; `physics_messages.rs`: fields added to the step result and the settlement answer, and one message for a hold that ran out; `physics_orchestrator_actor.rs`: a settled layout is paused on the finished step instead of before the next one. The clauses hold as before.
- **`9bb6e66ef`, the co-analysis crate and server code (read on 2026-12-29).** `Cargo.toml` makes `visionclaw-candidate`, a workspace member already, a dependency of the root package. `layer_direction.rs` lists the crate as a leaf and `ci.yml` tests it; no other allowed direction changed (the layer test was not run). The types lie in that crate, but the store, the services and the routes are new in the root crate (`src/adapters/sqlite_candidate_repository.rs`, `src/services/candidate_*.rs`, `src/handlers/candidate_*.rs`), which adds to the points under **Differs**. The other clauses hold.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files: main those under `src/actors`, ours `Cargo.toml`, `ci.yml` and the layer test. No actor uses the candidate crate, and no file under `src/actors` is ours. Nothing new for the clauses.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `presence_actor.rs`, `room_roster.rs`: a room asks a trait, `services/question_sight.rs`, who may be told that a question is open, as it asks one about nodes. The rule is with the candidate routes. No crate gained a dependency. The clauses hold.
- **`6990f052c`, a question does not hold up a room (read on 2026-12-29).** `room_roster.rs`, `presence_actor.rs`: the room still asks the trait in `services/question_sight.rs`; the look now runs beside the room, and a seat can begin to show a question once in 2 s. `graph_state_actor.rs` loses one debug line. No crate gained a dependency. The clauses hold.
- **`70cf0ba0a`, one exclude less (read on 2026-12-30).** `Cargo.toml` no longer excludes `agentbox/crates/headroom-napi`, a path that left the tree with the agentbox submodule. Members, dependencies, features and profiles are the same, and so are the resolved packages. **The clause under Holds that the workspace excludes both `xr-client/rust` and `agentbox/crates/headroom-napi` is true of the first only now**, and so are the sentences on it under Decision and Verification: the second has nothing left to exclude. No crate dependency or allowed direction changed (`layer_direction.rs` passes). The other clauses hold; the points under **Differs** stand.
- **`64a82b301`, one comment in the CI file (read on 2026-12-31).** The comment above the client's Vitest step in `.github/workflows/ci.yml`
  now says that the one generated types file it imports is committed. No job, step or line number changed. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05.** **New observation, not previously recorded.** `crates/graph-cognition-extract/` exists on disk but is empty (no `src`, no `Cargo.toml`) and is **not** a workspace member — an orphan directory that the member census should either adopt or delete.
- **2026-09-05, `b0bc275f6`.** So no actor was extracted this sprint. The gap narrowed from 25:4 to 23:4 purely by deleting dead code in the root. `implementation_status: partial` is not merely retained — it is confirmed by direct file-level evidence, and the `review_trigger` (completion of the actor extraction) is no closer. **Still open, unchanged:** allowed dependency directions are not machine-enforced, no forwarding-shim-versus-competing-implementation classification exists, and no incremental-build timing ran. File counts remain a proxy for extraction progress, not proof of independent responsibility.
- **2026-11-01.** `cargo test -p visionclaw-integration-tests --test layer_direction` passed (2 of 2). Note: root-crate `utils::unified_gpu_compute` now calls `actors::gpu::force_compute_actor::kernel_stage_*`, a module-level edge this crate-level test does not model.
- **2026-11-25.** **Counts moved:** the workspace now has **19** members (the 12 this record counted, plus `visionclaw-wire`, `visionclaw-integration-tests`, `visionclaw-memory-cloud`, `visionclaw-tri-layout`, `visionclaw-jev`, `visionclaw-splat`, `visionclaw-backup`); `exclude` is unchanged (`xr-client/rust`, `agentbox/crates/headroom-napi`).
- **2026-12-22, `94ec690d8`.** **The machine check passes.** `layer_direction.rs` had reported three edges: `visionclaw-backup` to `visionclaw-adapters` (test-only, `bd1b49b28`) is removed. The recovery drill writes its own provenance records, and the test that uses the server's writer moved to the server package, `tests/backup_provenance.rs`. `visionclaw-domain` to `vault-core` (`5b7317396`, ADR-2221) is allowed. `vault-core` is a leaf, so the edge points down. It gives the domain the one visibility rule; a second copy could drift and publish a page. `vault` to `visionclaw-server` (`710c29e15`, ADR-2234) is allowed only as an optional dependency that no default feature turns on, which the check now tests. `vault apply` runs the server's own decision admission, case lifecycle and forum confirmation, and those live in the root crate's actors, handlers, services and SQLite adapter. **Open item.** The last two are allowances, not a settled layout. Removing the `vault` edge needs those parts of the root crate moved to a lower crate, which belongs with the unfinished actor extraction. The owner may still rule against either.
- **2026-12-25, `18d6610f7`.** A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 203 sections on 2026-12-26; 114 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2005-hexagonal-crate-split.md`; a pointer elsewhere in this record to a re-verification means that text.
