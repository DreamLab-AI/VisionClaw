---
id: ADR-2028
title: SimParams is a size-locked 212-byte repr(C) raw-copy ABI, grown tail-append only
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 69b3c73b471d37fc97a2db14a1dc114a74eb3879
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
SimParams is a flat `#[repr(C)]` struct whose server declaration is one Rust struct and
one CUDA struct (the force-kernel test harness and Codescape keep their own copies, because
neither can import the server's),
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

## Source closeout verification — 2026-09-07

The CUDA changes add a hard positional clamp and a separate connected-node extent kernel, with no SimParams field, type or offset changes. The actual nvcc integration fixture compiles the production CUDA declaration and passes on a GPU; default-feature Rust binary checking passes. Existing host manifest/offset tests remain in the full library suite.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 7 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- "Declared once in Rust" is not so: a test harness and Codescape carry copies. All three agree today, field by field. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- SimParams is a flat repr(C) struct (`src/models/simulation_params.rs:26-28`)
- Transferred by raw POD device copy (Pod/Zeroable, DeviceRepr/DeviceCopy), with no serialisation layer (`simulation_params.rs:27`, `src/utils/unified_gpu_compute/execution.rs:581-582`)
- Size frozen at 212 with twin compile-time assertions (`simulation_params.rs:238`, `visionclaw_unified.cu:118`)
- New fields are appended at the tail; the prefix is never reordered, resized or retyped (by search)
- Growing the struct requires bumping both assertions in the same change (`simulation_params.rs:238`, `visionclaw_unified.cu:118`)
- Constraints ride a separate device buffer, not a struct field (Context, ADR-098 D2) (by search)
- Amendment 2026-09-05 and note 2026-11-02: keep a versioned field/type/offset manifest and conformance checks (`simulation_params.rs:320`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `visionclaw_unified.cu` and `src/models/simulation_params.rs` gain four stored factors for the repulsion by domain, in a struct and a device global of their own (`g_force_settings`). No field of `SimParams` was added, moved or retyped, and both size checks still say 212 (`src/models/simulation_params.rs:239`, `visionclaw_unified.cu:118`). The clauses hold; the point under **Differs** (copies of the struct in the test harness and in Codescape) stands. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
- **`69b3c73b4`, GPU errors, contexts and reductions.** `visionclaw_unified.cu` changes only the three loops that add up a block (kinetic energy, rest check, bounding box); they now keep every slot at any block width. `SimParams`, its size checks and its use did not change. The clauses hold; the point under **Differs** stands.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** **The blind spot named in the Consequences is now closed.** That paragraph says the size assertions "do not detect all field-order or same-width type mismatches" — every field is a 4-byte scalar, so same-size drift was the ordinary failure mode and the guard caught none of it. At HEAD there is a versioned field/type/offset manifest beside the size guard: `SIMPARAMS_MANIFEST: [SimParamsField; 53]` at `:327`, `SIMPARAMS_SIZE = 212` at `:296`, `AbiDrift` at `:268`, and a live manifest built with `std::mem::offset_of!` at `:618-626` and compared against the declared one at `:967-975`. **Still open, unchanged:** the manifest pins the *Rust* layout. Nothing here compares the actual CUDA toolchain's layout or the loaded device module's identity, so the cross-language half of the 2026-09-04 acceptance condition remains outstanding. No CUDA or GPU execution ran in this pass either.

**Earlier wording.** This entry replaced 18 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2028-simparams-212-byte-abi.md`; a pointer elsewhere in this record to a re-verification means that text.
