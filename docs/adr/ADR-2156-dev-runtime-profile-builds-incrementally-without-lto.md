---
id: ADR-2156
title: The dev-runtime profile builds incrementally without cross-crate LTO
date: 2026-10-29
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 70cf0ba0abf46cfd9ced866a3980637f7f272b8f
verified_paths: [Cargo.toml, scripts/rust-backend-wrapper.sh, build.rs]
owner: jjohare
review_trigger: a runtime-performance regression traced to the dev-runtime profile, or a move to pre-baked dev binaries (ADR-2008)
repo: visionclaw
domain: BASELINE-architecture
lineage: Amends ADR-2008 (on-start recompilation), whose review trigger, "a dev-loop turnaround that makes on-start compilation intolerable", fired.
---

# ADR-2156 — The dev-runtime profile builds incrementally without cross-crate LTO

## Context
ADR-2008 recompiles the backend on container start. Its diff detection is correct: the 2026-10-29 start rebuilt only `visionclaw-server` and `visionclaw-jev`. But `[profile.dev-runtime]` inherited release's `lto = true` and `codegen-units = 1`. The root crate therefore ran a fat-LTO pass over every rlib on a single core, for more than 10 minutes, on a 72-core host. Meanwhile nginx answered `/api/*` with 502. The wrapper's failure path also ran a full `cargo clean`, so a plain compile error wiped every cached dependency. Supervisor's autorestart then repeated that cold build on each retry. The root `build.rs` declared `rerun-if-changed=.git/HEAD`. `.git` is not mounted in the container, and cargo treats a missing path as always changed.

## Decision
- `[profile.dev-runtime]` keeps `inherits = "release"`, `opt-level = 3`, `debug-assertions` and `overflow-checks`. It overrides `lto = "off"`, `codegen-units = 256` and `incremental = true`. `[profile.release]` is unchanged, so production artefacts still use fat LTO.
- On a build failure, `rust-backend-wrapper.sh` runs only `cargo clean --profile dev-runtime -p visionclaw-server` before its single retry. It never runs a full `cargo clean`.
- The root `build.rs` declares `.git/HEAD` as a rerun input only when the file exists.

## Consequences
- An edit to the root crate is compiled in parallel and incrementally, and the slow single-core LTO link is gone. Runtime speed stays close to release, because cross-crate inlining is the only optimisation given up. Benchmarks taken on the dev container are therefore no longer release-equivalent, so measure performance on a release build.
- Changing the profile invalidates the `dev-runtime` cache once. The first start after this change rebuilds every dependency.
- Incremental artefacts make `target/` larger. The `cargo-target-cache` volume holds them.

## Verification
- `python3 scripts/tests/test_dev_launcher.py` passes: profile identity, skip and failure paths.
- `bash scripts/tests/test-dev-inputs.sh` passes: 86 checks.
- `cargo metadata --no-deps` accepts the manifest.
- Activation is staged until a `./scripts/launch.sh redeploy dev` has timed a single-file rebuild.

Re-verified 2026-10-30 at 17e3cdda0: code committed at dd5be4d9e; `Cargo.toml:332-334` (`lto = "off"`, `codegen-units = 256`, `incremental = true`), `build.rs:38` and `scripts/rust-backend-wrapper.sh:124` match the decision.

## Close-out 2026-10-30

`staged → live`. `verified_commit` moves to `772039bd172027af034d64befacca1ebcf0bbc04`; the governed paths are unchanged.

**Profile at this commit.** `Cargo.toml:332-334` holds `lto = "off"`, `codegen-units = 256` and
`incremental = true`. `[profile.release]` keeps `lto = true` and `codegen-units = 1` (`:318-319`).

**The timed rebuild.** The running backend is `/app/target/dev-runtime/visionclaw-server`, with build stamp
`/app/target/.visionclaw-dev-runtime-build-stamp` dated 19:02. Its wrapper log reads:
`[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, then
`Rebuilding: build input newer than binary`, `Compiling visionclaw-xr-presence`, `visionclaw-adapters`,
`visionclaw-server`, and finally `` Finished `dev-runtime` profile [optimized] target(s) in 1m 00s ``. That was a three-crate
incremental rebuild after a merge, not the single-file edit the Verification section names. It still ends the
condition the record was written against: a fat-LTO single-core pass of more than 10 minutes.
No command was typed: the container's wrapper started this rebuild on boot, so the log above is the whole invocation
record. The single-file timing in Verification has not been run; `live` here means the profile is the one serving, not
that the measurement passed (qualified after the 2026-10-30 cross-vendor audit).

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. Only Cargo dependency version requirements changed: nostr-bbs-core beta.19 and Solid alpha.21. The dev-runtime/release profile tables, wrapper and build script are unchanged. The incremental/LTO decision holds; the historical live profile receipt remains dated and no new rebuild timing or deployment is claimed.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. No profile, `build.rs` or `scripts/rust-backend-wrapper.sh` change; the `dev-runtime` profile is untouched. The 2026-11-15 VisionClaw rebuild compiled `target/dev-runtime/visionclaw-server` with it. Decision intact.

## Amendment — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- Cargo.toml` is two lines, `rusqlite` 0.31 to 0.43 and `tokio-rusqlite` 0.5 to 0.10. The `[profile.dev]` settings and the incremental, no-LTO build this record decides are untouched. The dated note above that says the crate "reuses oxigraph 0.4.11 and rusqlite 0.31.0" described `Cargo.lock` at its date; the lock now holds `rusqlite 0.43.0`. Decision holds.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- [profile.dev-runtime] inherits release with opt-level 3, debug-assertions and overflow-checks (`Cargo.toml:309-312`, `scripts/rust-backend-wrapper.sh:45`)
- It overrides lto = "off", codegen-units = 256, incremental = true (`Cargo.toml:313-315`, `scripts/tests/test_dev_launcher.py:109-113`)
- [profile.release] is unchanged, so production artefacts still use fat LTO (`Cargo.toml:297-302`, `Dockerfile.production:126`)
- On a build failure the wrapper runs only cargo clean --profile dev-runtime -p visionclaw-server before its single retry (`scripts/rust-backend-wrapper.sh:109-133`)
- The wrapper never runs a full cargo clean (`rust-backend-wrapper.sh:124`, `test-dev-inputs.sh:215`)
- The root build.rs declares .git/HEAD as a rerun input only when the file exists (`build.rs:43-47`)
- Consequence: the cargo-target-cache volume holds the incremental artefacts (`docker-compose.unified.yml:222`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`868a4db1a`, the estate's libraries.** `Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. No profile changed. The clauses hold.
- **`d40acfde3`.** `Cargo.toml` adds the crate `unicode-security` and the `v7` feature of `uuid`. `[profile.release]` and `[profile.dev-runtime]` are the same, and neither the build wrapper nor `build.rs` changed. The clauses hold.
- **`7e3f4b48e`, the skip switch and the deleted production entrypoint (read 2026-12-28).** With `SKIP_RUST_REBUILD=true` the wrapper now runs the binary of the last dev-runtime build, not `$APP_ROOT/visionclaw-server`. The build, its single retry and the package-only clean are as they were. `scripts/prod-entrypoint.sh` is deleted; release artefacts are built with `--release` by `Dockerfile.production`, and the citation above now says so. The clauses hold.
- **`fe28a1783`, the candidate crate and identifier (read on 2026-12-28).** `Cargo.toml` adds one workspace member, `crates/visionclaw-candidate`. No profile changed, and neither the build wrapper nor `build.rs` did. The clauses hold.
- **`9bb6e66ef`, one dependency of the root package (read on 2026-12-29).** `Cargo.toml` makes `visionclaw-candidate`, a workspace member already, a dependency of the root package. No profile changed, and neither the build wrapper nor `build.rs` did. The clauses hold.
- **`70cf0ba0a`, one exclude less (read on 2026-12-30).** `Cargo.toml` no longer excludes `agentbox/crates/headroom-napi`, a path that left the tree with the agentbox submodule. Members, dependencies, features and profiles are the same, and so are the resolved packages. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-01.** The manifest adds only the shared compiler dependency/default feature. Dev-runtime/release profile tables, wrapper retry behaviour and build.rs are unchanged. No runtime rebuild timing or deployment was repeated.
- **2026-12-24, `1de00147b`.** **Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no build was timed.

**Earlier wording.** This entry replaced 23 sections on 2026-12-26; 8 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2156-dev-runtime-profile-builds-incrementally-without-lto.md`; a pointer elsewhere in this record to a re-verification means that text.
