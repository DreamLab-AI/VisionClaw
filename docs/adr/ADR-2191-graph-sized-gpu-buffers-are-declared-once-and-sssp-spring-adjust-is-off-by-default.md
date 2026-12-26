---
id: ADR-2191
title: Graph-sized GPU buffers are declared once and resized together; SSSP results never outlive their graph; SSSP spring adjustment is off by default
date: 2026-11-10
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
amends: [ADR-2140]
relates: [ADR-2028, ADR-2029, ADR-2143, ADR-2169, ADR-2173]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/adapters/sqlite_settings_repository.rs, src/handlers/api_handler/analytics/pathfinding.rs, scripts/gpu-physics-gate.sh, crates/visionclaw-gpu/tests/force_kernel_baseline/harness.rs, src/utils/unified_gpu_compute/buffers.rs, src/utils/unified_gpu_compute/construction.rs, src/utils/unified_gpu_compute/memory.rs, src/utils/unified_gpu_compute/sssp.rs, src/utils/unified_gpu_compute/community.rs, src/utils/unified_gpu_compute/execution.rs, src/utils/unified_gpu_compute/lifecycle_gpu_tests.rs, crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu, crates/visionclaw-domain/src/types/physics_config.rs, src/handlers/api_handler/analytics/sssp_handlers.rs]
owner: jjohare
review_trigger: a new device buffer on UnifiedGPUCompute; stage S3 of the physics rework (separate path-length and stiffness buffers), which decides whether SSSP spring adjustment comes back on; any change to relaxation_step_kernel or the SSSP host loop
repo: visionclaw
domain: GPU-wire-abi
evidence_class: test
acceptance_boundary: GPU tests in the development container on one RTX 6000 Ada (sm_89, PCI bus 0xAF), driven through UnifiedGPUCompute exactly as the actors call it, plus compute-sanitizer memcheck over those tests. Not established by this record - a product build, a host smoke run, a deployed server, the actor message path (ShortestPathActor, ForceComputeActor) end to end, or the settings migration against a real production database (tested on in-memory and temporary-file databases).
---

# ADR-2191 — Graph-sized GPU buffers are declared once; SSSP results never outlive their graph; SSSP spring adjustment is off by default

Stage S1a of the physics rework (operator-approved plan, 10 November 2026).

## Context
- Production builds its engines at 1000 nodes x 1000 edges and resizes on the first graph. `resize_buffers` reassigned about 60 buffers one by one and missed eight: the SSSP working set (`dist`, `current_frontier`, `next_frontier_flags`) and the label-propagation set (`labels_current`, `labels_next`, `label_counts`, `label_mapping`, `rand_states`, plus `max_labels`).
- Reproduced on the GPU before the fix: SSSP panicked in cust's equal-length assert for any graph that was not exactly 1000 nodes and poisoned the shared engine mutex; label propagation on 1500 nodes wrote 124 times past `rand_states` (memcheck) and returned 1000 labels; after SSSP at 1000 nodes and growth to 1500, the force pass read the retained 1000-entry distances out of bounds (64 reads, memcheck; clean with the adjustment off); delta-stepping returned infinity for every node at distance >= delta; an out-of-range label made `relabel_communities_kernel` fault.
- SSSP and the force pass share one engine: every actor holds the same `Arc<Mutex<UnifiedGPUCompute>>` from the resource supervisor, so SSSP distances do reach the force pass.
- The L1 panic masked the SSSP faults. Fixing it alone would have made the stale-distance read fire on every graph growth.

## Decision
1. **One table.** Every device buffer whose length follows the node or edge count is declared once in `graph_sized_buffers!` (`buffers.rs`) with its extent (nodes, nodes + 1, edges, 256-thread node blocks) and default fill. The same allocator serves `new` and `resize_buffers`; a growth replaces the whole set, allocated in full before anything is replaced. Buffers that do not follow the graph are listed in `FIXED_EXTENT` with the reason. A CPU test reads the engine struct and fails if a `DeviceBuffer` field is in neither list.
2. **Bounds come from the registry.** SSSP and label propagation check every buffer they index against its registered extent before launching and return an error instead of launching out of bounds. `max_labels` is derived from the registered label capacity.
3. **Derived results die with their graph.** Every graph change (any `resize_buffers` call, including a shrink that keeps the allocation, and every CSR upload) discards the SSSP distances and availability. The force pass receives `d_sssp` only from `sssp_distances_for_force_pass`: current, available and at least `num_nodes` long, otherwise null. There is no fallback to the SSSP working buffer. No kernel signature changes (ADR-2143 I7).
4. **SSSP delta-stepping is correct, not disabled.** The relaxation kernel records every improvement and queues only those inside the bucket; the host moves the bound to the bucket of the nearest unsettled node, skipping empty buckets. All SSSP copies, memsets and launches are ordered on the SSSP stream. A run that reaches the round cap (a negative weight is a negative cycle in the symmetric CSR) is an error, and nothing is kept.
5. **The relabel kernel never indexes with an out-of-range label.** A label >= `num_nodes` becomes -1 (unassigned).
6. **SSSP spring adjustment is off by default** (`SSSP_SPRING_ADJUST_DEFAULT = false`, the one definition, read by both serde defaults and the `/sssp/status` fallback). SSSP reads the springs' stiffness (`edge_weights`) as path length, so a stiffer relation counts as a longer path and receives a longer rest length. The default stays off until stage S3 gives SSSP its own length buffer. A stored `ssspEnabled: true` is honoured. In LinLog mode, the live default, the term has no effect because LinLog attraction has no rest length.

## Consequences
- A new graph-sized buffer must be added to the table or `FIXED_EXTENT`; the registry test fails otherwise.
- SSSP works at every node count, and its distances reach the HTTP response and the force pass correctly.
- A growth briefly holds the old and new buffer sets together (about twice the graph-sized memory).
- A document without `ssspEnabled` now loads with the adjustment off (it loaded on before). Rows already holding `true` are unchanged until the boot-time settings migration (a later stage).
- **Unmasked by this fix (decision needed from the operator).** Before it, a stored `ssspEnabled: true` had no effect at any node count other than exactly 1000, because `run_sssp` panicked before producing distances. Now, once any SSSP request succeeds (`/pathfinding/sssp` or a `ComputeShortestPaths` forward; nothing runs SSSP per frame), the rest-length term is live for every following physics step until the next graph change. It moves nodes only in Hooke mode, which runs when a stored row sets `linLogMode: false` (no layout mode forces it). So the configurations whose layout changes are: stored `ssspEnabled: true` with `linLogMode: false`, after an SSSP request. The live settings fixture (`ssspEnabled: true`, `linLogMode: true`) is not affected. Stored values are applied as stored (ADR-2140 decision 2), so this change does not override them; migrating stored `true` rows to the new default is for the operator to decide (the boot-time settings migration stage).
- Not addressed here: `c_params` is uploaded only by a physics step, so label propagation on an engine that has never stepped casts zero votes and returns singletons (finding L13; production always steps first); context binding for `run_sssp` on a fresh thread (L16); the per-block buffers assume 256-thread blocks while `VISIONCLAW_BLOCK_SIZE` may lower the block size.

## Verification
At `verified_commit` (the fix is `212465a0d`; `9af9b0912` keeps the re-seeded frontier alive until its upload completes), on the RTX 6000 Ada (bus 0xAF) with `CUDA_DEVICE_ORDER=PCI_BUS_ID CUDA_VISIBLE_DEVICES=2 CUDA_ARCH=89`:
- `cargo test --lib lifecycle_gpu_tests -- --ignored --test-threads=1` under `compute-sanitizer --tool memcheck`: 7 passed, 0 errors. The tests: SSSP after growth and shrink through the shared mutex; label propagation after growth (1500 labels, 7 communities, modularity 0.803 on six components); SSSP against CPU Dijkstra (light, heavy and split graphs at 64 and 1500 nodes, delta and plain, three repeats each); no stale distances after growth; fresh distances change 4279 of 4500 coordinates through the Hooke rest-length term; out-of-range relabel; negative weight is an error.
- The five reproduction tests on `c35d718ba` (the commit that added them) fail as listed in Context; that commit's message summarises the logs. `c1b_fresh_sssp_distances_reach_the_force_pass` and `sssp_with_a_negative_weight_is_an_error` were added with the fix.
- `cargo test --lib`: all pass, including `buffers::registry_tests`. The force-kernel harness: 40 passed, unchanged.
- `scripts/gpu-physics-gate.sh` runs all of the above plus the CI CPU crates, clippy, fmt and this index check.

## Review round 1 (2026-11-10)

An independent review of the first implementation found one regression and five gaps. Decisions added or changed:

7. **`delta` is validated at both ends, and the bucket loop provably terminates.** The regression: with `delta` below half the f32 spacing at the nearest unsettled distance, `nearest + delta == nearest`, the next bucket was empty and the loop spun forever while holding the engine mutex, freezing physics (reproduced: `run_sssp(0, Some(1e-7))` on a 64-node chain of weight 2 did not return in 60 s). Now:
   - HTTP: `delta` that is not finite and greater than zero is a 400 before any graph or GPU is consulted; the engine's weight-relative refusal also answers 400.
   - Engine: `delta` must be finite, positive and at least `SSSP_MIN_DELTA_FRACTION` (1/4096) of the largest edge weight, recorded at CSR upload; negative weights are refused before launching. Refusals keep the distances from the last good run.
   - Loop: every bucketed pass strictly raises the bound or the run falls back to the plain relaxation, seeded with every tentatively labelled unsettled node, so distances are unchanged. At most `SSSP_MAX_DELTA_BUCKETS` (64) buckets run, each costing one n-float device-to-host copy and host scan (at most 2.5 MB at 10,000 nodes). A pass cap and a per-drain round cap (n + 1) turn any violation into an error, never a spin.
8. **A failed growth leaves the engine intact.** Positions and velocities are carried into the fresh buffer set before it is installed.
9. **Graph change clears all node-indexed state, not only SSSP.** Every `resize_buffers` call, and every `initialize_graph` whose counts or CSR topology fingerprint changed, clears the compute mask, community labels and count, degree weights, the hold overlay's rest lengths, SSSP results and `SemanticGpu`. The actor re-uploads each of these after `initialize_graph`. An identical re-upload keeps them, because GraphResourceActor and ForceComputeActor share the engine and both upload each graph.
10. **Stored `ssspEnabled: true` is migrated once** (operator decision, 10 November 2026). `SqliteSettingsRepository::open` runs migration `0003_sssp_spring_adjust_off` in one transaction before any reader. It copies each stored `physics` row (every owner layer) that has `ssspEnabled` (or `sssp_enabled`) true verbatim into `settings_archive`, sets that key alone to false, and logs a warning. The `schema_migrations` marker makes it run once, so turning the setting back on afterwards sticks. No other key, row or table is touched; `physics_profiles` are not migrated. This supersedes decision 6's "a stored `true` is honoured" for rows stored before the migration ran.
11. **The registry test parses structs.** It strips comments, splits fields at top-level commas, resolves crate-wide aliases of device memory, and finds nested holders by fixpoint. Engine fields holding device memory through another type must be listed in `NESTED_DEVICE_STATE`.
12. **The gate cannot pass without the GPU.** With `VISIONCLAW_EXPECT_PCI_BUS` set, a missing driver or device fails the harness and lifecycle tests instead of skipping. The gate fails on any `SKIP` line, on fewer than 12 lifecycle or 40 harness tests passed, or on fewer device lines on the expected bus than that.
13. **Every GPU test asks for its device in one place** (`visionclaw_gpu::test_device`, 24 December 2026). `cargo test` counts a test that returns early as passed and hides its output, and some 45 tests did so for any error: no PTX, an engine that could not be built, no memory. Now a run asks for the GPU, with `VISIONCLAW_GPU_TESTS_REQUIRED=1`, `VISIONCLAW_EXPECT_PCI_BUS` or `--ignored`, and then has it or fails. Any other run leaves the card alone, also on a machine that has one, and its total contains these tests as passed. A test that starts a whole server hides the card from its process by the same rule; the server has no switch for it. `RUN_GPU_SMOKE` is gone.

**Outside the table, stated plainly:**
- `semantic` (`SemanticGpu`, sized from its own inputs, dropped on graph change, rebuilt by `refresh_semantic`);
- the 15 `FIXED_EXTENT` buffers: grid cells, k-means, flags and scalars, constraint data and index, SSSP's kept distances.

**Still open:**
- The constraint index keeps node ids across a graph change. Constraints belong to the constraint actors, which re-send them on their own schedule.
- A relabelled graph with an identical CSR is indistinguishable from the old one by fingerprint.
- `set_compute_mask` failed for every sparse mask; it now fills the buffer's prefix, but it still has no production caller.
- L13, L16, and `VISIONCLAW_BLOCK_SIZE` below 256, as listed above.

**Verification, round 1:**
- Five more lifecycle GPU tests pass, 12 in all under memcheck in the gate: `sssp_tiny_delta_terminates` (the three measured cases now finish in 1-9 ms with exact distances, and `run_sssp` refuses them), `sssp_rejects_invalid_delta_and_keeps_prior_result`, `sssp_delta_edge_cases_match_dijkstra` (minimum delta on a three-component graph, all-zero and alternating zero/one weights, `1e30` and `f32::MAX`), `failed_resize_leaves_the_engine_intact`, and `graph_changes_discard_node_indexed_state`.
- CPU tests pass: three handler tests (`sssp_delta_validation_tests`), two migration tests, and the scanner fixture.
- On the pre-round code, the same-count rename and the shrink both kept degree weights and community labels.
- `cargo test --lib`: 1980 passed, 0 failed.

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`physics_config.rs` gains ADR-2192's `ontologyConstraintsEnabled` / `ontologyConstraintStrength` beside this record's `ssspEnabled` default, which is unchanged. **Decision unaffected.**

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths). **Decision item 9 lists the node-indexed state a graph change clears, and the list is now incomplete.** ADR-2204 S4a adds one graph-sized buffer, `repulsion_strength` (`buffers.rs:157`, declared once in the `graph_sized_buffers!` macro with fill `zero`), and `resize_buffers` / the topology-change path now also clears it and resets `repulsion_uploaded` (`buffers.rs:303`), so the kernel runs classic repulsion until `upload_repulsion` runs again. Read item 9 as "... degree weights, **the FA2 repulsion buffer**, the hold overlay's rest lengths ...". The rename `node_degrees` to `community_degrees` (community detection no longer shares the repulsion buffer, `8fe7f284c`) does not change the declared-once rule. The SSSP spring default (off) and the clear-on-change rule for SSSP, mask, community labels and `SemanticGpu` are unchanged. Not run: GPU tests.

> Note 2026-11-21: `src/handlers/settings_handler/types.rs` is removed from `verified_paths`: the whole `settings_handler` module was never mounted and has been deleted (`688775d17`, SETTINGS-HANDLER-DEAD). No decision in this record depended on it; the live settings path is `settings/api/settings_routes.rs` over `sqlite_settings_repository.rs`. Re-verified at `688775d17`.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff 688775d17..a33927b16 -- scripts/gpu-physics-gate.sh` (one commit, `fbb46da25`). The only change is the preflight file check at `scripts/gpu-physics-gate.sh:75-76`: it was `[[ -f agentbox/schema/federation-kinds.json ]]` (dying with "the agentbox submodule is not checked out") and is now `[[ -f src/uri/federation-kinds.json ]]` (dying with "the embedded federation contract is missing from src/uri"), following the ADR-2021 contract move. This record's claim about the gate is that it "runs all of the above plus the CI CPU crates, clippy, fmt and this index check"; that still reads true: `cargo fmt --all --check` `:90`, CPU crates build, clippy and test `:93-98`, the lib suite with the buffer-registry tests `:101`, the lifecycle and SSSP tests under `compute-sanitizer` memcheck `:108-111` (minimum `LIFECYCLE_MIN_TESTS=12`, `:44`), the force-kernel harness `:116-118`, the clippy ceiling `:123-129` and the ADR index check `:132-139`. Every other governed path (the unified GPU compute modules, `sssp.rs`, `physics_config.rs`, `sqlite_settings_repository.rs`, `pathfinding.rs`, the `.cu` source and the force-kernel harness) is unchanged in the range, so the decision (declared-once graph-sized buffers, SSSP results cleared on graph change, SSSP spring adjustment off by default) holds as written. Not run: no GPU test, no cargo command, no gate run. Note for the gate itself: its `KNOWN_STALE_ADRS` list (`:34`) still names only seven older records, so the ADR index step fails on any record in this re-verification round until it is re-stamped. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/unified_gpu_compute/buffers.rs` (`4c284ab5f`): test code only. The registry scan's comment stripper now blanks string literal contents, so the module's own fixture (a two-field `UnifiedGPUCompute` in a raw string) no longer replaces the real struct when `buffers.rs` is listed after `construction.rs`; `every_device_buffer_field_is_registered_fixed_extent_or_nested` now passes and checks the real fields.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/adapters/sqlite_settings_repository.rs` gains `remove_file_sha1s` (sync markers). The SSSP migration and its marker are untouched. **The decision holds.**

## Re-verification — 2026-12-22 (`e2d81189c`)

`sqlite_settings_repository.rs`: the owner key of a per-user settings row is lower-cased before use, so one user has one set of rows. No physics value, default or query changes. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `9f92ab6b5..fc5075037`:

- `src/adapters/sqlite_settings_repository.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/utils/unified_gpu_compute/buffers.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/adapters/sqlite_settings_repository.rs`: the table that keeps replaced rows is defined in one constant, which `fold-respelt-keys` uses too. The migrations do what they did.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Amendment — 2026-12-23: three more buffers in the table, and what a graph change now resets (re-verified at `79ce9dde5`)

- `buffers.rs`: `repulsion_out_x`, `_y` and `_z`, the output of the all-pairs repulsion kernel, are declared in `graph_sized_buffers!` with one element per node. `FIXED_EXTENT` still lists 15.
- A graph change also restarts the temperature decay, and an upload marks the spatial grid stale so that no later reader uses cells of the old layout.
- `community.rs`: levels are compared by modularity at the requested resolution. The label capacity checks are unchanged.
- `zero_buffer` is removed. The harness gained the all-pairs path and `g_force_extras`.

SSSP, its validation and its default are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`0f46c4fe4`, a loaded graph is grouped once)

`lifecycle_gpu_tests.rs` gains one test: community runs on graphs that grow and shrink, with a physics step after each. The buffer table and the SSSP rules are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). All 13 lifecycle tests passed under memcheck on an RTX A6000 with 0 errors.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

The buffer table keeps its rules. The gate script no longer copies PTX for deleted modules, and the engine has one constructor.

**Not checked clause by clause** (corrected 2026-12-26). The lifecycle tests passed under memcheck on an RTX A6000 with 0 errors, on the branch that stacks on this one.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

The follow share reads the existing `pinned_mask` buffer. No graph-sized buffer is added, and the SSSP paths are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff. On an RTX A6000 the 44 force-kernel tests and the hold and pin tests passed.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how. Grouping on load (`579dacf5e`) allocates its buffers through the existing declarations, and its test now uses the one engine constructor (`0f46c4fe4`).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (review of the initial layout)

`construction.rs` moves one field, the engine's CUDA context reference, to the end of `UnifiedGPUCompute` so that it is released after everything that lives in the context; `lifecycle_gpu_tests.rs` gains the test for that. No buffer is added, removed or resized, and SSSP is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The engine's context reference is released last, and the teardown test uses the one remaining constructor. No buffer is added, removed or resized.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`3c3bc5eb7`, CUDA start-up)

The engine's constructor now starts CUDA before it opens the device. No buffer is declared, sized or resized differently.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `visionclaw_unified.cu` lost a host template, an unused scan wrapper, three unread helpers and the second bounding-box kernel, and `compute_aabb_reduction_kernel` gained a nullable degree-weight filter; no force, integration, grid-build or constraint code changed; `execution.rs` passes a null filter to the bounding-box kernel and lost the uncalled `execute_physics_step` wrapper; `construction.rs` lost the unread metrics field and `memory.rs` two uncalled methods. The buffer table and SSSP handling are unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`84591dca9`, review fixes and the merge of main)

Since the last stamp, `execution.rs` changed in one test comment only. The buffer table and SSSP handling are unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`cd1759d41`, CUDA start-up, on main)

Main's GPU clean-up (#106) and saved layout (#104) are merged in. The constructor still only starts CUDA before it opens the device; no buffer is declared, sized or resized differently.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`ca540a85d`, linear Louvain pass)

Community detection reads each link once and is otherwise unchanged (ADR-2061, amendment of 2026-12-24). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cc342282a`, new link weights detect communities again)

The engine detects communities again when the links' weights change (ADR-2061), and the merge of a settings patch repairs stored detector settings in one function. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`35c228cfa`, community weights added up on the host)

The host adds up community weights between Louvain passes, in node order (ADR-2061). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a37812d82`, two more assertions in tests)

## Re-verified 2026-12-24 (`1aeb50316`, two more assertions in tests)

Only tests changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`489ad61d2`, a test allows for a better grouping)

Only a test changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`07e1482a1`, searches go on until nothing is gained)

Only when a community search ends has changed, as ADR-2061 says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`be4e7904d`, results judged after the run)

Point 16 names every route; the cited code holds.

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/adapters/sqlite_settings_repository.rs` gains a query for the sync records of one file name and a lock that lets one corpus sync run at a time. No settings row, default, bound or migration changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

Main and this branch are joined; `src/adapters/sqlite_settings_repository.rs` is as each side verified it above.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/adapters/sqlite_settings_repository.rs` has a new table for the names of unpublished pages (ADR-2040). The settings and their migrations are untouched. The same database now also says whether a sync has left that record open.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

## Re-verified 2026-12-24 (`c5e940961`, answers to a restricted caller)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37132a939`, answers to a restricted caller)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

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

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`29a4bf375`, Measure a step with and without the hierarchy levels)

At the live graph size, with levels as large as those of knowledge/ on made-up nodes, off and on in turn. It
fails if the force did not separate the levels, so that a force that did nothing cannot pass for a cheap one.
It ran on the HP's GPU 0 at `4f3d8d33f`: 6.45 and 6.50 ms a step without the levels, 7.12 and 7.18 ms with
them.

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

`execution.rs`: `clusterStrength` is used as stored, without a second clamp and without its own 0.0001 threshold; 0 is off. The settings repository serves a refused physics row as what acts. `physics_config.rs`: comments only. Buffers and the SSSP default are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `execution.rs`: one side applies the community pull as stored, so it also runs between 0 and 0.0001; the other only adds a measurement. `sqlite_settings_repository.rs`: the seed of the snapshot and the one-time switch-off of the levels meet; each is as it was on its side.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`a343fa5ea`, links on record)

The settings store has a table for these targets. No GPU buffer or default changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`4484092e0`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582

## Re-verified 2026-12-25 (`b9c407c9c`, Every SQLite store waits for who writes to its new file)

A file that is not in WAL mode yet, while another connection writes to it, refused the switch at once: SQLite
does not ask the busy handler there, whatever the timeout. Two parts that open a new store together could
meet that. All five stores now set the wait and try the switch again through one helper, for ten seconds at
most. The tests hold the lock from a second connection; without the cure both fail.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`65f22efc1`, Ninth bundle: reviewed parts together)

names c1857c582, headset-eight 5b63fba11, stores-wait-to-open 1daa805e0

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`462254797`, feat(gpu): a level alone decides the height of its nodes)

The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out
of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with
a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew
on the HP's RTX 6000 Ada.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`fa21579fe`, docs: small corrections from the review of the levels)

Where a pull of 1.0 cannot overshoot, which commit set which default, and a gate step that fails when its tests are gone.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 12 clauses hold, 3 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

52 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- About twenty GPU tests open the card themselves and so do not check that it is the right one. (VC-GPU-TEST-DEVICE)
- Two tests start a server without hiding the card. (VC-GPU-TEST-DEVICE)
- Loading an identical graph does discard shortest paths and the rest lengths of a hold (`memory.rs:256`, `:332`). (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. One table: every graph-sized device buffer is declared once with extent and fill; the same allocator serves new and resize; the full set is allocated before replacement; the rest is in … (`src/utils/unified_gpu_compute/buffers.rs:76-122`, `construction.rs:448`)
- 2. Bounds come from the registry; SSSP and label propagation check every buffer before launch; max_labels derives from label capacity (`buffers.rs:255-275`, `sssp.rs:9-16`)
- 3. Derived results die with their graph (any resize, shrink included, and every CSR upload); the force pass gets d_sssp only when current, available and long enough, else null; no fallback to the … (`memory.rs:256`, `buffers.rs:279-284`)
- 4. Delta-stepping is correct: record every improvement, queue only those inside the bucket, skip empty buckets, order work on the SSSP stream, error at the round cap and keep nothing (`crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:1051-1059`, `sssp.rs:171-218`)
- 5. relabel_communities_kernel never indexes with a label >= num_nodes; it becomes -1 (`visionclaw_unified.cu:1571-1576`)
- 6. SSSP spring adjustment is off by default, one definition read by the serde defaults and the /sssp/status fallback; no effect in LinLog mode (`crates/visionclaw-domain/src/types/physics_config.rs:108-112`, `src/handlers/api_handler/analytics/sssp_handlers.rs:172-179`)
- 7. delta is validated at HTTP and engine (finite, positive, at least 1/4096 of the largest weight; negative weights refused; refusals keep prior distances); at most 64 buckets, then plain relaxation; … (`src/handlers/api_handler/analytics/pathfinding.rs:33-34`, `sssp.rs:25`)
- 8. A failed growth leaves the engine intact: positions and velocities are carried into the fresh set before install (`memory.rs:569-624`, `lifecycle_gpu_tests.rs:807`)
- 10. Stored ssspEnabled: true is migrated once, transactionally, before any reader; the row is archived verbatim, only that key changes, the marker stops a repeat, profiles are untouched (`src/adapters/sqlite_settings_repository.rs:156`)
- 11. The registry test strips comments, splits at top-level commas, resolves aliases and requires nested holders to be listed in NESTED_DEVICE_STATE (`buffers.rs:320-325`)
- 12. The gate cannot pass without the GPU: it fails on SKIP, on fewer than 12 lifecycle or 40 harness tests, and on too few device lines on the expected bus (`scripts/gpu-physics-gate.sh:44-45`, `crates/visionclaw-gpu/src/test_device.rs`)
- 13 (part). A run that asks for the GPU has it or fails; any other run leaves the card alone; RUN_GPU_SMOKE is gone **But:** except the two tests named above. (`test_device.rs`, `crates/visionclaw-gpu/tests/gpu_stability.rs:18-21`)

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/handlers/api_handler/analytics/sssp_handlers.rs` lost `compute_sssp`, which ran on the CPU and touched no device buffer. The fallback of `/sssp/status` (decision 6) is unchanged. The clauses hold.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`class_charge` left the list of graph-sized buffers and `class_id` starts at -1 (never uploaded). The rest of the list and the resize are the same.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`class_charge` left the one table in `buffers.rs`, and `class_id` now starts at -1, which means that no domain was uploaded and no factor applies; `construction.rs` and `memory.rs` follow, also when a buffer is larger than the graph. Resizing, the bounds checks, the shortest-path code and its default did not change. The clauses hold; the points under **Differs** stand. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
