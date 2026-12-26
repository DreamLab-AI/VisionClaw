---
id: ADR-2173
title: The force pass reads a per-node constraint index, not every constraint
date: 2026-11-01
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
relates: [ADR-2169]
verified_paths: [src/utils/unified_gpu_compute/constraint_index.rs, src/utils/unified_gpu_compute/memory.rs, crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu, src/utils/unified_gpu_compute/execution.rs, src/actors/gpu/force_compute_actor.rs]
owner: jjohare
review_trigger: the constraint count or node count grows 10x, or a kernel signature changes
repo: visionclaw
evidence_class: test
acceptance_boundary: Measured on a synthetic graph of the live shape on an RTX 6000 Ada (GPU 1); establishes bit-identical positions and a 3.0x faster step there. It does not establish the live RTX A6000 rate, which is measured only after redeploy, and the hub slope (flat to about 14k entries, then steeper) was measured on the Ada's 96 MB L2: the A6000 has 6 MB, so its knee is expected to be lower.
---

# ADR-2173 — The force pass reads a per-node constraint index, not every constraint

## Context
- The live dev backend stepped physics at 8 to 12 Hz. Its own step-timing log put 84 of 95 ms in `execute`; readback was 0.3 ms and the tick interval is 16 ms (0 while a node is held).
- `force_pass_kernel` and `force_pass_with_stability_kernel` found a node's constraints by having every thread scan all `num_constraints` and test membership: 9,688 nodes x 96,742 constraints, about 0.94 billion checks per tick.
- On a synthetic graph of the live shape (9,688 nodes, 147,048 edges, 96,742 constraints) that scan is 19 of 29 ms per step; without constraints the step is 10 ms.
- Codescape consumes this PTX and refuses it unless the kernel arities match (ADR-2143 I7: `force_pass_kernel` is 30).

## Decision
- **Constraints upload when the set changes, and only then (owner, 2026-11-01).** `ForceComputeActor::sync_constraints` (`force_compute_actor.rs`, called from `apply_ontology_forces` before every step) uploads the cached set only when the actor marks it pending or the engine's resident count differs from the cache; a step with an unchanged set does no clone, allocation, index build or synchronisation. There is no per-step re-upload from the actor. The set becomes pending at exactly these points: `replace_constraint_cache` (`force_compute_actor.rs:1657`), the single writer of the cache, called from the three handlers that receive a set (`UpdateConstraints` `:3391`, `UploadConstraintsToGPU` `:3408`, `UpdateOntologyConstraintBuffer` `:3532`), and a new GPU context (`:846` self-initialisation, `:3554` `SetSharedGPUContext`; a new engine holds nothing). What reaches those handlers: an ontology change (`ontology_constraint_actor.rs:277` sends the buffer), and a change to the orchestrator's ontology or user constraint groups (`physics_orchestrator_actor.rs:898`, `:1008` send `UploadConstraintsToGPU`); a settings change that alters constraint generation and a graph change reach the actor the same way, through those producers. `sync_constraints` is `:1675`, called from `apply_ontology_forces` (`:1700`, upload at `:1729`) before every step (`:1876`) and from the `UploadConstraintsToGPU` handler (`:3410`). The count compare catches an engine that lost its set (a failed rebuild after a node-capacity resize clears it) or had it replaced by another actor. A failed `try_lock` or `set_constraints` leaves the set pending. **What reaches the actor, traced:** `AdjustConstraintWeights` (the ontology-strength control, `api_handler/ontology_physics/mod.rs:364`) and domain-axiom ingestion both re-upload and then notify the actor (`ontology_constraint_actor.rs:670` then `:680`; `:238` then `:265`). A graph change is not traced to a re-send: the actor's graph upload does not send a set, so the resident set persists, a node-capacity resize rebuilds its index (`memory.rs` `resize_buffers`), and the count compare re-uploads if that rebuild failed and cleared it.
- **Open: not every writer goes through the actor, so this is not yet one upload path.** `OntologyConstraintActor` still writes the engine directly (`set_constraints` `:321`, `clear_constraints` `:315` and `:340`). Two of its handlers do so without notifying the actor, `ApplyOntologyConstraints` (`:429`) and `UpdateConstraints` (`:621`), and `ConstraintActor` writes the engine directly with no route to the actor (`constraint_actor.rs:76`, `:250`). Before this change the actor's cache overwrote whatever those wrote on the next step; now an engine set the cache does not hold stays until the cache changes or the resident count differs from it (a same-length set stays). The paired paths upload twice per change (once direct, once from the actor), not per step. Removing the direct writes, with `sync_constraints` clearing the device set when the cache is emptied, is the owner's end state and is not done here. Every real change restamps `activation_frame` on the whole set, so a changed set ramps in again over `constraint_ramp_frames`.
- **Constraints are active on every step.** They act at their stored strength during a hold, the 2 s settle window and warm-up as well as at idle. The cause of the old behaviour was the per-step upload: `set_constraints` stamps `activation_frame` with the current iteration, so every step the plain kernel (the one bypass steps run) computed `frames_since_activation / constraint_ramp_frames = 0` and zeroed the force, while the stability kernel had no ramp at all. Both kernels now use one `constraint_ramp_multiplier`, which is the ramp the plain kernel already had; no new ramp was added. The stability kernel also had no POSITION branch, so a POSITION constraint never acted on an idle step; it now has the plain kernel's.
- The host builds a CSR from node to constraint ids (`constraint_index.rs`) on every `set_constraints`, `clear_constraints` and node-capacity `resize_buffers`. A node lists a constraint exactly when the old test matched (`node_idx[k] == n`, `k < min(count, 4)`), once per constraint, ascending, which is the old accumulation order.
- Both force kernels loop over the node's own list. The loop body is untouched.
- The index reaches the kernels as one `__device__` global, `g_constraint_index`, a `{offsets, ids}` pair written with `get_global` in a single 16-byte copy, as `c_params` is. The two pointers are bound together or not at all. No kernel signature and no `c_params` field changes, so the I7 arity guard still holds.
- A null `offsets` means no constraints: the loop runs zero times. The kernels contain no unindexed walk, and the unlaunched `blend_semantic_physics_forces` kernel, a second flat walk, is deleted. A failed index upload, or a PTX without the symbol, is an error returned to the caller (fail loud), and `set_constraints` stages the new constraint buffer and index, writes the global, and only then swaps them in, so a failure leaves the previous constraints, index and binding consistent. A failed rebuild after a node-capacity resize drops the constraints (none counted, index unbound) and returns the error.

## Consequences
- Output is bit-identical: positions after 60 steps match the pre-change run in 29,064 of 29,064 floats, and a GPU test compares the production index against an all-constraints index (every node lists every constraint, which reproduces the old flat scan exactly and exists only in the test) under both kernels, with every node in motion and annealing jitter on so the stability kernel reaches its constraint loop, and reads the per-node constraint force back to prove it did. A second test shows an unbound index with constraints resident acts as no constraints.
- Held step 29.0 to 9.77 ms and idle 27.9 to 9.16 ms on the synthetic live shape (about 3.0x; repeats within 1%).
- **The hub knee is an upper bound for the live card.** The ~14k flat-to-knee figure and the slope table below were measured on an RTX 6000 Ada with a 96 MB L2. The live RTX A6000 has a 6 MB L2, so each list entry costs more there and its knee is expected to be lower.
- A host copy of the constraints (6 MB at 96,742) is kept to rebuild the index on a node-capacity change, and the index is rebuilt on every constraint upload, which is on change only (host cost only).
- **Cost now follows the longest per-node list.** A node's thread walks its own list serially and the step ends when the slowest warp does. On the synthetic set (longest list 3,539, p99 327) the step is flat at about 9.8 ms up to a longest list of about 14k; then 12.1 ms at 18.5k, 15.4 ms at 23.5k, 40.3 ms at 33.5k and 66.9 ms at 63.5k (GPU 1, `TICK_HUB`). The live maximum is not known; every upload logs `constraint index: ... longest node list N (p99 M)`. A top-level class with tens of thousands of children would need a hub-splitting follow-up.
- The remaining 9.5 ms is repulsion (7 to 9 ms) and springs (about 2.4 ms). Reducing it bit-exactly means a cell-ordered position gather in `force_pass_kernel`; that is a separate decision.

## Verification
- Built `visionclaw_unified.ptx`: `force_pass_kernel` has 30 `.param` entries (the I7 arity), `force_pass_with_stability_kernel` 29, `c_params[212]`, and `g_constraint_index` is present (`codescape_abi_tests`, which reads the PTX).
- `cargo test --lib` at the stamped commit: 1791 passed, 0 failed, 11 ignored, exit 0.
- `cargo test --lib constraint_index` (host equivalence to the old scan) and `adr_2029_constraint_gpu_tests::the_constraint_index_changes_no_bit_of_the_result`, `an_unbound_index_means_no_constraints` and `the_index_view_is_bound_whole_and_follows_the_buffers`.
- `execution.rs` `step_stage_timings_at_the_live_graph_size` (`--ignored --nocapture`, spare GPU): the live-shape graph (9,688 nodes, 147,048 edges, 96,742 constraints), held and idle ms per step, readback, and the per-stage breakdown. `TICK_HUB=n` adds n constraints on node 0, `TICK_CONSTRAINTS=0` removes them, `TICK_MIN_HZ` asserts a floor. The stage breakdown is `StepTiming`'s kernel sub-phases (`VISIONCLAW_STEP_STAGES=1` adds it to the live "step timing" log line); there is no second profiler.
- Constraint scheduling (`constraint_schedule_tests`, `force_compute_actor.rs`): 50 steps of an unchanged set upload once and one change uploads once more (`constraint_uploads`); the per-node constraint force read back is non-zero after the ramp on bypass steps run for a hold, the settle window and warm-up, and zero on every unconstrained node; a POSITION constraint moves its node toward the target under both kernels, against an unconstrained control. Each failed first against the per-step re-upload and, for the stability half of POSITION, against the kernel without the branch. The live-shape timing test now steps through `sync_constraints` and fails if the steady state uploads.
- Held step with the live per-step path (the actor's upload decision before each step), GPU 1, 96,742 constraints: **9.74 ms with change-only upload against 16.96 ms with a re-upload on every step** (idle 9.10 against 15.46); steady-state uploads 0 against 900. R21's arithmetic estimate for the re-upload was about 15 ms.
- Re-run after folding the profiler into `StepTiming`: held 9.76 ms, idle 9.18 to 9.35 ms with constraints, identical to the standalone bench it replaced (9.20 idle) on the same GPU.

## Relation to ADR-2169
ADR-2169 recorded the live step at 9 to 10 Hz with 84 to 94 ms in the force kernel and left the cause "not investigated further". This record is that investigation: the cost was every thread scanning every ontology constraint (about 0.94 billion involvement checks per step), not the node count or the card sharing. ADR-2169's step-rate question is answered by this record; the per-client stream rate stays ack-paced (ADR-2141) and is not changed here.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

Re-verified after the integration with `phys/hold-springs` and the removal of the unindexed walk: the PTX has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` at 29, `c_params[212]`, `g_constraint_index`, and no `blend_semantic_physics_forces`. `cargo test --lib`: 1791 passed, 0 failed, 11 ignored (exit 0). The live-shape timing test (GPU 1): held 9.80 ms, idle 9.18 ms (a second run: idle 9.20 ms), longest list 3,539, p99 327, unchanged from the stamped numbers. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/utils/unified_gpu_compute/constraint_index.rs src/utils/unified_gpu_compute/memory.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs src/actors/gpu/force_compute_actor.rs` → `5 files changed, 2071 insertions(+), 187 deletions(-)`.

## Re-stamp — 2026-11-01 (comment-only follow-up, `1ec762f39`)

Comment-only change since `8f796ad86` (the commit the tests and measurements in the previous stamp ran at): `git diff 8f796ad86 1ec762f39 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs` is 3 comment lines in the `.cu` file and 1 doc-comment line in `execution.rs`, no code token. The `.cu` still compiles with `nvcc -ptx`, and its PTX still has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` at 29, `c_params[212]` and no `blend_semantic_physics_forces`. Re-run: `git diff --stat 531df5ef7 1ec762f39 -- src/utils/unified_gpu_compute/constraint_index.rs src/utils/unified_gpu_compute/memory.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs src/actors/gpu/force_compute_actor.rs` → `5 files changed, 2073 insertions(+), 188 deletions(-)`.

## Re-stamp — 2026-11-01 (change-only upload and always-active constraints, `e2afd65d6`)

New decision in this stamp: the owner's change-only upload and the always-active constraints above, with the ramp unification and the stability kernel's POSITION branch. `cargo test --lib`: 1794 passed, 0 failed, 11 ignored. The PTX has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` 29, `integrate_pass_kernel` 24, `cluster_cohesion_kernel` 13, `c_params[212]`, `g_constraint_index`, no `blend_semantic_physics_forces`; `codescape_abi_tests`: 2 passed. With `constraint_ramp_frames` 0 the multiplier is exactly 1.0, and `the_constraint_index_changes_no_bit_of_the_result` (ramp 0) still passes, so the index equality claim stands. Behaviour that differs from before and is intended: with a ramp above 0 the stability kernel now ramps a freshly uploaded set in, where it applied it at full weight at once. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- src/actors/gpu/force_compute_actor.rs src/utils/unified_gpu_compute/memory.rs src/utils/unified_gpu_compute/execution.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `e2afd65d6`: `src/actors/gpu/force_compute_actor.rs` (`7c58d3e6e`, `ab05ee9d6`, `405edcfe1`): `GetCurrentPositions` (`:3246`) skips a GPU slot with no node id (`slot_node_id`, `:3226`) instead of labelling it with its own index, and averages KE over mapped slots only (review L2); the refusing `Handler<RunCommunityDetection>` stub is deleted (community detection is `ClusteringActor`'s). No force, kernel parameter, rank or constraint code moved. `sync_constraints` is `force_compute_actor.rs:1675`, unchanged. **Decision unaffected.** Re-run: `git diff e2afd65d6..7bd25427e -- src/actors/gpu/force_compute_actor.rs`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (ADR-2191, `212465a0d`)

**Decision unaffected.** `resize_buffers` was rewritten around one registered buffer table (ADR-2191); the constraint index is listed there as fixed-extent and is still rebuilt from the host copy after every node-capacity growth, with the same unbind-on-failure path. The `.cu` change is confined to `relaxation_step_kernel` and `relabel_communities_kernel`; the constraint loop and `g_constraint_index` are untouched. Re-run on the RTX 6000 Ada (bus 0xAF) at `3f6c5faeb`, whose governed files are identical to `212465a0d`: `scripts/gpu-physics-gate.sh` (lib suite 1974 passed, harness 40 of 40), then the lib test binary that run built, filtered by name (`visionclaw_server-<hash> <filter> --test-threads=4`): `cargo test --lib constraint_index` (6) passes, the `constraints` golden passes in the harness, and `codescape_abi` still finds `force_pass_kernel` at 30 parameters.

## Re-verification — 2026-11-10 (ADR-2191 review round 1)

**Decision unaffected.** `resize_buffers` now carries positions into the fresh buffer set before installing it, and clears node-indexed host state on every call. The constraint-index rebuild after a node-capacity growth, and its unbind-and-drop path on failure, are unchanged and still run after the counts are updated. `initialize_graph` does not touch the constraint index. Re-run on the RTX 6000 Ada (bus 0xAF): `cargo test --lib constraint_index` (6) passes, and the `constraints` golden passes in the gate's harness step.

## Amended by ADR-2192 (2026-11-10, `7a6adcc83`)

- **Part of the end state is done.** `ForceComputeActor` is now the one writer of the ontology set. It keeps two host sources, ontology and user (`UpdateConstraints`, `UploadConstraintsToGPU`), and uploads their union, so the stored ontology switch removes only the ontology set and an empty `UpdateConstraints` only the user set. `sync_constraints` clears the device only when a writer has emptied both sources and the engine still holds constraints (`constraint_sync_action`: empty, pending and resident > 0 gives `Clear`). An empty cache that is not pending never clears. `OntologyConstraintActor` hands its set to `ForceComputeActor` instead of writing the engine.
- **Still open.** `ConstraintActor` still writes the engine directly. When it does, `ForceComputeActor` re-uploads its union at the next step whose resident count differs.
- **Renamed.** `AdjustConstraintWeights` is replaced by `SetOntologyConstraintPolicy { enabled, strength }`, which still re-uploads, then notifies the actor.
- **Evidence.** `constraint_sync_action_tests` (CPU). A device test, `switching_the_ontology_source_off_and_on_leaves_the_user_set_on_the_device` in `constraint_schedule_tests`, is `#[ignore]` without a device. It passed on an RTX 6000 Ada (`CUDA_VISIBLE_DEVICES=2`, `CUDA_ARCH=89`), together with the module's three other device tests. `constraint_source_tests` covers the split on the CPU.

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

This stamp covers the ADR-2192 amendment above at the merge with main. `constraint_schedule_tests` (4) pass on an RTX 6000 Ada (`CUDA_VISIBLE_DEVICES=2`, `CUDA_ARCH=89`). **Decision unaffected.**

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397 -- src/actors/gpu/force_compute_actor.rs src/utils/unified_gpu_compute/execution.rs src/utils/unified_gpu_compute/memory.rs`). The per-node constraint index, `g_constraint_index`, the kernel arities (30 and 29) and the change-only upload are untouched; the kernel launch only changes which buffer feeds the FA2 repulsion pointer (`repulsion_strength`, ADR-2204 S4a, no signature change). **The live-shape figures are out of date.** The "96,742 constraints" (20,000 of them sibling alignment, per the comment in `execution.rs`) and the 9.7 ms / 29 ms step times were measured before `06f78f2d4` (ADR-2204 D5) deleted sibling alignment and stopped the Whelk `subClassOf`/`partOf` closure reaching the constraint mapper, so the live constraint set is smaller and its per-node lists shorter than the synthetic set here; the bit-identical and speed-up results stand for a graph of that shape but are no longer the live shape. Constraints are also now addressed by compact node id (`5407bd48c`). The hub-knee figures are unaffected. Not run: GPU tests.

## Amendment — 2026-12-23: both kernels reach the index through one body, and some figures are of their date (re-verified at `79ce9dde5`)

- **Where the loop is.** `force_pass_kernel` and `force_pass_with_stability_kernel` are launchers around `write_node_force`, which walks the node's own constraint list. `g_constraint_index`, the arities (30 and 29) and the change-only upload are unchanged.
- **Nodes at rest.** The stability kernel no longer skips a node because its own velocity is small; the whole-graph skip stays. So a constraint on a still node acts on every step that runs. No step runs while `physics.enabled` is off, so "active on every step" means every step taken.
- **What is left of the step.** "The remaining 9.5 ms is repulsion and springs" was measured before the all-pairs repulsion path (`RepulsionPath::choose`), which replaces the grid walk when the grid has few cells or the graph is small. The live step has not been measured again here.
- **Lines.** The Decision's line numbers are those of `e2afd65d6`. In `force_compute_actor.rs` now: `replace_constraint_cache` `:1994`, `sync_constraints` `:2036` (called at `:2105`), and the two places a new engine marks the set pending, `:1066` and `:4142`.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (node holds while physics is off)

`force_compute_actor.rs` changes in one comment only. The constraint path is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

The constraint index, its upload and the constraint loop are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

The kernel's edge loop changes while a node is held. The constraint index, its upload and the constraint loop are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff. On an RTX A6000 the 44 force-kernel tests and the hold and pin tests passed.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

`force_compute_actor.rs`: an initial layout when physics is stored off (ADR-2241). The constraint path is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (review of the initial layout)

`force_compute_actor.rs` changes in tests only since `ba2996527`. The constraint index and the force pass are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. The constraint index and its loop are untouched by all three.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Node positions are saved and restored by page identity (ADR-2252). The per-node constraint index and the force pass are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). The per-node constraint index and the force pass are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `visionclaw_unified.cu` lost a host template, an unused scan wrapper, three unread helpers and the second bounding-box kernel, and `compute_aabb_reduction_kernel` gained a nullable degree-weight filter; no force, integration, grid-build or constraint code changed; `execution.rs` passes a null filter to the bounding-box kernel and lost the uncalled `execute_physics_step` wrapper; `memory.rs` lost `download_csr` and `set_mode`. The constraint index is unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`84591dca9`, review fixes and the merge of main)

Since the last stamp, `execution.rs` changed in one test comment only. The constraint index is unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). The per-node constraint index and the force pass are unchanged here.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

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

## Re-verified 2026-12-24 (`81bb5b6fa`, main with room sign-in and single detection)

Main brought room sign-in (ADR-2264) and one community detection per graph (ADR-2061). Pins and holds follow their page as before. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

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

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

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

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.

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

`execution.rs`: `clusterStrength` is used as stored, without a second clamp and without its own 0.0001 threshold; 0 is off. The constraint index is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `execution.rs`: one side applies the community pull as stored, so it also runs between 0 and 0.0001; the other only adds a measurement.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-26 (`462254797`, feat(gpu): a level alone decides the height of its nodes)

The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out
of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with
a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew
on the HP's RTX 6000 Ada.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 11 clauses hold, 2 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

50 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- When the constraint actor stops, it still clears the set on the card, the user's own constraints included. (VC-CONSTRAINT-SET-SIDE-WAYS)
- A change of policy uploads nothing itself; the compute actor does at its next step. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Result is bit-identical to the old scan, 3.0x faster, hub knee near 14k entries

**Holds**

- The force pass reads each node's own constraint list from a host-built CSR index, in place of scanning every constraint (`src/utils/unified_gpu_compute/constraint_index.rs:87`, `crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:597`)
- Each constraint is listed once per involved node, first min(count,4) slots, ascending order (`constraint_index.rs:87`)
- Both kernels share one body, so the ramp and the POSITION branch are the same in each (`visionclaw_unified.cu`)
- The index reaches the kernels through one device global, g_constraint_index; kernel parameter counts are unchanged (`visionclaw_unified.cu:157`, `src/utils/unified_gpu_compute/memory.rs:738-762`)
- An unbound index means no constraints (`memory.rs:826`)
- The index is rebuilt after a node-capacity change; on failure it is unbound and constraints dropped (`memory.rs`)
- blend_semantic_physics_forces is removed (`visionclaw_unified.cu`)
- Upload only on change: a set is uploaded when a writer replaces it or a new engine arrives, never per step (`src/actors/gpu/force_compute_actor.rs`)
- Constraints act on every step taken, bypass and stability alike (`semantic_forces.cu:723-739`)
- ADR-2192 amendment: the device is cleared only when a writer emptied both sources; an empty cache that is not pending never clears **But:** the compute actor's own rule; the constraint actor's stop is the exception above. (`force_compute_actor.rs`)
- Still open: ConstraintActor writes the engine directly (`src/actors/gpu/constraint_actor.rs`)

## What the engine keeps, 2026-12-26 at `1e686a662`

The first point under **Differs** is settled: when the constraint actor stops, it hands over an empty set of its own, and the user's constraints stay on the card (VC-CONSTRAINT-SET-SIDE-WAYS). `UploadConstraintsToGPU` had no sender but an unused path of the orchestrator and is gone, so two messages put a set in the cache now: `UpdateConstraints` and `UpdateOntologyConstraintBuffer`. The clauses on uploading only on change and on clearing only when both sources are empty were read again; the exception named there no longer exists. They hold. Still open: `ConstraintActor` writes the engine directly for `UpdateConstraints` sent through the GPU manager.

## One route for shortest paths, 2026-12-26 at `977f325bd`

A correction of the note above. That the user's constraints stay when the constraint actor stops is true of the actor's own message, but nothing stops that actor alone while the server runs: a failure makes the supervisor replace all three physics actors, and the new compute actor starts without the user's constraints. So a person sees no gain yet. Keeping them over such a restart is open (VC-CONSTRAINTS-OVER-RESTART).

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

The point still open is settled: `ConstraintActor`, the last one beside `ForceComputeActor` that wrote constraints to the engine, is gone. In the server only `sync_constraints` does now, so the clause "not every writer goes through the actor" no longer holds. The rest of the decision is unchanged.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The pair repulsion takes its factors from the new global; the constraint index and its loop are untouched, and the arities are the same.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`visionclaw_unified.cu`, `execution.rs` and `memory.rs` gain the global `g_force_settings` and drop the unread charge buffer. The constraint index, its loop and its upload on change are the same. `force_pass_kernel` still takes 30 parameters and `force_pass_with_stability_kernel` 29, counted in the kernel source and in the server's launches. The clauses hold; the measured speed was not judged, and the wording point under **Differs** (a change of policy uploads at the next step) stands. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
