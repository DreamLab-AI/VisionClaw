---
id: ADR-2004
title: Embedded Oxigraph plus per-writer SQLite owns canonical graph and local state
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 296e0db94b756893fd812addcd0dc1e79383a13a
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

## Estate audit — 2026-09-07

The default graph/local-state decision remains accepted. `Cargo.toml:253` exposes the non-default `redis` feature, and `src/services/nostr_service.rs:149-187,245-299` configures Redis, restores sessions and persists them with SETEX when that feature is enabled. Redis is not a networked graph database, so its presence does not undo the Oxigraph decision. It does invalidate the universal claim that all non-triple persistence is SQLite. No Redis deployment was observed in this audit. Backup, erasure and release-profile inventories must include session Redis if enabled. See [VC-A11](../../../VisionFlow/docs/estate-review/2026-09-07-visionclaw-audit.md).

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `src/app_state.rs` gains the layout-mode migration at the physics load (it reads the stored `quality_gates` row and writes the migrated `physics` row back once, ADR-2140 item 1). No Oxigraph handle, repository constructor, `DATA_DIR` or `.sqlite3` path changed, so the substrate this record decides is untouched. **Decision unaffected.** Re-run: `git diff --stat 75b72416b 93302275e -- src/app_state.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The dependency-only Cargo changes move nostr-bbs-core to beta.19 and Solid to alpha.21. AppState removes the retired ontology pipeline and adds the ADR-2192 ontology-strength migration: it archives the old quality-gate row before persisting the migrated physics document. Oxigraph is still opened once and shared (`src/app_state.rs:409-414`); settings, enrichment, liveness and KPI remain separate SQLite files (`:417`, `:430`, `:445`, `:475`). The existing graph-share store is separate too (`:484`). This confirms storage composition; it does not establish a cross-store transaction or repeat restore acceptance.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. No Oxigraph, rusqlite or persistence crate moves, and `src/app_state.rs` is unchanged. Decision intact.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 5db8ccf30..b188b0397 -- Cargo.toml src/app_state.rs`). **The driver versions this record names are out of date.** `b188b0397` (RUSTSEC-2026-0459) moves `rusqlite` from 0.31 to **0.43** (still `bundled`) and `tokio-rusqlite` from 0.5 to **0.10** (`Cargo.toml:100-101`); the Verification and 2026-11 notes above that cite `rusqlite = "0.31"`, `tokio-rusqlite = "0.5"` and `Cargo.toml:92-93` were true at their dates and are not rewritten. The change is mechanical: `Connection::call` closures gained an explicit `-> rusqlite::Result<_>`, and each adapter's `map_db_err` became generic over `Display`. No persistence claim moves: the dual-store split, the SQLite adapters' statements and the `persistence-oxigraph` default feature are unchanged (the `sqlite_*_repository.rs` diffs are signature-only). `app_state.rs` gains the `graph_readiness` boot gate (`GraphReadiness`, created before the supervisor starts), which touches no store wiring. Decision holds.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 6 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- The canonical graph/ontology store is embedded Oxigraph (RocksDB-backed, SPARQL 1.1) (`Cargo.toml:97`, `Cargo.toml:347-348`)
- Oxigraph is opened exactly once at data/oxigraph and shared; the graph repository is from_store off the ontology repository's handle (`src/app_state.rs:428-435`, `src/bin/load_ontology.rs:62-66`)
- Settings, enrichment, liveness and KPI state lives in SQLite files under DATA_DIR (four named files) (`src/app_state.rs:455`, `settings.sqlite3`)
- One file per single writer, to keep migration and lock posture isolated (`settings.sqlite3`, `src/app_state.rs:457`)
- Neo4j and any external or networked graph database are forbidden (`docker-compose.unified.yml`, `Cargo.toml:14`)
- 2026-09-07 estate-audit note: Redis session persistence is an optional, non-default exception to 'non-triple state is SQLite' (`Cargo.toml:102`, `src/services/nostr_service.rs:6`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** `src/app_state.rs` changed in one place: the ontology actor is no longer given the address of the GPU manager, which it used only for the message described in ADR-2192. The clauses on the stores rest on other lines of this file (one Oxigraph handle, one SQLite file per writer), were read again and hold.
- **`868a4db1a`, the estate's libraries.** `Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. The stores and their versions are untouched. The clauses hold.
- **`d244bb982`, one writer for the constraints on the card.** `src/app_state.rs` lost the unused place for the constraint actor. No store, file or opening changed. The clauses hold.
- **`d40acfde3`.** `Cargo.toml` adds the crate `unicode-security` and the `v7` feature of `uuid`; the Oxigraph version and its patch are the same. `src/app_state.rs` loses the fields of the deleted voice modules and gains the two parts that send spoken tasks and read agents' results, neither of which opens a store or a file. Oxigraph is still opened once and shared, and each SQLite file is opened where it was. The clauses hold.
- **`7e3f4b48e`, discovery and monitor wiring removed (read 2026-12-28).** `src/app_state.rs` drops the multi-MCP discovery service, the MCP client of the agent monitor and an auto-balance query handler, and puts a time limit on fetching the force actor. No store, file or opening changed: Oxigraph is still opened once and shared, with one SQLite file per writer. The clauses hold.
- **`fe28a1783`, the candidate crate and identifier (read on 2026-12-28).** `Cargo.toml` adds one workspace member, `crates/visionclaw-candidate`, and no dependency of the root package. The Oxigraph version and patch, the SQLite crates and `src/app_state.rs` are unchanged. The clauses hold.
- **`9bb6e66ef`, the candidate store (read on 2026-12-29).** `Cargo.toml` makes `visionclaw-candidate`, a workspace member already, a dependency of the root package. `src/app_state.rs` opens one more SQLite file with a writer of its own, `data/candidates.sqlite3`: made only while `CO_ANALYSIS_EXPERIMENT` is on, and opened if it is there otherwise, so that it goes on being erased from (ADR-2280, proposed). Unlike the others it may fail to open without stopping the server. Oxigraph is still opened once and shared, and no version moved. The clauses hold.
- **`70cf0ba0a`, one exclude less (read on 2026-12-30).** `Cargo.toml` no longer excludes `agentbox/crates/headroom-napi`, a path that left the tree with the agentbox submodule. Members, dependencies, features and profiles are the same, and so are the resolved packages. The clauses hold.
- **`296e0db94`, a log line without the full address (read on 2026-12-30).** In `src/app_state.rs` the line that names the forum's relay shows its scheme, host and port only. The stores, their writers and how they are opened are unchanged, and so is `Cargo.toml`. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05.** **New observation, relevant to the storage decision.** `Cargo.toml:250` sets `default = ["gpu", "ontology", "persistence-oxigraph", "solid-pod-embed"]`, and `persistence-oxigraph` (`:266`) is an empty marker feature — it gates nothing at this commit. The Oxigraph dependency and the open calls above are unconditional, so the feature name currently documents intent rather than enforcing a choice. A future alternative-substrate ADR must either wire this feature or delete it. The 2026-09-04 closeout extension's limits are unaffected and are retained in full: this re-verification confirms **storage composition only** — it establishes no cross-store transaction, no actor reload/generation identity and no restore correctness, and consistency must not be inferred from the shared handle.
- **2026-11-05, `81e711267`.** Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..de4ee9e3a`, the last hunk whitespace-only): `src/app_state.rs` opens one more SQLite store (`shares.sqlite3`, graph shares) and no longer builds the `node_sssp` map or `ProtectedSettingsActor`; `Cargo.toml` drops the fastwebsockets/postcard/hyper networking deps of the deleted `FastWebSocketServer`. The embedded Oxigraph open and its sharing are untouched.
- **2026-12-20, `aafb185d2`.** `src/app_state.rs` opens one more per-writer SQLite file, `data/headset-signer.sqlite3` (the headset signer pairing store, mode 0600), as an optional field.
- **2026-12-24, `acb40e6c1`.** The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

**Earlier wording.** This entry replaced 72 sections on 2026-12-26; 31 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2004-oxigraph-sqlite-persistence.md`; a pointer elsewhere in this record to a re-verification means that text.
