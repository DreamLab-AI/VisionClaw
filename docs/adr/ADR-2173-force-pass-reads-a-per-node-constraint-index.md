---
id: ADR-2173
title: The force pass reads a per-node constraint index, not every constraint
date: 2026-11-01
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d77d26b630e0cc6ebf998540bfe42b10d77c9a3b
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

## Amended by ADR-2192 (2026-11-10, `7a6adcc83`)

- **Part of the end state is done.** `ForceComputeActor` is now the one writer of the ontology set. It keeps two host sources, ontology and user (`UpdateConstraints`, `UploadConstraintsToGPU`), and uploads their union, so the stored ontology switch removes only the ontology set and an empty `UpdateConstraints` only the user set. `sync_constraints` clears the device only when a writer has emptied both sources and the engine still holds constraints (`constraint_sync_action`: empty, pending and resident > 0 gives `Clear`). An empty cache that is not pending never clears. `OntologyConstraintActor` hands its set to `ForceComputeActor` instead of writing the engine.
- **Still open.** `ConstraintActor` still writes the engine directly. When it does, `ForceComputeActor` re-uploads its union at the next step whose resident count differs.
- **Renamed.** `AdjustConstraintWeights` is replaced by `SetOntologyConstraintPolicy { enabled, strength }`, which rebuilds the set from its unscaled base and hands it to `ForceComputeActor`, which uploads it at its next step; a policy equal to the one already applied does nothing. What the Decision says `AdjustConstraintWeights` re-uploads is replaced by this.
- **Evidence.** `constraint_sync_action_tests` (CPU). A device test, `switching_the_ontology_source_off_and_on_leaves_the_user_set_on_the_device` in `constraint_schedule_tests`, is `#[ignore]` without a device. It passed on an RTX 6000 Ada (`CUDA_VISIBLE_DEVICES=2`, `CUDA_ARCH=89`), together with the module's three other device tests. `constraint_source_tests` covers the split on the CPU.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397 -- src/actors/gpu/force_compute_actor.rs src/utils/unified_gpu_compute/execution.rs src/utils/unified_gpu_compute/memory.rs`). The per-node constraint index, `g_constraint_index`, the kernel arities (30 and 29) and the change-only upload are untouched; the kernel launch only changes which buffer feeds the FA2 repulsion pointer (`repulsion_strength`, ADR-2204 S4a, no signature change). **The live-shape figures are out of date.** The "96,742 constraints" (20,000 of them sibling alignment, per the comment in `execution.rs`) and the 9.7 ms / 29 ms step times were measured before `06f78f2d4` (ADR-2204 D5) deleted sibling alignment and stopped the Whelk `subClassOf`/`partOf` closure reaching the constraint mapper, so the live constraint set is smaller and its per-node lists shorter than the synthetic set here; the bit-identical and speed-up results stand for a graph of that shape but are no longer the live shape. Constraints are also now addressed by compact node id (`5407bd48c`). The hub-knee figures are unaffected. Not run: GPU tests.

## Amendment — 2026-12-23: both kernels reach the index through one body, and some figures are of their date (re-verified at `79ce9dde5`)

- **Where the loop is.** `force_pass_kernel` and `force_pass_with_stability_kernel` are launchers around `write_node_force`, which walks the node's own constraint list. `g_constraint_index`, the arities (30 and 29) and the change-only upload are unchanged.
- **Nodes at rest.** The stability kernel no longer skips a node because its own velocity is small; the whole-graph skip stays. So a constraint on a still node acts on every step that runs. No step runs while `physics.enabled` is off, so "active on every step" means every step taken.
- **What is left of the step.** "The remaining 9.5 ms is repulsion and springs" was measured before the all-pairs repulsion path (`RepulsionPath::choose`), which replaces the grid walk when the grid has few cells or the graph is small. The live step has not been measured again here.
- **Lines.** The Decision's line numbers are those of `e2afd65d6`. In `force_compute_actor.rs` now: `replace_constraint_cache` `:1994`, `sync_constraints` `:2036` (called at `:2105`), and the two places a new engine marks the set pending, `:1066` and `:4142`.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 11 clauses hold, 2 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- When the constraint actor stops, it still clears the set on the card, the user's own constraints included. (VC-CONSTRAINT-SET-SIDE-WAYS) *(Settled at `1e686a662` in part, corrected at `977f325bd`; see "Read since".)*
- A change of policy uploads nothing itself; the compute actor does at its next step. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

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
- Still open: ConstraintActor writes the engine directly (`src/actors/gpu/constraint_actor.rs`) *(Settled at `d244bb982`; see "Read since".)*

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** The first point under **Differs** is settled: when the constraint actor stops, it hands over an empty set of its own, and the user's constraints stay on the card (VC-CONSTRAINT-SET-SIDE-WAYS). `UploadConstraintsToGPU` had no sender but an unused path of the orchestrator and is gone, so two messages put a set in the cache now: `UpdateConstraints` and `UpdateOntologyConstraintBuffer`. The clauses on uploading only on change and on clearing only when both sources are empty were read again; the exception named there no longer exists. They hold. Still open: `ConstraintActor` writes the engine directly for `UpdateConstraints` sent through the GPU manager.
- **`977f325bd`, one route for shortest paths.** A correction of the note above. That the user's constraints stay when the constraint actor stops is true of the actor's own message, but nothing stops that actor alone while the server runs: a failure makes the supervisor replace all three physics actors, and the new compute actor starts without the user's constraints. So a person sees no gain yet. Keeping them over such a restart is open (VC-CONSTRAINTS-OVER-RESTART).
- **`d244bb982`, one writer for the constraints on the card.** The point still open is settled: `ConstraintActor`, the last one beside `ForceComputeActor` that wrote constraints to the engine, is gone. In the server only `sync_constraints` does now, so the clause "not every writer goes through the actor" no longer holds. The rest of the decision is unchanged.
- **`d40acfde3`.** `visionclaw_unified.cu`, `execution.rs` and `memory.rs` gain the global `g_force_settings` and drop the unread charge buffer. The constraint index, its loop and its upload on change are the same. `force_pass_kernel` still takes 30 parameters and `force_pass_with_stability_kernel` 29, counted in the kernel source and in the server's launches. The clauses hold; the measured speed was not judged, and the wording point under **Differs** (a change of policy uploads at the next step) stands. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
- **`69b3c73b4`, GPU errors, contexts and reductions.** The greatest constraint force that the rest check sees is now taken over all blocks. The index, its loop, its upload on change and the parameters of both force kernels did not change; the read of the velocities in `memory.rs` makes the card's context current first. The clauses hold; the points under **Differs** and **Not shown** stand.
- **`7e3f4b48e`, unused code removed (2026-12-28).** `memory.rs` and `execution.rs` lose the compute mask, which nothing set, and `force_compute_actor.rs` loses a handler that only returned an error (`GetConstraints`). The constraint index, `visionclaw_unified.cu`, the upload on change and the one writer did not change; the force kernels keep their parameter counts, the mask now passed as null. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `force_compute_actor.rs`, `execution.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `force_compute_actor.rs`: each finished step also says whether anything is under way and how fast the fastest node gets away; a node let go is followed until it is home, and the layout does not rest before; changed community settings wake the layout. Forces, ranks, constraints, the saved layout and the frozen layout are untouched. **Also no step runs** while a settled layout rests; a changed constraint set wakes it, so it acts from the next step. The other clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-25, `18d6610f7`.** A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-25, `29a4bf375`.** At the live graph size, with levels as large as those of knowledge/ on made-up nodes, off and on in turn. It fails if the force did not separate the levels, so that a force that did nothing cannot pass for a cheap one. It ran on the HP's GPU 0 at `4f3d8d33f`: 6.45 and 6.50 ms a step without the levels, 7.12 and 7.18 ms with them.
- **2026-12-26, `462254797`.** The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew on the HP's RTX 6000 Ada.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 69 sections on 2026-12-26; 51 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2173-force-pass-reads-a-per-node-constraint-index.md`; a pointer elsewhere in this record to a re-verification means that text.
