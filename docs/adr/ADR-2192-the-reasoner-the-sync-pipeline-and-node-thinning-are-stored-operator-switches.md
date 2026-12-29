---
id: ADR-2192
title: The reasoner's layout constraints, the sync pipeline's reasoning and materialisation, and node thinning are stored operator switches
date: 2026-11-10
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 39ae4268ddf75e5c638c3b2c89e7b8c1ab234dcd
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
   - They are not `SimParams` fields. `SetOntologyConstraintPolicy` carries them to the constraint actor, sent from three places: every `apply_physics_patch` (after the engine took the physics: a refused write is rolled back everywhere and changes no policy; amended 2026-12-28), the layout reset (once its physics are saved, whether or not the positions could be re-randomised), and every physics-supervisor (re)start (`restore_saved_physics`).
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 8 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The constraint actor still clears the set on the card when it stops. (VC-CONSTRAINT-SET-SIDE-WAYS) *(Settled at `1e686a662`; see "Read since".)*
- Validating the ontology uploads constraints without asking the switch or the strength. (VC-CONSTRAINT-SET-SIDE-WAYS) *(Settled at `1e686a662`; see "Read since".)*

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** Both points under **Differs** are settled (VC-CONSTRAINT-SET-SIDE-WAYS). *Stopping:* the actor withdraws its own set only. *Validating:* a validation with findings used to send one constraint per finding, each naming no node. They moved nothing, but they took the place of the reasoner's live set, so validating the ontology took its constraints off the layout until the next sync or change of the switch. That sending is removed, with everything only it used: the message and its merge modes, the orchestrator's copy of the sets, and the translator of a reasoning report (ADR-2238). The one way in is now a sync's axioms (`ApplyMaterializedAxioms`), under the stored switch and strength. The other clauses of D1 were read against the change and hold, the exception named there included.
- **`69b3c73b4`, GPU errors, contexts and reductions.** `force_compute_actor.rs` changes how speed, energy and anomalies are read. The two constraint sets, their union and the policy did not change. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `force_compute_actor.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `motion.ts`: one more switch, under Layout › Simulation; `physics_config.rs`: "Rest when settled" is on by default, and a stored document without `autoPause` gets the shipped settings; the limit on how fast a node may still get away is 1.0; no force changed; `force_compute_actor.rs`: each finished step also says whether anything is under way and how fast the fastest node gets away; a node let go is followed until it is home, and the layout does not rest before; changed community settings wake the layout. Forces, ranks, constraints, the saved layout and the frozen layout are untouched; `physics_messages.rs`: fields added to the step result and the settlement answer, and one message for a hold that ran out; `mod.rs`: the settlement answer gains `switchedOff`; `settings_routes.rs`: a layout reset leaves "Rest when settled" as it is. The clauses hold as before.

- **`6de248a30`, small repairs.** `src/actors/client_coordinator_actor.rs` changed in one place: a log line at sign-in that claimed the stored node filter was applied is gone. Nothing about the switches or the thinning changed. The clauses hold.

  The two notes above met in a merge. Both changes were read together: the hold count is separate from the constraint sets and from the save at the end of the first layout. `verified_commit` names the merge.

- **`d244bb982`, one writer for the constraints on the card.** "`ForceComputeActor` is the one device writer" is now true without exception, since `ConstraintActor` is gone. The two sources, the stored switch, its three senders and the restart of the physics actors together are unchanged. The clauses hold.

- **`d40acfde3`.** `motion.ts` and `physics_config.rs` gain four sliders and four stored numbers beside the constraint switch and strength, whose keys, defaults and range are the same. `settings_routes.rs` now turns the Rust name of any number in the physics table into its stored key, `ontology_constraint_strength` included; a write that names the policy is still recognised in both spellings. The quality gates and the node filter did not change. The clauses hold.

- **`ad200cbab`, physics writes as one step (read on 2026-12-28).** `physics_commit.rs` saves, holds and runs the new physics or puts all three back. The policy is sent only after that, so D1's order was amended above. `reset_layout` sends it before the positions move; until this commit a failed re-randomisation left the saved strength unapplied. The two stored keys, their defaults, the kept switch and the two sources are unchanged. The clauses hold.
- **`e6a2afc06`, a rendering save and a quality-gate update wait for a physics write (read 2026-12-28).** `settings_routes.rs`: the rendering route and the last step of a quality-gate update now hold the lock of a physics write. The stored switches, their defaults and range, and what is sent to the constraint actor are the same. The clauses hold.
- **`9bb6e66ef`, erasing co-analysis candidates (read on 2026-12-29).** `github_sync_service.rs`: at its end a sync also erases from the co-analysis store, if there is one, what names a page that is private or gone (ADR-2280, proposed). It makes no node and no edge, and reads none of the switches: the quality gates, what they purge, and the constraints sent after a sync are unchanged. The clauses hold as recorded.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files: main the engine, the settings and the settlement answer, ours `github_sync_service.rs`. The erasure at the end of a sync asks nothing of the engine and sends it nothing, so it neither wakes a layout at rest nor waits for one. Nothing new for the clauses.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `github_sync_service.rs`: after its erasure a sync adds one fixed sentence to its notes if something in the co-analysis store cannot be read; it names nothing. It reads none of the switches. The clauses hold as recorded.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `1b3873f23`.** `client_coordinator_actor.rs`, `client_filter.rs`: the set the counts describe is now the set that is streamed, whether or not the filter is enabled. The answer to a `filter_update` is the graph, then the counts; if the client names the graph it already holds (`topologyRevision`), it is the counts alone. An unreadable graph still gives `filter_update_error`. `settings_routes.rs`: saving the node filter also hands `includeLinkedPages` to the coordinator, which applies it to sessions that have not stated their own (the headset).
- **2026-12-25, `18d6610f7`.** A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-25, `cf2fbcf26`.** `settings_routes.rs`: a physics write and a layout reset are refused when a row that was never archived cannot be archived first. The archive of the quality gates still precedes the migrated strength, and the three switches are the same.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 124 sections on 2026-12-26; 94 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2192-the-reasoner-the-sync-pipeline-and-node-thinning-are-stored-operator-switches.md`; a pointer elsewhere in this record to a re-verification means that text.
