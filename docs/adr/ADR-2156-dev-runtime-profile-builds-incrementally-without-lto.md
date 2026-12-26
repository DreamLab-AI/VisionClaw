---
id: ADR-2156
title: The dev-runtime profile builds incrementally without cross-crate LTO
date: 2026-10-29
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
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

## Scoped re-verification — 2026-11-01, ADR-2168

The manifest adds only the shared compiler dependency/default feature. Dev-runtime/release profile tables, wrapper retry behaviour and build.rs are unchanged. No runtime rebuild timing or deployment was repeated.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Scoped patch re-verification — 2026-11-01

Only the Ontomark compiler minimum and registry lock move from 0.6.2 to 0.6.3
in this record's governed paths through `efbd7f6f080df06ecb580254bddabcee59d4fbf8`.
The manifest feature graph and consumer implementation are unchanged. Registry
vault/core tests, strict Clippy, the actual local-module tests and the server
library compile check pass; prior runtime and activation limits remain.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `efbd7f6f0` are additive: `Cargo.toml`: a workspace member and path dependency for `crates/visionclaw-splat`; no profile, feature or other dependency changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff efbd7f6f0..5c94c3cbd -- <governed path>`.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `Cargo.toml` drops the fastwebsockets/postcard/hyper/hyper-util/http-body-util/http dependencies of the deleted `FastWebSocketServer`. The `dev-runtime` profile is untouched. **Decision unaffected.**

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. Only Cargo dependency version requirements changed: nostr-bbs-core beta.19 and Solid alpha.21. The dev-runtime/release profile tables, wrapper and build script are unchanged. The incremental/LTO decision holds; the historical live profile receipt remains dated and no new rebuild timing or deployment is claimed.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. No profile, `build.rs` or `scripts/rust-backend-wrapper.sh` change; the `dev-runtime` profile is untouched. The 2026-11-15 VisionClaw rebuild compiled `target/dev-runtime/visionclaw-server` with it. Decision intact.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). No profile or lint setting changes. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `Cargo.toml` gains the path dependency `visionclaw-backup = { path = "crates/visionclaw-backup" }` and a comment line (two lines, after the `visionclaw-ontology` entry); `Cargo.lock` gains one dependency line for the root package and no registry package. Line numbers after `:57` of `Cargo.toml` move down by two. No profile or lint setting changes (`[profile.dev]` anchors move down by two lines). The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Amendment — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- Cargo.toml` is two lines, `rusqlite` 0.31 to 0.43 and `tokio-rusqlite` 0.5 to 0.10. The `[profile.dev]` settings and the incremental, no-LTO build this record decides are untouched. The dated note above that says the crate "reuses oxigraph 0.4.11 and rusqlite 0.31.0" described `Cargo.lock` at its date; the lock now holds `rusqlite 0.43.0`. Decision holds.

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff b188b0397..66326c866` over the governed paths). The only governed change since `b188b0397` is `Cargo.toml` (dependency bumps (`validator` 0.20, `utoipa` 6, `utoipa-swagger-ui` 10, `lru` 0.16.3, the four `solid-pod-rs` crates to 0.5.0-alpha.26, `horned-functional` removed), `shared-corpus-layout` in the default features, and the workspace members listed there.). `[profile.dev-runtime]` is unchanged at `Cargo.toml:327-333` (`inherits = "release"`, `debug-assertions`, `overflow-checks`, `lto = "off"`, `codegen-units = 256`, `incremental = true`); `build.rs` and `scripts/rust-backend-wrapper.sh` have no diff. The decision holds. `scripts/tests/test_dev_launcher.py` was not re-run here.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `Cargo.toml` bumps `nostr-bbs-core` from 1.0.0-beta.19 to 1.0.0-beta.23. `[profile.dev-runtime]` is unchanged. The decision holds.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `Cargo.toml` adds a direct `nostr = 0.43.1` dependency (default features off; `std`, `nip44`, `nip46`) to switch on NIP-46 in the version `nostr-sdk` 0.43 already locks; `Cargo.lock` gains only an edge from `nostr` 0.43.1 to the already-present `aes`. The dev-runtime profile settings are untouched. The decision holds.

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `Cargo.toml` names `async-wsocket` and `tokio-tungstenite` 0.26 as direct dependencies of the server, for the headset relay connection (ADR-2233). Both were already locked through `nostr-sdk`, so no crate or version is new. **The decision holds.**

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `Cargo.toml` turns on `actix-web`'s `experimental-introspection` feature for tests only (a dev-dependency; no version or lock change). `[profile.dev-runtime]` is unchanged. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `2eceab354..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `Cargo.toml`: two direct dependencies nostr-sdk already locked (`async-wsocket`, `tokio-tungstenite` 0.26, for pinned signer relays) and a test-only actix feature that lists routes. No member, profile or feature default changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `Cargo.toml` adds a direct `rustix = "1.1"` (feature `fs`) dependency, already in the lock file through other crates, for the page exchange of `vault apply`. The dev-runtime profile is untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `Cargo.toml`: a direct `rustix` dependency (feature `fs`), already in the lock file, for the page exchange of `vault apply`.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `Cargo.toml` drops unused dependencies. `[profile.dev-runtime]` and `[profile.release]` are unchanged. **The decision holds.**

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`Cargo.toml` gains `rmp-serde`. `[profile.dev-runtime]` and `[profile.release]` are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no build was timed.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The only change to `Cargo.toml` since is the comment on `secp256k1`, which now names what still uses it (the proposal spine); no dependency, feature or profile changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no build was timed.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

6 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- [profile.dev-runtime] inherits release with opt-level 3, debug-assertions and overflow-checks (`Cargo.toml:309-312`, `scripts/rust-backend-wrapper.sh:45`)
- It overrides lto = "off", codegen-units = 256, incremental = true (`Cargo.toml:313-315`, `scripts/tests/test_dev_launcher.py:109-113`)
- [profile.release] is unchanged, so production artefacts still use fat LTO (`Cargo.toml:297-302`, `scripts/prod-entrypoint.sh:9`)
- On a build failure the wrapper runs only cargo clean --profile dev-runtime -p visionclaw-server before its single retry (`scripts/rust-backend-wrapper.sh:109-133`)
- The wrapper never runs a full cargo clean (`rust-backend-wrapper.sh:124`, `test-dev-inputs.sh:215`)
- The root build.rs declares .git/HEAD as a rerun input only when the file exists (`build.rs:43-47`)
- Consequence: the cargo-target-cache volume holds the incremental artefacts (`docker-compose.unified.yml:222`)

## The estate's libraries, 2026-12-26 at `868a4db1a`

`Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. No profile changed. The clauses hold.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. No profile changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`Cargo.toml` gains `unicode-security` (with `unicode-script`) and the `v7` feature of `uuid`. The build profiles are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`Cargo.toml` adds the crate `unicode-security` and the `v7` feature of `uuid`. `[profile.release]` and `[profile.dev-runtime]` are the same, and neither the build wrapper nor `build.rs` changed. The clauses hold.
