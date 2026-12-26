---
id: ADR-2029
title: Force channels map over the flat struct; execution.rs is the flag authority and ENABLE_CONSTRAINTS is residency-owned
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/models/force_channels.rs, src/utils/unified_gpu_compute/execution.rs, src/models/simulation_params.rs]
owner: jjohare
review_trigger: array-backed force-term refactor (deferred step 2), or any new host→GPU conversion path
repo: visionclaw
domain: GPU-wire-abi
lineage: legacy ADR-098 (keystone residency wire — flip the already-allocated bit from residency; 18,933 constraints live), ADR-138 (mapping-layer-now / array-backed-later + guarded Constraints round-trip), ADR-141 (phased programme consuming the seam).
---

# ADR-2029 — Force channels map over the flat struct; execution.rs is the flag authority and ENABLE_CONSTRAINTS is residency-owned

## Context
The ten force terms are scattered scalars plus feature-flag bits inside the flat
SimParams (ADR-2028). A future refactor wants them array-backed, but shipping that
now would churn the ABI. Three separate host→GPU conversion paths derive the same
`repulsion/spring/centering` enable bits from the `scalar > 0` rule, risking drift.
Constraints are residency-owned: the bit means "constraints are resident", set from
`num_constraints > 0` (18,933 live per ADR-098), not a user preference. A naive UI
toggle on it would fight the residency system every tick.

## Decision
Force terms are exposed through a bounded `ForceChannel` enum that maps each channel
to its existing scalar + flag — a view/mutator seam, not an array rewrite (the
array-backed step 2 is deliberately not built). `execute_physics_step` is the single
flag authority: it rebuilds `feature_flags` from scratch, calls `to_sim_params()`, then
overwrites the flag word — setting `ENABLE_CONSTRAINTS` iff `num_constraints > 0` and
the runtime SSSP bit. Consequently `Constraints` is a read-only channel: its `apply()`
is a no-op, so any UI constraints toggle is inert by design. This forecloses letting
the registry own constraint enablement and forecloses a second flag-deriving authority.

## Consequences
Flag derivation has one owner, so paths cannot disagree on the constraint or SSSP bit,
and the seam lets the array-backed refactor land later touching only channel bodies.
The costs: `Constraints.apply()` silently doing nothing surprises anyone expecting the
registry to gate it; the three conversion paths still each derive the simple enable bits
(only the authoritative path adds the residency/runtime bits); and the deferred step 2
means the "array-backed" promise is documented but unshipped. A UI author must know the
constraints channel is diagnostic-read-only.

## Verification
Re-checked at e0f8cd896: `src/models/force_channels.rs` — `apply()` returns early when
`is_read_only()` (lines 191–203), `is_read_only` matches only `Constraints` (lines 210–212),
and tests `only_constraints_is_read_only` / `constraints_apply_is_a_noop` (from line ~372).
`src/utils/unified_gpu_compute/execution.rs` — `execute_physics_step` rebuilds
`feature_flags` from 0 (line 884), sets `ENABLE_CONSTRAINTS` when `num_constraints > 0`
(lines 903–904), calls `to_sim_params()` then overwrites the word (lines 912–913).
`From`/`to_sim_params` impls at `simulation_params.rs:222,236,319`. Mapping layer present;
array-backed refactor absent — implementation is partial as recorded.
Re-verified at `542d63d1d` after the ADR-141 formatting sweep (test-only line
wrapping of a `constraint_max_force_per_node` assertion in `force_channels.rs`) —
the flag-derivation semantics are unchanged.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with simulation/GPU maintainers. Partial/live is retained: the scalar mapping exists and the array-backed step remains deferred. Current source confirms the final physics-step wrapper derives residency/runtime flags and overwrites converter flags before execute; Constraints.apply is a no-op. An actor parameter mirror also derives flags, so the authority claim is scoped to final dispatch rather than every in-memory flag assignment.

**Acceptance condition:** Inventory conversion/update/direct-execute callers. Observe the final device word and force output through zero/nonzero/removed constraint residency, runtime SSSP changes, scalar boundaries and settings updates. Keep constraints read-only in product controls or explicitly revise the ownership decision. Reopen on new conversion/dispatch paths, residency semantics or the deferred array refactor. See [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#simulation-layout-and-force-authority) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/wire-force-boundaries.json). No constraint upload or GPU tick ran; the historical resident count is not current acceptance evidence.

## Acceptance progress — 2026-09-05

**Caller inventory.** Three paths reach the feature word; only one is
authoritative.

| Path | Role | Authority |
|---|---|---|
| `SimulationParams::to_sim_params()` (converter) | maps settings → `SimParams`, including a feature word | **not** authoritative — its word is overwritten |
| actor parameter mirror | holds a converter-derived word for inspection | informational only |
| `execute_physics_step_with_bypass` → `execute` | builds the final word immediately before dispatch | **authoritative** |

`execute_physics_step` delegates to `execute_physics_step_with_bypass`, so both
direct-execute entry points share one derivation. Two of the derivation's inputs —
constraint residency and the runtime SSSP toggle — are live device state the
converter cannot see, which is *why* the converter's word cannot be trusted and is
assigned over.

**Implemented — the derivation is now a pure, observable function.** The logic was
inline in the physics-step wrapper on `UnifiedGPUCompute`, so the final device word
could not be observed without a GPU. It is extracted to
`models::force_channels::derive_dispatch_feature_flags(ForceDispatchInputs)`, and
the wrapper now calls it. Behaviour is unchanged; what changed is that the exact
word uploaded to the device is computable and assertable on the host.

Rules, now documented in one place: repulsion/springs/centering gate on a
**strictly positive** scalar (so `0.0`, `-0.0`, negative and `NaN` are all off —
a poisoned scalar disables its term rather than enabling one the kernel cannot
evaluate); SSSP spring adjust is the settings flag **or** the runtime toggle;
`ENABLE_CONSTRAINTS` derives from residency (`num_constraints > 0`) and never from
a setting — which is why `ForceChannel::Constraints` is read-only in the registry
and its `apply` is deliberately a no-op.

**Tests run.** `cargo test --lib --no-default-features adr_20` — 34 pass, 8 in
`adr_2029_dispatch_authority`, all observing the final device word:

- residency `0 → 1 → 4096 → 0`, asserting the bit tracks in **both** directions
  (removing every constraint must clear it, or the kernel keeps walking a buffer
  that no longer describes anything);
- residency decides constraints regardless of every scalar and SSSP combination;
- scalar boundaries — `0.0`, `-0.0`, `-1.0`, `NaN`, `-inf` all off;
  `f32::MIN_POSITIVE`, `1e-6`, `1.0`, `inf` all on;
- each scalar gates only its own term;
- runtime SSSP toggle changes the word with no settings change, and the two
  sources are OR-ed;
- the dispatch word overriding the converter's — a settings record with
  `repel_k = 0` plus 3 resident constraints yields a word carrying the
  residency-derived bit the converter cannot know, and differing from the
  converted word;
- input gathering from settings plus runtime state;
- no bit outside the five declared flags is ever produced.

**Governed paths changed.** `src/models/force_channels.rs`,
`src/utils/unified_gpu_compute/execution.rs`.

**Open.** No constraint was uploaded, no GPU tick ran, and no force *output* was
observed — these tests observe the word, not its effect on positions. Settings
updates through the live actor path, and the deferred array-backed channel
representation, are untouched. Partial/live is retained.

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

**Governed changes since `9423abdb3`:** all three paths —
`src/models/force_channels.rs`, `src/utils/unified_gpu_compute/execution.rs` and
`src/models/simulation_params.rs`.

**The single-authority decision holds, but the authority has moved and the
Verification citations above are now wrong.** That block cites
`execute_physics_step` rebuilding `feature_flags` from `0` at
`execution.rs:884`, setting `ENABLE_CONSTRAINTS` at `:903-904` and overwriting
the converter's word at `:912-913`. At HEAD none of those lines hold that code.
The current shape:

- `execute_physics_step` (`execution.rs:934-939`) is now a thin wrapper
  delegating to `execute_physics_step_with_bypass` (`:941`).
- The flag word is derived by a **pure function** —
  `crate::models::force_channels::derive_dispatch_feature_flags(
  ForceDispatchInputs::new(params, self.num_constraints,
  self.sssp_spring_adjust_enabled))` at `execution.rs:954-960`, with the
  ADR-2029 rationale comment at `:946-953` naming this record.
- The converter's word is still **overwritten, not trusted**:
  `let mut sim_params = params.to_sim_params();` at `:967` immediately followed
  by `sim_params.feature_flags = feature_flags;` at `:968`.

This is the same decision realised better, not a different one: extracting the
derivation to a pure function is precisely what makes the 2026-09-04 acceptance
condition ("observe the final device word … without a GPU") testable, and the
comment at `:947-950` says so. `derive_dispatch_feature_flags` is at
`force_channels.rs:486`, `ForceDispatchInputs` at `:427`, with the residency rule
documented at `:439` and `:478` and the runtime-SSSP-or-settings rule at `:477`.

**Constraints is still a read-only channel.** `apply` at `force_channels.rs:183`
returns early on `is_read_only` (`:210`), which matches only
`ForceChannel::Constraints`; the rationale comment at `:185` and `:207` still
states the flag is rebuilt every physics step from residency. The tests
`only_constraints_is_read_only` (`:373`) and `constraints_apply_is_a_noop`
(`:380`) both survive.

**Status stays `partial`:** the array-backed step 2 is still not built — the
channel enum still maps onto scattered scalars (`:118`, `:132`, `:165`, `:222`) —
and no constraint upload or GPU tick ran in this pass.

**Commands run:** `git diff --stat 9423abdb3..HEAD -- src/models/force_channels.rs
src/utils/unified_gpu_compute/execution.rs src/models/simulation_params.rs`;
`grep -n` over both files for `derive_dispatch_feature_flags|ForceDispatchInputs|
is_read_only|ENABLE_CONSTRAINTS|ENABLE_SSSP|to_sim_params|execute_physics_step`;
`awk` dumps of `execution.rs:930-1000`; `cargo test --lib --no-default-features
force_channels` → **19 passed, 0 failed** (1248 filtered out).

## Source closeout verification — 2026-09-07

Connected extent is a separate reduction consumed only by the unbounded isolated-shell radius. The all-node spatial-index extent and final force-channel flag derivation remain intact. Constraints ownership and the deferred array representation are unchanged; this fix does not certify every runtime force/residency combination.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/models/force_channels.rs`: `ToSimParams` imported only in the test module that uses it; doc paragraph breaks; `src/models/simulation_params.rs`: calls the renamed `AutoBalanceConfig::recommended()` / `AutoPauseConfig::recommended()` (the inherent constructors formerly spelled `default()`; same values); `src/utils/unified_gpu_compute/execution.rs`: `AABB` renamed `Aabb` (same `repr(C)` layout); `connected_extent` is `pub(crate)`; `div_ceil`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`src/models/simulation_params.rs` drops only the retired `graph_separation_x` from the reverse conversion. Flag derivation is untouched. Decision holds. Citations at 31bc3d3a1: `src/models/simulation_params.rs:182`.

## Re-checked at b4a175412 (2026-10-19)

Governed changes since `31bc3d3a1`: `src/utils/unified_gpu_compute/execution.rs` (grid cell floor and cell-bounds launch fixes, plus a new optional semantic-force pass `enable_semantic` / `set_semantic_config`, applied to the force buffers before integration when `semantic_active`) and `src/models/simulation_params.rs` (see ADR-2028). `force_channels.rs` is unchanged. **Holds.** The flag authority is as decided: `execute_physics_step_with_bypass` (`execution.rs:1056`) calls `force_channels::derive_dispatch_feature_flags` (`:1069`, defined `src/models/force_channels.rs:488-508`; `ENABLE_CONSTRAINTS` iff `num_constraints > 0` `:504`), calls `params.to_sim_params()` (`:1082`) and overwrites the word (`:1083`). `ForceChannel::Constraints` is still the only read-only channel (`is_read_only` `force_channels.rs:212`, `apply` early return `:185-190`). Note, not a conflict: the semantic forces are a separate module outside the ten-channel registry and outside `feature_flags`; they derive no flag bit, so there is still no second flag-deriving authority. They do mean "ten force terms" is now the flat-struct count, not the total number of force contributions per step.

## Close-out 2026-10-31

**Gap closed:** the "GPU tick observing `ENABLE_CONSTRAINTS` effect on positions". Module
`adr_2029_constraint_gpu_tests` in `src/utils/unified_gpu_compute/execution.rs` steps the real kernel with
repulsion, springs, centring, gravity and jitter all zero, so only the constraint loop can move a node. The kernel
loops `for c < num_constraints`, so with nothing resident the bit is moot; the tests therefore keep the **same
resident constraint** and change only `feature_flags`, which `execute()` uploads as given (it does not re-derive):

- `bit_4_alone_decides_whether_a_resident_constraint_moves_positions` — 64 nodes, a DISTANCE constraint between
  nodes 0 and 1 (start gap 400, target 10), `execute` called directly for 30 frames. Bit 4 clear: gap stays 400
  (1e-3). Bit 4 set: the gap closes, positions finite, constrained nodes differ and every other node is
  bit-identical.
- `the_physics_step_authority_sets_the_bit_the_converter_leaves_clear` — the converter's word has bit 4 clear
  (asserted); `execute_physics_step_with_bypass` on the same resident constraint produces positions bit-identical to
  the explicit bit-set run, so the authority's overwrite is what turns the effect on.
- `removing_residency_through_the_authority_restores_the_unconstrained_result` — constraints uploaded then cleared
  give positions identical to a never-constrained engine (residency cleared gives the unconstrained result; with
  zero constraints the loop is empty regardless of bit 4, so the bit's clearing direction is covered by the
  host-side `constraint_enablement_follows_residency_through_zero_nonzero_zero`, not by this GPU test).

An earlier draft of these tests compared "constraints resident" against "none resident"; that shows residency,
not the flag, and a "settings change cannot switch it on" test that could not fail. Both were removed.

**Commands run** (worktree `adr-sprint/w2`, shared target dir). GPU present (`nvidia-smi -L`: RTX A6000 and two
RTX 6000 Ada); no test skipped. `cargo test --lib adr_2029_constraint_gpu -- --nocapture` → 3 passed, 0 failed,
no `SKIPPED` line (about 17 s). `cargo test --lib adr_2029` earlier in the session → 8 passed (the host-side
`adr_2029_dispatch_authority` set, unchanged). `cargo clippy -p visionclaw-server --lib --tests`: the crate has
45 pre-existing warning/error lines; none is in the new module (the one `execution.rs` hit, at line 1986, is in
older test code). `cargo fmt --all --check` reports 280 pre-existing diffs repo-wide, none in the files this change
touches.

**Status stays `partial`.** The array-backed step 2 is deliberately not built (out of scope). The scenario uses a
DISTANCE constraint on the main force pass only; SEPARATION/POSITION/ALIGNMENT kinds, the bad-frame fallback pass
and the production 18,933-constraint residency are not exercised. `verified_commit` is the last code commit; a
docs-only commit follows it.

## Re-verification — 2026-10-31

ADR-2140 (`25cac8851`) makes the settings half of the OR a stored value: `From<&PhysicsSettings>` now sets `use_sssp_distances` from `physics.ssspEnabled` (default on) instead of always on, and `derive_dispatch_feature_flags` is unchanged (`force_channels.rs:499`, `use_sssp_distances || sssp_spring_adjust_enabled`). The runtime toggle is still a separate input that defaults off. `cargo test --lib adr_20` → 43 passed, 0 failed, and `cargo test --lib sssp` passes, including `the_runtime_sssp_toggle_changes_the_word_without_a_settings_change`.

Re-stamped to `b06d44613` after merging W2's close-out (2026-10-31). The `From<&PhysicsSettings> for SimulationParams` conversion this note describes lives in `crates/visionclaw-domain/src/models/simulation_params.rs:467` (one line changed, `use_sssp_distances: physics.sssp_enabled`), outside `verified_paths`. Re-run: `git diff --stat ae0aed893f34e17b89db0562f0770f4ad677bf25 b06d44613 -- src/models/force_channels.rs src/utils/unified_gpu_compute/execution.rs src/models/simulation_params.rs crates/visionclaw-domain/src/models/simulation_params.rs` → `crates/visionclaw-domain/src/models/simulation_params.rs | 2 +-` and `src/models/simulation_params.rs | 8 +++++---` (2 files changed, 6 insertions, 4 deletions); `force_channels.rs` and `execution.rs` are unchanged since W2's close-out, so both sections stand. After the merge: `cargo test --lib adr_20` → 46 passed, 0 failed (43 here plus W2's 3 GPU tests).

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `execution.rs` gains only a test module (`adr_2140_layout_mode_gpu_tests`, the GPU receipt) and `simulation_params.rs` routes the direct `PhysicsSettings` conversion through the resolver. `derive_dispatch_feature_flags` and `force_channels.rs` are unchanged, so the final feature word is still derived there from the (now mode-resolved) scalars and the settings flag, and a stored `ssspEnabled=false` clears the bit in every mode (the receipt reads `c_params` back). **Decision holds.** Re-run: `git diff --stat 75b72416b 93302275e -- src/models/simulation_params.rs src/utils/unified_gpu_compute/execution.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

Re-verified at `d184e89fb` after ADR-2173 touched `execution.rs`: `derive_dispatch_feature_flags` is still the single authority (call at `execution.rs:1150`); `cargo test --lib` 1773 passed, including all four `adr_2029_constraint_gpu_tests` on a real device.

## Re-verification — 2026-11-01
Re-verified at `d5c46cdd8`: `execute_physics_step` is still the single flag authority and `Constraints` is still read-only; the only `execution.rs` changes are the stage marks and the live-shape timing test. `cargo test --lib` 1774 passed, 0 failed.

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `execution.rs` gains the overlay pointer, the held-only gain (applied to `spring_k` and `max_force` after the feature word is derived) and GPU tests. `derive_dispatch_feature_flags` and `force_channels.rs` are unchanged, so the final feature word is as before; the force-flag tests pass. Re-stamped from `37d1226b1` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- src/utils/unified_gpu_compute/execution.rs` → `1 file changed, 765 insertions(+), 2 deletions(-)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

`derive_dispatch_feature_flags` is still the single flag authority (call at `execution.rs:1141`) and `Constraints` is still read-only. The `execution.rs` changes are the stage marks, the overlay-pointer binding (`bind_edge_rest`), the held-only gain applied after the word is derived, and tests. The four existing `adr_2029_constraint_gpu_tests` pass on a real device, now beside the oracle-index equality test (both kernels, nodes in motion), `an_unbound_index_means_no_constraints` and two pointer-state tests. A resident constraint with an unbound index now acts as no constraints, which does not change the flag derivation. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/models/force_channels.rs src/utils/unified_gpu_compute/execution.rs src/models/simulation_params.rs` → `1 file changed, 1445 insertions(+), 47 deletions(-)`.

## Re-stamp — 2026-11-01 (comment-only follow-up, `1ec762f39`)

Comment-only change since `8f796ad86` (the commit the tests and measurements in the previous stamp ran at): `git diff 8f796ad86 1ec762f39 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs` is 3 comment lines in the `.cu` file and 1 doc-comment line in `execution.rs`, no code token. The `.cu` still compiles with `nvcc -ptx`, and its PTX still has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` at 29, `c_params[212]` and no `blend_semantic_physics_forces`. Re-run: `git diff --stat 531df5ef7 1ec762f39 -- src/models/force_channels.rs src/utils/unified_gpu_compute/execution.rs src/models/simulation_params.rs` → `1 file changed, 1446 insertions(+), 48 deletions(-)`.

## Re-stamp — 2026-11-01 (constraint scheduling, `e2afd65d6`)

Re-read against `execution.rs` at `e2afd65d6`: the change is test-only (the live-shape timing test steps through the actor's upload decision). `derive_dispatch_feature_flags` is still the single flag authority and `Constraints` is still read-only; the four `adr_2029_constraint_gpu_tests` and the oracle-index equality test pass. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- src/utils/unified_gpu_compute/execution.rs`.

## Re-verification — 2026-11-10 (ADR-2191, `212465a0d`)

**Decision unaffected.** `derive_dispatch_feature_flags` and the word written over `sim_params.feature_flags` are untouched. The governed change in `execution.rs` is which pointer the SSSP bit makes the force pass read: `sssp_distances_for_force_pass` (distances current, available and at least `num_nodes` long, else null), with the fallback to the SSSP working buffer removed. The ADR-2140 note above says the settings half of the OR defaults on; since ADR-2191 it defaults **off** (`SSSP_SPRING_ADJUST_DEFAULT`), and a stored value is honoured. Re-run on the RTX 6000 Ada (bus 0xAF) at `3f6c5faeb`, whose governed files are identical to `212465a0d`: `scripts/gpu-physics-gate.sh` (lib suite 1974 passed, harness 40 of 40), then the lib test binary that run built, filtered by name (`visionclaw_server-<hash> <filter> --test-threads=4`): `cargo test --lib adr_2029` (15) passes.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 212465a0d..b188b0397 -- src/models/simulation_params.rs src/utils/unified_gpu_compute/execution.rs`. `simulation_params.rs` changes only the host-side `From<SimParams>` defaults, so the flag derivation is untouched. `execution.rs` gains (a) the FA2 repulsion buffer rename and pointer choice (`self.repulsion_uploaded`, `repulsion_strength`; ADR-2204 S4a, the kernel signature is unchanged) and (b) about 700 lines of GPU tests; no `ENABLE_*` flag is derived or set differently. Decision holds. GPU tests not run.

## Re-verification — 2026-12-23 (`f6ab36f32`)

`src/models/simulation_params.rs`: one comment now names `StressMajorizationActor` where it named the deleted `SemanticProcessorActor`. No field, conversion or assertion changed. The flag derivation is unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/utils/unified_gpu_compute/execution.rs`: the step chooses between the grid and all-pairs repulsion, binds the class buffers through `g_force_extras`, and restarts the anneal when its settings change. The all-pairs kernel runs only when `ENABLE_REPULSION` is set, so the flags still decide which forces act, and they are derived as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

`execution.rs`: community centres come from the clustering module's `update_centroids_kernel`. Flag derivation is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `cohesion_centres_are_the_community_means` passed on an RTX A6000.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`execution.rs` binds the pinned mask and the follow share while the hold springs run. No feature flag is added, and `execute_physics_step` is still the one place flags are derived.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff. On an RTX A6000 the 44 force-kernel tests and the hold and pin tests passed.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Amendment — 2026-12-24: the forwarding wrapper is gone

`execute_physics_step` only forwarded to `execute_physics_step_with_bypass` with the bypass off
and had no caller, so it was deleted (ADR-2238). Where this record names `execute_physics_step`
as the single flag authority, read `execute_physics_step_with_bypass`: the derivation is
unchanged and still the only one that reaches the device.

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `execution.rs` passes a null filter to the bounding-box kernel and lost the uncalled `execute_physics_step` wrapper. The flag derivation is unchanged (see the amendment above). Decision unaffected.

## Re-verified 2026-12-24 (`84591dca9`, review fixes and the merge of main)

Since the last stamp, `execution.rs` changed in one test comment only. The flag derivation is unchanged. Decision unaffected.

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

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`execution.rs`: `clusterStrength` is used as stored, without a second clamp and without its own 0.0001 threshold; 0 is off. The flags and who sets them are unchanged.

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

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 6 clauses hold, 1 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

25 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- "Any constraints toggle is inert" is no longer true: "Reasoner Constraints" empties the set on the card. That comes from ADR-2192, which is proposed and does not name this record. (VC-RECORDS-PROPOSED-BUT-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Force terms are exposed through a bounded ForceChannel enum mapping each channel to its existing scalar and flag (`src/models/force_channels.rs`)
- It is a seam, not an array rewrite; array-backed step 2 is not built (`src/models/force_channels.rs`)
- The step entry rebuilds feature_flags from scratch, calls to_sim_params(), then overwrites the word (`src/utils/unified_gpu_compute/execution.rs:1202`, `src/actors/gpu/force_compute_actor.rs:2699`)
- ENABLE_CONSTRAINTS is set iff num_constraints > 0; SSSP is the setting or the runtime toggle; repel/spring/centre need a strictly positive scalar (`src/models/force_channels.rs:488-508`, `execution.rs:3108`)
- Constraints is a read-only channel and apply() is a no-op for it (`src/models/force_channels.rs:185`)
- No second flag-deriving authority; the registry does not own constraint enablement (`src/models/simulation_params.rs:788-799`, `execution.rs:1229`)

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The feature flags are derived as before; none of the four new numbers sets or clears one.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`execution.rs` takes the four new factors from the settings of the step and writes them to the card before the forces run; `simulation_params.rs` only carries them. The feature flags are built as before, none of the new numbers sets one, and `force_channels.rs` did not change. The clauses hold; the point under **Differs** stands. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
