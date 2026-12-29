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
verified_commit: 030697516fd8946b91d67e788f5d9d7ba3d6a8b7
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
9. **Graph change clears all node-indexed state, not only SSSP.** Every `resize_buffers` call, and every `initialize_graph` whose counts or CSR topology fingerprint changed, clears the compute mask, community labels and count, degree weights, the hold overlay's rest lengths, SSSP results and `SemanticGpu`. The actor re-uploads each of these after `initialize_graph`. An identical re-upload keeps the mask, the community labels, the degree weights and `SemanticGpu`, because GraphResourceActor and ForceComputeActor share the engine and both upload each graph. It still discards the SSSP results (decision 3) and the hold overlay's rest lengths, as every CSR upload does.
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

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths). **Decision item 9 lists the node-indexed state a graph change clears, and the list is now incomplete.** ADR-2204 S4a adds one graph-sized buffer, `repulsion_strength` (`buffers.rs:157`, declared once in the `graph_sized_buffers!` macro with fill `zero`), and `resize_buffers` / the topology-change path now also clears it and resets `repulsion_uploaded` (`buffers.rs:303`), so the kernel runs classic repulsion until `upload_repulsion` runs again. Read item 9 as "... degree weights, **the FA2 repulsion buffer**, the hold overlay's rest lengths ...". The rename `node_degrees` to `community_degrees` (community detection no longer shares the repulsion buffer, `8fe7f284c`) does not change the declared-once rule. The SSSP spring default (off) and the clear-on-change rule for SSSP, mask, community labels and `SemanticGpu` are unchanged. Not run: GPU tests.

> Note 2026-11-21: `src/handlers/settings_handler/types.rs` is removed from `verified_paths`: the whole `settings_handler` module was never mounted and has been deleted (`688775d17`, SETTINGS-HANDLER-DEAD). No decision in this record depended on it; the live settings path is `settings/api/settings_routes.rs` over `sqlite_settings_repository.rs`. Re-verified at `688775d17`.

## Amendment — 2026-12-23: three more buffers in the table, and what a graph change now resets (re-verified at `79ce9dde5`)

- `buffers.rs`: `repulsion_out_x`, `_y` and `_z`, the output of the all-pairs repulsion kernel, are declared in `graph_sized_buffers!` with one element per node. `FIXED_EXTENT` still lists 15.
- A graph change also restarts the temperature decay, and an upload marks the spatial grid stale so that no later reader uses cells of the old layout.
- `community.rs`: levels are compared by modularity at the requested resolution. The label capacity checks are unchanged.
- `zero_buffer` is removed. The harness gained the all-pairs path and `g_force_extras`.

SSSP, its validation and its default are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Amendment — 2026-12-28 (DBSCAN's neighbour list is bounded by the card)

The neighbour list is not sized by the graph: it holds every pair of points within `eps`, up to n(n-1) entries. It
is allocated on the card for one run, after a pass that counts the pairs, with no copy of it on the host. A list
that would take more than half of the card memory free at that moment (`NEIGHBOR_LIST_SHARE`) is refused before it
is allocated, with an error that says to use a smaller `eps`. Counting again in the second pass instead of storing
the pairs would need new kernel parameters and was not done.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 12 clauses hold, 3 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- About twenty GPU tests open the card themselves and so do not check that it is the right one. (VC-GPU-TEST-DEVICE) **Settled at `7f4c6155f`.**
- Two tests start a server without hiding the card. (VC-GPU-TEST-DEVICE) **Settled at `7f4c6155f`.**
- Loading an identical graph does discard shortest paths and the rest lengths of a hold (`memory.rs:256`, `:332`). (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`977f325bd`, one route for shortest paths.** `src/handlers/api_handler/analytics/sssp_handlers.rs` lost `compute_sssp`, which ran on the CPU and touched no device buffer. The fallback of `/sssp/status` (decision 6) is unchanged. The clauses hold.
- **`d40acfde3`.** `class_charge` left the one table in `buffers.rs`, and `class_id` now starts at -1, which means that no domain was uploaded and no factor applies; `construction.rs` and `memory.rs` follow, also when a buffer is larger than the graph. Resizing, the bounds checks, the shortest-path code and its default did not change. The clauses hold; the points under **Differs** stand. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
- **`69b3c73b4`, GPU errors, contexts and reductions.** Two of the open points above are settled. `run_sssp` makes the card's context current, so it runs on a fresh thread (L16); so do PageRank, connected components and the reads of positions and velocities. The kinetic energy kernel and the community centres always use blocks of 256, so a lower `VISIONCLAW_BLOCK_SIZE` no longer writes past the end of the block sums. L13 stands. No buffer is added or resized, and the distances and the default of the spring adjustment did not change. The clauses hold; the points under **Differs** stand.
- **`7e3f4b48e`, the compute mask deleted, one place for the test card, DBSCAN's list (2026-12-28).** `compute_mask` left the one table in `buffers.rs` with its setters (ADR-2238), so where decision 9 and the review round name the mask there is nothing to clear, and the `set_compute_mask` point under "Still open" is gone with it. Both engine streams are now made as blocking ones, which is what `cust` 0.3 made them already, by the note in `construction.rs`. `community.rs` sizes DBSCAN's list as the amendment of 2026-12-28 says. `scripts/gpu-physics-gate.sh` gains the oracle and release start-up steps and keeps its refusal of a skip. Tests take the card from `test_device`, and the two that started a server hide it: the first two points under **Differs** are settled. The clauses hold; no card test was run for this reading.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `execution.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `physics_config.rs`: "Rest when settled" is on by default, and a stored document without `autoPause` gets the shipped settings; the limit on how fast a node may still get away is 1.0; no force changed; `sqlite_settings_repository.rs`: the one-time change of a stored switch now also changes a stored rest limit (`0005_rest_limit`); the earlier two run as they did. Its own migration keeps its marker, its rows and its archive; the function is called `change_once` now. The other clauses hold as before.
- **`22ba0b208`, the gate runs more tests (read on 2026-12-29).** `scripts/gpu-physics-gate.sh` also tests the candidate crate and four server test files on erasure and co-analysis; the steps on the card, their minimum counts and the refusal of a skip are the same. `sqlite_settings_repository.rs` makes the lock of a corpus sync public; the migration of `ssspEnabled` did not change. The clauses hold. The gate was not run for this reading.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. Both changed `sqlite_settings_repository.rs`, in different places: main the one-time changes at opening, ours only who may take `sync_turn`. `0003_sssp_spring_adjust_off` runs first, as before. Nothing new for the clauses. The gate was not run.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `scripts/gpu-physics-gate.sh` gains one step, the tests of the type generator, which need no card; the other steps, their minimum counts and the refusal of a skip are the same. The clauses hold. The gate was not run for this reading.
- **`030697516`, the request-log test joins the gate (read on 2026-12-29).** `scripts/gpu-physics-gate.sh` runs one more test file, `candidate_request_log`, in the co-analysis step, which needs no card; the other steps, their minimum counts and the refusal of a skip are the same.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23.** `construction.rs` moves one field, the engine's CUDA context reference, to the end of `UnifiedGPUCompute` so that it is released after everything that lives in the context; `lifecycle_gpu_tests.rs` gains the test for that. No buffer is added, removed or resized, and SSSP is unchanged.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-25, `29a4bf375`.** At the live graph size, with levels as large as those of knowledge/ on made-up nodes, off and on in turn. It fails if the force did not separate the levels, so that a force that did nothing cannot pass for a cheap one. It ran on the HP's GPU 0 at `4f3d8d33f`: 6.45 and 6.50 ms a step without the levels, 7.12 and 7.18 ms with them.
- **2026-12-26, `462254797`.** The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew on the HP's RTX 6000 Ada.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 68 sections on 2026-12-26; 53 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md`; a pointer elsewhere in this record to a re-verification means that text.
