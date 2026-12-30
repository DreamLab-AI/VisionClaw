---
title: VisionClaw Current Architecture Baseline
doc_id: VC-BASELINE
version: 0.4.22
status: draft-for-ratification
verified_commit: 
date: 2026-08-31
sources:
  - Cargo.toml
  - docker-compose.unified.yml
  - src/app_state.rs
  - src/main.rs
  - src/actors/graph_service_supervisor.rs
  - src/actors/gpu/mod.rs
  - src/actors/gpu/gpu_manager_actor.rs
  - src/services/github_sync_service.rs
  - src/middleware/rbac_gate.rs
  - src/services/role_store.rs
  - src/middleware/public_demo.rs
  - crates/visionclaw-protocol/src/lib.rs
  - src/utils/binary_protocol.rs
changelog:
  - "0.4.22 (2026-12-30): the node panel can answer what a page rests on, on request, off by default (ADR-2283, proposed). No invariant changed."
  - "0.4.21 (2026-12-29): three statements that named Agentbox as present are corrected: the leftover Cargo exclude, the payment proxy that will not be built, and unsigned pod writes. No invariant changed."
  - "0.4.20 (2026-12-29): the co-analysis section says what is built and what is not, with the result of run `coanalysis-1` (ADR-2275 to ADR-2282, proposed). No invariant changed."
  - "0.4.19 (2026-12-28): `candidates.sqlite3` added to the stores and `visionclaw-candidate` to the crates (ADR-2280, proposed; off by default). No invariant changed."
  - "0.4.18 (2026-12-28): the co-analysis interface may be built and tested before a method passes, off by default and never on in production (ADR-2279 to ADR-2282, proposed). No invariant changed."
  - "0.4.17 (2026-12-28): what watches readiness after a graph actor stops, and what `GET /pay/{resource}` does when payments are on (external review of 2026-12-28). The two healthcheck citations are refreshed, ADR-2111 is cited as `partial` (it said `none`), and the Codescape section says what `VISIONCLAW_BIND` publishes. No invariant changed."
  - "0.4.16 (2026-12-28): typed decisions never go to the cloud vendor; every item needs a backend declared local (ADR-2148 amendment)."
  - "0.4.15 (2026-12-28): the citation of the V5 envelope points at the server encoder; the settings codec it named is deleted (ADR-2238)."
  - "0.4.14 (2026-12-28): proposed co-analysis and lexical-hygiene pack noted (ADR-2275 to ADR-2278, proposed, not built). No invariant changed."
  - "0.4.13 (2026-12-26): a stop of the production container reaches the server, and a full sync is no longer the example (ADR-2274)."
  - "0.4.12 (2026-12-26): the questions that wait for the owner are listed, with their register ids. No rule changed."
  - "0.4.11 (2026-12-24): ADR-2251 (proposed): a desktop client without the position stream asks for node positions again (`positions_only=true`), a bounded number of times, and draws them without shared memory. No invariant changed."
  - "0.4.10 (2026-12-23): ADR-2243 (proposed): overview edge alpha follows density and zoom; the focus fit takes the body that holds the graph and frames its outline; a selected node is framed with its neighbours and the rest recedes; long legend lists fold; Explore for visitors who cannot use the memory cloud; a colour per corpus domain. No invariant changed."
  - "0.4.9 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.4.8 (2026-12-21): Workspace count is 19 members (visionclaw-backup added); query-string token note corrected; Agentbox item removed."
  - "0.4.7 (2026-11-23): Jev note corrected: VISIONCLAW_JEV_ALLOW_CLOUD defaults to 0 since the 2026-11-16 owner ruling (local-only items fall back unless the backend is declared local), not 1. Known divergences: Oxigraph backup tool and periodic checkpoint are on main (ADR-2103). No invariant changed. Verified at 4900ec60b."
  - "0.4.6 (2026-11-07): crate census corrected: eighteen workspace members (Cargo.toml:2-21), visionclaw-splat (ADR-2170, a leaf) added to the list and to layer_direction.rs ALLOWED, where its absence had failed the rust-cpu gate. Citation refresh; no invariant changed."
  - "0.4.5 (2026-11-06): one desktop renderer: WebGPURenderer only, with its WebGL2 backend as the fallback (TSL materials only, BloomNode only, linear blend everywhere, Lightformer studio into CubeRenderTarget); splats one backend (three GaussianSplat addon; Spark removed, ADR-2170 amended); graph-view suite status per ADR (2179/2181/2182 partial) with its remaining gaps, and ADR-2187 rejected; ADR-2184 node table is typed arrays (apache-arrow removed). No invariant changed."
  - "0.4.4 (2026-11-06): ADR-2189 menus: explore, Memory explorer and node detail are tabs of one right-hand drawer; the timeline Diff checkbox and provenance.diffMode are one control; one edge colour per graph mode; Show Clusters/Communities merged into colour scheme. Corrects 0.4.3: non-physics server buckets are stored under one key each and reach every viewer, they do not follow the account."
  - "0.4.3 (2026-11-06): ADR-2189 accepted (partial: desktop built, XR HUD not): one seven-section menu information architecture for desktop and XR, generated from the settings registry as ia.json; 40 settings nothing read were deleted with tolerant loading on both sides; one client write path. Note under XR + React clients. No invariant changed."
  - "0.4.2 (2026-11-05): ADR-2179 to ADR-2187 (proposed, not built): desktop graph-view upgrade suite note under XR + React clients (overview-first contract, knowledge-body fit, screen-space edges, sprite nodes, highlight mask, client-side node table, crossfilter widgets, label budget, cosmos.gl reference spike). No invariant changed."
  - "0.4.1 (2026-11-01): ADR-2170 (proposed, not built): Gaussian splat rendering note under XR + React clients. No invariant changed."
  - "0.4.0 (2026-10-18): ADR-2143 A4/A5: Codescape served as its own compose service behind the dev nginx at /codescape/ on 3001; the frozen wire record extracted to crates/visionclaw-wire (re-exported by visionclaw-protocol); Codescape's only estate dependency is that crate and its CUDA PTX is a runtime artefact. Minor bump: subsystem paragraph and crate census updated; the one Codescape invariant is unchanged in kind"
  - "0.3.0 (2026-10-17): ADR-2143: Codescape section (separate workspace and lock, ports 4100/4101, tested build-graph isolation) and one invariant; citation refresh in Processes and ports (compose :8/:26,215/:48-49/:70-71/:204/:304, HttpServer::new at main.rs:959). Minor bump: new subsystem and one additive invariant; no existing invariant changed"
  - "0.2.1 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.2.0 — Data pipeline: the authored corpus is an Obsidian vault (docs/VAULT-corpus-format.md); inclusion gate is frontmatter `public: true` or `owl-class` (ADR-2040), superseding the Logseq `public:: true` property line."
  - "0.1.1 — Corrected wire-protocol citation: WireNodeDataItemV3 struct is defined in src/utils/binary_protocol.rs (webxr crate), not the visionclaw-protocol lib.rs doc-comment."
---

# VisionClaw Current Architecture Baseline

## Purpose

Ground-truth map of what actually runs today: the effective stores, processes,
actor topology, crate layout, data pipeline, GPU/XR/client surfaces, and trust
boundaries. Code wins over legacy ADR prose; every load-bearing claim cites
`file:line` at commit `73540faa0`.

## Current State

### Typed decisions (staged rollout)

The Compose deployment opts all eleven System One consumers in through the
shared proxy (Compose names no endpoint since 2026-12-28, so nothing is judged until the operator
sets one and declares it local, [ADR-2148](adr/ADR-2148-enable-local-typed-decisions.md)). The library still defaults off outside
that deployment. Existing authentication, validation and governance own actions;
model errors retain the previous behaviour. `/api/jev/edge` provides bounded,
authenticated edge suggestions; the unused enrichment writer was deleted on 2026-12-23.
Automatic outcome thresholds remain unset pending calibration. Activation is
live since the 2026-10-30 host recreate (ADR-2148 close-out; dev profile). Since the
2026-12-28 owner decision (ADR-2148 amendment) no typed-decision text goes to the cloud
vendor: every item needs a backend declared local and otherwise takes its non-judge
fallback (`crates/visionclaw-jev/src/config.rs`, `resolve`); there is no override;
see [configuration](reference/configuration.md#jev-option).

### Stores (effective persistence)

Persistence is embedded, not networked. Neo4j is fully removed — no `neo4rs` or
`neo4j` dependency exists in `Cargo.toml` (grep returns nothing; legacy ADR-132).

- **Oxigraph** (RocksDB-backed SPARQL 1.1 quad store) is the canonical knowledge
  graph + ontology store. `oxigraph = { version = "0.4" }`, `Cargo.toml:97`;
  default features include `persistence-oxigraph`, `Cargo.toml:260,278`. Opened
  once at `data/oxigraph` and shared by both repositories:
  `OxigraphOntologyRepository::open(...)` then
  `OxigraphGraphRepository::from_store(store.clone())` — `src/app_state.rs:440-463`.
- **SQLite** carries all non-triple state, one DB file per single-writer domain
  under `data/`:
  - `settings.sqlite3` — settings + RBAC role store, `src/app_state.rs:466-471`.
  - `enrichment.sqlite3` — durable `EnrichmentProposal` lifecycle, isolated writer,
    `src/app_state.rs:479-484`.
  - `liveness.sqlite3` — liveness/canary rows, `src/app_state.rs:505-510`.
  - `kpi.sqlite3` — KPI snapshot + lineage, `src/app_state.rs:535-540`.
  - `shares.sqlite3` — graph shares (`/api/graph-export/share`), one store for every
    actix worker, `src/app_state.rs:542-548`; the handler is built once before
    `HttpServer::new` (`src/main.rs:943-948`).
  - `candidates.sqlite3` — co-analysis candidates and verdicts (ADR-2280, proposed). Only there
    where that feature is or was on; the server opens one it finds and makes none
    (`src/app_state.rs`, `candidate_repository`).
- **Storage root**: `DATA_DIR` (default `./data`), mounted from the Docker named
  volume `visionclaw-data:/app/data` (`docker-compose.unified.yml:95,190,303`);
  `DATA_ROOT=/app/data` in production, `docker-compose.unified.yml:172`.

### Processes and ports

Single application container `visionclaw_container`
(`docker-compose.unified.yml:48-49`) running the Actix backend plus a Vite dev
server behind nginx:

- **actix backend** — `SYSTEM_NETWORK_PORT` default `4000`
  (`docker-compose.unified.yml:8`); health `GET /api/health`
  (`docker-compose.unified.yml:48,243`). Started via `HttpServer::new`,
  `src/main.rs:948`.
- **nginx** — dev `3001` (`DEV_NGINX_PORT`, `docker-compose.unified.yml:204`);
  production readiness `GET /readyz` on `3001` (`:335`).
- **Vite** — dev server `5173` (`VITE_DEV_SERVER_PORT`,
  `docker-compose.unified.yml:70`), proxying the API on `4000` (`:71`).

### Codescape (separate section, ADR-2143)

Codescape, a voice-collaborative live code-graph view, is a **separate section**, not part of the
knowledge-work system. It is its own Cargo workspace in the `codescape/` git submodule
(DreamLab-AI/codescape, ADR-2143 A5) with its own `Cargo.lock` (`codescape/Cargo.toml`), never a root-workspace member, because the
graphicle engine it consumes (pinned git rev, `codescape/Cargo.toml:53`) turns on serde_json `arbitrary_precision`,
which Cargo would unify into every root build. It runs as its own compose service `codescape`
(`docker-compose.unified.yml`, profiles `codescape`, chosen in the `launch.sh` sidecar menu or with `--sidecars=codescape`), on
port `4100` for clients (loopback by default) and `4101` for token-authenticated hook ingest (never
published), and is reached through the dev nginx at `/codescape/` on `3001` as a network peer
(`nginx.dev.conf`, ADR-2143 A4). Both ports are published on loopback unless told otherwise, each
by its own variable: `3001` by `VISIONCLAW_BIND` and `4100` by `CODESCAPE_PUBLISH_ADDR`
(`docker-compose.unified.yml:232`, `:649`). Because the proxy forwards `/codescape/` over the
compose network (`nginx.dev.conf:74-77`), `VISIONCLAW_BIND=0.0.0.0` alone publishes Codescape on the
LAN through `3001` when the `codescape` service is up, and the compose file calls its authentication "open" until its verifier lands
(`:646-648`). The comment at `nginx.dev.conf:63-65`, that `3001` is already LAN-published in
development, records an owner decision of 2026-10-18; its premise changed with `c1a407a42` on 2026-11-15, when the default became loopback. The production proxy has no Codescape location. Read
at `80f844877`, [external review of 2026-12-28](reference/external-review-2026-12-28.md). It produces the frozen V3/V5 contract unchanged (see
`PROTOCOL-registry.md`, "Second producer: Codescape"). **Isolation** from the ontology,
memory-cloud, vault, Oxigraph, RuVector/Postgres and Solid stores is enforced in four layers: the
build graph (`codescape/crates/codescape-server/tests/isolation.rs`, where `visionclaw-wire` is the
only VisionClaw crate allowed), source-only read-only mounts without `/vault`, `.env` or `data/`,
the server's refusal to boot with a RuVector connection string, and the client import graph
(`codescape/client/src/__tests__/isolation.test.ts`). Its only estate crate dependency is
`visionclaw-wire` (the frozen wire record, MIT OR Apache-2.0), taken from crates.io and never as a path
or git dependency on VisionClaw (I10); VisionClaw's `crates/visionclaw-wire` is the same crate, re-exported by
`visionclaw-protocol`; the CUDA PTX reaches it as a runtime artefact staged by the service's
entrypoint (`CODESCAPE_PTX_DIR`). Status: P0, P1 and the shared-port access of A4 landed on
2026-10-18; extraction to its own repository is in progress (ADR-2143 A5).

### Crate layout

The monolith split (legacy ADR-090) is **real but incomplete**. The root binary
is renamed `visionclaw-server` (`Cargo.toml` `[package] name = "visionclaw-server"`)
with `src/lib.rs` + `src/main.rs`. The workspace has 20 members
(`Cargo.toml`, `[workspace].members`): the root package and 19 crates:

`visionclaw-contracts`, `visionclaw-domain`, `visionclaw-protocol`,
`visionclaw-wire` (the frozen position wire, ADR-2143 A5), `visionclaw-adapters`,
`visionclaw-gpu`, `visionclaw-ontology`, `visionclaw-actors`,
`visionclaw-xr-presence`, `visionclaw-analytics-oracle`, `vault-core`, `vault`,
`visionclaw-integration-tests`, `visionclaw-memory-cloud` (ADR-2133) and
`visionclaw-tri-layout` (ADR-2135) and `visionclaw-jev` (the opt-in System One typed-decision client, ADR-2148) and
`visionclaw-splat` (the Gaussian splat manifest, cache and SPZ codec, ADR-2170; a leaf), `visionclaw-candidate` (the types of a co-analysis candidate, ADR-2280; a leaf) and `visionclaw-backup` (the backup tool, ADR-2103). The original census (`ADR-2005`) was the root plus
nine; `vault-migrate`, once the tenth, was replaced by `vault-core` + `vault`. The empty
orphan dir `graph-cognition-extract` never was a member and has been removed.
`xr-client/rust` (Godot gdext, Quest APK cdylib) is workspace-**excluded** so a server build does not
compile it. The `exclude` list still names `agentbox/crates/headroom-napi`, a path that is no longer in the tree.

**Layer direction is machine-checked** (ADR-2005, 2026-10-31):
`crates/visionclaw-integration-tests/tests/layer_direction.rs` reads
`cargo metadata` and fails CI (`rust-cpu` job) on any workspace edge outside its
allow-list, on any dependency on `visionclaw-server`, and on a member with no
declared layer. One exception stands, as an open item of ADR-2005: `vault` may use the
server crate behind its `apply` feature, which must stay optional and off by default.
`visionclaw-domain` may use the leaf `vault-core` (ADR-2221).

**Actor extraction is unfinished**: `src/actors/*.rs` holds **24** actor
source files while `crates/visionclaw-actors/src` holds **9** counted
recursively (2 at the top level — `lib.rs`, `voice_commands.rs` —
plus 7 under `messages/`), counted 2026-12-23. The live supervisor
tree runs from `src/actors/`, not the crate. `voice_commands.rs` exists in
both trees. `protected_settings_actor.rs`, formerly in both, was deleted from both on
2026-11-06 (dead: started, never addressed).

### Actor system topology

Two independent Actix supervision trees, both spawned from `AppState::new`
(`src/app_state.rs`).

**Graph/service tree** — root `GraphServiceSupervisor`
(`src/actors/graph_service_supervisor.rs:324`, `impl Actor` at `:764`), started
at `src/app_state.rs:702` over the Oxigraph-backed repository. It starts
its children (`GraphStateActor`, `PhysicsOrchestratorActor`,
`SemanticProcessorActor`) in `start_children` and owns the position path:
`ForceComputeActor` sends it each step's positions (`UpdateNodePositions`), and
`publish_positions` (`:492`) hands them to `GraphStateActor` for REST polling and,
as `PublishPositions`, to `ClientCoordinatorActor`, which streams each client its
next chunk over the WebSocket (ADR-2141). `PhysicsOrchestratorActor` asks for the
steps (`ComputeForces`); positions do not pass through it.
`AppState` starts the `ClientCoordinatorActor`, the instance clients
register with, and passes it to `GraphServiceSupervisor::new`. Peer actors started in
`AppState`: `AgentBeamActor` (`:687`, fans 0x23 agent
frames), plus `OntologyActor`,
`OptimizedSettingsActor`,
`PresenceActor`, `TaskOrchestratorActor`, `ElevationActor`,
`DecisionElevationActor`, `VoiceInterfaceActor`,
`AgentMonitorActor` (each `impl Actor` in the corresponding `src/actors/*.rs`).
`/api/semantic/*` has no actor: `semantic_handler.rs` runs the CPU analytics over the
caller's view on a blocking thread, and answers 501 for an algorithm with no implementation.

`GraphServiceSupervisor` is now the **only** supervision mechanism. Two others existed and both
were dead; `ADR-2045` removed them. A generic restart supervisor (`SupervisorActor`, formerly
`src/actors/supervisor.rs`) carried backoff, restart-window caps and a
drain/`InitiateGracefulShutdown` path, but `SupervisorActor::new` was called only from its own
`#[cfg(test)]` module, `InitiateGracefulShutdown` was never sent anywhere in `src/`, and its
`Escalate` arm only logged because the type carried no parent field. Its one non-test coupling was
`GraphServiceSupervisor`'s `parent_supervisor` field, settable only by `SetParentSupervisor` —
which nothing ever sent, so the field was permanently `None` and the escalation branch always took
the stop path; field, message, handler and branch were removed with the file. A second, fully independent mechanism,
`ActorLifecycleManager` (formerly `src/actors/lifecycle.rs`) with its own
`PhysicsOrchestratorActor`/`SemanticProcessorActor` pair,
`initialize_actor_system`/`shutdown_actor_system` and a health monitor, was never called from
anywhere and was removed entirely.

`GraphServiceSupervisor` reports, it does not restart (ADR-2045 amendment, 2026-12-23). Every 30 s
it checks that each child's address is still connected. A child that has stopped is logged once and
added to `AppState::degraded_reason`, so `/readyz` answers 503 until the server is restarted.

Nothing in the repository restarts it (read at `80f844877`,
[external review of 2026-12-28](reference/external-review-2026-12-28.md)). The development
service's healthcheck asks `GET /api/health` (`docker-compose.unified.yml:243`), which answers
200 whenever the process is up (`src/handlers/api_handler/mod.rs:30-37`), as `/healthz` does, so
that container stays healthy with a child lost. The production service's healthcheck asks
`/readyz` (`:335`) and turns unhealthy, but its `restart: unless-stopped` (`:333`) acts when the
process exits, and the compose file names nothing that restarts an unhealthy container. Until
something watches `/readyz` and acts on it, a lost child means degraded service until a person
restarts the server.

**GPU tree** — root `GPUManagerActor` (`src/actors/gpu/gpu_manager_actor.rs:57`,
`impl Actor` at `:146`), started at `src/app_state.rs:988` when GPU is enabled.
Refactored from a "God Actor" into a coordinator that spawns four subsystem
supervisors (`gpu_manager_actor.rs:88-123`), documented in `gpu/mod.rs:1-33`:

- `ResourceSupervisor` → `GPUResourceActor` (GPU init, timeouts).
- `PhysicsSupervisor` → `ForceComputeActor`,
  `OntologyConstraintActor`. (`SemanticForcesActor` was removed under
  ADR-2140: the semantic forces are the `physics.semantic` settings group, applied by
  `ForceComputeActor`.)
  A physics number has its range, step and default in one table, `types/physics_fields.rs` in the
  domain crate; the server's check and both panels read it (ADR-2272).
- `AnalyticsSupervisor` → `ClusteringActor`, `AnomalyDetectionActor`,
  `PageRankActor`.
- `GraphAnalyticsSupervisor` → `ShortestPathActor`, `ConnectedComponentsActor`.

`ResourceSupervisor` distributes `SharedGPUContext` to the registered supervisors by direct
messages (`resource_supervisor.rs:143-230`, send results checked) and then publishes it on the
`GPUContextBus` (`gpu/context_bus.rs`, `resource_supervisor.rs:235-240`) as a **supplementary**
broadcast for observers that are not registered supervisors (ADR-2053, ADR-2007).

### Data pipeline (GitHub → Oxigraph → client)

`GitHubSyncService` (`src/services/github_sync_service.rs`) synchronises markdown
from the source repo into Oxigraph. The source is the authored **Obsidian
vault** — plain markdown with YAML frontmatter, specified in
[`VAULT-corpus-format.md`](VAULT-corpus-format.md), read through the
`CorpusSource` port — the mounted local vault (`VAULT_ROOT`, default) or the
GitHub repo `DreamLab-AI/visionGraph` (`CORPUS_SOURCE=github`, ADR-2114) — with base
paths `knowledge,working` (pages sit at each vault root; `templates/`, `bases/`,
`assets/`, `journals/` and dot-folders are furniture and never pages). A page is
ingested as a KG node iff its
frontmatter carries `public: true` **or** a non-empty `owl-class` (formal data
bypasses the publish gate); absence of both is private, fail-closed. The corpus
is frontmatter-only (ADR-2112): the retired Logseq property lines
(`public:: true`, `owl:class::`) are body text and carry no metadata. The gate
anchors on parsed metadata, never on the file path. The live ingest path parses
each page once through `page_parser::parse_page` (`vault_core`, ADR-2113)
and writes **quads** through `OxigraphOntologyRepository` — `sync_graphs()`
(`:264`) / `sync_graphs_with()` (`:272`), `insert_quads_to_store()` (`:1085`);
module header `:4-6`. It clears then repopulates the store, resolves bridge edges
in a final pass (`:341-352`), rebuilds the OWL assert graph
`urn:ngm:graph:ontology:assert` (`:917`), and runs reasoning + persists inference
via `store_inference_results()` (`:1147`). The service is wired to
`GPUManagerActor` so `POST /api/admin/sync` can dispatch semantic constraints to
the GPU (`src/main.rs:518-519`; registered `src/app_state.rs:997-1003`). Positions
then flow GPU → `ForceComputeActor` → `GraphServiceSupervisor` →
`ClientCoordinatorActor` → WebSocket binary.

### GPU physics pipeline

Dual Rust/CUDA `SimParams` (212 bytes, static assertions; legacy ADR-138/141).
`ForceComputeActor` runs force integration and drives the periodic
position stream; wire slot 28 (SSSP distance) carries only its defaults,
`(INFINITY, -1)`: the live encoder is passed no SSSP map, and the shared
`node_sssp` map that only the never-constructed `FastWebSocketServer` read was
removed with it (2026-11-06). An SSSP run is returned to its caller only. Ontology constraints
(legacy ADR-098) are wired and live via `ENABLE_CONSTRAINTS`. DAG-rank radial
layout is live (commit `73540faa0`, "hierarchical" edge label). Analytics
kernels are Partial — see divergences.

### Live wire protocol

The canonical node-data encoder is `src/utils/binary_protocol.rs` in the webxr
crate. One **52-byte** `WireNodeDataItemV3` frame, version byte `0x03`,
`centrality@48`, stride 52 (`struct WireNodeDataItemV3` at
`src/utils/binary_protocol.rs:40-50`, `WIRE_V3_ITEM_SIZE == 52` at `:69-90`).
The `visionclaw-protocol` crate's own `binary_protocol` module was removed as a
stale 48-byte copy; its `src/lib.rs:11-24` doc-comment now only points to the
webxr encoder as the single source of truth. An optional **V5 envelope**
`[0x05][u64 broadcast_seq][V3 body]` is emitted/parsed alongside `0x03`
(`src/utils/binary_protocol.rs` `encode_position_frame`, `decode_node_data`).
Separate `0x23` and `0x43` frame types carry the agent and avatar channels. `0x44` is
superseded by ADR-2142; nothing sends it, the handler refuses it. Legacy
ADR-061 ("28B") and ADR-031 ("48B") are both stale; the V5 envelope has no
owning ADR (the Protocol Registry becomes its owner).

### XR + React clients

- **Private evidence (ADR-2127)**. Ontology → Query opens a local task report
  through `TaskInspector`. Evidence stays in component state. Shared stores,
  network requests and ontology mutations receive no report data.

- **XR**: Godot 4 gdext client (`xr-client/rust`, separate workspace, Quest APK
  cdylib) forced to `gl_compatibility` — Vulkan multiview black-screens on
  SteamVR/Linux/NVIDIA (legacy ADR-136); glow/bloom off, Linear tonemap. 90fps
  validated only on VIVE + dual RTX 6000; Quest 3 unmeasured, APK unbuilt.
  Presence via `visionclaw-xr-presence` + `PresenceActor`
  (`src/actors/presence_actor.rs:380`).
- **React/web**: Vite client (`client/`) served through nginx, consuming the
  binary WebSocket position stream and the `/api` REST surface.
  three.js is pinned at **0.187.0** (`client/package.json`, with `@types/three`
  0.187.0 and the `overrides.three` pin), bumped from 0.183.0 on 2026-11-01 with
  owner approval, per ADR-2170 decision 2 (a separate change that lands before
  any splat work). `postprocessing` stays at 6.38.2: no release of it allows
  three 0.187 (6.39.5 caps at `< 0.187.0`), and `@react-three/postprocessing`
  is not imported by `client/src`, so the peer-range breach is dormant.
- **One renderer (2026-11-06).** The desktop canvas runs only three's
  `WebGPURenderer` (`client/src/rendering/rendererFactory.ts`). Where WebGPU is
  missing, or the WebGPU init hangs past 5 s, it runs on three's own WebGL2
  backend (`WebGPURenderer.getFallback` → `WebGLBackend`). The
  `visionclaw-force-webgl` localStorage override maps to `forceWebGL: true`.
  A WebGPU canvas that fails while running, or loses its device twice within a
  minute, is built again on WebGL2 for that visit; the stored choice is kept.
  - **One dialect.** Every material is TSL, which the backend compiles to WGSL
    or GLSL, so there are no GLSL `ShaderMaterial` twins and no
    `onBeforeCompile` injections.
  - **Post-processing** is `RenderPipeline` + `BloomNode` only
    (`rendering/GemPostProcessing.tsx`), with the `emphasis`, `scene` and
    `off` bloom scopes.
  - **Environment.** The environment map is a Lightformer studio rendered into
    three/webgpu's `CubeRenderTarget` (`rendering/StudioEnvironment.tsx`);
    drei's `<Environment>` (a `WebGLCubeRenderTarget`) does not bind on the
    WebGL2 backend.
  - **Blend space.** Blending is linear on both backends, so `greyoutOpacity`
    needs no per-backend correction (ADR-2183 D3).
  - **No silent skip.** A material that fails to build, a draw that throws on
    3 frames, a WebGPU pipeline failure or a WebGL2 link failure faults its
    layer (`rendering/renderFaults.ts`, `overview/overviewLive.ts`). The canvas
    notice (`OverviewEdgeNotice`) names the failed layer.
  - **Not drawn any more.** The GLSL fog plane that only `WebGLRenderer` drew is
    gone (the WASM atmosphere plane remains).
- **Splats (ADR-2170, built, no frame verified).** One backend, the three
  `GaussianSplat` addon, runs under `WebGPURenderer` on either backend.
  `features/splats/selectBackend.ts` picks the variant tier from the live
  backend: `desktop-hi` on WebGPU, `desktop` on WebGL2, where the addon has
  no GPU sort. Spark, which needs `WebGLRenderer`, is removed (ADR-2170
  amendment, 2026-11-06). Variants are offline-converted SPZ from a
  content-addressed cache. A splat scene is a scene-level volume or
  environment, never per-node geometry.
- **Desktop graph view (ADR-2179 to ADR-2186; ADR-2187 rejected).** ADR-2180 and
  ADR-2183 to ADR-2186 are complete; ADR-2179, ADR-2181 and ADR-2182 are partial
  (no performance receipts; the real WebGPU backend unverified).
  ADR-2179 holds the desktop knowledge view to four properties:
  - a legible overview at the default fit;
  - edges carry the structure;
  - interactive filters grey out rather than remove;
  - no silent render-side truncation.

  Each record decides one part:
  - ADR-2180: knowledge-body fit;
  - ADR-2181: screen-space, length-faded overview edges with data-sized
    capacity (`overview/OverviewEdgeLines.tsx`; one fade formula,
    `overview/edgeStyle.ts` `fadeAlphaWith`, which the TSL shader evaluates and
    the tests pin on numbers);
  - ADR-2182: sprite nodes with gems as close-zoom detail and glow for emphasis;
  - ADR-2183: a per-node highlight mask;
  - ADR-2184: a client-side node table of typed arrays built in a worker from
    the existing graph load (no new read path), driving colour, size and legend;
  - ADR-2185: linked timeline, histogram, category and search widgets over it;
  - ADR-2186: a priority-ranked label budget on one drawing path (TSL glyph
    quads; no DOM label layer).

  ADR-2243 (proposed) adapts these to the graph given: overview edge alpha
  falls with the density of the lit edges and rises with zoom
  (`overview/edgeDensity.ts`); the default fit frames the graph body that holds
  the nodes (`utils/sceneFitBounds.ts`); and a selected node is framed with its
  neighbours, clear of the panels, while every other node recedes to the
  grey-out level (`hooks/useGraphSelection.ts`, `state/highlightMask.ts`).

  ADR-2251 (proposed) covers a client without the position stream, such as a
  signed-out visitor under public reads: it asks
  `GET /api/graph/data?positions_only=true` (nodes without edges or metadata) at
  growing intervals, at most four times a load, until the layout is at rest or
  nearly still, and moves the nodes it holds
  (`managers/dataManager/layoutFollow.ts`). The stream, when up, owns positions.

  Remaining gaps (2026-11-06):
  - With overview edges off (`graphView.overviewEdges.enabled`, off in the dev
    backend's stored settings), the glass tubes carry every edge and clip at
    65,536 (`GlassEdges.tsx`), against a live 140,352. The clip is reported
    only as a console warning, not on the canvas notice.
  - No ADR-2171 GPU-timestamp receipt exists for the suite.

  [ADR-2187](archive/adr/ADR-2187-a-cosmos-gl-2d-overview-is-built-as-a-time-boxed-reference-spike.md)
  (archived), the cosmos.gl 2D reference spike, was rejected on 2026-11-06: the
  overview-first upgrade covers the need, and a second renderer would work
  against consolidation. Sizes and widths in pixels are instanced TSL quads,
  because WebGPU has no sized point or line primitives. Performance claims use
  ADR-2171's GPU-timestamp receipt.
- **Menus: one information architecture (ADR-2189, accepted; desktop built).**
  Every control lives in one of seven sections, in this order on both clients:
  Layers, Explore, Encode, Layout, Look, Agents & Governance, System (desktop
  hotkeys 1-7). Group files under `client/src/features/control-center/registry/groups`
  declare fields; `registry/placement.ts` places each in one section and
  subsection, and `buildIa()` emits the same map to `registry/ia.json` and
  `xr-client/data/ia.json` (a registry test pins both copies). Each control shows
  where its value is stored: the physics document is shared by every viewer and
  the headset; the other server buckets are each stored under one key, so they
  reach every viewer too; the rest stay in the browser.
  The explore panel, the Memory explorer and node detail are tabs of one
  right-hand drawer (`control-center/drawer/RightDrawer.tsx`), so none covers
  another. All client setting writes go through `state/settingWrites.ts`
  (store batch, autosave queue, layout side effect). Settings removed because
  nothing read them are dropped on rehydrate and at the settings API boundary
  (`store/settings/retiredPaths.ts`), and the server ignores them in stored
  documents and path updates (`PROTOCOL-registry.md`, settings wire removals).
  The render and explore lanes connect through `control-center/integrationSlots.ts`.

### Trust boundaries

RBAC is live (legacy ADR-142): Owner > Admin > Editor > Viewer on NIP-98 pubkeys,
enforced by `RbacGate` middleware (`src/middleware/rbac_gate.rs`), role store in
`settings.sqlite3` (`src/services/role_store.rs`). **Shipped posture is open by
default via compose**: the structural code default for `RBAC_PUBLIC_READS` is
`false` (`rbac_gate.rs:122-128`, `unwrap_or(false)`), but `docker-compose.unified.yml:93`
sets `RBAC_PUBLIC_READS=1`, `:94` sets `RBAC_ALLOW_OWNERLESS=1`, and an unassigned
authenticated pubkey resolves to `Editor` — the resolution is
`UserRole::default_authenticated()` (`src/models/rbac.rs:70`), reached from
`parse_default_role` for both unset and empty (`role_store.rs:296-297`).
`PUBKEY_VISIBILITY_FILTER` defaults `1` in compose (`:107`); the code-level demo
read-only guard defaults off (`public_demo.rs:29-33`, `unwrap_or(false)`).

## Known divergences and open items

- **The sidestr library release does not replace VisionClaw's payment host.** The
  `FsPaymentStore` ledger and `/pay/*` routes still exist in
  `src/handlers/pay_handler.rs:199-905`, while `AnchorConfirmer` remains an interface backed
  only by test doubles (`src/web_contract/ritual.rs:182`; the captured-testnet4 double at
  `:527`). Since 2026-10-03 `verify` walks every trail link with solid-pod-rs's Blocktrails
  walker (ADR-2111, S4 amendment), but no confirmer answers from a node yet. ADR-2111 therefore
  remains `proposed / partial / inactive`. The authenticated proxy it asks for was to front a wallet
  service of Agentbox, which is retired, so that part will not be built; a real sidestr-backed
  confirmer is still missing. The master estate board tracks this as N-3.
  What the routes do today (read at `80f844877`,
  [external review of 2026-12-28](reference/external-review-2026-12-28.md)): with `PAY_ENABLED`
  unset, the default, every gated `/pay/*` route answers 403 (`pay_handler.rs:99-101`, `:541-545`).
  With it set, `GET /pay/{resource}` verifies the caller, debits the price from the local ledger
  and answers 200 with a receipt; it fetches and forwards nothing (`:532-562`), so the caller pays
  and receives no resource. `POST /pay/.deposit` answers 501 (`:509-522`), so the ledger cannot be
  funded by this route (`.sell`, `.swap` and `.pool` were not traced). Whether the store and the routes stay is the owner's open choice
  (ADR-2111, D1).

- **Security fixes landing 2026-08-31** (write-up reflects post-fix state):
  (1) `PUBKEY_VISIBILITY_FILTER` default flipped ON (encoder existed but was
  inert); (2) NIP-98 single-use event-id replay cache added in
  `src/utils/nip98.rs` (was ±60s window, no replay protection).
- `?token=` on `/wss` is read only in debug or `dev-auth` builds (ADR-2058).
  `/wss/agent-events` still reads it for legacy sessions, which are off by default.
- NIP-26 delegation not wired — `nostr_bridge.rs` re-signs under the bridge key;
  fail-closed NIP-26 deferred (legacy Phase 5).
- **Actor extraction incomplete**: 25 `src/actors/*.rs` vs 11 in
  `crates/visionclaw-actors`. Live tree runs from `src/`.
- **BrokerActor never merged**; main uses a stateless ACSP producer + a
  cherry-picked storage-agnostic domain broker kernel (~936 LOC).
- **GPU analytics Partial**: Louvain (`sigma_tot` race → converges ~0; on the host since 2026-12-24, ADR-2061), DBSCAN
  (border points → noise), PageRank (dangling-kernel block bound bug); LOF fixed.
  Node embeddings (legacy ADR-072) are effectively random (hash bag-of-characters).
- **Sources-of-truth conflict**: Oxigraph (132) vs Pod write-master (050/052) vs
  GitHub `public::true` (051) vs RuVector agent memory (030). The browser's
  own way to delete agent memory in a pod was never called and has gone (ADR-2238); RuVector has no erasure by subject.
- **No estate-wide erasure/backup design**: `scripts/backup-sqlite.sh` covers
  SQLite only. Oxigraph now has a point-in-time backup (corrected 2026-11-23): the
  server checkpoints the store every 6 hours (`src/main.rs:717-721`, on by default in
  `docker-compose.unified.yml:26-28`) and `crates/visionclaw-backup` (ADR-2103, on main
  since `4f02b817c`) dumps and restores it; the repository schedules nothing, the host
  runs a nightly timer. Still missing: cross-store consistent restore and a ratified
  RPO/RTO (see [DATA-authority-erasure](DATA-authority-erasure.md)).
- **Identifier grammars unreconciled** (vc:, urn:visionclaw:, visionclaw:owner:,
  hex/npub), DID doc ADR-074-D2' vs ADR-125 conflict.
- **SOPS** (legacy ADR-109) accepted 2026-05-09, never executed — `.env`
  plaintext today, no SOPS artifacts.

## Questions for the owner — 2026-12-26

Nothing below has been changed on an assumption; an answer names the record that carries it. The register in VisionFlow (`docs/open-work/register.jsonl`; this repository's rows in [TODO-unified.md](TODO-unified.md)) keeps their state under the id given.

| Question | Today, and what is recommended | Id |
|---|---|---|
| Must the tests of the root server and the GPU crate pass before a merge? | **Answered 2026-12-26 (ADR-2274):** yes, once there is a runner with a GPU. Until then hosted checks cover the CPU crates and the client. | VC-MERGE-GATE-SERVER-TESTS |
| May the production start script pass a stop on to the server? | **Answered 2026-12-26 (ADR-2274):** yes. The script stops nginx and the server and waits for both; tested with stand-ins, not in a container. | VC-PRODUCTION-STOP-SIGNAL |
| Is `FORCE_FULL_SYNC=1` right in `env.example`? | **Answered 2026-12-26 (ADR-2274):** no. It is 0. | VC-ENV-EXAMPLE-FULL-SYNC |
| Is the log reuse reported to the Oxigraph project? | This workspace builds a patched copy (ADR-2253). No recommendation recorded. | VC-OXIGRAPH-UPSTREAM |
| Is the "Cross-Domain Links" switch corrected? | It does not turn its force on or off. A correction shifts every layout, so it was left alone (ADR-2256). | VC-CROSS-DOMAIN-LINKS-SWITCH |
| Is the graph in levels what the owner wants to see? | Built, never seen on the real graph. It needs the update of the development trial and "Levels" at 1.0 in the panel (ADR-2256). | VC-LEVELS-ON-REAL-GRAPH |

## Proposed: co-analysis and lexical hygiene (ADR-2275 to ADR-2282)

Built, off by default and never on in production: the offline runs (`crates/coanalysis`, a workspace of its own), the
store, the routes and both clients (ADR-2279 to ADR-2282). Not built: agents and shared rooms in co-analysis, the study of
ADR-2277 and the table of names of ADR-2278. No invariant changes.

- **Candidates stay outside the graph** ([ADR-2275](adr/ADR-2275-possible-discoveries-are-investigated-outside-the-graph.md)): offline runs over public pages produce typed candidate records investigated by people and agents in shared rooms (verdicts only from people an administrator has made `Editor` or above, each blind at first, with passages that can be checked); `vault propose` and a human-signed decision remain the only write path into the graph.
- **Discovery methods must beat simple baselines** ([ADR-2276](adr/ADR-2276-a-discovery-method-must-beat-the-simplest-one.md)): corpus census first, a gain over the best simple method with Bonferroni-corrected intervals, shuffles that keep link counts, domains or tool stamps, hidden links that do not leak, and blind review by at least two people.
- **Layout value is tested against a meaningless decoy** ([ADR-2277](adr/ADR-2277-whether-the-picture-helps-is-tested-against-a-meaningless-layout.md)): desk study comparing search/tables, normal layout and the same picture with positions swapped, on valid and false finds per hour, with bounds set beforehand, followed by headset and nominal-pair collaboration studies only if prior stages justify them.
- **Lexical variants and homonyms are separated from concepts** ([ADR-2278](adr/ADR-2278-lexical-variants-and-homonyms-are-separated-from-concepts.md)): visionGraph's own check already refuses unreviewed title collisions; if the census shows that names still cost enough, one table and one rule for "same name" separate names from OWL classes before candidates are generated.

The interface is built and tested before a method passes ADR-2276, by the owner's decision of 28 December 2026
([ADR-2279](adr/ADR-2279-the-co-analysis-interface-is-built-before-a-method-passes-and-stays-off.md)). It is off by
default and always off in production. Store, identifier and erasure are in ADR-2280, routes and the blind rule in
ADR-2281, both clients in ADR-2282. Delegated agent identity, private or team pages and key custody between nodes stay
gated follow-on records.

Run `coanalysis-1` (29 December 2026, `crates/coanalysis/results/coanalysis-1/report.md`) labels three simple methods
"recovers": they found hidden recorded links again. That is not discovery, no list has been reviewed by people, and no
method has passed ADR-2276.

## Proposed: what a page rests on (ADR-2283)

Built, desktop only, off by default (`provenance.showFooting`). On request the node panel lists what a page is recorded
to need and up to three pages it may need as well, each with the pages that need it as the reason. The browser works
this out from the graph it already holds: no route, no model, nothing sent or stored
([ADR-2283](adr/ADR-2283-what-a-page-rests-on-is-answered-on-request-from-the-links-held.md)). Nobody has used it yet,
and whether it helps is not shown.

## Invariants (must not silently change)

- Persistence is Oxigraph (`data/oxigraph`) + per-domain SQLite files under
  `DATA_DIR`; a single Oxigraph store is shared by ontology and graph
  repositories. No networked graph DB.
- Live node wire format is 52-byte V3 (`0x03`), optional V5 envelope
  (`0x05` + `u64 seq` + V3 body). Any width change is a protocol break.
- Position broadcast path: GPU → `ForceComputeActor` → `GraphServiceSupervisor`
  → `ClientCoordinatorActor` → WebSocket (ADR-2141). The live `ClientCoordinatorActor` must
  be the one clients register with (registry not empty).
- The physics step must not scale with nodes x constraints: the force kernels read a per-node
  constraint index (ADR-2173, `docs/GPU-wire-abi.md`). The `step timing` log line in
  `ForceComputeActor` is the first place to look when the stream rate drops.
- Backend on `4000`, nginx `3001`, Vite `5173`, all inside `visionclaw_container`.
- Codescape (ADR-2143) is a separate Cargo workspace and lock in the `codescape/` submodule, on ports
  `4100`/`4101`, and its build graph contains no knowledge-work crate (ontology, memory-cloud,
  vault, Oxigraph, Postgres/RuVector, Solid, `visionclaw-server`), enforced by
  `codescape/crates/codescape-server/tests/isolation.rs`.
- RBAC open-by-default is a compose-env choice, not a structural code default;
  changing the compose defaults changes the security posture and requires a named
  security profile.

## Change process

This is a living document. Update it in the same PR as any change to store
topology, actor tree, wire protocol, port map, or trust boundary. Re-verify
`verified_commit` and cited `file:line` anchors on each edit; bump `version`
(semver: patch for citation refresh, minor for new subsystem, major on invariant
change). Historical rationale stays in the legacy corpus
(`docs/adr`, `docs/prd`, `docs/ddd`) — cite, do not narrate. Ratification promotes
`status` from `draft-for-ratification` to `ratified`.

## Persistence closeout extension — 2026-09-04

ADR-2004 retains the embedded shared-store decision and now names its CP-01/06/08
closeout boundary: shared Oxigraph ownership does not establish a cross-store
transaction, actor reload consistency or restore correctness. See the current
[graph runtime evidence](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/visionclaw-data-runtime.md)
and the data-authority governing document for sync, provenance and backup limits.

## ACSP workflow closeout — 2026-09-04

ADR-2006 distinguishes the forum event surface from stateful consumers and durable case reconciliation. The retained domain kernel's presence does not prove integration into the elevation actor or inbox DTO. Require signed-event/request correlation, case authority and failure/restart receipts through gate and PR outcomes. See [estate ACSP review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/forum-decisions.md#visionclaw-acsp-consumption-and-recovery). Current source review does not certify a complete human-approval journey.

## Crate and supervision closeout — 2026-09-04

ADR-2005 remains partial; the current workspace adds converter and integration-test members to the historical census. ADR-2007 is partial: four supervisors exist, but context delivery uses direct messages plus optional bus publication. Require responsibility/dependency acceptance, acknowledged context generations and failure/restart evidence. See [estate architecture](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/vision-and-architecture.md#server-extraction-and-enforceable-boundaries) and [supervision review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#gpu-supervision-and-context-delivery).

## Development and corpus acceptance — 2026-09-04

ADR-2008 is partial: normal development startup uses a timestamp-gated supervisor wrapper, with demonstrated misses for crate CUDA and manifest edits. ADR-2001 retains partial/staged corpus status despite complete closeout-extension coverage of the operative series. Four stale baselines still fail the current validator. See [development inputs](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/configuration-projection.md#development-restart-and-build-input-coverage) and [corpus debt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/canon-and-verification.md#visionclaw-operative-pack-coverage-and-baseline-debt).

## Remediation — 2026-09-05

- ADR-2045 — removed both dead supervision mechanisms. `src/actors/lifecycle.rs` (`ActorLifecycleManager`, `initialize_actor_system`, `shutdown_actor_system`) had no coupling and went first. `src/actors/supervisor.rs` (the generic `SupervisorActor`, `ActorFactory`, `SupervisedActorTrait`, `SupervisionStrategy`, `ActorFailed`, `InitiateGracefulShutdown`) followed once its one non-test coupling was resolved: `GraphServiceSupervisor` held a `parent_supervisor: Option<Addr<SupervisorActor>>` field settable only by `SetParentSupervisor`, which nothing ever sent — so the field was permanently `None` and the `Escalate` branch always took the stop path. The field, the message, its handler and the unreachable escalation branch were removed with it, which left `Escalate` as the top of the tree. `GraphServiceSupervisor` remained the only supervisor of the graph services; its own restart and `Escalate` code, which nothing reached, was removed on 2026-12-23 (see the ADR-2045 amendment under "Graph/service tree" above).
- ADR-2046 — removed the dead `SettingsActor` (`src/settings/settings_actor.rs`, never started outside its own disabled test), the already-disabled `src/handlers/tests/settings_tests.rs`, and six orphaned `src/config/*.rs` copies (`field_mappings.rs`, `physics.rs`, `services.rs`, `system.rs`, `validation.rs`, `xr.rs`) not declared in `src/config/mod.rs`; `OptimizedSettingsActor` and `crates/visionclaw-domain/src/config/*` remain the sole live definitions.
- ADR-2043 — the ADR-2003 full-disclosure flag pair (`RBAC_PUBLIC_READS=1` with `PUBKEY_VISIBILITY_FILTER=0`) is now rejected at boot on its own terms, unconditionally, rather than only as drift from a *declared* profile. The shipped `demo-open` compose posture is unaffected and a test asserts that for all three ratified profiles.
- ADR-2044 — session credentials fail closed and expire identically on every transport. `NostrService::get_session` enforced no expiry at all while `validate_session` did, so a WebSocket token outlived its REST equivalent indefinitely; both now share one `session_is_fresh` rule. `/ws/client-messages` resolves its token through the session realm instead of checking non-emptiness. Partial: the same defect in `mcp_relay_handler` and `multi_mcp_websocket_handler` is routed to the estate lead.
- ADR-2047 — settings-change broadcasts are emitted from one function and `physics` now emits, closing the per-category asymmetry. Recorded, but not yet useful: no client consumes `settingsUpdated` at all (the React validator knows `settings_update`), so the channel is dead end-to-end until vc-clients adds a handler.
- ADR-2049 — the production image's dependency-warming stage can fail again. `cargo build --release || true && cargo build --release --lib || true` could not fail for any reason, so a broken lockfile or an uncompilable dependency produced a green layer; the stage now gates on `cargo fetch --locked` and tolerates only the crate compile, which legitimately fails against the stub `build.rs`.
- ADR-2048 — re-verified every `file:line` in the sections above. Three compose citations pointed at unrelated lines (`RBAC_PUBLIC_READS` was cited at `:78`, a comment; the real lines are `:93`, `:94`, `:107`), the Editor default was cited at a doc-comment rather than `UserRole::default_authenticated()` (`src/models/rbac.rs:70`), the whole NIP-98 section in IDENTITY-authority-chain had drifted ~60 lines, and the crate census was stale (nine members → eleven, 25 actor files → 23). Two of these were caught by other leads reviewing my edits.
- ADR-2071 — inferred-edge materialisation is one implementation again. `GitHubSyncService::run_post_sync_reasoning` no longer hand-rolls edge selection: it calls `inferred_edge_materialiser` for the vacuous-axiom filter, the transitive-to-immediate parent reduction, asserted-pair suppression and the ≤8 parents-per-child cap (`src/services/github_sync_service.rs:1141` and `:1309`), so the live sync path and `OntologyPipelineService` now apply identical rules. The edges it writes also finally carry `metadata["inferred"]="true"`, so `edge_is_inferred` classifies sync-produced edges onto the client's inferred channel — previously they set `edge_type: "inferred"` and no metadata key, and rendered as ordinary asserted edges. Edge counts drop on deep hierarchies as intended: against real Whelk output over a 6-level chain plus a diamond, 67 entailments yielded 23 edges before and 12 after, the retained set a strict subset of the old one.
- ADR-2098 — `SOLID_POD_URL` names an endpoint that exists. Both defaults pointed at the JSS sidecar removed by ADR-032 M3 (`.github/workflows/ontology-publish.yml` had `http://jss:3030`, `env.example` had `http://visionclaw-jss:3030`); neither host resolves, so the ontology-publish deploy step could only fail DNS unless a repository variable overrode it. Both now default to `http://localhost:4000/solid` — the `/solid` scope the embedded `solid-pod-rs` actually serves on the server's own listener. The workflow's POST to `/.notifications` is annotated as a best-effort no-op on the embedded pod, where that path is a GET WebSocket upgrade, not a POST broadcast trigger.
- ADR-2101 — decision-elevation cases have a named durable case-state authority. `DecisionElevationActor` kept every open case in two in-process `HashMap`s with no repository field at all, so a crash between the kind-31404 publish and its bookkeeping silently lost an open governance decision (the ADR-2006 `partial` gap, and the VC-24.6 diagram divergence). Cases and decisions now persist through `DecisionElevationStore` (`src/adapters/decision_elevation_store.rs`) into the same `data/enrichment.sqlite3` the `ElevationActor` uses — case rows tagged `category="decision-elevation"`, decision rows carrying the ADR-2006 signed-event correlation — written durable-first on open and durable-before-in-memory on the PR stamp; at boot a pure `plan_reconciliation` reloads every non-terminal case and re-arms the merge poll, re-opens a PR whose approval crashed before it landed, and re-arms a case still awaiting a human, however old: no case is closed for its age (owner, 2026-12-28). An approval opens a pull request only where no page would be written over, and waits while the corpus repository does not answer. Resuming an approval can open a duplicate PR if the previous process died between creation and the durable stamp — recorded as follow-on 1 in ADR-2101, not closed.
- ADR-2110 — the VisionClaw judgment surfaces are instrumented against the augmentation conditions (PRD-augmentation-conditions, EXP-AC-002/004/005/006). `ElevationActor` gained the recovery posture ADR-2101 gave its sibling: (since 2026-12-28 no case is closed for its age and a new proposal carries no expiry, by the owner's decision "drop expiries for now"; the 14-day limit described here before is gone), boot reconciliation of durable `pending` rows through a pure `plan_elevation_reconciliation` before the first cycle, and an `elevation_expired` kind-31404 receipt, now only for a case closed at the unconfirmed-request bound or by the visibility rule, with a terminal durable status that does not depend on the receipt publishing (`src/actors/elevation_actor.rs`). Before this a kind-31403 arriving after a restart hit an empty in-memory `pending` map and returned early — the human's signed decision was dropped and the row sat `pending` for ever. The EL++ consistency gate's synthetic rejection carried the *human responder's* pubkey, so a reasoner outcome counted as a human override; it now carries the reserved non-DID actor `system:whelk-gate`, which `kpi_compute` excludes from the Trust Variance human-outcome series and from both terms of HITL Precision. HITL Precision itself is computed rather than stubbed: warranted ÷ decided over human-decided cases with the denominator always reported and no value at a zero denominator. Declared `intent` is persisted verbatim on `kpi_agent_events` (`migrations/sqlite/0006_kpi_agent_event_intent.sql`) and compared with the act at `/api/trace` (`src/services/intent_match.rs`). `AgentContext.confidence` became `Option<f32>` so the elevation paths' hardcoded `0.5` no longer reaches a reviewer as the agent's own confidence. The 20-character rationale gate is enforced server-side on `apply_decision` (`src/handlers/enrichment_proposals_handler.rs`), the single core both decide routes funnel through: a `high`/`critical` case decided with an absent or too-short rationale is refused with a structured HTTP 422 before anything is minted or persisted, and is never completed for the caller. Follow-ons open, not closed: that gate reads the case's *declared* `risk_tier` rather than the forum's not-yet-landed `effective_tier`, and the approve path still trusts relay-side admission with no in-process admin allowlist (the same deepsec `acl-check` MEDIUM that stands against `DecisionElevationActor`).
- ADR-2106 amendment (2026-10-19) — the embedded pod's ontology pull no longer writes resources sequentially. `services::ontology_pull` is generic over `OntologyPublication` (`src/services/ontology_pull.rs:30`, `:302`): container and ACL probes propagate errors and abort the pull (`:354-363`), and the resources plus manifest are published in one `publish_ontology` call (`:380`) to `PublishedStorage` (`src/services/ontology_generation.rs:33`), which stages an immutable generation and atomically switches an active pointer; the pod handler uses it as its filesystem backend (`src/handlers/solid_proxy_handler.rs:48`) and the client pins JSON-LD and Turtle reads to one generation (`schemaParser.ts:73`). Boot spawn is `src/main.rs:864-870`. Post-rename directory-fsync durability and old-generation garbage collection remain open (ADR-2106).
- ADR-2156 (2026-10-29) — amends ADR-2008. The dev loop's cost was the profile, not the diff detection. `[profile.dev-runtime]` (`Cargo.toml`) now overrides release's fat LTO and single codegen unit with `lto = "off"`, `codegen-units = 256` and `incremental = true`, and keeps `opt-level = 3`. `scripts/rust-backend-wrapper.sh` retries a failed build after cleaning only the root package, never with a full `cargo clean`. The root `build.rs` declares `.git/HEAD` only when it exists. Release builds are unchanged.

## Retired code (ADR-2238)

Deleted code in this area (server modules, client features, tests and scripts) is indexed by feature,
with the commit to mine, in [ADR-2238](adr/ADR-2238-retired-code-is-deleted-and-indexed-by-commit.md).
