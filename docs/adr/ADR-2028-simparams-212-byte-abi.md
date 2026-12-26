---
id: ADR-2028
title: SimParams is a size-locked 212-byte repr(C) raw-copy ABI, grown tail-append only
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/models/simulation_params.rs, crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu]
owner: jjohare
review_trigger: any new SimParams field, or a driver/toolkit change altering the 212-byte size
repo: visionclaw
domain: GPU-wire-abi
lineage: legacy ADR-138 (flat repr(C) SimParams + dual static_asserts), ADR-141 (grew 180→212 in lockstep), ADR-098 D2 (constraints ride a separate buffer, not a struct field); ADR-031/ADR-061 wire sizes stale.
---

# ADR-2028 — SimParams is a size-locked 212-byte repr(C) raw-copy ABI, grown tail-append only

## External review note, 2026-11-02

The [scoped reconciliation](../reference/external-review-2026-11-02.md) confirms the 212-byte
image and 53-field manifest at `e78210c4d`. Size assertions alone do not establish
field-order or type identity; retain the manifest/offset conformance checks.
This source check adds no GPU execution or deployment evidence.

## Context
The Rust host and the CUDA kernel share simulation parameters every physics tick.
There is no serialisation layer: the struct is copied device-ward as raw bytes.
That makes the memory layout itself the wire contract, and any drift between the
two declarations is silent memory corruption rather than a caught error.
Four shipping clients already speak the current byte prefix (ADR-138/ADR-141).
Successive features (FA2/LinLog, DAG radial bias, the ADR-141 layout blocks)
needed to grow the struct without breaking those clients. Constraints deliberately
do not live in the struct — they ride a separate device buffer (ADR-098 D2).

## Decision
SimParams is a flat `#[repr(C)]` struct declared once in Rust and once in CUDA,
transferred by raw POD device copy via `Pod`/`Zeroable` + `DeviceRepr`/`DeviceCopy`.
Its size is frozen at 212 bytes and guarded by twin compile-time assertions — a Rust
`const _: () = assert!(size_of == 212)` and a CUDA `static_assert(sizeof == 212)`.
Every new field is appended at the tail; the existing prefix is never reordered or
resized. This forecloses adding a serde/flatbuffer layer, inserting fields mid-struct,
and changing any prefix field's type or order. Growing the struct requires bumping
both assertions in the same change.

## Consequences
The layout uses memcpy without an encoding layer. The size assertions reject
size drift; they do not detect all field-order or same-width type mismatches. The cost is rigidity: fields cannot be logically grouped or
reordered for readability, deprecated fields cannot be reclaimed without a coordinated
ABI bump, and the 212 magic number must be maintained in two languages. A reviewer can
verify compliance by checking that a new field is at the tail and both assertions moved.

## Verification
Re-checked at e0f8cd896: `src/models/simulation_params.rs` — derives `Pod, Zeroable`
(line 27), `unsafe impl DeviceRepr`/`DeviceCopy` (lines 118–119), size assertion
`== 212` (line 228), and tail fields each carry the comment "Added at the end to
preserve the existing repr(C) prefix layout" (lines 78–112).
`crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:117` —
`static_assert(sizeof(SimParams) == 212, ...)`. Both assertions present and in
lockstep; the raw-copy path and tail-append discipline are intact.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with GPU/protocol/release maintainers. Complete/live is retained for the flat representation and paired size guards. The [host layout probe](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/simparams-layout-probe.json) matches all 53 field offsets at size 212/alignment 4. A temporary same-size field swap still compiles under the original assertion: size guards do not prove field order or type identity.

**Acceptance condition:** Version field/type/offset and feature-bit manifests; compare actual Rust/CUDA toolchains and loaded device-module identity in CI and release evidence. Include same-size drift negatives, copy-size and old/new consumer cases, and coordinated rollout/rollback before tail growth. Reopen on any field, compiler, precompiled module or consumer change. See [simulation compatibility review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#simulation-layout-and-force-authority). This pass ran host extracted declarations only, with no CUDA or GPU execution.

## Acceptance progress — 2026-09-05

**Implemented — a versioned field/type/offset manifest.** The closeout showed the
existing guard's blind spot precisely: swapping `dt` and `damping` in a fixture
left `size_of` at 212, so the paired `const _: () = assert!(… == 212)` /
`static_assert` still passed while both offsets had moved. Every field is a 4-byte
scalar, so **same-size drift is the ordinary failure mode**, not an exotic one —
and the size guard is blind to all of it.

Added to `src/models/simulation_params.rs`:

- `SIMPARAMS_MANIFEST` — all 53 fields as `(name, FieldType, offset)`, in
  declaration order.
- `SIMPARAMS_FEATURE_BITS` — the 7 `FeatureFlags` bits. The feature word is as
  much part of the device ABI as the offsets: a bit reassigned on one side only
  silently enables the wrong force term.
- `SIMPARAMS_ABI_VERSION` — the coordination token for rollout and rollback, to be
  bumped on *any* manifest change. A precompiled module or raw-copy consumer can
  be checked against this number instead of inferring compatibility from a size
  that did not happen to change.
- `simparams_actual_layout()` reads the real layout with `offset_of!`;
  `verify_simparams_abi()` compares any candidate against any manifest and returns
  every departure as typed `AbiDrift` (`Name`, `Type`, `Offset`, `FieldCount`,
  `Size`). It is generic over the candidate, which is what makes the negative test
  meaningful rather than a restatement of the manifest.
- `simparams_abi_digest()` — a stable FNV-1a tag over the triples plus the feature
  bits, for binding a shipped artefact to the exact ABI it was compiled against.
  Explicitly non-cryptographic and not a security boundary.

**The same-size drift negative test.** Two tests state the gap and its closure as
a pair: `a_same_size_field_swap_still_passes_the_size_assertion` asserts the
drifted fixture is still 212 bytes (so the existing guard passes), and
`the_manifest_catches_the_same_size_field_swap` asserts the manifest reports a
`Name` drift at `dt`'s slot while reporting **no** `Size` drift. A same-size
retype (`f32` → `u32`, which moves nothing and reinterprets every value) and a
tail append (which preserves every existing offset but is still unsafe for a
shorter allocation or an older device module) are covered separately.

**Tests run.** `cargo test --lib --no-default-features adr_20` — 34 pass, 10 in
`adr_2028_abi_manifest`: real struct matches the manifest; frozen size 212 and
alignment 4; dense ascending offsets; unique field names; the two same-size drift
tests above; same-size retype; tail-append growth; digest stability, equality with
the real layout and sensitivity to a same-size reorder; single-bit uniqueness
across all 7 feature bits; and a cross-check that the fields ADR-2029's dispatch
word reads are all present.

**Governed paths changed.** `src/models/simulation_params.rs`.

**Open — this is host-side only.** No CUDA compilation, driver load, device copy
or shipped-PTX comparison ran, and the manifest is not yet compared against the
CUDA declaration by an automated check (the closeout's Python probe does that
comparison out of tree). Matching the loaded device module's identity to the host
binary, and coordinated rollout/rollback across every raw-copy consumer before
tail growth, remain open. `implementation_status` is unchanged: complete/live
still refers to the scoped flat, size-locked representation.

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. For this record's largest such file,
`src/models/simulation_params.rs` (+303/-70 raw), the `SIMPARAMS_MANIFEST` field
names and byte offsets hash identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed change since `eac011303`:** `src/models/simulation_params.rs` only.
`crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu` is **unchanged**,
so the CUDA half of the twin assertion was not touched.

**The 212-byte lock is intact on both sides.** Rust:
`const _: () = assert!(std::mem::size_of::<SimParams>() == 212);` at
`src/models/simulation_params.rs:228` — citation still exact. CUDA:
`static_assert(sizeof(SimParams) == 212, "SimParams size mismatch with Rust");`
at `crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:117` — also
still exact. The raw-copy path is unchanged: `#[derive(… Pod, Zeroable)]` at
`:27`, `unsafe impl DeviceRepr` / `DeviceCopy` at `:118-119`. Tail-append
discipline is still visible in the source, with the "Added at the end to preserve
the existing repr(C) prefix layout" comments at `:88`, `:94`, `:99`, `:105` and
`:111`.

**The blind spot named in the Consequences is now closed.** That paragraph says
the size assertions "do not detect all field-order or same-width type
mismatches" — every field is a 4-byte scalar, so same-size drift was the ordinary
failure mode and the guard caught none of it. At HEAD there is a versioned
field/type/offset manifest beside the size guard:
`SIMPARAMS_MANIFEST: [SimParamsField; 53]` at `:327`, `SIMPARAMS_SIZE = 212` at
`:296`, `AbiDrift` at `:268`, and a live manifest built with
`std::mem::offset_of!` at `:618-626` and compared against the declared one at
`:967-975`. The test at `:1046` asserts *"same-size drift must be detected"* — the
exact `dt`/`damping` swap the 2026-09-04 closeout used to defeat the size guard.
Cross-checks also assert `SIMPARAMS_MANIFEST.len() * 4 == SIMPARAMS_SIZE`
(`:987`) and that every field lies inside the struct (`:994`), so the manifest
cannot silently disagree with the size.

**Still open, unchanged:** the manifest pins the *Rust* layout. Nothing here
compares the actual CUDA toolchain's layout or the loaded device module's
identity, so the cross-language half of the 2026-09-04 acceptance condition
remains outstanding. No CUDA or GPU execution ran in this pass either.

**Commands run:** `git diff --stat eac011303..HEAD -- src/models/simulation_params.rs
crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu`; `grep -n` over
`simulation_params.rs` for `== 212|Pod, Zeroable|DeviceRepr|DeviceCopy|Added at
the end|SIMPARAMS_MANIFEST|AbiDrift|offset_of`; `grep -n
'static_assert(sizeof(SimParams)' …visionclaw_unified.cu`; `cargo test --lib
--no-default-features simulation_params` → **11 passed, 0 failed**.

## Source closeout verification — 2026-09-07

The CUDA changes add a hard positional clamp and a separate connected-node extent kernel, with no SimParams field, type or offset changes. The actual nvcc integration fixture compiles the production CUDA declaration and passes on a GPU; default-feature Rust binary checking passes. Existing host manifest/offset tests remain in the full library suite.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/models/simulation_params.rs`: calls the renamed `AutoBalanceConfig::recommended()` / `AutoPauseConfig::recommended()` (the inherent constructors formerly spelled `default()`; same values). No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`src/models/simulation_params.rs` drops `graph_separation_x` from the reverse `SimParams → SimulationParams` conversion. That field was never in the repr-C `SimParams`, so the compile-time `size_of::<SimParams>() == 212` assertion still holds. Decision holds. Server lib 1,568 passed. Citations at 31bc3d3a1: `src/models/simulation_params.rs:227` (`size_of::<SimParams>() == 212`, unchanged), `:182` (reverse conversion comment, field removed).

## Re-checked at b4a175412 (2026-10-19)

Governed change since `31bc3d3a1`: `src/models/simulation_params.rs` (+4, reverse conversion fills the new `semantic` settings field with its default; no `SimParams` field) and `visionclaw_unified.cu` (+`#include <thrust/sequence.h>` and a `thrust_sort_key_value` fix, `stable_sort_by_key` over an identity sequence; the `SimParams` declaration is untouched). **Holds.** Fresh anchors: `#[derive(Pod, Zeroable)]` `src/models/simulation_params.rs:27`; `unsafe impl DeviceRepr`/`DeviceCopy` `:118-119`; `const _: () = assert!(size_of::<SimParams>() == 212)` `:231`; `SIMPARAMS_SIZE` `:299`, `SIMPARAMS_MANIFEST` (53 fields) `:330`; CUDA `struct SimParams` `visionclaw_unified.cu:22`, `static_assert(sizeof(SimParams) == 212)` `:118` (both one line lower since the new include). The ontology-derived semantic forces added to `execution.rs` use a separate device module and constant memory, not a `SimParams` field.

## Re-verification — 2026-10-31

`PhysicsSettings` gained `sssp_enabled`, read by the `SimParams` and `SimulationParams` conversions (ADR-2140, `25cac8851`). `SimParams` (the 212-byte image) gained no field; the SSSP bit was already part of `feature_flags`, and only whether it is set now follows the stored toggle. The size and offsets are unchanged.

Re-stamped to `b06d44613` (2026-10-31, ADR-2140 review follow-ups). Re-run: `git diff --stat 2107637d662ac70f38418c08e3892b77d5358c4e b06d44613 -- src/models/simulation_params.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu` → `src/models/simulation_params.rs | 8 +++++---` (1 file changed, 5 insertions, 3 deletions); the `.cu` file is untouched and no `SimParams` field changed, so the 212-byte size holds.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `From<&PhysicsSettings> for SimParams` now delegates to `SimParams::from(&SimulationParams::from(..))` (ADR-2140 item 1); the `SimParams` struct, its field order, the `== 212` assertion and `SIMPARAMS_MANIFEST` are untouched, and `layout_mode` stays one `u32` (the two new modes take values 6 and 7). **Decision holds.** The ABI manifest tests pass in `cargo test --lib` (1721 passed). Re-run: `git diff --stat 75b72416b 93302275e -- src/models/simulation_params.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

Re-verified at `d184e89fb` after ADR-2173 added two `__device__` pointer globals to `visionclaw_unified.cu`: `static_assert(sizeof(SimParams) == 212)` (line 118) and the Rust `== 212` assertion (`simulation_params.rs:231`) are present and in lockstep; no `c_params` field or kernel signature changed.

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** the `.cu` file gains `snapshot_edge_rest_kernel` and a trailing nullable `edge_rest_snapshot` parameter on the two force kernels. `SimParams` (212 bytes), its field offsets and the feature word are untouched; the ABI digest tests pass in the full `cargo test --lib` run. Re-stamped from `93302275e` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu` → `1 file changed, 56 insertions(+), 2 deletions(-)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

`static_assert(sizeof(SimParams) == 212)` (`visionclaw_unified.cu:118`) and the Rust `== 212` assertion (`simulation_params.rs:231`) are present and in lockstep. The `.cu` file now declares the `ConstraintIndexView` struct, the `g_constraint_index` and `g_edge_rest_snapshot` device globals and the `edge_spring_scale` device function, gains `snapshot_edge_rest_kernel`, and loses `blend_semantic_physics_forces`; no `c_params` field, no `SimParams` offset and no kernel signature changed (`codescape_abi_tests` reads the built PTX: `force_pass_kernel` 30, `force_pass_with_stability_kernel` 29, `c_params[212]`). The ABI digest tests pass in the full `cargo test --lib` run. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/models/simulation_params.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu` → `1 file changed, 121 insertions(+), 119 deletions(-)`.

## Re-stamp — 2026-11-01 (comment-only follow-up, `1ec762f39`)

Comment-only change since `8f796ad86` (the commit the tests and measurements in the previous stamp ran at): `git diff 8f796ad86 1ec762f39 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs` is 3 comment lines in the `.cu` file and 1 doc-comment line in `execution.rs`, no code token. The `.cu` still compiles with `nvcc -ptx`, and its PTX still has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` at 29, `c_params[212]` and no `blend_semantic_physics_forces`. Re-run: `git diff --stat 531df5ef7 1ec762f39 -- src/models/simulation_params.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu` → `1 file changed, 122 insertions(+), 119 deletions(-)`.

## Re-stamp — 2026-11-01 (constraint scheduling, `e2afd65d6`)

Re-read against `visionclaw_unified.cu` at `e2afd65d6`: the file gains `constraint_ramp_multiplier` and a POSITION branch plus the ramp in `force_pass_with_stability_kernel`. No `c_params` field, no `SimParams` offset and no kernel signature changed: `force_pass_kernel` 30, `force_pass_with_stability_kernel` 29, `c_params[212]` in the built PTX; `static_assert(sizeof(SimParams) == 212)` unchanged. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu`.

## Re-verification — 2026-11-10 (ADR-2191, `212465a0d`)

**Decision unaffected.** The governed change in `visionclaw_unified.cu` is in two analytics kernels only: `relaxation_step_kernel` records every SSSP improvement and queues only those inside the bucket, and `relabel_communities_kernel` sends a label `>= num_nodes` to -1. Neither signature changed, `SimParams` and its static assertion are untouched, and no field moved. Re-run on the RTX 6000 Ada (bus 0xAF) at `3f6c5faeb`, whose governed files are identical to `212465a0d`: `scripts/gpu-physics-gate.sh` (lib suite 1974 passed, harness 40 of 40), then the lib test binary that run built, filtered by name (`visionclaw_server-<hash> <filter> --test-threads=4`): `cargo test --lib adr_2028` (11) and `codescape_abi` (2: arities 30/29, `c_params[212]`) pass; the force-kernel harness passes 40 of 40, unchanged.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 212465a0d..b188b0397 -- src/models/simulation_params.rs` is eight lines in the `From<SimParams>` direction: the host-side-only fields ADR-2204 added to the domain `SimulationParams` (`hierarchy_affinity`, `weighting_mode`, `repulsion_mode`, `hub_damping`, `weight_min`, `weight_max`) are filled with their defaults on a device round trip. The device struct is untouched, so the 212-byte ABI, its field offsets and the size assertions this record decides are unchanged. Decision holds.

## Re-verification — 2026-12-23 (`f6ab36f32`)

`src/models/simulation_params.rs`: one comment now names `StressMajorizationActor` where it named the deleted `SemanticProcessorActor`. No field, conversion or assertion changed. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `visionclaw_unified.cu`: both force kernels now call one body, `write_node_force`; a separate kernel can sum repulsion over every pair; new inputs arrive through module globals. `SimParams` keeps its fields and its 212-byte assertion (`visionclaw_unified.cu:118`), and the force kernels keep 30 and 29 parameters.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

`visionclaw_unified.cu` loses kernels nothing launched. `SimParams`, its field order and both 212-byte assertions are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`visionclaw_unified.cu`: `ForceExtras` grows by two trailing fields. `SimParams` keeps its 212 bytes, its field order and both size assertions.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff. On an RTX A6000 the 44 force-kernel tests and the hold and pin tests passed.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

One comment that named the removed `StressMajorizationActor` is gone. No field, size or conversion changed; the stress bit and settings stay reserved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `visionclaw_unified.cu` lost a host template, an unused scan wrapper, three unread helpers and the second bounding-box kernel, and `compute_aabb_reduction_kernel` gained a nullable degree-weight filter; no force, integration, grid-build or constraint code changed. `SimParams` and its size assertion are untouched. Decision unaffected.

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

6 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- "Declared once in Rust" is not so: a test harness and Codescape carry copies. All three agree today, field by field. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- SimParams is a flat repr(C) struct (`src/models/simulation_params.rs:26-28`)
- Transferred by raw POD device copy (Pod/Zeroable, DeviceRepr/DeviceCopy), with no serialisation layer (`simulation_params.rs:27`, `src/utils/unified_gpu_compute/execution.rs:581-582`)
- Size frozen at 212 with twin compile-time assertions (`simulation_params.rs:238`, `visionclaw_unified.cu:118`)
- New fields are appended at the tail; the prefix is never reordered, resized or retyped (by search)
- Growing the struct requires bumping both assertions in the same change (`simulation_params.rs:238`, `visionclaw_unified.cu:118`)
- Constraints ride a separate device buffer, not a struct field (Context, ADR-098 D2) (by search)
- Amendment 2026-09-05 and note 2026-11-02: keep a versioned field/type/offset manifest and conformance checks (`simulation_params.rs:320`)

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`SimParams` keeps its 212 bytes, fields and offsets. The new stored numbers were put into a global of their own for that reason.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`visionclaw_unified.cu` and `src/models/simulation_params.rs` gain four stored factors for the repulsion by domain, in a struct and a device global of their own (`g_force_settings`). No field of `SimParams` was added, moved or retyped, and both size checks still say 212 (`src/models/simulation_params.rs:239`, `visionclaw_unified.cu:118`). The clauses hold; the point under **Differs** (copies of the struct in the test harness and in Codescape) stands. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
