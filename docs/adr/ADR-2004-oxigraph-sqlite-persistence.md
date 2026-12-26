---
id: ADR-2004
title: Embedded Oxigraph plus per-writer SQLite owns canonical graph and local state
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [Cargo.toml, src/app_state.rs]
owner: jjohare
review_trigger: a scale requirement that exceeds a single-node embedded store, or any proposal to reintroduce a networked graph database
repo: visionclaw
domain: BASELINE-architecture
lineage: Distils legacy ADR-132 (Neo4j removal, Oxigraph+SQLite adoption; cutover 2026-05-20) and its ADR-101 versioning regime / ADR-098-100 IRI-provenance migrations.
---

# ADR-2004 — Embedded Oxigraph plus per-writer SQLite owns canonical graph and local state

## Context

The graph/ontology data needs SPARQL 1.1 and durable triples; the non-triple
state (settings, enrichment lifecycle, liveness, KPI) needs a single-writer
transactional store. A networked graph DB (Neo4j) added an operational
dependency, a second query dialect, and a cross-process consistency problem the
deployment does not need. Prior state carried both. Lineage: ADR-132 cutover
(2026-05-20), ADR-101 versioning, ADR-098-100 IRI-provenance migrations.

## Decision

The canonical graph/ontology store is **embedded Oxigraph** (RocksDB-backed,
SPARQL 1.1), opened exactly once at `data/oxigraph` and shared: the graph
repository is derived `from_store(...)` off the same handle the ontology
repository opens. The settings, enrichment, liveness and KPI state lives in **per-writer SQLite files** under
`DATA_DIR` (`settings`, `enrichment`, `liveness`, `kpi`.sqlite3), one file per
single-writer to keep migration and lock posture isolated. Neo4j and any
external or networked graph database are forbidden.

## Consequences

- The canonical graph and named local state stores are process-local and back up as files. This does not cover every optional session persistence path.
- The store is bound to one node: horizontal scale-out is foreclosed without a
  new ADR. Oxigraph/RocksDB has no PITR (see ADR-2017 for backup posture).
- Sharing one handle means a corrupt or locked store takes down both
  repositories together — accepted for a single-operator deployment.

## Verification

`Cargo.toml:80` pins `oxigraph = { version = "0.4" }`; no `neo4rs` dependency
anywhere (the only match is a comment asserting its absence). `src/app_state.rs`
opens `OxigraphOntologyRepository::open(&oxigraph_path)` (~:451) and derives
`OxigraphGraphRepository::from_store(...)` (~:456). The four SQLite files are
opened under `data_dir` at ~:459 (settings), ~:472 (enrichment), ~:487
(liveness), plus the KPI store. Verified at `e0f8cd896`.

## Closeout extension — 2026-09-04

**Work package:** CP-01 / CP-06 / CP-08. **Owner:** existing owner above. Dependencies are
CP-01 revision/ownership mapping and the relevant corpus or authority contract.

**Current evidence:** Source confirms AppState opens one Oxigraph handle and shares it between ontology and graph repositories, plus separate SQLite files. This verifies storage composition, not a cross-store transaction or consistent serving generation.

See [runtime analysis](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/visionclaw-data-runtime.md),
[source hashes](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/visionclaw-data-snapshot.json)
and [backup receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/visionclaw-backup-probe.json).
Source was inspected at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`. Earlier verification at `4fed5663dfbc0940c6b19a175dfcc8a9c67f2ab8`
remains historical evidence; this annex does not claim a new deployed activation
or complete verification of every older assertion.

**Acceptance still required:** Record per-store commit points, actor reload/generation identity and a restore manifest. Test startup failures and restart against separately restored stores; do not infer consistency from the shared Oxigraph handle.

### Re-verification 2026-09-05 (ADR-2004)

Re-checked at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4` after `Cargo.toml` changed
since the previous `verified_commit` (`4fed5663`). `verified_paths` is emptied and
`verified_commit` set to current HEAD for this pass; **both must be restored at the
landing commit** (`verified_paths: [Cargo.toml, src/app_state.rs]` plus that
commit's SHA) so the staleness check regains its teeth.

Claim-by-claim against the Verification section above:

- **Oxigraph pin — line drift, claim holds.** The dependency is at
  **`Cargo.toml:82`**, not `:80`: `oxigraph = { version = "0.4" }`. The version
  constraint is unchanged.
- **No Neo4j — holds.** `grep -n "neo4rs" Cargo.toml` returns nothing; the only
  matches anywhere in the tree remain comments asserting its absence.
- **One shared Oxigraph handle — holds, with exact lines.** `src/app_state.rs:448`
  reads `DATA_DIR` (default `./data`), `:449` joins `oxigraph`, `:451` opens
  `OxigraphOntologyRepository::open(&oxigraph_path)`, and `:456` derives
  `OxigraphGraphRepository::from_store(oxigraph_store)` off that same handle. The
  Decision's "opened exactly once and shared" is exact at this commit.
- **Four per-writer SQLite files — holds; the KPI line is now recorded.** Under
  `data_dir`: `settings.sqlite3` path `:459`, `SqliteSettingsRepository::open`
  `:461`; `enrichment.sqlite3` `:472`, `SqliteEnrichmentRepository::open` `:474`;
  `liveness.sqlite3` `:487`, `SqliteCanaryRepository::open` `:489`; and the KPI
  store, previously cited only as "plus the KPI store", is `kpi.sqlite3` at
  **`:517`** with `SqliteKpiRepository::open` at **`:519`**.
- **New observation, relevant to the storage decision.** `Cargo.toml:250` sets
  `default = ["gpu", "ontology", "persistence-oxigraph", "solid-pod-embed"]`, and
  `persistence-oxigraph` (`:266`) is an empty marker feature — it gates nothing at
  this commit. The Oxigraph dependency and the open calls above are unconditional,
  so the feature name currently documents intent rather than enforcing a choice.
  A future alternative-substrate ADR must either wire this feature or delete it.

The 2026-09-04 closeout extension's limits are unaffected and are retained in full:
this re-verification confirms **storage composition only** — it establishes no
cross-store transaction, no actor reload/generation identity and no restore
correctness, and consistency must not be inferred from the shared handle.

**Re-confirmed after the 2026-09-05 remediation edits to `Cargo.toml`.** ADR-2066
removed the `quinn`/`rustls`/`rcgen` dependencies along with the unwired QUIC
transport server. Every citation above was re-read afterwards and all still land
on the claimed line: `Cargo.toml:82` `oxigraph = { version = "0.4" }`, `:250`
`default = ["gpu", "ontology", "persistence-oxigraph", "solid-pod-embed"]`, `:266`
`persistence-oxigraph = []`, and `src/app_state.rs:448/449/451/456` (`DATA_DIR`
read, `oxigraph` path join, `OxigraphOntologyRepository::open`,
`OxigraphGraphRepository::from_store`). `grep -n "neo4rs" Cargo.toml` remains
empty. The removed dependencies sat below the storage block, so no line shifted.
`node scripts/adr-index-gen.js docs/adr --check` → `ok: 72 ADR(s) valid`.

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

**Governed changes since `b00c28a0d`:** `Cargo.toml` (-24/+14) and
`src/app_state.rs` (-50/+38). **Neither touches the persistence substrate.** The
`Cargo.toml` delta drops `quinn`/`rustls`/`rcgen` (direct deps only of the dead
`QuicTransportServer` removed under ADR-2066) and retires the `physics-v2`
feature (ADR-2055); the `app_state.rs` delta removes the standalone
`ShortestPathActor`/`ConnectedComponentsActor` pair under ADR-2053. The
persistence substrate is untouched by both.

**Substrate confirmed at HEAD, with the `~` citations made exact:**

| Claim | Cited | Actual at HEAD |
|---|---|---|
| `oxigraph = { version = "0.4" }` | `Cargo.toml:80` | **`Cargo.toml:82`** |
| Store opened once | `~:451` | `OxigraphOntologyRepository::open(&oxigraph_path)` at `src/app_state.rs:449`, path built at `:447` |
| Graph repo derived off the same handle | `~:456` | `OxigraphGraphRepository::from_store(oxigraph_store)` at `:454` |
| settings.sqlite3 | `~:459` | `:457` |
| enrichment.sqlite3 | `~:472` | `:470` (isolation rationale at `:469`) |
| liveness.sqlite3 | `~:487` | `:485` |
| kpi.sqlite3 | "plus the KPI store" | `:515` |

The one-handle-shared-by-both-repositories property — and therefore the accepted
consequence that a corrupt store takes both down together — is intact: `:454`
still derives the graph repository `from_store` the ontology repository opened at
`:449`.

**Neo4j still absent.** `grep -rn neo4rs --include=*.toml --include=*.rs`
(excluding `target/`) returns exactly one hit, and it is the negative assertion
in a comment: `crates/visionclaw-contracts/Cargo.toml:19` — "this crate … pulls
no actix, no neo4rs". No dependency, no client, no connection string.

**Commands run:** `git diff --stat b00c28a0d..HEAD -- Cargo.toml src/app_state.rs`
plus the full patches; `grep -n 'oxigraph|neo4rs|neo4j' Cargo.toml`; `grep -n`
over `app_state.rs` for the repository constructors and the four `.sqlite3`
paths; `grep -rn neo4rs` across the tree.

## Landing re-verification — 2026-09-06 (2cf222406)

Governed paths changed in the Wave 3 landing commit: src/app_state.rs: `validate_security_env_vars` made `pub(crate)` so AgentMonitorActor reuses it (ADR-2094); no persistence, Oxigraph or SQLite path changed. Decision unaffected; `verified_commit` moved to the landing commit. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.

## Estate audit — 2026-09-07

The default graph/local-state decision remains accepted. `Cargo.toml:253` exposes the non-default `redis` feature, and `src/services/nostr_service.rs:149-187,245-299` configures Redis, restores sessions and persists them with SETEX when that feature is enabled. Redis is not a networked graph database, so its presence does not undo the Oxigraph decision. It does invalidate the universal claim that all non-triple persistence is SQLite. No Redis deployment was observed in this audit. Backup, erasure and release-profile inventories must include session Redis if enabled. See [VC-A11](../../../VisionFlow/docs/estate-review/2026-09-07-visionclaw-audit.md).

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `2cf222406`:** `Cargo.toml` gained a
`[profile.dev-runtime]` (inherits `release`, `debug-assertions` and
`overflow-checks` on) and `src/app_state.rs` changed two doc comments
(Kokoro → PocketTts in the local speech-stack description).

**Decision unaffected.** Neither touches persistence. At HEAD `Cargo.toml` still
declares `oxigraph = "0.4"`, `rusqlite = "0.31"` (bundled) and
`tokio-rusqlite = "0.5"`, and `persistence-oxigraph` is still in the default
feature set; the `app_state.rs` edits are comment-only and the store wiring they
sit beside is unchanged. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `Cargo.toml` swapped the workspace member `crates/vault-migrate` for `crates/vault-core` + `crates/vault` and renamed the `sync_local`/`sync_github` bins to one `sync_corpus`; `src/app_state.rs` now builds the sync service over a `CorpusSource` (ADR-2114) instead of the GitHub API directly.

**Decision unaffected.** Neither touches persistence: `oxigraph = "0.4"`, `rusqlite = "0.31"` (bundled) and the `persistence-oxigraph` default feature are unchanged, and the `app_state.rs` edit is upstream of the store (which corpus is read), not the store itself. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at 853c4a069 (Sovereign Corpus landing)

**Governed changes since `a32abac57`:** `Cargo.toml` adds the root dependency `vault-core = { path = "crates/vault-core" }` (ADR-2113: ingest parses pages and the relation vocabulary through the same crate `vault` builds from). **Decision unaffected.** No persistence dependency, feature or store path changed; Oxigraph remains the canonical store. `verified_commit` moved to the landing commit. Gates at that commit: vault 294 + vault-core 111 + golden parity 15/15; server lib 1,444; corpus_local_sync 4, vault_gate_test 18, jsonld_validator_test 3; client tsc clean; fmt and clippy -D warnings clean on the crates.

## Re-verification — 2026-10-03 at fdcbc9120fda25fd93fdaee744d68d2c00713d6b

`1d3e14a30` and `fdcbc9120` change `Cargo.toml`: solid-pod-rs and its siblings move to `=0.5.0-alpha.12` with feature `mrc20`, and `nostr-bbs-core` is patched to nostr-rust-forum `b73ec8c` (ADR-2111, S4 amendment). No oxigraph, rusqlite or persistence feature changed, and `src/app_state.rs` is untouched. The decision holds unchanged.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`1e55daebb` drops the `[patch.crates-io]` git override for `nostr-bbs-core` from `Cargo.toml` in favour of the crates.io `=1.0.0-beta.13` pin. That changes no storage dependency. In `780eb3edb`, `src/app_state.rs` changes only the decision-projection client's key lookup (`:1362-1368`, now `load_panel_secret`). Oxigraph and the per-writer SQLite wiring are untouched. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `Cargo.toml` adds the workspace member `crates/visionclaw-memory-cloud` (pure logic, no server-layer dependency), root dependencies `tokio-postgres 0.7.18`, `deadpool-postgres 0.14.2` and the new crate, and a `[profile.dev.package.visionclaw-memory-cloud] opt-level = 3` override. Line citations into `Cargo.toml` after line 15 shift by +1, after line 128 by +8 and after line 310 by +14. **Decision unaffected.** Oxigraph, SQLite and their features are untouched; the new Postgres client is a read-only consumer of the external RuVector store, not a graph or local-state store. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/app_state.rs`: three field-wise `Default` impls become derives; the SSSP map uses `SharedNodeSssp`; `format!` without arguments becomes `to_string()`; `fetch_update` is renamed `try_update`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `Cargo.toml`: adds `subtle = "2.6.1"` as a direct dependency for the constant-time `X-Agent-Key` comparison (`utils::agent_key`).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/app_state.rs` changes only how the saved physics settings reach the GPU: boot sends `SetPhysicsSettingsSource` carrying the existing SQLite settings repository (`:1022`) and pushes them through `physics_restore::push_physics` (`:1078`); `get_gpu_compute_addr` refreshes a cached `ForceComputeActor` address that a supervisor restart left stale. Oxigraph is still opened once at `data/oxigraph` (`:425-427`), and the graph repository is still derived `from_store` off the same handle (`:431-432`). No store was added and no SQLite file was split or merged. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 adds the path dependency `visionclaw-tri-layout` to the root `Cargo.toml`. No store, persistence or SQLite/Oxigraph code changed. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`src/app_state.rs` changes only log text and comments: the boot physics logs name `axis_compression_z` instead of the retired `graph_separation_x`. Persistence is unchanged. Decision holds. Citations at 31bc3d3a1: `src/app_state.rs:715`, `:725` (boot log lines).

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/app_state.rs` changes one log line: the ACSP client now says its relay is set rather than claiming a connection (`:1343`). Persistence is unchanged. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

HOLDS. The governed diff since `bb76e75bd` (`git diff bb76e75bd..HEAD -- Cargo.toml src/app_state.rs`) touches no storage dependency, feature or open call: the `Cargo.toml` hunks are the Codescape/wire/workspace additions and `src/app_state.rs` drops only comments about the post-sync reload. Fresh anchors:
- `Cargo.toml:91` `oxigraph = { version = "0.4" }`; `:92-93` `rusqlite 0.31` (bundled) and `tokio-rusqlite 0.5`; default features `:274` still include `persistence-oxigraph`, which is still an empty marker (`:290`). The optional `redis` dependency is `:96`, feature `:277`.
- No `neo4rs`/`neo4j` dependency anywhere; the only live hit is the negative comment at `crates/visionclaw-contracts/Cargo.toml:19`.
- `src/app_state.rs:431-439`: `DATA_DIR` (default `./data`), `data/oxigraph` opened once by `OxigraphOntologyRepository::open` (`:434`), and the graph repository derived `from_store` off the same handle (`:439`). Per-writer files: `settings.sqlite3` `:442-444`, `enrichment.sqlite3` `:455-457`, `liveness.sqlite3` `:470-472`, `kpi.sqlite3` `:500-502`; the combined log line is `:536`.

## Re-checked at 8e380aad3 (2026-10-20)

Governed change since 2107637d6: `Cargo.toml` solid-pod-rs crates 0.5.0-alpha.13 → alpha.17 (db7ea58de), a dependency version bump unrelated to persistence. Decision intact.

Re-verified 2026-10-30 at c75004696: the root `Cargo.toml` gains the workspace member and path dependency `visionclaw-jev` and its dev-dependency (the opt-in Jev option, ADR-2148). No oxigraph, rusqlite, redis or persistence feature changed. Anchors at HEAD: `oxigraph` `Cargo.toml:92`, `rusqlite` `:93`, `redis` `:97`, `default` features `:278`, `persistence-oxigraph` `:294`; no `neo4rs`. The decision holds.

Re-verified 2026-10-30 at 17e3cdda0: `Cargo.toml` changed only in `[profile.dev-runtime]` (ADR-2156); persistence dependencies unchanged, claim holds.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `src/app_state.rs` gains the layout-mode migration at the physics load (it reads the stored `quality_gates` row and writes the migrated `physics` row back once, ADR-2140 item 1). No Oxigraph handle, repository constructor, `DATA_DIR` or `.sqlite3` path changed, so the substrate this record decides is untouched. **Decision unaffected.** Re-run: `git diff --stat 75b72416b 93302275e -- src/app_state.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Scoped re-verification — 2026-11-01, ADR-2168

The manifest adds only the optional shared compiler dependency and its default feature. Oxigraph/SQLite dependencies, persistence features and AppState store wiring are unchanged.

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

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` changes `src/app_state.rs` only in wiring: the CQRS `get_bots_graph_data` handler is removed (its store is deleted), and the `AgentBeamActor` address is now kept and handed to the graph supervisor (`SetAgentBeamAddr`) so swarm rosters reach the real-agent feed (ADR-2142 amendment). Nothing this record decides is touched. The decision holds unchanged.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `15acb9219` are additive: `Cargo.toml`: a workspace member and path dependency for `crates/visionclaw-splat`; no profile, feature or other dependency changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 15acb9219..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `src/app_state.rs` (`6b811f7a1`): `get_api_keys` now reads the `NostrService` user record that the POST writes, through `get_nostr_user`, instead of messaging `ProtectedSettingsActor`. No Oxigraph, SQLite or `Cargo.toml` line moved. **Decision unaffected:** persistence adapters and features are as recorded.

Re-run: `git diff 5c94c3cbd..81e711267 -- Cargo.toml src/app_state.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..de4ee9e3a`, the last hunk whitespace-only): `src/app_state.rs` opens one more SQLite store (`shares.sqlite3`, graph shares) and no longer builds the `node_sssp` map or `ProtectedSettingsActor`; `Cargo.toml` drops the fastwebsockets/postcard/hyper networking deps of the deleted `FastWebSocketServer`. The embedded Oxigraph open and its sharing are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `809a859aa`: `src/app_state.rs` (`57ba04beb`, `f284c2953`, `dffbeceba`, the shared Whelk engine) adds two in-memory fields:
- `ontology_view_reasoner` (`:297`), the ADR-2184 Q1 per-caller view reasoner;
- `ontology_inference_engine` (`:301`), one `WhelkInferenceEngine` shared by the sync and the ontology-agent routes.

At start-up it is loaded from the Oxigraph store (`load_shared_inference`, `:573`, non-fatal on failure). Neither field is a store: both hold derived state rebuilt from Oxigraph. No database, persistence backend or `Cargo.toml` dependency changed. **Decision unaffected.** Re-run: `git diff 809a859aa..7bd25427e -- Cargo.toml src/app_state.rs`. Checked by reading that diff; no test was re-run for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The dependency-only Cargo changes move nostr-bbs-core to beta.19 and Solid to alpha.21. AppState removes the retired ontology pipeline and adds the ADR-2192 ontology-strength migration: it archives the old quality-gate row before persisting the migrated physics document. Oxigraph is still opened once and shared (`src/app_state.rs:409-414`); settings, enrichment, liveness and KPI remain separate SQLite files (`:417`, `:430`, `:445`, `:475`). The existing graph-share store is separate too (`:484`). This confirms storage composition; it does not establish a cross-store transaction or repeat restore acceptance.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. No Oxigraph, rusqlite or persistence crate moves, and `src/app_state.rs` is unchanged. Decision intact.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). The persistence decision is unchanged; ADR-2103 now records the backup tool built on this branch. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `Cargo.toml` gains the path dependency `visionclaw-backup = { path = "crates/visionclaw-backup" }` and a comment line (two lines, after the `visionclaw-ontology` entry); `Cargo.lock` gains one dependency line for the root package and no registry package. Line numbers after `:57` of `Cargo.toml` move down by two. The decision (Oxigraph plus SQLite, no networked graph database) is unchanged; the `oxigraph` pin is still `{ version = "0.4" }`, now at `Cargo.toml:99`, and no graph-database dependency was added. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 5db8ccf30..b188b0397 -- Cargo.toml src/app_state.rs`). **The driver versions this record names are out of date.** `b188b0397` (RUSTSEC-2026-0459) moves `rusqlite` from 0.31 to **0.43** (still `bundled`) and `tokio-rusqlite` from 0.5 to **0.10** (`Cargo.toml:100-101`); the Verification and 2026-11 notes above that cite `rusqlite = "0.31"`, `tokio-rusqlite = "0.5"` and `Cargo.toml:92-93` were true at their dates and are not rewritten. The change is mechanical: `Connection::call` closures gained an explicit `-> rusqlite::Result<_>`, and each adapter's `map_db_err` became generic over `Display`. No persistence claim moves: the dual-store split, the SQLite adapters' statements and the `persistence-oxigraph` default feature are unchanged (the `sqlite_*_repository.rs` diffs are signature-only). `app_state.rs` gains the `graph_readiness` boot gate (`GraphReadiness`, created before the supervisor starts), which touches no store wiring. Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since b188b0397: `src/app_state.rs` loses the `EventBus` and the file-backed `EventStore` (`event_bus`, `event_store` fields, the handler registration block and the `EVENT_STORE_PATH` read; CD-F1, CD-F2). Neither touched the Oxigraph or SQLite adapters, the graph repository wiring or `Cargo.toml`. Re-run: `git diff b188b0397..745a46f12 -- Cargo.toml src/app_state.rs`. **Decision unaffected.**

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff 745a46f12..66326c866` over the governed paths). Governed changes since `745a46f12`: `Cargo.toml` (dependency bumps (`validator` 0.20, `utoipa` 6, `utoipa-swagger-ui` 10, `lru` 0.16.3, the four `solid-pod-rs` crates to 0.5.0-alpha.26, `horned-functional` removed), `shared-corpus-layout` in the default features, and the workspace members listed there.) and `src/app_state.rs` (the read-only ADR-2219 boot guard: it calls `corpus_history::legacy_forms` and logs; it writes nothing and touches neither the Oxigraph nor the SQLite wiring). Claims re-checked: `oxigraph = { version = "0.4" }` is at `Cargo.toml:99` (it was `:82`; the line numbers above are historical); `grep -n neo4rs Cargo.toml` finds nothing; `rusqlite = 0.43` and `tokio-rusqlite = 0.10` at `:100-101`; the default features (`:275`) still include `persistence-oxigraph`. The decision holds.

## Re-verification — 2026-12-04 (`462deb34b`)

Re-verified at `462deb34b` (`git diff 66326c866..462deb34b -- src/app_state.rs`, with `Cargo.toml` unchanged in this change). The only governed change is the ADR-2219 boot-guard comment and log text in `AppState::new`, which now names the earlier temporal forms the guard finds; the block is shorter by none and longer by none, so no cited line moved, and nothing about how the Oxigraph store or the SQLite databases are opened changed. The decision and the claims above stand.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `Cargo.toml` bumps `nostr-bbs-core` from 1.0.0-beta.19 to 1.0.0-beta.23 (`Cargo.lock` changes that crate only). Oxigraph, SQLite and the persistence features are untouched. The decision holds.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/app_state.rs` now builds the MCP monitor and Management API clients only when `MCP_HOST` / `MANAGEMENT_API_HOST` are set (`6a498d9a7`); `MANAGEMENT_API_KEY` is validated whenever the Management API is configured, and the `JWT_SECRET` check runs either way. Storage wiring is unchanged. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `Cargo.toml` adds a direct `nostr = 0.43.1` dependency (default features off; `std`, `nip44`, `nip46`) to switch on NIP-46 in the version `nostr-sdk` 0.43 already locks; `Cargo.lock` gains only an edge from `nostr` 0.43.1 to the already-present `aes`. `src/app_state.rs` opens one more per-writer SQLite file, `data/headset-signer.sqlite3` (the headset signer pairing store, mode 0600), as an optional field. Oxigraph and the existing stores are untouched. The decision holds.

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/app_state.rs` (`0bbc64d99`): the `BotsClient` boot poll is not started when no MCP server is configured (VCS-02, one MCP resolver).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `Cargo.toml` names `async-wsocket` and `tokio-tungstenite` 0.26 as direct dependencies of the server, for the headset relay connection (ADR-2233). Both were already locked through `nostr-sdk`, so no crate or version is new. **The decision holds.**

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `Cargo.toml` turns on `actix-web`'s `experimental-introspection` feature for tests only (a dev-dependency; no version or lock change). `src/app_state.rs` is unchanged, and so is how the store is built. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `2eceab354..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `Cargo.toml`: two direct dependencies nostr-sdk already locked (`async-wsocket`, `tokio-tungstenite` 0.26, for pinned signer relays) and a test-only actix feature that lists routes. No member, profile or feature default changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `Cargo.toml` adds a direct `rustix = "1.1"` (feature `fs`) dependency, already in the lock file through other crates, for the page exchange of `vault apply`. The stores, their files and their single writers are untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `Cargo.toml`: a direct `rustix` dependency (feature `fs`), already in the lock file, for the page exchange of `vault apply`.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`:

- `Cargo.toml`: unused dependencies go, among them `ordered-float`, `notify` and three pod crates. `oxigraph = "0.4"` stays and `neo4rs` is still absent.
- `src/app_state.rs`: the degraded reason becomes a shared type, and the graph supervisor is given it and the client coordinator. The store is still opened once and `from_store` still shares the handle.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the change.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Start-up no longer reads the whole graph twice to log a node count, and the store is flushed after each sync. The one store, opened once, and the per-writer SQLite files are as decided.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`Cargo.toml` gains `rmp-serde`, for the speech recogniser's wire. No store or its dependencies change.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server crate's tests gave 2,735 passed, 0 failed, 90 ignored.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The only change to `Cargo.toml` since is the comment on `secp256k1`, which now names what still uses it (the proposal spine); no dependency, feature or profile changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/app_state.rs`: the sync service is told where the markdown mirror lies (ADR-2040). No store is opened or closed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`87127a9fb`, main with #131 and #133)

Main merged; the cited code is unchanged in substance.

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f1241563`, main with #130)

Main merged; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/app_state.rs` builds the sync service through `GitHubSyncService::for_server`. The stores are opened, shared and closed as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`d349432f3`, merge with main after #129)

The merge joins two sides that were each verified above. In `src/app_state.rs` main adds who pinned which page, in memory, and this branch builds the sync service through `for_server`. No store is opened or closed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/app_state.rs` loads the names of unpublished pages from the settings database before anything is served; the database has one more table for them (ADR-2040). Stores and their places are the same. Errors of the first sync are counted in the log and named at debug level.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/app_state.rs` drops three graph query handlers that nothing called (constraints, equilibrium, shortest paths). No store is opened, flushed or closed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/app_state.rs` they touch different places, and no store is opened or closed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`app_state.rs` no longer builds three query handlers that could only answer with defaults (ADR-2267). The stores and what lies in them are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`app_state.rs`: before the start replaces a physics row the simulation refuses, the row as it was goes to an archive key in the same SQLite store. Which store owns what is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`app_state.rs`: the start reads the physics row through one function in `physics_restore.rs`, which archives any row it replaces in the same SQLite store. Which store owns what is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 6 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

27 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- The canonical graph/ontology store is embedded Oxigraph (RocksDB-backed, SPARQL 1.1) (`Cargo.toml:97`, `Cargo.toml:347-348`)
- Oxigraph is opened exactly once at data/oxigraph and shared; the graph repository is from_store off the ontology repository's handle (`src/app_state.rs:428-435`, `src/bin/load_ontology.rs:62-66`)
- Settings, enrichment, liveness and KPI state lives in SQLite files under DATA_DIR (four named files) (`src/app_state.rs:455`, `settings.sqlite3`)
- One file per single writer, to keep migration and lock posture isolated (`settings.sqlite3`, `src/app_state.rs:457`)
- Neo4j and any external or networked graph database are forbidden (`docker-compose.unified.yml`, `Cargo.toml:14`)
- 2026-09-07 estate-audit note: Redis session persistence is an optional, non-default exception to 'non-triple state is SQLite' (`Cargo.toml:102`, `src/services/nostr_service.rs:6`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/app_state.rs` changed in one place: the ontology actor is no longer given the address of the GPU manager, which it used only for the message described in ADR-2192. The clauses on the stores rest on other lines of this file (one Oxigraph handle, one SQLite file per writer), were read again and hold.

## The estate's libraries, 2026-12-26 at `868a4db1a`

`Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. The stores and their versions are untouched. The clauses hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`src/app_state.rs` lost the unused place for the constraint actor. No store, file or opening changed. The clauses hold.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. `app_state.rs` holds what sends a spoken task and what reads results from the forum. The store is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

`app_state.rs`: the actor that answers spoken requests about the interface no longer gets the task orchestrator, and two log lines about the voice loop are gone (ADR-2262, decision 15). The store is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`Cargo.toml` gains `unicode-security` (with `unicode-script`) and the `v7` feature of `uuid`. Storage is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

Three unused voice modules are deleted (ADR-2238). `app_state.rs` loses their fields. The canary store keeps the rows and fires of their two canaries; `LivenessHarness` no longer lists them.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`Cargo.toml` adds the crate `unicode-security` and the `v7` feature of `uuid`; the Oxigraph version and its patch are the same. `src/app_state.rs` loses the fields of the deleted voice modules and gains the two parts that send spoken tasks and read agents' results, neither of which opens a store or a file. Oxigraph is still opened once and shared, and each SQLite file is opened where it was. The clauses hold.
