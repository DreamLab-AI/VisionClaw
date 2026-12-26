---
id: ADR-2008
title: The development image recompiles the Rust backend on container start
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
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

### Re-verification 2026-09-05 (ADR-2086)

Verification ran on the **uncommitted working tree** above SHA
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`; `verified_paths` is emptied because
the tree is uncommitted and the staleness gate cannot bind paths to a commit that
does not yet contain them. Both must be restored at the landing commit.

All claims above still hold, with one line-number correction:

- `scripts/dev-entrypoint.sh:103` guards on `SKIP_RUST_REBUILD` (`!= "true"`),
  `:108` runs `cargo build --release --features gpu,dev-auth`, `:113` `exit 1`s on
  failure, `:119` logs the skip path. Unchanged.
- `docker-compose.unified.yml:52` `target: development` and `:55`
  `BUILD_TARGET: ${BUILD_TARGET:-development}`. Unchanged.
- The production stage's `BUILD_TARGET: production` has moved from `:157` to
  **`:178`**.
- The closeout's note that the normal supervisor path goes through
  `scripts/rust-backend-wrapper.sh` is confirmed: it builds with
  `cargo build --release --features "$BUILD_FEATURES"` at `:70` and `:79`, i.e.
  the feature set is a variable rather than the literal in `dev-entrypoint.sh`.

**Security consequence, now gated.** `dev-entrypoint.sh:108` produces a
`--release` binary carrying `dev-auth`, which is precisely the hazard ADR-2037
names: `src/main.rs:169` compiles `enforce_release_env_hygiene()` to a no-op stub
under `#[cfg(any(debug_assertions, feature = "dev-auth"))]`, so such a binary
ships the boot-abort disabled. This ADR's dev-loop decision is unchanged and
remains correct for the dev image; ADR-2086 adds the CI assertion that stops a
`dev-auth`-featured binary being built for production.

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

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `1ad881cab`:** `scripts/dev-entrypoint.sh` (-24 net)
no longer inlines its own `cargo build --release --features gpu,dev-auth`; it
backgrounds `/app/scripts/rust-backend-wrapper.sh`, so both entry modes share
one development build identity, input stamp, binary name and failure handling.
`docker-compose.unified.yml` changed only the dev service's
`VISIONCLAW_DEV_MODE` default (`:-0` → `:-1`, ADR-2108).

**Decision unaffected, and better served.** The dev image still recompiles the
backend on start; the recompile simply moved into the shared wrapper, which is
where the `dev-auth` feature now lives. ADR-2037's CI gate was updated in the
same period to accept the feature on either file, so the positive control still
fires. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `docker-compose.unified.yml` gained the ADR-2114 corpus-source environment (`CORPUS_SOURCE`, `VAULT_ROOT`, `VAULT_BASE_PATHS`), a read-only `agent-workspace:/vault` mount and the external volume declaration. `scripts/dev-entrypoint.sh` is unchanged.

**Decision unaffected.** The dev image still recompiles on start via `rust-backend-wrapper.sh`; the compose change is runtime configuration for what the recompiled binary reads, not how it is built. `verified_commit` moved to the CI-repair commit.

**Governed changes since `b39b1a626`:** `docker-compose.unified.yml` moved the `cloudflared` service from the `production`/`prod` profiles to its own `tunnel` profile (host ADR-2119). The `visionclaw` dev service is untouched.

**Decision unaffected.** Nothing in how the dev image builds or recompiles changed. `verified_commit` moved to `920401379`.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `docker-compose.unified.yml` adds `RUVECTOR_PG_CONNINFO` (empty default) and five `MEMORY_CLOUD_*` variables to the `visionclaw` and `visionclaw-production` environment blocks, after `FORUM_RELAY_URL`; no other key, profile, port, volume or build argument changes. **Decision unaffected.** The dev image's recompile-on-start behaviour is unchanged. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `docker-compose.unified.yml` adds `MEMORY_CLOUD_QUERY_PER_MINUTE: ${MEMORY_CLOUD_QUERY_PER_MINUTE:-30}` to the visionclaw (after line 135) and visionclaw-production (after line 253) environment blocks; nothing else changes. Dev-image recompilation is unaffected. The decision holds.

## Amendment — 2026-10-07 at a9d587976: root files arrive through `.dev-inputs/`, never a single-file mount

**Defect.** The dev service bind-mounted six single host files, `Cargo.lock` read-write. A single-file mount pins the host inode at container start; git replaces files with new inodes, so after a merge the container kept the old `Cargo.toml` while the directory-mounted `src/` showed new code, and the wrapper failed with `error[E0432]: unresolved import subtle`. Only a stop/start re-resolved it. The container could also write a `Cargo.lock` the host never saw.

**Change.** The host publishes exactly seven root files (the six plus `client/postcss.config.cjs`) into the gitignored `.dev-inputs/` with a `.stamp` holding `source_sha`, `source_dirty` and the set's digest (`scripts/lib/dev-inputs.sh --publish`: content-compared, copy-then-rename, stamp last). `launch.sh` publishes on `up`, `restart`, `build` and the new `redeploy dev`; `.githooks/post-checkout`, `post-merge` and `post-rewrite` republish in a checkout that already has `.dev-inputs/`. Compose mounts only that directory, read-only. In the container the same script installs the files into `/app` only when the digest matches the stamp: at boot, before every build in the wrapper, and every 2 s from the supervisord program `dev-inputs-sync` for Vite. The wrapper refuses to build without a verified stamp, logs `Building from published inputs: source_sha=…`, builds `--locked`, and stops with the remedy instead of `cargo clean` on a lock mismatch. Copies, not symlinks: Vite 6.4.1 resolves a symlinked `vite.config.ts` to its realpath, moving `__dirname` and the `@` alias out of `/app/client` (measured; cargo keeps the link path). `BUILD_INPUT_PRUNE_DIRS` gains `.dev-inputs`.

**Not mounted, and why.** The checkout root (it holds `.env`, `.env.prod`, `GH`, `cth.env`); host `client/` (it holds `client/.env`, and would shadow the image's `node_modules`); `.git` (`config` can hold credentials, and a worktree's `.git` is a file). The container therefore cannot compare the stamp with the host's HEAD; the stamp's `source_sha` in the backend log is the operator's check, and `redeploy` always republishes first.

**Deploy path.** `./scripts/launch.sh redeploy dev` publishes, then runs `supervisorctl -c /app/supervisord.dev.conf restart rust-backend` in the running container; it refuses, naming `up dev`, when the compose config drifted. `up` on a running container with newer build inputs now redeploys instead of stopping and starting the container. Pre-existing defect fixed alongside: `up` against a running healthy container never applied compose changes. Both app services carry `visionclaw.compose-hash` (sha256 of the service's resolved `docker compose config`, computed with the label empty), and `up` recreates on mismatch. `needs_recompile` reads this record's build-input inventory and counts a redeploy since start.

**Verification.** `bash scripts/tests/test-dev-inputs.sh`: 83 pass; against the parent's compose file the mount checks fail. `SECRETS_ROOT=<main checkout>` runs the secret scan over the real checkout's mount sources (clean). `python3 scripts/tests/test_dev_launcher.py`: 2 pass (8 consecutive runs). `cargo test -p visionclaw-integration-tests --test dev_build_inputs` 18/18 and `--test prod_ingress` 9/9. No container operation ran. Activation needs a recreate for the new mounts and label (`launch.sh up dev` does it); `LIVE=1 bash scripts/tests/test-dev-inputs.sh` then checks the running container read-only.

## Re-verification — 2026-10-08 at 67086c29e

`docker-compose.unified.yml` changed only in the memory-cloud sample default
(`MEMORY_CLOUD_SAMPLE` 6000 → 30000, ADR-2133 amendment; `docker-compose.unified.yml:136`, `:275`). Nothing
this decision governs moved, so it holds as written.

## Re-checked at b4a175412 (2026-10-19)

HOLDS. The two Verification-section anchors above (`dev-entrypoint.sh` running `cargo build --release --features gpu,dev-auth`) were superseded by the 2026-09-07 and 2026-09-21 sections and are stale as written; the Decision text is accurate. Current anchors:
- `scripts/rust-backend-wrapper.sh:42` `BUILD_FEATURES` defaults to `gpu,ontology,dev-auth`; `:66` runs `cargo build --locked --profile dev-runtime --features "$BUILD_FEATURES"`; `:82` gates the whole rebuild on `SKIP_RUST_REBUILD != true`; a missing or unverified published input stamp and a lock mismatch both `exit 1` (`:73`, `:93`); the skip path is logged at `:130`.
- `scripts/dev-entrypoint.sh:104` backgrounds the same wrapper; it no longer builds inline.
- `Cargo.toml:321-324` `[profile.dev-runtime]` inherits `release` with `debug-assertions = true` and `overflow-checks = true`.
- `docker-compose.unified.yml:59` `target: development`, `:62` `BUILD_TARGET: ${BUILD_TARGET:-development}`; production is a distinct `Dockerfile.production` build with `BUILD_TARGET: production` (`:240`); the `.dev-inputs` mount is `:165-166`; the `visionclaw.compose-hash` label is `:54` and `:233`.
- Deploy path: `scripts/launch.sh` publishes `.dev-inputs` (`:631-640`) and `redeploy dev` restarts only `rust-backend` (`:667-700`); production refuses it (`:683`).
- `scripts/lib/build-inputs.sh:35` prunes `.dev-inputs`; the supervisord program `dev-inputs-sync` is `supervisord.dev.conf:21`.
The governed diff since `67086c29e` is the opt-in `codescape` compose service and profile (separate image target, volumes and port, `docker-compose.unified.yml:439-`), the `VAULT_BASE_PATHS` default and the `CODESCAPE=1` branch in `launch.sh:259-275`. None changes how the `visionclaw` dev service builds the backend. Not exercised: no container operation ran (read-only verification).

Re-verified 2026-10-30 at c75004696: `docker-compose.unified.yml` gains the shared System One environment block and the Codescape estate mounts (ADR-2148 amendment, ADR-2143), and `scripts/launch.sh` gains the sidecar selection menu (`--sidecars=`, `--no-prompt`). The dev image recompile path is untouched. Anchors at HEAD: `target: development` `docker-compose.unified.yml:80`, `BUILD_TARGET` default `:83`, `.dev-inputs` mount `:186-187`, production `BUILD_TARGET: production` `:261`; `launch.sh` publishes `.dev-inputs` at `:640-648`, `redeploy_backend` `:679-683` and `redeploy_environment` (production refusal) `:690-692`. The `CODESCAPE=1` branch cited in the older Codescape note is now internal: `select_sidecars` exports it (`launch.sh:1508`) and an operator-set value has no effect. The decision holds.

Re-verified 2026-10-30 at 17e3cdda0: `scripts/rust-backend-wrapper.sh` retry now cleans only the root package (`cargo clean --profile dev-runtime -p visionclaw-server`) instead of a full `cargo clean` — ADR-2156 amendment; the failure/retry path and build stamp handling are otherwise unchanged.

Re-verified 2026-11-16 at 9450923f9: the only change to this record's governed paths since its previous stamp is the cloud-judge default (`*_JEV_ALLOW_CLOUD` 1 to 0, ADR-2148 owner ruling) in `docker-compose.unified.yml` and `env.example`. This record makes no claim about that setting, so its decision and evidence are unaffected.


## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. The development build target and the recompile-on-start path are untouched. Decision intact.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default reversed to `:-0` (the `:-1` the 2026-09-21 entry above records, ADR-2108, is superseded by ADR-2039) and ports 3001/4000 bound to `${VISIONCLAW_BIND:-127.0.0.1}`; this record makes no claim about it.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff c143ef890..a33927b16 -- docker-compose.unified.yml scripts/launch.sh` (commits `fbb46da25`, `e067fac18`, plus the workspace/speech launcher work in the same range). Governed changes: (1) `docker-compose.unified.yml` drops the dev `visionclaw` service's `agentbox/schema` read-only bind mount and its comment (`include_str!` now reads the in-tree `src/uri/federation-kinds.json`, ADR-2021), so the dev source mounts are `src`, `crates`, `docs`, `client/*` only; the same range repoints the `codescape` estate scene from `agentbox` to `stratum-extensions` and binds the `loom` port to `${LOOM_BIND:-127.0.0.1}`. (2) `scripts/launch.sh` loses the agent-container restart/rebuild commands (`--with-agent` now exits 64), gains `--with-workspace`, speech-engine and decision-route checks (`start_speech_engines`, `check_decision_route`, both no-ops under their `external` defaults) and a `loom` profile in the dev case. None of this touches how the dev image builds the backend. Anchors at `a33927b16`: `target: development` `docker-compose.unified.yml:86`, `BUILD_TARGET: ${BUILD_TARGET:-development}` `:89`, `.dev-inputs` read-only bind with `create_host_path: false` `:207-208`, `visionclaw.compose-hash` labels `:81` and `:266`, production `BUILD_TARGET: production` `:273`; `scripts/launch.sh` `sync_dev_inputs` `:661`, called from `start_environment` `:863`, `redeploy_backend` `:695-701`, `redeploy_environment` with its production refusal `:706-710`. Unchanged in the range (empty `git diff --stat`): `scripts/rust-backend-wrapper.sh` (`BUILD_FEATURES` default `:42`, `cargo build --locked --profile dev-runtime` `:66`, `SKIP_RUST_REBUILD` gate `:82`, `exit 1` on failure `:73`, `:93`, `:130`), `scripts/dev-entrypoint.sh:104` (backgrounds the wrapper), `scripts/lib/dev-inputs.sh`; `Cargo.toml:327-330` `[profile.dev-runtime]` still inherits `release` with `debug-assertions` and `overflow-checks`. One ungoverned change bears on the input inventory: `scripts/lib/build-inputs.sh` now lists `federation-kinds.json` in `BUILD_INPUT_NAME_GLOBS`, so the embedded contract, now under the mounted `src/`, triggers a rebuild like any other source file; `Cargo.toml` otherwise only bumps dependency versions. The decision holds. Read from the diff and source only; no build, container or launcher run. `STRATUM_*` and workspace paths in `launch.sh` reference `stratum/...` files that are not tracked at `a33927b16` (`git ls-tree` shows no `stratum/` directory); they are opt-in and do not affect the dev build path. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose now gives a signed-in key with no stored role the Viewer role by default (ADR-2245). Nothing this record governs changed. Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 8 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

1 earlier section above said that the decision holds without recording a check of each clause; it says so now, and what it tells of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- `SKIP_RUST_REBUILD=true` selects a binary that the development image does not contain, so the wrapper stops. (VC-BUILD-INPUTS-EMBEDDED)
- The list of build inputs leaves out files compiled in with `include_str!`: `data/relations.yaml`, `shapes/*.shacl.ttl`, `migrations/sparql/*.rups`. A change to one of them alone does not rebuild. (VC-BUILD-INPUTS-EMBEDDED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Production pre-compiles in the image build.

**Holds**

- Both development entry paths use scripts/rust-backend-wrapper.sh. (`supervisord.dev.conf`, `/app/scripts/rust-backend-wrapper.sh`)
- The wrapper builds with cargo --profile dev-runtime and features gpu,ontology,dev-auth. (`scripts/rust-backend-wrapper.sh:42`)
- dev-runtime inherits release and enables debug assertions and overflow checks. (`Cargo.toml:309-315`)
- The binary and build stamp are separate from release outputs. (`scripts/rust-backend-wrapper.sh:39`)
- Production does not recompile on start. (`scripts/production-startup.sh`, `prod-entrypoint.sh`)
- A broken tree fails loudly and does not run an old binary. (`scripts/rust-backend-wrapper.sh:124`)
- 2026-10-07: root build files are published to .dev-inputs, verified and installed at boot, before each build and by a watcher; only the directory is mounted, read-only. (`scripts/lib/dev-inputs.sh`, `docker-compose.unified.yml:206-211`)
- launch.sh publishes on build, start, restart and redeploy; git hooks republish; redeploy refuses prod and compose drift. (`scripts/launch.sh:464`, `scripts/tests/test-dev-inputs.sh`)
