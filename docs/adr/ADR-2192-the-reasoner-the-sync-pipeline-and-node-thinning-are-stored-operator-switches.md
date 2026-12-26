---
id: ADR-2192
title: The reasoner's layout constraints, the sync pipeline's reasoning and materialisation, and node thinning are stored operator switches
date: 2026-11-10
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [crates/visionclaw-domain/src/types/physics_config.rs, src/actors/gpu/ontology_constraint_actor.rs, src/actors/gpu/force_compute_actor.rs, src/actors/gpu/physics_supervisor.rs, src/actors/messages/physics_messages.rs, src/settings/models.rs, src/settings/api/settings_routes.rs, src/services/github_sync_service.rs, src/handlers/api_handler/ontology_physics/mod.rs, src/actors/client_filter.rs, src/actors/client_coordinator_actor.rs, src/handlers/api_handler/graph/mod.rs, client/src/features/control-center/registry/groups/quality.ts, client/src/features/control-center/registry/groups/motion.ts, client/src/features/ontology/components/OntologyForcesPanel.tsx]
relates: [ADR-2140, ADR-2183, ADR-2189, ADR-2173, ADR-2071, ADR-098]
owner: jjohare
review_trigger: "The operator accepts or rejects the switches after using them on the dev stack; a request to thin the GPU simulation itself; any new sync-time producer of nodes or edges."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Local runs only: not built into or deployed on the dev stack. Server behaviour is shown by unit tests of the pure decisions (constraint sync action, live buffer, switch parsing, domain-root plan, inferred-edge purge set, node cap, REST/stream parity) and one actix test of the constraint actor without a GPU context. The source split has a GPU test (constraint_schedule_tests::switching_the_ontology_source_off_and_on_leaves_the_user_set_on_the_device, #[ignore] without a device), run on one RTX 6000 Ada (CUDA_VISIBLE_DEVICES=2, CUDA_ARCH=89). No sync was run, so the 110 s saving and the purges are not observed. The client is shown by Vitest and tsc, not a browser."
---

# ADR-2192 — The reasoner, the sync pipeline and node thinning are stored operator switches

## Context
- On the dev stack (9,688 nodes, 147,048 edges), start-up Whelk produced 81,049 inferred axioms, post-sync reasoning took 110 s, 104,489 materialised axioms went to the GPU constraint mapper, 9 domain roots were materialised and 0 inferred edges were written. Every node was streamed and simulated. The operator found the graph overloaded and the reasoner's contribution too strong. None of this could be switched off.
- The flags that seemed to govern it (`SemanticPhysicsConfig`: `auto_trigger_reasoning`, `constraint_strength: 1.0`, `materialise_inferred_edges: false`) belonged to `OntologyPipelineService`, whose entry point `on_ontology_modified` had no caller. The live path is `GitHubSyncService::sync_graphs` → `materialise_domain_roots` → `run_post_sync_reasoning` (which always wrote inferred edges) → `OntologyConstraintActor`, at a compiled-in strength of 0.6.
- Three more copies of the constraint switch existed and none was in force: `qualityGates.ontologyPhysics` (stored, default false), `qualityGates.ontologyStrength` (0.5, pushed only when `ontologyPhysics` was true), and the Ontology panel's local state (0.6), which posted to `/api/ontology-physics/{enable,disable,weights}`. `/disable` cleared the device, but `ForceComputeActor` still cached the full set and re-uploaded it on the next step, because the resident count differed from the cache.
- The node filter parsed and persisted `max_nodes` but never applied it. The client listened for counts that the server never sent. A REST reload (`/api/graph/data`) bypassed server-side removal.

## Decision
1. **The reasoner-derived constraints are two stored physics keys** (ADR-2140 decision 1):
   - `physics.ontologyConstraintsEnabled` (default `true`) and `physics.ontologyConstraintStrength` (default `0.6`, bound 0..=1 in `physics_bounds`). Both carry serde defaults, so a stored row without them loads today's behaviour.
   - They are not `SimParams` fields. `SetOntologyConstraintPolicy` carries them to the constraint actor, sent from three places: every `apply_physics_patch` (before the `SimParams` send, so a refusal there cannot leave the policy unapplied), the layout reset, and every physics-supervisor (re)start (`restore_saved_physics`).
   - The store cannot say whether an application succeeded, because it is written first. So the constraint actor holds the policy it last handed to the device writer (`applied_policy`) and answers an identical one without re-uploading. Anything else is applied, including the first policy after a restart. A refused or failed push leaves `applied_policy` unset, so the next write or supervisor start retries. A write that names a policy key gets a 500 saying it was stored but not applied.
   - A layout reset keeps `ontologyConstraintsEnabled`, as it keeps `layoutMode`: the switch is an operator choice, not tuning. An operator who switched the constraints off and then reset a collapsed layout does not get them back. The strength is tuning, so it resets to 0.6.
   - Off empties the live buffer and keeps the unscaled set, so on re-applies it without a sync.
   - **The switch governs the ontology-derived set only.** `ForceComputeActor` is the one device writer and keeps two sources on the host: the ontology set (`UpdateOntologyConstraintBuffer`) and the user set (`UpdateConstraints` from the constraints and analytics routes, and `UploadConstraintsToGPU` from the orchestrator). It uploads their union. Off removes only the ontology set, and an empty `UpdateConstraints` clears only the user set. The device is cleared only when both are empty (`constraint_sync_action`). `OntologyConstraintActor` no longer writes the engine directly, because a direct write replaced the user set too.
   - `GET /api/ontology-physics/constraints` reports the ontology count the device writer holds (`activeConstraints`), with `userConstraintsOnDevice` and `deviceSynced`. `deviceSynced` is false while an upload is pending for the next step.
   - **Restart.** The physics supervisor restarts all its actors together (all-for-one). Both sources are then empty and the reasoned set is gone, so "on" has nothing to re-apply until the next sync (`POST /api/admin/sync`) re-dispatches the constraints. User constraints return when their writers resend them. The stored policy itself is re-applied at the restart. Rebuilding the ontology set at actor start would need the ontology and graph stores inside the supervisor, so it is not built. The control's help text says this.
2. **The sync pipeline has three stored quality gates**, read key by key from the global settings layer each time a sync, or the start-up reasoning load, runs. They take effect at the next sync or restart, not live. Each defaults to `true`, which is what the sync did, and a missing key reads as on.
   - `qualityGates.ontologyReasoning` gates the start-up Whelk load and post-sync reasoning. When a sync runs with it off, the sync also forgets earlier inference: it clears the shared Whelk closure and the stored inferred graph, which holds the persisted inference results and their run id, so nothing keeps serving the last run.
   - `qualityGates.materialiseDomainRoots`: when off, `plan_domain_roots` has no live domain, so the stored roots and every edge on them are purged.
   - `qualityGates.materialiseInferredEdges`: when off, or when reasoning is off, no inferred edges are written and the stored `inferred:true` edges are removed.
3. **What degrades when reasoning is off:**
   - The ontology-agent routes (`OntologyQueryService`, through the shared engine) hold no inferred closure, so they answer from asserted axioms only.
   - No inference results are persisted, and earlier ones are cleared.
   - The gated per-view reasoner (`ontology_view_reasoner`, ADR-2184) is not switched separately. It never reasons while the switch is off: the hierarchy reads skip it when the shared closure is empty, and the `/inference/results` and `/inferred` reads now check for a stored run first, answering "none" or the empty graph without a per-view Whelk run.
   - No inferred edges are written.
   - The layout constraints come from asserted axioms only (subClassOf, disjointWith, equivalentClass as written), dispatched without Whelk. With the constraint switch on, the layout keeps those forces and loses only the inferred ones.
4. **The retired copies:**
   - `qualityGates.ontologyPhysics` and `ontologyStrength` are retired, read and dropped, following the ADR-2189 `gnnPhysics` precedent. A stored `ontologyPhysics: false` was never in force, so giving it meaning would have switched the constraints off on deploy.
   - **Migration.** The old strength was applied, on each quality-gate save, while `ontologyPhysics` was true. So under exactly that condition, a physics row without `ontologyConstraintStrength` takes `qualityGates.ontologyStrength` (when it is within 0..=1), at boot and on every saved-physics restore (`migrate_ontology_strength`). Before the migrated row is written back, the quality-gate row is archived unchanged under `quality_gates.archive.adr-2192`. The archive is written once and never overwritten. If it cannot be written, nothing from that boot's migration is persisted.
   - `/api/ontology-physics/{enable,disable,weights}` are thin writers of the two physics keys through `apply_physics_patch`. Out-of-range strength is a 400, not a clamp.
   - The Ontology panel reads and writes the same keys.
   - `OntologyPipelineService` (636 lines) and its orphan test are deleted.
5. **Not in the semantic `FIELDS` table.** These five values follow the stored-settings path instead, for four reasons:
   - `semantic_config.rs` defines that group as the mirror of the device struct `SemanticConfig` ("adding a field here is a change to both").
   - Any change to `semantic` re-uploads constant memory and reheats through the GPU change gate.
   - The packer (`unified_gpu_compute/semantic.rs`) and the device struct sit in directories reserved by another open change.
   - None of the five is a constant-memory force: two are a constraint-buffer policy, and three are sync-time switches.
6. **Node thinning reuses the ADR-2183 filter:**
   - `nodeFilter.maxNodes` (default 0, no cap; ceiling 100,000) is applied in `recompute_filtered_nodes` under the same opt-in as predicate removal (`enabled && serverRemove`). The nodes that pass are ranked by the predicate's own quality signal (unscored nodes after scored ones), then by degree, then by id.
   - **Who it reaches.** The stream applies each client's own filter: every desktop session sends its `filter_update`, `maxNodes` included, and thins its own stream. The value is the `nodeFilter` document, saved through `PUT /api/settings/node-filter`. Each write is broadcast to every connected session as `settingsUpdated`, and that payload is now the serialised stored document. Before, it listed fields by hand, left out `maxNodes`, and wiped the cap on every other desktop. So a cap set in one desktop session reaches the other open desktop sessions, and each then thins its own view. The headset ignores `maxNodes`. It sends `filter_update` only from its quality toggle, with `server_remove: false` and no `max_nodes`, so it never removes and never writes the stored row.
   - After the recompute, the coordinator answers `filter_update` with `filter_update_success { visible_nodes, total_nodes }`. M counts the nodes in scope, so with nothing removed the panel says "all". On every graph change (`UpdateNodeTypeArrays`, sent after a load or sync) the coordinator recomputes every client's filter and resends its counts. When the graph cannot be read, it answers `filter_update_error { error }`, and the panel shows the reason rather than a stale count.
   - `GET /api/graph/data?node_filter=<json>` takes the caller's own filter snapshot, the same body as its `filter_update`, built by one client function (`filterWireBody`). It is parsed with the socket's parser and mapped with the coordinator's function (`apply_filter_update`), then thinned by the stream's `recompute_filtered_nodes_admitting`. One order applies to both: visibility, scope, the request's `graph_type` population, predicates, then the cap. With no `graph_type`, REST keeps exactly the stream's nodes. With one, the cap keeps the best N of that population.
   - **This thins what a client receives and draws, not the GPU simulation**, which is shared by every viewer and the headset. Thinning the simulation would need a server-global population scope applied where the graph is uploaded to `ForceComputeActor`, with the constraint mapper resolving against the thinned set. That is not built.

## Consequences
- Defaults reproduce today's behaviour, so a deploy changes nothing until the operator flips a switch.
  - The constraint switch and strength act live. The pipeline switches act at the next sync (`POST /api/admin/sync`) or restart.
  - The 110 s saving and the purges need a sync to be seen.
- Conflict with the brief: it asked for the inferred-edge flag to stay off by default, but the live sync always wrote inferred edges, so this ADR defaults it **on**. It is a one-line flip (`default_on` → false on `materialise_inferred_edges` in `src/settings/models.rs`, and the client default). On this dataset the two choices look the same: 0 inferred edges were produced.
- Why every node is shown: the filter and `serverRemove` are off by default, and nothing else thins the desktop graph. The cheapest honest reduction is filter on, "Also remove on server" on, and Max Nodes set. The panel's "Showing N of M nodes" line reports the server's actual count.
- `SetOntologyConstraintPolicy` replaces `AdjustConstraintWeights`.
- `filter_update` no longer gets an immediate acknowledgement. Its one reply comes after the recompute.
- The `tests/node-filter-parity.json` default case does not list `maxNodes`: it is a server-removal setting, and the XR client never removes.
- Size: 24 server files and 31 client and IA files, plus this record and 16 amended or re-stamped ADRs. The stored-settings path cost model, validator, route, message, actor, client types, defaults, registry and test edits for each key, against the one-row-plus-regenerate the `FIELDS` table offers its own group.

## Verification
At `01196ca74` (the merge with main that includes ADR-2191), stamped by the following docs-only commit:
- `scripts/gpu-physics-gate.sh` passed in 988 s on an RTX 6000 Ada, PCI bus 0xAF (`CUDA_VISIBLE_DEVICES=2`, `CUDA_ARCH=89`). That covers:
  - fmt, and the CPU crates (build, clippy, test);
  - the server lib suite: 2,001 passed, 0 failed, 28 ignored;
  - 12 GPU buffer-lifecycle and SSSP tests under compute-sanitizer memcheck;
  - the 40-test force-kernel golden harness;
  - server clippy: 32 warnings, against main's baseline of 33;
  - the ADR index: no errors beyond the seven records stale on main.
- `switching_the_ontology_source_off_and_on_leaves_the_user_set_on_the_device` (`#[ignore]` without a device) passed on the same card, with the same environment. The module's three other device tests also passed with `VISIONCLAW_GPU_TESTS_REQUIRED=1`.
- `cargo test -p visionclaw-server --test corpus_local_sync`: 10 passed, 1 ignored. This includes the sync-switch test: reasoning and roots off, the purge and restore of roots, and reasoning off forgetting the closure and the stored results.
- Client: `vitest run` gives 207 files and 1,921 tests passed; `tsc --noEmit` exits 0.
- Not run: anything against the live stack.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths). The switches this record decides (`ontologyConstraintsEnabled`, `ontologyConstraintStrength`, `qualityGates.ontologyReasoning`, `materialiseInferredEdges`, `nodeFilter`) and their wiring are intact. **The statement of what the constraint switch governs is incomplete.** Since `06f78f2d4` (ADR-2204 D5) `constraint_axioms` (`src/physics/ontology_constraint_mapper.rs:166`) passes every asserted axiom and only those inferred axioms that do not attract: the Whelk `subClassOf`/`partOf` closure no longer reaches the constraint mapper even with reasoning on (inferred `disjointWith`/`sameAs` still do), and sibling alignment is deleted. Where this record says the layout loses "only the inferred ones" when reasoning is off, with reasoning on it now also loses the inferred attracting ones. Constraints are addressed by compact node id (`5407bd48c`, `map_to_live_constraints`). Other diffs: the node cap and the sync switches in `github_sync_service.rs` now read relation weights and the fan-out bound from the schema (`FANOUT_NODE_THRESHOLD` is still read, now through `relations.yaml`); `graph/mod.rs` gains the boot-readiness 503. The control-centre `scalingRatio` slider floor falls to 0.01 and two hull toggles are added (`motion.ts`, `quality.ts`). Decision holds. Not run: cargo, vitest.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff b188b0397..7da4c1798` over the governed paths). `src/services/github_sync_service.rs`: the §V4 gate takes the page's `Rules` (`SyncScope::rules_for`, from the corpus vocabulary's version and the page path), and a corpus vocabulary that exists but will not load now stops the sync before anything is cleared or written (it used to record an error and continue). No other line of the file changed. The stored sync switches, `forget_inference` and the quality gates are untouched. Read the diff; not run.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `7da4c1798..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `client_coordinator_actor.rs`: each broadcast names its audience, and four text frames now go only to sessions that may read their source (ADR-2136). `settings_routes.rs`: its two broadcasts are declared for everyone, as before.

The filter counts and the stored switches are untouched. The decision holds.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/services/github_sync_service.rs`: an incremental sync now removes the node, edges and ontology class of a page that is held back or gone, reads every page again when the publication rule or vocabulary version changes (without clearing the store), and records a page as synced only if it was read and stored. The operator switches are read and applied as before. **The decision holds.**

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/services/github_sync_service.rs` (`6cca64519`): `SyncScope::rules_for` passes the vocabulary itself to `Rules::for_path` instead of its version number, and two comments changed. The corpus vocabulary is version 3, so every page keeps its reading; a vocabulary below 3 now stops the sync, as one that will not load already did. The stored switches and where the sync reads them are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/services/github_sync_service.rs`: a page now held back or gone is withdrawn from the stores, a changed publication rule re-reads every page, and the rule takes the vocabulary itself. Both branches' changes were read together after the merge.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/services/github_sync_service.rs`: example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`e428d8610`)

One governed file changed in `fc5075037..e428d8610`:

- `client/src/features/control-center/registry/groups/motion.ts`: seven layout rows (spring strength, repulsion, spacing, scaling ratio, SSSP alpha, global speed, damping) gained a note shown when the current mode ignores them, and four descriptions were reworded. Keys, paths and ranges are unchanged, and so are the `ontologyConstraintsEnabled` and `ontologyConstraintStrength` rows this record decides.

**Not checked clause by clause** (corrected 2026-12-26). Read from the diff. The client's tests pass; the server was not changed or run.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `client_coordinator_actor.rs`, `client_filter.rs`: the set the counts describe is now the set that is streamed, whether or not the filter is enabled. The answer to a `filter_update` is the graph, then the counts; if the client names the graph it already holds (`topologyRevision`), it is the counts alone. An unreadable graph still gives `filter_update_error`. `maxNodes`, its ranking and its opt-in are untouched.
- `settings_routes.rs`: saving the node filter also hands `includeLinkedPages` to the coordinator, which applies it to sessions that have not stated their own (the headset).
- `graph/mod.rs`: `ClientFilter::admits` in place of a set lookup.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/github_sync_service.rs`: the sync statistics also list the pages stored (`processed_pages`), so the older reload routes can keep their reply shapes. Otherwise `src/handlers/api_handler/graph/mod.rs`: `POST /graph/update` runs that same sync, so it now follows the stored quality gates too. The switches are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/services/github_sync_service.rs`: `processed_pages` now names only published pages, and only once their batch is stored. `src/handlers/api_handler/graph/mod.rs`: `POST /graph/update` reports sync errors. The switches are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. Governed changes since `e428d8610`, beyond the notes above:

- `client_coordinator_actor.rs`, `client_filter.rs`: the filter answer is computed off the actor's thread, and the graph is sent before its counts. `filter_update_success` and `filter_update_error` are still sent, and the counts are sent again on a graph change.
- `force_compute_actor.rs`, `settings_routes.rs`: the freeze switch; a physics reset keeps `enabled`. The two ontology constraint keys are applied as before.
- `quality.ts`, `motion.ts`: descriptions and settings of other features.

The stored switches and their defaults are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (node holds while physics is off)

`force_compute_actor.rs` changes in one comment only. No behaviour changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

`force_compute_actor.rs` loses the memory manager and the APSP module load. The constraint policy and its sources are untouched.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`force_compute_actor.rs` changes only how the pinned mask is built. The constraint policy and its two sources are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

`force_compute_actor.rs` and `physics_messages.rs`: an initial layout when physics is stored off (ADR-2241), which leaves the stored switch as it is. The switches of this record and the constraint sources are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (review of the initial layout)

`force_compute_actor.rs` changes in tests only since `ba2996527`. No operator switch changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. No operator switch or its default changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`ba67ad362`, positions-only repeats)

`src/handlers/api_handler/graph/mod.rs`: `GET /api/graph/data` takes `positions_only=true` (ADR-2251), applied after the population, linked-page and node-filter removal, which are unchanged. The client's repeat for positions sends neither `graph_type` nor `node_filter`: it only moves nodes it already holds, so it cannot re-expand a thinned view. Checked by reading the diff.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Node positions are saved and restored by page identity (ADR-2252). The switches are read and applied as before. With reasoning on, a closure that is already stored is not rewritten.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A first ordinary sync adds the corpus classes the store lacks and clears nothing (ADR-2017). The switches are read and applied as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`40ec52979`, second review)

An ordinary sync adds the corpus classes the store was never given, each recorded, and removes nothing (ADR-2252). A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). The switches are read and applied as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

When a page leaves the corpus, its class now goes together with the record that it was given, so the class returns with the page (ADR-2252). The switches are read and applied as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

## Re-verified 2026-12-24 (`b76369f1b`, no flush after a sync)

The store is no longer flushed after a sync, because it could then refuse to open (ADR-2252, point 8). What a sync reads, writes and clears is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

## Re-verified 2026-12-24 (`43bfc6b29`, main with the store's log reuse off)

Main with the patched Oxigraph (#113) taken in; it changes how the store reuses its logs, and nothing this record describes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cc342282a`, new link weights detect communities again)

The engine detects communities again when the links' weights change (ADR-2061), and the merge of a settings patch repairs stored detector settings in one function. Nothing this record describes has changed.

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

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

## Re-verified 2026-12-24 (`4b0d4a351`, main taken in)

Main with the linear, repeatable community detection (#118) is in; it does not touch node numbers. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/services/github_sync_service.rs`: after a sync that read its source completely, outdated copies are deleted from the markdown mirror (ADR-2040). What the sync writes to the stores is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`eec9d8291`, main taken in: numbers that stay, one search on the host)

Main with #120 and #121 is in. What this record describes has not changed.

## Re-verified 2026-12-24 (`1f53ebeae`, pages that share a node are reported)

Each sync now names different pages of the corpus that share one node id. No id, node or relation changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6a51536c7`, merge of the mirror's rule with main)

The merge joins two sides that were each verified above. In `github_sync_service.rs` they are apart: main names pages that share a node before the loop over the files, this branch deletes old copies after a complete sync.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side since `2729afd71`.

## Re-verified 2026-12-24 (`3214e6fa4`, re-verified after #121 and #123)

Main taken in after #121 and #123; the code this record cites was read again.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`31a4379bc`, main and #122 taken in)

Main with #120 and #121, and #122, are in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2aba5fabe`, a round that gains nothing is not used)

The community search keeps the grouping it had when a round gains nothing, and stops after a fixed number of looks. Main taken in.

## Re-verified 2026-12-24 (`fc96e0e2f`, main with #122 taken in)

The search beside the layout (#122) and the mirror's rule change no file in common except this record; each side was verified above.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`9de0bc9c3`, steady groups)

Groups keep their members, numbers and colours when little changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`da760e474`, GPU tests that did not run do not count)

A GPU test that cannot run says so and fails instead of passing.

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

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/services/github_sync_service.rs`: a page that an incomplete listing leaves out stays, syncs over one database take turns, and the markdown mirror takes the texts a sync read (ADR-2040). The three quality gates are read and applied as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/services/github_sync_service.rs` also puts the aliases of a page on its node, and the recorded publication rule has a new name, so the next sync reads every page once. Which pages are public is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`0a2e6d2ec`, one file per node)

The cited code holds.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/services/github_sync_service.rs` records the names of the pages it does not publish, and reads every page once for that (ADR-2040). Which pages are public, and what is stored of them, is as before. The sync now marks that record as open before it writes the first page and as settled at the end; pages that cannot be read are counted in the log.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`62ac01204`, Totals over the whole graph go only to who sees it)

Reports are refused while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`08b332c60`, Retries for node sets)

Pauses and counts only; no decision changed.

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7e56bc533`, The fifth candidate)

Merged branches; the decisions are those of their records.

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/github_sync_service.rs` works out each admitted page's approval state, writes it on the node as `approval_state` and counts the published pages. Nothing is admitted, refused or hidden by it. The reasoner settings and their record are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/services/github_sync_service.rs` this branch adds the approval states, and the roster as a part of the publication rule, so that a changed roster has every page read again without a cleared graph. The three quality gates are read and applied as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`github_sync_service.rs`: a sync reports each published page's approval state (ADR-2267), the roster is part of the publication rule, and a full sync that was stopped is done again. The operator's switches are read and applied as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

## Re-verified 2026-12-25 (`a05f10001`, Keep a page's written domain)

A page's written domain stands and a guess needs a whole word (ADR-2255). What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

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

`github_sync_service.rs` changed in when it reads every page and in what its answer says. The operator switches are read as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0304c371c`, a refill that was stopped goes on)

`github_sync_service.rs`: a sync that fills an emptied store notes it first and goes on after a stop or an error. The operator switches are read as before.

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

The constraint strength's range, step and default are read from the server's table in both places that show it. The three switches, their keys and defaults are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`settings_routes.rs`: a physics write and a layout reset are refused when a row that was never archived cannot be archived first. The archive of the quality gates still precedes the migrated strength, and the three switches are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. The governed files were changed on one side only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

`settings_routes.rs` checks the headset's room size before it merges a patch into the `visual` document. The operator switches are untouched. The largest room is 66 m instead of 96, and only a test in `settings_routes.rs` changes for it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`6f05b4b00`, fix(client): Escape closes the corner panel one is in)

And Layout Mode names its choices in words.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`a16131db8`, fix(client): what the review of the sign-in card found)

The key form stays open when an extension is found late, the texts say what is true, and an extension that does not answer no longer blocks the key.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`1f8a1a01c`, fix(client): a late answer of the extension changes nobody's sign-in)

Refused after a sign-in with a key it threw the person out, approved it replaced them. login() now checks the stay, as leave() and the session key do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`fa21579fe`, docs: small corrections from the review of the levels)

Where a pull of 1.0 cannot overshoot, which commit set which default, and a gate step that fails when its tests are gone.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 8 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

92 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- The constraint actor still clears the set on the card when it stops. (VC-CONSTRAINT-SET-SIDE-WAYS)
- Validating the ontology uploads constraints without asking the switch or the strength. (VC-CONSTRAINT-SET-SIDE-WAYS)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- D1: two stored physics keys (enabled true, strength 0.6, bound 0..1, serde defaults), sent to the constraint actor from every physics patch, the layout reset and each supervisor start; a failed push … (`crates/visionclaw-domain/src/types/physics_config.rs:122-137`, `src/settings/api/settings_routes.rs`)
- D1: two host-side sources are uploaded as a union; the device is cleared only when both are empty; GET constraints reports activeConstraints, userConstraintsOnDevice, deviceSynced **But:** cleared only when both are empty is the compute actor's own rule; the constraint actor's stop is the exception above. (`src/actors/gpu/force_compute_actor.rs:2215-2295`, `src/handlers/api_handler/ontology_physics/mod.rs:149-205`)
- D1: a supervisor restart drops both sources until the next sync; the help text says so (`src/actors/gpu/physics_supervisor.rs:351-450`, `registry/groups/motion.ts:63`)
- D2: three quality gates, missing key reads as on, read once per sync or start-up load; off purges roots, forgets inference, removes inferred edges (`src/services/github_sync_service.rs:249-292`, `tests/corpus_local_sync.rs:191-262`)
- D3: with reasoning off, answers and constraints come from asserted axioms, nothing is persisted, and per-view reasoning does not run (`src/services/ontology_query_service.rs`, `src/handlers/ontology_handler.rs`)
- D4: ontologyPhysics/ontologyStrength retired, strength migrated with a write-once archive, thin enable/disable/weights writers, Ontology panel on the same keys, OntologyPipelineService deleted (`src/settings/models.rs:304-367`, `src/actors/gpu/physics_restore.rs:58-118`)
- D5: the five values are not in the semantic FIELDS table (`crates/visionclaw-domain/src/types/semantic_config.rs:463`)
- D6: maxNodes cap (0 = none, ceiling 100,000) under enabled && serverRemove, ranked by quality, degree, id; stored document broadcast; counts and errors answered; REST uses the same function; the … (`src/actors/client_filter.rs:28-140`, `src/settings/models.rs:175`)

## What the engine keeps, 2026-12-26 at `1e686a662`

Both points under **Differs** are settled (VC-CONSTRAINT-SET-SIDE-WAYS). *Stopping:* the actor withdraws its own set only. *Validating:* a validation with findings used to send one constraint per finding, each naming no node. They moved nothing, but they took the place of the reasoner's live set, so validating the ontology took its constraints off the layout until the next sync or change of the switch. That sending is removed, with everything only it used: the message and its merge modes, the orchestrator's copy of the sets, and the translator of a reasoning report (ADR-2238). The one way in is now a sync's axioms (`ApplyMaterializedAxioms`), under the stored switch and strength. The other clauses of D1 were read against the change and hold, the exception named there included.

## Small repairs, 2026-12-26 at `6de248a30`

`src/actors/client_coordinator_actor.rs` changed in one place: a log line at sign-in that claimed the stored node filter was applied is gone. Nothing about the switches or the thinning changed. The clauses hold.

The two notes above met in a merge. Both changes were read together: the hold count is separate from the constraint sets and from the save at the end of the first layout. `verified_commit` names the merge.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

"`ForceComputeActor` is the one device writer" is now true without exception, since `ConstraintActor` is gone. The two sources, the stored switch, its three senders and the restart of the physics actors together are unchanged. The clauses hold.

## Re-verified 2026-12-25 (`61caeab54`, one second press)

`settings_routes.rs`: line breaks in one test. No code changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

Four sliders and four stored fields were added beside the switches; the switches are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`motion.ts` and `physics_config.rs` gain four sliders and four stored numbers beside the constraint switch and strength, whose keys, defaults and range are the same. `settings_routes.rs` now turns the Rust name of any number in the physics table into its stored key, `ontology_constraint_strength` included; a write that names the policy is still recognised in both spellings. The quality gates and the node filter did not change. The clauses hold.
