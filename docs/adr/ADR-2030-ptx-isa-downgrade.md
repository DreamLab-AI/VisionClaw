---
id: ADR-2030
title: PTX ISA is text-rewritten to .version 9.0 at build time
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [crates/visionclaw-gpu/build.rs, crates/visionclaw-gpu/src/ptx_policy.rs, crates/visionclaw-gpu/src/ptx_loader.rs]
owner: jjohare
review_trigger: host driver gains support for a newer PTX ISA, or nvcc changes its .version emission
repo: visionclaw
domain: GPU-wire-abi
lineage: legacy ADR-070 (CUDA integration hardening — toolkit/driver ISA skew on CachyOS); distils the project-memory PTX-version-mismatch fingerprint.
---

# ADR-2030 — PTX ISA is text-rewritten to .version 9.0 at build time

## Context
CUDA toolkit 13.x emits PTX with `.version 9.x`, but some host drivers (the CachyOS
build environment among them) only accept ISA up to 9.0 and reject anything newer at
load time. Pinning the whole toolkit to an older version to hold the ISA down was the
alternative, but that forfeits newer nvcc and its codegen. The build also has to
tolerate machines with no nvcc at all, where a bundled pre-compiled PTX is the only
option. An empty or missing PTX must fail loudly rather than ship a silently dead kernel.

## Decision
`build.rs` post-processes every compiled `.ptx`: it finds the leading `.version 9.`
token and, if it is not already `.version 9.0`, splices `.version 9.0` in place before
writing the file back. **Both** nvcc failure modes fall back to bundled pre-compiled PTX
from a fixed set of paths — a launch failure (no toolkit on `PATH`) and a non-zero exit are
distinguished only in the *diagnosis*, not in whether the fallback is consulted. If neither
compilation nor a fallback yields PTX it panics. This records the chosen header rewrite rather
than toolkit pinning. Output is rejected by structural validation — directives plus required
symbols — not merely a non-empty check; even so, validation does not establish a tested kernel.
*(Corrected 2026-09-05: this paragraph previously read "failure to launch nvcc panics before
fallback" and described the gate as a non-empty check. Both were true of the original `build.rs`
and are false at `b0bc275f6` — panicking on a missing toolchain defeated the purpose of shipping
fallback PTX, which is exactly why it was changed. Evidence below.)*

## Consequences
The rewrite aims to support older-driver hosts. Driver acceptance and kernel
behaviour still require runtime evidence; failures can occur after the build. The costs: the rewrite is a brittle
string splice keyed on the exact `.version 9.` prefix (a differently formatted or
non-9.x header would slip through), it hard-codes 9.0 as the floor so a genuinely newer
required ISA would need a code change, and the bundled-PTX fallback can mask a missing
toolchain. Compliance means any new kernel goes through this same `build.rs` path.

## Verification
Re-checked at e0f8cd896: `crates/visionclaw-gpu/build.rs` — locates `.version 9.`
(line 165), compares against `.version 9.0` and splices the replacement when different
(lines 168–171), emits a `cargo:warning` on downgrade (lines 172–176); the bundled-PTX
fallback (lines 137–151) and the twin panics on empty/missing PTX (lines 186–187) are
present. The rewrite, fallback and hard-fail behaviours all match the record.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with GPU/build/release maintainers. Implementation is partial against the original missing-toolchain and compatibility promises; historical live activation is retained. Six [isolated PTX-phase cases](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/ptx-build-probe.json) show absent nvcc panics before fallback, failed nvcc reaches fallback, invalid nonempty output passes and empty output fails. Existing 9.0 content produces a downgrade warning, and an invented two-digit minor exposes fixed-width splicing. Historical verification did not establish those stronger guarantees.

**Acceptance condition:** Test launch failure separately from compiler failure; validate version tokens, required symbols, fallback provenance, native/stub linking and host/device ABI identity. Record the selected runtime module and original/rewritten hashes, then exercise representative kernels on the intended driver with rollback. Reopen on toolkit/driver changes, fallback selection, native linking or runtime loader changes. See [build/runtime review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#ptx-build-acceptance-and-loaded-artefact-identity). The fixture omits the native phase and uses a fake compiler; no CUDA or driver execution occurred.

## Acceptance progress — 2026-09-05

**Implemented.** The build-time policy is extracted to
`crates/visionclaw-gpu/src/ptx_policy.rs`, which is compiled **twice from one
source**: `include!`d into `build.rs` and declared as `pub mod ptx_policy` in the
library. A build script cannot depend on the crate it builds, which is why the
closeout had to extract a separate probe to test the phase at all — and nothing
guaranteed that probe still matched the script. Now the tests run against the
exact code the build executes. The module is `std`-only, so the include costs
nothing.

Each closeout finding is addressed:

| Finding | Fix |
|---|---|
| `nvcc` absent panicked *before* the fallback was consulted | `NvccOutcome::LaunchFailed` is distinct from `CompilerFailed`; **both** reach the fallback, with different diagnoses. Panicking on a missing toolkit defeated the entire purpose of the bundled PTX. |
| a successful compiler writing `NOT PTX` passed the non-empty gate | `validate_ptx` checks `.version`, `.target`, `.entry` **and required kernel symbols** — the last catches a compiler that succeeded against stale or partial source |
| the fixed 12-byte splice turned `.version 9.10` into `9.00` | `rewrite_ptx_version` locates the version token by span and rewrites exactly those characters, whatever their width. `9.00` is *lower* than either the original or the target — a silent downgrade past the intended floor |
| a "downgrade" warning was emitted on unchanged content | `VersionRewrite::Unchanged` is reported distinctly from `Rewritten` |
| nothing recorded which module was selected, or its identity | `PtxArtefact` records module, source path, provenance, resulting ISA and content tags **before and after** the rewrite; the build writes a manifest to `OUT_DIR` and exports `VISIONCLAW_PTX_MANIFEST` |

Provenance is three-valued — `Compiled`, `FallbackAfterLaunchFailure`,
`FallbackAfterCompilerFailure` — so a manifest line says not just that a fallback
was used but *why*. The panic when no fallback exists now names the diagnosis and
lists every path searched.

**Tests run.**

- `cargo test -p visionclaw-gpu --lib --no-default-features ptx_policy` — 17 pass:
  launch-vs-compiler classification and their distinct diagnoses; success implying
  neither fallback nor validity; fallback provenance per failure; two-digit-minor
  rewrite explicitly asserting `9.00` never appears; unchanged-not-downgraded for
  `9.0`/`8.7`/`1.0`; higher major and minor both downgrading; span-based token
  parsing with tab and multi-space separation; malformed and missing version as
  defects; `9.0` vs `9.10` display; `NOT PTX` and whitespace-only rejected; each
  structural directive required; required symbols checked by name; artefact tag
  divergence on rewrite and equality without.
- **Real toolkit build** — `cargo check -p visionclaw-gpu` (GPU feature on, nvcc
  12.9 present) completed with all 9 modules compiled, validated (including the
  required-symbol check on `visionclaw_unified`) and recorded. Manifest receipt:
  `docs/estate-closeout/2026-09-05/ptx-build-manifest.txt`. The installed toolkit
  emits `.version 8.8`, below the 9.0 target, so every module is correctly
  reported `Unchanged` with `original == rewritten` — no spurious downgrade
  warning, which is the closeout's fourth finding demonstrated on real output.

**Governed paths changed.** `crates/visionclaw-gpu/build.rs`,
`crates/visionclaw-gpu/src/ptx_policy.rs`, `crates/visionclaw-gpu/src/lib.rs`.

**Open — every runtime-side condition.** No driver module was loaded, no kernel
ran, and no rollback was exercised. `ptx_loader`'s *runtime* selection is
untouched: it still prefers modification-time-sorted build outputs, which is not
proof of source revision or ABI identity, and its own `validate_ptx` remains the
weaker three-substring check. Rewriting a declared ISA still does not prove the
instruction body is supported by the target driver. Implementation remains partial
against the original compatibility promise; the build phase is now tested and
recorded, the runtime phase is not.

## Amendment — 2026-10-19 (host toolchain selection)

`build.rs` no longer looks for the nvcc host compiler only at four fixed `/usr` paths. `NVCC_CCBIN`, then
`CUDAHOSTCXX`, then those paths choose it (`select_host_compiler`, `build.rs:96`), and the directory holding
`cuda_runtime.h` under `CUDA_PATH` is added as `-I` when it exists; both are passed through
`host_toolchain_args` to the PTX step (`:151`) and the object step (`:334`). The rules sit in
`src/nvcc_toolchain.rs`, which `build.rs` includes and the library unit-tests (7 tests). The cause was that the
Nix agentbox image has neither a supported host compiler on the old paths nor the CUDA headers beside `nvcc`,
so every kernel failed and the fallback below hid it.

Nothing else in this decision moved. Re-checked at the stamp: both nvcc failure modes still reach the fallback
(`NvccOutcome::classify` at `:162-163`, `needs_fallback` at `:174`, fixed `fallback_paths` at `:182`), a missing
fallback still panics (`:200`), the `.version` rewrite is `rewrite_ptx_version` (`:221`), and the output is
rejected by `validate_ptx` (`:252`). Measured: with plain `nvcc`, only `NVCC_CCBIN` and `CUDA_PATH` set, and no
wrapper on `PATH`, all eight modules report `provenance=compiled` and none a fallback, in the agentbox container
that previously compiled none.

## Close-out 2026-10-31

**Gap closed:** a runtime PTX identity check. `build.rs` now also emits `<MODULE>_PTX_TAG`
(`cargo:rustc-env`), the `ptx_policy::content_tag` of the exact bytes it left on disk after the ISA rewrite (the
same value the build manifest records as `rewritten=`). `ptx_loader` exposes `PTXModule::expected_content_tag()`,
`verify_build_identity(module, path, content, expected)` and `PtxIdentityMismatch`, and
`load_ptx_module_sync_raw` runs `check_baked_artefact` first: if the build's baked artefact file is present and
its bytes hash differently, the load returns an `Err` naming module, path, expected and actual tags, and does
**not** fall through to another source. A missing baked file is not an error (images ship without the build
tree), and a module with no baked tag (`dynamic_grid`, no longer compiled) is not checked.

Honest limits: the tag is the existing FNV-1a `content_tag`, chosen so the runtime value equals the manifest
value. It detects a stale or altered artefact; it is not a defence against deliberate forgery. The check covers
the baked build output only. These loads **bypass** it: PTX read from the source-tree copies
(`src/ptx`, `/app/...`) or produced by the runtime nvcc fallback (different artefacts by definition, validated only
structurally), and `src/adapters/gpu_semantic_analyzer.rs`, which `include_str!`s the gitignored
`src/utils/ptx/*.ptx` copies at compile time and never touches `ptx_loader`. `gpu_diagnostics.rs` loads via
`load_ptx_sync`, so it is checked. `crate::utils::ptx` is a re-export of `visionclaw_gpu::ptx_loader`, not a
second loader.

**Inert in the runtime images.** Neither runtime image ships the build tree (`Dockerfile.production:230-232`,
`Dockerfile.unified:406`), so in the production and unified images the baked file is absent, the check is
skipped, and the PTX actually loaded (`/app/src/utils/ptx`, from the separate `cuda-ptx` nvcc stage) is
unverified. The check is effective only where the binary runs beside its own `target/` (the dev container,
`cargo test`). It therefore cannot trip a production deploy, and it gives production no identity protection;
that gap is part of why this record stays `partial`.

**Failure behaviour (new hard-fail on the GPU-init path).** A mismatch makes `load_ptx_module_sync` return `Err`.
`ForceComputeActor` turns an `Err` for the main module into `GPUInitFailed` (logged, reported; no panic or process
exit) and treats the clustering and APSP modules as optional (`warn!`, `None`); `GpuResourceActor` propagates the
main-module error as its init error. The backend therefore starts without GPU physics rather than crashing; the
risk is a graph that runs without GPU physics, reported at `error!`, if the baked artefact is altered after
the build (in practice: a same-profile rebuild in the dev container overwriting `OUT_DIR` under a running binary).

**Commands run.** `cargo test -p visionclaw-gpu --lib` → 70 passed, 0 failed (also run before the commit, after rustfmt) (includes five new tests:
match passes; altered bytes fail naming both tags; a post-build ISA edit fails; no tag means no check; and
`build_tag_matches_the_baked_file_for_every_module`, an end-to-end check of this build's own eight artefacts).
`cargo clippy -p visionclaw-gpu --lib --tests -- -D warnings` clean (no diagnostics); `rustfmt --check` clean on `ptx_loader.rs` and `build.rs` (`cargo fmt --all --check` reports 280 pre-existing diffs elsewhere, none in these files). `verified_commit` is the last code commit; a docs-only commit follows it.

**Status stays `partial`.** Still outstanding from the acceptance condition: exercising representative kernels
on the intended (older-ISA) driver with rollback, and the loader's modification-time scan for non-baked paths.

## Note — 2026-12-23 (one embedded copy removed)

The close-out above lists `gpu_semantic_analyzer.rs` as a load that bypasses the identity check, because it
`include_str!`d git-ignored files from `src/utils/ptx/`. That also stopped a clean clone compiling. It now loads
through `ptx_loader`, so no PTX is embedded in the binary. The other bypasses are unchanged.

## Note — 2026-12-23 (a stale copy is refused by its settings size)

A trial server ran from an image whose `/app/src/utils/ptx` held an August PTX with a 172-byte `c_params`. The
loader accepted it, because outside the build tree nothing but well-formedness was checked. `validate_module_ptx`
in `ptx_loader.rs` now requires the force kernels' `c_params` to be `SIM_PARAMS_BYTES` (212), wherever the file came
from, including a path the operator names. A refused file is logged and named in the error. The content tag is still
checked only for the baked file: the production `cuda-ptx` stage compiles with other flags, so its tag differs by
design. A stale copy with the right settings size but older kernels is therefore still not detected.

## Amendment — 2026-12-26 (a GPU build that cannot compile stops)

The PTX fallback in the Decision covers PTX only. The three files the server links (`thrust_sort.cu`,
`pagerank.cu`, `gpu_connected_components.cu`) had a second fallback this record did not describe: when `nvcc`
failed, `build.rs` linked C functions that did nothing, so sorting and PageRank did no work and no error said so.
That fallback is deleted. The build now stops, naming the file, `nvcc`'s own message and the settings to check.

The loader no longer runs `nvcc`, and no longer searches old build folders by modification time. The first looked
in a folder that holds no CUDA source, the second in one that does not exist in this workspace, so neither found
anything. The runtime `nvcc` bypass and the modification-time scan named in the 2026-10-31 close-out are gone.
The ISA rewrite, the PTX fallback, the validation and the identity check are unchanged.

Test: `crates/visionclaw-gpu/tests/gpu_build_fails_loudly.rs` runs the real `build.rs` and `ptx_loader.rs` with a
fake `nvcc`.

Checked at `ef9e23e50` by reading the diff of the two changed files (`build.rs`, `ptx_loader.rs`) against the clauses of
the 2026-12-26 check below. They hold, except that no PTX is compiled at run time any more, so the clause that such PTX
is not checked for its settings size no longer applies. Both points under **Differs** stand.

## Amendment — 2026-12-28 (nvcc is required; there is no PTX fallback)

This replaces the fallback in the Decision, the second paragraph of Consequences about it, and the parts of the
earlier amendments that say the PTX fallback stands.

`build.rs` compiles every kernel with `nvcc`. A missing `nvcc` stops the build as a failing one does, naming the
file and the settings to check (CUDA toolkit on `PATH`, `NVCC_CCBIN`, `CUDA_PATH`). No PTX from another build
stands in, so `PtxProvenance` is gone and every line of the build manifest says `provenance=compiled`. The field
stays because Codescape reads the manifest, skips a line without it and requires that value (ADR-2143 I7). A GPU
is not needed to build.

The production image has no compile stage of its own. Its builder runs `cargo build`, so the PTX it ships is the
PTX `build.rs` compiled, rewritten and validated, copied to `/app/ptx` and installed at `IMAGE_PTX_DIR`
(`/app/src/utils/ptx`). The loader looks in three places in this order: the path baked in at build time, the
operator's override variable, then `IMAGE_PTX_DIR`.

The server still cannot be built on a machine without the CUDA toolkit, with or without its `gpu` feature: `cust`
and `cudarc` are not optional dependencies, and `cust_raw`'s build script stops when it finds no CUDA. Whether such
a build is wanted is open with the owner.

Test: `crates/visionclaw-gpu/tests/gpu_build_fails_loudly.rs`.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 9 clauses hold, 2 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Without `nvcc` the build stops at the native objects (`build.rs:342`), and a clean checkout has no compiled kernels to fall back on. (VC-BUILD-WITHOUT-NVCC) **Settled at `fcd6fa059`:** there is no fallback, as the amendment of 2026-12-28 decides.
- The production image compiles the kernels in a stage of its own, past the checks of `build.rs`. (VC-BUILD-WITHOUT-NVCC) **Settled at `fcd6fa059`:** the image ships the PTX that `build.rs` compiled and checked (`Dockerfile.production:128-130`, `:197`).

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- build.rs rewrites each PTX it builds or takes as a fallback to .version 9.0 if above 9.0; 9.0 and below is unchanged (`crates/visionclaw-gpu/build.rs:218-237`, `crates/visionclaw-gpu/src/ptx_policy.rs:35`)
- In the PTX phase, a missing nvcc and a failing nvcc both consult the fallback paths, differing only in the diagnosis (`crates/visionclaw-gpu/build.rs:157-193`, `ptx_policy.rs:75-90`)
- In build.rs, if neither compilation nor a fallback yields PTX, the build panics (`crates/visionclaw-gpu/build.rs:195-204`)
- build.rs output must pass structural validation; required symbols are checked for visionclaw_unified only (`crates/visionclaw-gpu/build.rs:244-256`, `ptx_policy.rs:262`)
- Amended: the host compiler is NVCC_CCBIN, then CUDAHOSTCXX, then fixed paths; CUDA -I is added for PTX and object steps (`crates/visionclaw-gpu/src/nvcc_toolchain.rs:38-72`, `build.rs:337-340`)
- Amended: a baked PTX whose content tag differs is refused with no fall-through; a missing baked file is not checked (`crates/visionclaw-gpu/src/ptx_loader.rs:445-455`, `build.rs:272`)
- Amended: a PTX identity mismatch stops GPU physics but not the server (`src/actors/gpu/force_compute_actor.rs:1174-1192`, `src/actors/gpu/gpu_resource_actor.rs:89-117`)
- Amended: unified PTX loaded from a file must declare a 212-byte c_params; PTX compiled at run time is not checked for it (`crates/visionclaw-gpu/src/ptx_loader.rs:361-373`)
- Amended: no PTX is embedded in the binary (by search)

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, no PTX fallback (`fcd6fa059`, `4c93863fd`).** `build.rs` runs `nvcc` for every kernel and stops on a missing or failing one; the ISA rewrite, the validation and the manifest remain, and each manifest line says `provenance=compiled`. `ptx_loader.rs` tries the baked path, the module's variable, then `IMAGE_PTX_DIR`, after the identity check, and still refuses a unified file whose `c_params` is not 212 bytes. That is what the amendment of 2026-12-28 says. The two clauses under **Holds** on the fallback paths, and on a panic when neither yields PTX, are replaced by it; the others hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** **Three claims in the Decision were re-checked against the code, and two were wrong — corrected inline above:** `NvccOutcome` (`ptx_policy.rs:59-70`) distinguishes `LaunchFailed` from `CompilerFailed`, but `needs_fallback()` at `:85-87` is `!matches!(self, NvccOutcome::Succeeded)` — **both** failure modes consult the fallback. The doc comment at `:55-57` states the reason explicitly: a missing toolchain is the case the fallback PTX was shipped for, so panicking there defeated its purpose. The old "panics before fallback" text is false at HEAD. The output gate is `validate_ptx` (`:262-293`), which rejects an empty file (`:263`) **and** checks directives and required symbols, returning a typed `PtxDefect` (`:159`). The closeout's "a fake compiler writing `NOT PTX` passed the non-empty gate" case is closed — noted in the module header at `:22`. This also closes the closeout's "invented two-digit minor exposes fixed-width splicing" finding, since the token is parsed into a `PtxVersion` instead of overwritten at a fixed width. **Status stays `partial`, correctly.** Everything above is host-side build policy. No CUDA compile, driver load or kernel execution ran, so "exercise representative kernels on the intended driver" is still outstanding.

**Earlier wording.** This entry replaced 7 sections on 2026-12-26; 1 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2030-ptx-isa-downgrade.md`; a pointer elsewhere in this record to a re-verification means that text.
