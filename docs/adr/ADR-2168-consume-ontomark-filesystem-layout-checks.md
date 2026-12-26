---
id: ADR-2168
title: Consume Ontomark filesystem layout checks through crate features
date: 2026-11-01
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [Cargo.toml, Cargo.lock, crates/vault/Cargo.toml, crates/vault/src/main.rs, crates/vault/tests/shared_layout.rs, src/services/corpus_source/local.rs]
owner: jjohare
review_trigger: a layout or discovery change, Ontomark dependency upgrade, or producer cutover
repo: visionclaw
domain: VAULT-corpus-format
evidence_class: source+test
acceptance_boundary: registry crate, real vault CLI, actual-module tests and server cargo check; no server link, deployment or producer parity
amends: [ADR-2114, ADR-2137]
---

# ADR-2168 — Consume Ontomark filesystem layout checks through crate features

## Context

The estate audit reproduced ambiguous roots and different relative-path discovery
between corpus consumers. Ontomark owns the shared checks (ADR-OM-011). The operator
authorised owner-first implementation and crate consumption on 2026-11-01. This
adoption must preserve the producer migration's existing parity boundary.

## Decision

- `vault/shared-layout` and server `shared-corpus-layout` are default features.
  Each enables the registry dependency `ontomark-compile >=0.6.3,<0.7`, without
  its default reasoner feature. No cross-repository path dependency ships.
- `vault` shares canonical ancestor discovery and validates its estate layout,
  while retaining `vault-core` vocabulary parsing and the existing producer.
  A layout refusal exits 2 before build promotion.
- The local corpus source checks configured roots before listing: canonical roots
  must remain within the repository and cannot alias or contain each other.
  Missing optional halves remain skippable. Child symlinks are skipped, matching
  Ontomark's walk; prefixes and fetched files must stay within configured roots.
- Feature-off builds preserve the old path for compatibility comparisons. Root
  checks are configuration validation, not a defence against concurrent filesystem
  replacement. GitHub ingestion is outside this filesystem change.

## Consequences

Existing disjoint estate layouts keep page identity and output names. Invalid
layouts now fail before partial ingestion; linked child pages no longer ingest
with the feature enabled. The format contract moves to 3.0.0 because the default
reader rejects layouts previously accepted. No running service is redeployed by
this source change. Producer retirement, full required-key enforcement and the
other audit findings retain their separate acceptance gates.

## Verification

`crates/vault/tests/shared_layout.rs` exercises the actual binary's relative
ancestor discovery and refuses a linked-root build before promotion. Local source
unit tests cover aliases, nested roots, parent escapes, linked roots, child links,
cycles and out-of-root fetches alongside the existing missing-half and ordering
checks. The implementation receipt distinguishes CPU tests from full server/GPU
acceptance; source completion never implies runtime activation.

Verification receipt: [shared layout consumption](../evidence/2026-11-01-shared-layout-consumption.md).

## Scoped patch re-verification — 2026-11-01

Only the Ontomark compiler minimum and registry lock move from 0.6.2 to 0.6.3
in this record's governed paths through `efbd7f6f080df06ecb580254bddabcee59d4fbf8`.
The manifest feature graph and consumer implementation are unchanged. Registry
vault/core tests, strict Clippy, the actual local-module tests and the server
library compile check pass; prior runtime and activation limits remain.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `efbd7f6f0` are additive: `Cargo.lock`: the `visionclaw-splat` entry only; `Cargo.toml`: a workspace member and path dependency for `crates/visionclaw-splat`; no profile, feature or other dependency changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff efbd7f6f0..5c94c3cbd -- <governed path>`.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `Cargo.toml`/`Cargo.lock` drop the networking deps of the deleted `FastWebSocketServer`, and `corpus_source/local.rs` prunes with the shared `is_excluded_from_ingest` rule (ADR-2114 amendment). The shared-layout root checks are untouched. Not re-stamped: `local.rs` already changed before this branch. **Decision unaffected.**

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `809a859aa`: `crates/vault/src/main.rs` (`a5a265dd4`) lets a grouped `vault propose --dry-run` run without a signing key (`:455-461`, `:520-535`). The shared-layout code is untouched: the `LayoutError` refusal still exits 2 (`crates/vault/src/main.rs:323-329`), and `Layout::default().validate(&root)` (`:364-365`) is unchanged. **Decision unaffected.** Re-run: `git diff 809a859aa..7bd25427e -- <verified_paths>`. Checked by reading that diff; `shared_layout` was not re-run for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. Cargo manifests move nostr-bbs-core to beta.19 and Solid to alpha.21, with corresponding HTTP, compression and cryptography lock updates. Parsed Ontomark lock entries remain identical: ontomark-compile 0.6.3, ontomark-parse 0.1.3 and ontomark-ngg1 0.1.0, including their sources, checksums and dependency lists. The shared-layout feature declarations, CLI, local-source implementation and tests are unchanged. This source review preserves staged activation; the historical registry/CLI acceptance suite was not rerun.

## Re-verification — 2026-11-15

The lockfile adopts ontomark-parse 0.1.4 with serde for portable review metadata. The shared-layout compiler remains 0.6.3; layout ownership and the deployed filesystem contract are unchanged.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. The ontomark crates and `crates/vault` are unchanged in both `Cargo.toml` and `Cargo.lock`, as are `crates/vault/src/main.rs`, `crates/vault/tests/shared_layout.rs` and `src/services/corpus_source/local.rs`. Decision intact.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). The ontomark dependency and its feature set are unchanged. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `Cargo.toml` gains the path dependency `visionclaw-backup = { path = "crates/visionclaw-backup" }` and a comment line (two lines, after the `visionclaw-ontology` entry); `Cargo.lock` gains one dependency line for the root package and no registry package. Line numbers after `:57` of `Cargo.toml` move down by two. The ontomark dependency and its feature set are unchanged. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Amendment — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- Cargo.toml Cargo.lock`. `Cargo.toml` changes two lines (`rusqlite` 0.43, `tokio-rusqlite` 0.10); `Cargo.lock` moves `rusqlite` 0.31.0 to 0.43.0, `libsqlite3-sys` 0.28 to 0.40, `tokio-rusqlite` 0.5.1 to 0.10.0, drops `ahash`/`hashlink` 0.9 and adds `rsqlite-vfs`/`sqlite-wasm-rs`. The `ontomark-compile = 0.6.3` optional dependency and the `vault` layout checks this record decides are untouched. The 2026-11-16 note's "rusqlite 0.31.0" described the lock at its date. Decision holds.

Re-verified 2026-11-20 at 1f9e79db7: `git diff b188b0397..1f9e79db7 -- Cargo.lock`. Lockfile only: `openssl` 0.10.73 to 0.10.82, `openssl-sys` 0.9.109 to 0.9.118, `rustls` 0.23.31 to 0.23.46, `rustls-webpki` 0.103.4 to 0.103.17, `quinn-proto` 0.11.13 to 0.11.19, and a new `rand_pcg` 0.10.3 entry. No ontomark entry or feature set changes, so no claim in this record is affected.

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff 1f9e79db7..66326c866` over the governed paths). Governed changes since `1f9e79db7`: `Cargo.lock` and `Cargo.toml` (dependency bumps (`validator` 0.20, `utoipa` 6, `utoipa-swagger-ui` 10, `lru` 0.16.3, the four `solid-pod-rs` crates to 0.5.0-alpha.26, `horned-functional` removed), `shared-corpus-layout` in the default features, and the workspace members listed there.) and `crates/vault/src/main.rs` (`validate` and `gate` load the roster with `Roster::load` and call `validate_with`; the layout discovery and refusal code is untouched). Checked: `ontomark-compile` is still `0.6.3` in both manifests and the lock (`Cargo.lock:3999`); `shared-corpus-layout` is still the default feature; `crates/vault/tests/shared_layout.rs` passes (2 tests, in the `vault` suite run at this commit). `local.rs` and `crates/vault/Cargo.toml` have no diff. The decision holds.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `Cargo.toml`, `crates/vault/Cargo.toml` and `Cargo.lock` bump `nostr-bbs-core` from 1.0.0-beta.19 to 1.0.0-beta.23 (the lock changes that crate only). `ontomark-compile` and the `shared-corpus-layout` feature are unchanged. The decision holds; `cargo test -p vault` passes (351 unit tests plus the integration suites).

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `Cargo.toml` adds a direct `nostr = 0.43.1` dependency (default features off; `std`, `nip44`, `nip46`) to switch on NIP-46 in the version `nostr-sdk` 0.43 already locks; `Cargo.lock` gains only an edge from `nostr` 0.43.1 to the already-present `aes`. The Ontomark features are untouched. The decision holds.

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `Cargo.lock` and `crates/vault/Cargo.toml` change only by the optional `visionclaw-server` dependency of the new `apply` feature (no new external crate); `crates/vault/src/main.rs` gains the `apply` subcommand. The `shared-layout` feature and its Ontomark layout checks are untouched. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `Cargo.lock` and `crates/vault/Cargo.toml` add `env_logger` (already locked) as an optional dependency of the `apply` build; `crates/vault/src/main.rs` adds `vault verify`, which resolves the repository through the same `resolve_repo`, so the ontomark layout check still runs first. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-22 (`bd1b49b28`)

Governed change since `90bac7b14`: `Cargo.lock` gained one line, `visionclaw-adapters` as a development dependency of `visionclaw-backup` (ADR-2103's restore test). No ontomark version moved. The decision is unaffected.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `Cargo.lock` drops the unused `reqwest` of `visionclaw-ontology`. The ontomark crates are unchanged. **The decision holds.**

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `Cargo.toml` and `Cargo.lock` name `async-wsocket` and `tokio-tungstenite` 0.26 as direct dependencies of the server, for the headset relay connection (ADR-2233). Both were already locked through `nostr-sdk`, so no crate or version is new. The ontomark crates are unchanged. **The decision holds.**

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `Cargo.toml` turns on `actix-web`'s `experimental-introspection` feature for tests only (a dev-dependency; no version or lock change). `crates/vault/src/main.rs` gains the read-only `gaps` subcommand. It finds the repository through the same `resolve_repo`, so the Ontomark layout check still runs first. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `Cargo.lock` moves `ontomark-parse` 0.1.4 to 0.1.5 and drops `vault-core`'s `bech32` edge; `crates/vault/src/main.rs` changed one argument and `crates/vault/tests/shared_layout.rs` its fixture's vocabulary version (`1b98e6c6b`, `6cca64519`). The layout checks still come from ontomark's crate; `shared_layout` passes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `bd1b49b28..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `Cargo.lock`: `ontomark-parse` 0.1.4 to 0.1.5 and `bech32` no longer used by `vault-core`; `ontomark-compile` is unchanged.
- `Cargo.toml`: two direct dependencies nostr-sdk already locked (`async-wsocket`, `tokio-tungstenite` 0.26, for pinned signer relays) and a test-only actix feature that lists routes. No member, profile or feature default changed.
- `crates/vault/src/main.rs`: the read-only `vault gaps` command, and the visibility rules take the vocabulary itself. `certify`, `propose` and `apply` are unchanged.
- `crates/vault/tests/shared_layout.rs`: fixtures declare vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `Cargo.toml` adds a direct `rustix = "1.1"` (feature `fs`) dependency, already in the lock file through other crates, for the page exchange of `vault apply`; `crates/vault/Cargo.toml` adds `ontomark-parse` as a development dependency; `Cargo.lock` gains those two edges and no package; `vault verify` in `crates/vault/src/main.rs` loads the knowledge pages itself, so that one it cannot read does not stop it, from the repository root the same `resolve_repo` gives, so the layout check still runs first. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `Cargo.lock`: edges only, no new package: `rustix` for the server, `ontomark-parse` for the tests of `vault`; `visionclaw-backup` no longer links the adapters crate.
- `Cargo.toml`: a direct `rustix` dependency (feature `fs`), already in the lock file, for the page exchange of `vault apply`.
- `crates/vault/Cargo.toml`: `ontomark-parse` as a development dependency.
- `crates/vault/src/main.rs`: `vault verify` loads its own pages and reports `CONTENT UNPROVEN`; after the merge it takes the publication rule from the vocabulary itself. `vault gaps` stands beside it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `crates/vault/src/main.rs` changes `vault verify`'s verdicts and exit codes and one line `vault apply` prints. A layout refusal still exits 2; `vault verify` now also exits 2 for a page name the vault does not hold. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault/src/main.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

`crates/vault/src/main.rs` gains the read-only `vault gaps` command (`d048a030b`); nothing this record governs is altered. `Cargo.toml` adds the introspection feature of actix-web for tests only. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault/src/main.rs`: formatting only; comments only.
- `src/services/corpus_source/local.rs`: example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `Cargo.toml` and `crates/vault/Cargo.toml` drop unused dependencies, and `Cargo.lock` loses 65 packages with no version changed. `ontomark-compile`, both layout features and their defaults are unchanged. **The decision holds.**

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`Cargo.lock`: `visionclaw-xr-presence` uses `serde_json`, already locked, in its tests. The `ontomark-compile` entry is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`Cargo.toml` and `Cargo.lock` gain `rmp-serde` and what it needs. The `ontomark-compile` entry is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server crate's tests gave 2,735 passed, 0 failed, 90 ignored.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The only change to `Cargo.toml` since is the comment on `secp256k1`, which now names what still uses it (the proposal spine); no dependency, feature or profile changes. The `ontomark-compile` entry and `Cargo.lock` are unchanged by it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`8f76116aa`, with #132)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`Cargo.lock` names two crates that were in it already as dependencies of `visionclaw-domain`. The pinned ontomark revision is the same.

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/corpus_source/local.rs` gains `roster()`, which reads the attribution file. The layout checks are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0223abd74`, links in every text a reader gets)

`src/services/corpus_source/local.rs` also names the files that are no pages. It reads no text of them, and follows a link to a folder only within the vault. The checks of the configured roots and the page walk are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`local.rs` gains the reading of the roster. The layout checks are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 13 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

16 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- vault/shared-layout and server shared-corpus-layout are default features (`crates/vault/Cargo.toml:20-22`, `Cargo.toml:260-262`)
- Registry dependency ontomark-compile >=0.6.3,<0.7 without its default reasoner feature (`Cargo.toml:45`, `crates/vault/Cargo.toml:33`)
- No cross-repository path dependency ships (`Cargo.toml`, `/Cargo.toml`)
- vault shares canonical ancestor discovery and validates its estate layout (`crates/vault/src/main.rs:440-458`, `src/input/vocabulary.rs:507-523`)
- vault keeps vault-core vocabulary parsing and the existing producer (`crates/vault/src/main.rs:23`)
- A layout refusal exits 2 before build promotion (`crates/vault/src/main.rs:416-420`, `crates/vault/tests/shared_layout.rs`)
- The local source checks configured roots before listing: canonical, inside the repository, no alias, no containment (`src/services/corpus_source/local.rs`, `src/profile/layout.rs:140-165`)
- Missing optional halves remain skippable (`src/services/corpus_source/local.rs`)
- Child symlinks are skipped in the page walk (`src/services/corpus_source/local.rs:208-215`)
- Prefixes and fetched files must stay within the configured roots (`src/services/corpus_source/local.rs:94-111`)
- Feature-off builds preserve the old path (`src/services/corpus_source/local.rs:92-93`, `crates/vault/src/main.rs:433-439`)
- Root checks are configuration validation, not a defence against concurrent replacement; GitHub ingestion is outside (`layout.rs:180-189`, `docs/VAULT-corpus-format.md`)
- The format contract moves to 3.0.0 (`docs/VAULT-corpus-format.md:577`)

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault/src/main.rs` gained options for `vault propose` and a verdict for `vault verify`. The discovery of the layout and its refusal with exit code 2 are unchanged. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

`Cargo.lock` gains one edge, `vault-core` to `similar`, a crate it held already. The `ontomark-compile` entry, both layout features and the refusal with exit code 2 are unchanged. The clauses hold.

## The estate's libraries, 2026-12-26 at `868a4db1a`

`Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30; `Cargo.lock` follows with `ipnet`, which the pod library now asks for, and nothing else. `ontomark-compile` stays at 0.6.3 without its reasoner, and the two features are as they were. The clauses hold.

## Merged with the vault follow-ups, 2026-12-26 at `36170d76e`

The library versions met the checks of `vault apply` in a merge. The two libraries are used there for verifying events and for the request a proposal is signed into, and both do what they did except for refusing upper-case keys and signatures (read by the reviewer in the published sources too). The filesystem layout checks come from ontomark's crates, whose pins did not move. The clauses hold.

## Merged with the fifth read, 2026-12-26 at `a9a594029`

The library versions met the repairs after the fifth read. `Cargo.lock` differs from that branch by the two libraries, `ipnet` and `percent-encoding`, which they now ask for (the earlier note names only the first). The `ontomark-compile` entry is the same. The clauses hold.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. The ontomark checks are untouched; the vault's tests pass.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`Cargo.toml` gains `unicode-security` (with `unicode-script`) and the `v7` feature of `uuid`. The Ontomark dependency and its features are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`Cargo.toml` and `Cargo.lock` add `unicode-security` with `unicode-script`, and `uuid` gains its `v7` feature. `ontomark-compile` stays at 0.6.3 without its default features, both layout features are still on by default, and the code of the layout checks did not change. The clauses hold.
