---
id: ADR-2008
title: The development image recompiles the Rust backend on container start
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 70cf0ba0abf46cfd9ced866a3980637f7f272b8f
verified_paths: [scripts/dev-entrypoint.sh, docker-compose.unified.yml, scripts/rust-backend-wrapper.sh, scripts/lib/dev-inputs.sh, scripts/launch.sh]
owner: jjohare
review_trigger: a dev-loop turnaround that makes on-start compilation intolerable, or a move to pre-baked dev binaries by default
repo: visionclaw
domain: BASELINE-architecture
lineage: No dedicated legacy ADR; distils the dev/prod build-path divergence (project_dev_prod_build_sync.md).
---

# ADR-2008 — The development image recompiles the Rust backend on container start

## Context

The project mount is a host bind-mount: developers edit source on the host and
expect changes to take effect without an image rebuild. A pre-baked binary in
the image would silently run stale code against edited source. The dev and prod
build paths therefore diverge deliberately. Lineage: the dev/prod build-path
divergence note (`project_dev_prod_build_sync.md`).

## Decision

Both development entrypoints use `scripts/rust-backend-wrapper.sh`, which builds
`cargo build --profile dev-runtime --features gpu,ontology,dev-auth`. The
`dev-runtime` profile inherits release optimisation and explicitly enables debug
assertions and overflow checks. Its binary and build stamp are separate from
release outputs. See the closeout extension for input coverage and failure handling. The pre-baked binary is opt-in via
`SKIP_RUST_REBUILD=true`. Production pre-compiles in the image build and does not
recompile on start.

## Consequences

- Edit-on-host, restart-container is the dev loop; no `docker build` per change.
- Container start pays an optimised development compile (minutes) unless
  `SKIP_RUST_REBUILD=true` — the cost of never running stale code by accident.
- A broken tree fails the container loudly at boot instead of masking the error
  behind an old binary.

## Verification

`scripts/dev-entrypoint.sh` guards the rebuild on `SKIP_RUST_REBUILD` (~:103),
runs `cargo build --release --features gpu,dev-auth` (~:108) and `exit 1`s on
failure (~:113). `docker-compose.unified.yml` sets `target: development` (:52)
and `BUILD_TARGET: ${BUILD_TARGET:-development}` (:55), with the production stage
distinct (`BUILD_TARGET: production`, :157). Verified at `e0f8cd896`.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with development/build/GPU maintainers. Implementation is partial; historical live activation is retained. The normal supervisor path invokes rust-backend-wrapper.sh, whose timestamp heuristic can skip Cargo without SKIP_RUST_REBUILD. Its build uses gpu,ontology,dev-auth and visionclaw-server. Three extracted decision fixtures show crate Rust edits trigger rebuilding, while crate CUDA and crate-manifest edits are missed. The older individual-service branch is not the default supervisor path.

**Acceptance condition:** Define authoritative startup/build-input handling; verify every source/config/toolchain/feature input, skip mode, failure/retry and selected-binary identity in the actual image. Reconcile the old path and inspect process readiness separately from compilation success. Reopen on wrapper, supervisor, mounts, build-input or toolchain changes. See [development review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/configuration-projection.md#development-restart-and-build-input-coverage), [probe](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-build-input-probe.json) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-docs-closeout.json). No build, clean, container or server operation ran.

## Acceptance progress — 2026-09-05

**Implemented.** The rebuild decision is extracted from
`scripts/rust-backend-wrapper.sh` into `scripts/lib/build-inputs.sh`, the single
authoritative build-input inventory, and the wrapper now sources it. Both
reproduced misses are closed: the old heuristic globbed `*.rs` under
`/app/src` + `/app/crates` but stat'd only the **root** `Cargo.toml`/`Cargo.lock`/
`build.rs`, and globbed `*.cu` under `/app/src` only, so a crate manifest, a
crate build script and a crate CUDA kernel all left a stale binary running.

The inventory covers `*.rs`, `*.cu`, `*.cuh`, `*.ptx`, every `Cargo.toml`,
`Cargo.lock`, `rust-toolchain*` and `.cargo/config.toml` under both roots, with
`target/`, `node_modules/`, `.git/` pruned. It also covers the build inputs no
timestamp can see: `build_env_signature` records the cargo feature set and the
`rerun-if-env-changed` variables both build scripts declare — notably
`CUDA_ARCH`, which the wrapper itself recomputes from `nvidia-smi` on every
start, so moving the image to a different GPU changes a real build input with no
file touched. The signature is written to a stamp after a successful build and
compared on the next start; the stamp is removed on a failed build. Rebuild is
the safe default for every unevaluable branch (missing binary, empty tree,
missing stamp, changed environment), and the mtime comparison is `<=` so a
same-second edit rebuilds.

**Tests.** `cargo test -p visionclaw-integration-tests --test dev_build_inputs`
— 18 passed, 0 failed. The three probe fixtures are executable rows: crate Rust
(rebuilds), crate CUDA (**was skipped**, now rebuilds), crate manifest (**was
skipped**, now rebuilds), plus crate build script, PTX, root inputs, the
CUDA_ARCH swap with no file edit, unset-vs-empty variables, missing stamp,
missing binary, empty tree, same-second edit, and negative cases proving
`target/`, `node_modules/` and docs are not build inputs.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2008-dev-build-inputs.txt`.

**Remains open.** No build, container or supervisor operation ran (CLAUDE.md
forbids docker builds in this container), so selected-binary identity in the
actual image, skip-mode behaviour under the real supervisor, failure/retry, and
the older individual-service branch remain unverified. Process readiness is
still not inspected separately from compilation success.


## Source closeout verification — 2026-09-07

Compose now forwards explicit profile intent and a default-off session compatibility flag. Source mounts and the recompilation entrypoint are unchanged. A release/dev-auth entrypoint is now refused by the boot guard; development must use a debug build as recorded in SECURITY-profiles.md. This is a required migration, not a claim that hosted dev images have been rebuilt.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## 2026-09-07 host startup correction

The host entered a roughly 20-second restart loop: the old development wrapper
built `release/dev-auth`, which ADR-2038 correctly refused before binding port
4000. Six profile findings were captured by following stderr across retries;
the wrapper had truncated that file on each launch.

Development now uses `dev-runtime` (debug assertions enabled); the production
profile assertion is unchanged. Supervisor retains and rotates stderr. The
individual-service entrypoint delegates to the same wrapper, removing its stale
`webxr` binary path. Input patterns are split into arrays before iteration so
`*.rs` cannot expand against `build.rs` in the caller's working directory.

Validation: 18 existing build-input tests pass when executed from the repository
root; two launcher tests cover initial build, unchanged restart, failed rebuild,
retained diagnostics and profile/entrypoint selection. A standalone Cargo probe
compiled using the actual profile values confirms `cfg!(debug_assertions)` is
true. Run `python3 scripts/tests/test_dev_launcher.py` for the launcher fixtures.
The full host backend rebuild and graph-delivery acceptance remain pending the
operator restart; these checks do not claim runtime recovery.

Restart with `./scripts/launch.sh up dev` from the updated host checkout, with
`SKIP_RUST_REBUILD` unset or false. A plain `docker restart` can retain the old
image-copied launcher. Expect a first build in `target/dev-runtime`.

## Amendment — 2026-10-07 at a9d587976: root files arrive through `.dev-inputs/`, never a single-file mount

**Defect.** The dev service bind-mounted six single host files, `Cargo.lock` read-write. A single-file mount pins the host inode at container start; git replaces files with new inodes, so after a merge the container kept the old `Cargo.toml` while the directory-mounted `src/` showed new code, and the wrapper failed with `error[E0432]: unresolved import subtle`. Only a stop/start re-resolved it. The container could also write a `Cargo.lock` the host never saw.

**Change.** The host publishes exactly seven root files (the six plus `client/postcss.config.cjs`) into the gitignored `.dev-inputs/` with a `.stamp` holding `source_sha`, `source_dirty` and the set's digest (`scripts/lib/dev-inputs.sh --publish`: content-compared, copy-then-rename, stamp last). `launch.sh` publishes on `up`, `restart`, `build` and the new `redeploy dev`; `.githooks/post-checkout`, `post-merge` and `post-rewrite` republish in a checkout that already has `.dev-inputs/`. Compose mounts only that directory, read-only. In the container the same script installs the files into `/app` only when the digest matches the stamp: at boot, before every build in the wrapper, and every 2 s from the supervisord program `dev-inputs-sync` for Vite. The wrapper refuses to build without a verified stamp, logs `Building from published inputs: source_sha=…`, builds `--locked`, and stops with the remedy instead of `cargo clean` on a lock mismatch. Copies, not symlinks: Vite 6.4.1 resolves a symlinked `vite.config.ts` to its realpath, moving `__dirname` and the `@` alias out of `/app/client` (measured; cargo keeps the link path). `BUILD_INPUT_PRUNE_DIRS` gains `.dev-inputs`.

**Not mounted, and why.** The checkout root (it holds `.env`, `.env.prod`, `GH`, `cth.env`); host `client/` (it holds `client/.env`, and would shadow the image's `node_modules`); `.git` (`config` can hold credentials, and a worktree's `.git` is a file). The container therefore cannot compare the stamp with the host's HEAD; the stamp's `source_sha` in the backend log is the operator's check, and `redeploy` always republishes first.

**Deploy path.** `./scripts/launch.sh redeploy dev` publishes, then runs `supervisorctl -c /app/supervisord.dev.conf restart rust-backend` in the running container; it refuses, naming `up dev`, when the compose config drifted. `up` on a running container with newer build inputs now redeploys instead of stopping and starting the container. Pre-existing defect fixed alongside: `up` against a running healthy container never applied compose changes. Both app services carry `visionclaw.compose-hash` (sha256 of the service's resolved `docker compose config`, computed with the label empty), and `up` recreates on mismatch. `needs_recompile` reads this record's build-input inventory and counts a redeploy since start.

**Verification.** `bash scripts/tests/test-dev-inputs.sh`: 83 pass; against the parent's compose file the mount checks fail. `SECRETS_ROOT=<main checkout>` runs the secret scan over the real checkout's mount sources (clean). `python3 scripts/tests/test_dev_launcher.py`: 2 pass (8 consecutive runs). `cargo test -p visionclaw-integration-tests --test dev_build_inputs` 18/18 and `--test prod_ingress` 9/9. No container operation ran. Activation needs a recreate for the new mounts and label (`launch.sh up dev` does it); `LIVE=1 bash scripts/tests/test-dev-inputs.sh` then checks the running container read-only.

## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. The development build target and the recompile-on-start path are untouched. Decision intact.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default reversed to `:-0` (the `:-1` the 2026-09-21 entry above records, ADR-2108, is superseded by ADR-2039) and ports 3001/4000 bound to `${VISIONCLAW_BIND:-127.0.0.1}`; this record makes no claim about it.

## Amendment — 2026-12-28 (skipping the rebuild runs the last build; embedded files count)

`SKIP_RUST_REBUILD=true` runs the binary the last build left in the target directory, which is where the
development image's builds go; the wrapper stops only when there is none. The inputs that force a rebuild include
the files the code embeds (`relations.yaml`, `*.shacl.ttl`, `*.rups`, `context-v1.jsonld`) and a change of CUDA
host compiler (`NVCC_CCBIN`, `CUDAHOSTCXX`). `crates/visionclaw-integration-tests/tests/dev_build_inputs.rs` fails
when an `include_str!` or `include_bytes!` names a file the inventory does not cover.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 8 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- `SKIP_RUST_REBUILD=true` selects a binary that the development image does not contain, so the wrapper stops. (VC-BUILD-INPUTS-EMBEDDED) **Settled at `d6d1b78a8`.**
- The list of build inputs leaves out files compiled in with `include_str!`: `data/relations.yaml`, `shapes/*.shacl.ttl`, `migrations/sparql/*.rups`. A change to one of them alone does not rebuild. (VC-BUILD-INPUTS-EMBEDDED) **Settled at `d6d1b78a8`.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Production pre-compiles in the image build.

**Holds**

- Both development entry paths use scripts/rust-backend-wrapper.sh. (`supervisord.dev.conf`, `/app/scripts/rust-backend-wrapper.sh`)
- The wrapper builds with cargo --profile dev-runtime and features gpu,ontology,dev-auth. (`scripts/rust-backend-wrapper.sh:42`)
- dev-runtime inherits release and enables debug assertions and overflow checks. (`Cargo.toml:309-315`)
- The binary and build stamp are separate from release outputs. (`scripts/rust-backend-wrapper.sh:39`)
- Production does not recompile on start. (`scripts/production-startup.sh`)
- A broken tree fails loudly and does not run an old binary. (`scripts/rust-backend-wrapper.sh:124`)
- 2026-10-07: root build files are published to .dev-inputs, verified and installed at boot, before each build and by a watcher; only the directory is mounted, read-only. (`scripts/lib/dev-inputs.sh`, `docker-compose.unified.yml:206-211`)
- launch.sh publishes on build, start, restart and redeploy; git hooks republish; redeploy refuses prod and compose drift. (`scripts/launch.sh:464`, `scripts/tests/test-dev-inputs.sh`)

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, a skipped rebuild and embedded files (read on 2026-12-28).** Both differences of 2026-12-26 are settled at `d6d1b78a8`: with `SKIP_RUST_REBUILD=true` the wrapper keeps `target/dev-runtime/visionclaw-server`, the last build's binary (`rust-backend-wrapper.sh:135`), and `scripts/lib/build-inputs.sh` now names `relations.yaml`, `*.shacl.ttl`, `*.rups` and `context-v1.jsonld`; the other `include_str!` of data files under `src/` and `crates/` found by search are in tests or are documentation. `launch.sh` gains two checks (a profile for production, a warning for a published development server) that touch neither publishing nor redeploy, and Compose changes no mount. `scripts/prod-entrypoint.sh` is deleted, so `production-startup.sh` is the only production start script and it does not compile. The clauses hold.
- **`e1739aa67`, comments no longer name Agentbox (read on 2026-12-28).** In `docker-compose.unified.yml` only comments changed: the note above the System One block, and four that named Agentbox. A YAML parser reads the same document before and after; `docker compose config` was not run. The `.dev-inputs` mount and the start-time build are untouched. The clauses hold; the points under **Differs** stand.
- **`3a22be55e`, one comment (read on 2026-12-30).** `docker-compose.unified.yml` alone changed among the cited files: in a comment on `DISTILL_BACKEND_URL`, a private network address became `<lan-host>`. No setting changed. The clauses hold as before.
- **`2e2e68f98`, where the Stratum extensions are (read on 2026-12-30).** `scripts/launch.sh` alone changed among the cited files: `STRATUM_EXTENSIONS_DIR` can name the checkout that decisions, speech, three sidecars and the two workspace build commands read from; without it that is `stratum/`, as before. In the launcher publishing the root build files, redeploy and its refusals did not change, though their lines moved by up to 10. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05.** **Security consequence, now gated.** `dev-entrypoint.sh:108` produces a `--release` binary carrying `dev-auth`, which is precisely the hazard ADR-2037 names: `src/main.rs:169` compiles `enforce_release_env_hygiene()` to a no-op stub under `#[cfg(any(debug_assertions, feature = "dev-auth"))]`, so such a binary ships the boot-abort disabled. This ADR's dev-loop decision is unchanged and remains correct for the dev image; ADR-2086 adds the CI assertion that stops a `dev-auth`-featured binary being built for production.
- **2026-10-19, `b4a175412`.** The two Verification-section anchors above (`dev-entrypoint.sh` running `cargo build --release --features gpu,dev-auth`) were superseded by the 2026-09-07 and 2026-09-21 sections and are stale as written; the Decision text is accurate. The `CODESCAPE=1` branch cited in the older Codescape note is now internal: `select_sidecars` exports it (`launch.sh:1508`) and an operator-set value has no effect.
- **2026-12-20, `94038d579`.** `STRATUM_*` and workspace paths in `launch.sh` reference `stratum/...` files that are not tracked at `a33927b16` (`git ls-tree` shows no `stratum/` directory); they are opt-in and do not affect the dev build path.

**Earlier wording.** This entry replaced 10 sections on 2026-12-26; 1 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2008-dev-image-recompiles.md`; a pointer elsewhere in this record to a re-verification means that text.
