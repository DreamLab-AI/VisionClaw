---
title: Security Profiles & Flag Matrix
doc_id: VC-SECURITY
version: 0.1.23
status: draft-for-ratification
changelog:
  - "0.1.23 (2027-01-01): `CO_ANALYSIS_OWNER_TRIAL` in the flag matrix (ADR-2275, proposed): off by default, nothing without `CO_ANALYSIS_EXPERIMENT`, and off in production whatever its value."
  - "0.1.22 (2026-12-28): `CO_ANALYSIS_EXPERIMENT` in the flag matrix (ADR-2279, proposed): off by default, and off in production whatever its value."
  - "0.1.21 (2026-12-28): the start checks the two pins it skipped: a declared profile needs `APP_ENV=production` and keeps `personal-context` out of the memory cloud. The profile is judged before any store is opened."
  - "0.1.20 (2026-12-25): a task spoken in a headset is proposed and confirmed at the server, and signed by the person (ADR-2262, proposed)."
  - "0.1.19 (2026-12-26): a decision must be signed unless the setting says no, and the proxy keeps the port on every route (ADR-2274); three questions are answered."
  - "0.1.18 (2026-12-26): the questions that wait for the owner are listed, with their register ids. No rule changed."
  - "0.1.17 (2026-12-24): presence rooms take a NIP-98 sign-in for this server's own address, room and challenge (ADR-2264, proposed); a localhost address only from the machine itself."
  - "0.1.16 (2026-12-24): held speech from a headset (ADR-2262, proposed): who may use it, its limits, and that a spoken name is looked up only in what the wearer was sent. `VISIONCLAW_ASR_URL` has no default."
  - "0.1.15 (2026-12-24): what people in a room are told of each other's selections passes the visibility rule for each receiver (ADR-2260, proposed)."
  - "0.1.14 (2026-12-23): `PRESENCE_ADMIT_ANY_KEY` added to the flag matrix (ADR-2236)."
  - "0.1.13 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.1.12 (2026-12-23): The boot-time profile assertion (ADR-2038) is described as built throughout; decision traces and KPI lineage need a power user under public reads."
  - "0.1.11 (2026-12-22): The entry on query-string tokens corrected; it still described /wss/agent-events as it was before 0.1.10."
  - "0.1.10 (2026-12-22): Every socket passes one check; no socket reads a query-string token; signed addresses are compared with configured origins; a claimed body hash is checked; login takes a fresh NIP-98 event only."
  - "0.1.9 (2026-12-21): Dev bypass is off by default; an unassigned pubkey is a Viewer; query-string tokens are ignored in release builds except on /wss/agent-events for legacy sessions; Agentbox items closed."
verified_commit: 
sources:
  - src/middleware/rbac_gate.rs
  - src/services/role_store.rs
  - src/models/rbac.rs
    - crates/visionclaw-domain/src/utils/visibility_filter.rs
  - src/utils/nip98.rs
  - src/handlers/socket_flow_handler/http_handler.rs
  - src/main.rs
  - docker-compose.unified.yml
  - .env
date: 2026-08-31
---

# Security Profiles & Flag Matrix

## Purpose

Single source of truth for every security-relevant runtime flag, the three
validated deployment profiles built from them, and the illegal combinations the
operator must never ship. Ground-truth order: live code > audit facts > legacy ADR prose.

## Current State

### Flag inventory (from code)

Every flag below is read directly from process env. The **code default** is what
the binary does with the var *absent*; the **compose default** is what
`docker-compose.unified.yml` injects. Where they differ, the compose value is the
shipped posture — that gap is called out in Known divergences.

| Flag | Purpose | Code default | Source (file:line) |
|------|---------|--------------|--------------------|
| `RBAC_PUBLIC_READS` | Allow anonymous safe-method (`GET`/`HEAD`/`OPTIONS`) reads across `/api` | **OFF** (fail-closed: absence requires auth) | `src/middleware/rbac_gate.rs:135-141` |
| `RBAC_ALLOW_OWNERLESS` | Permit boot with no Owner assigned in the role store | **OFF** (fail-closed: refuses to start, exit on no Owner) | `src/main.rs:746-768`, `src/services/role_store.rs:33` |
| `PUBKEY_VISIBILITY_FILTER` | ADR-060 drop-set: strip private nodes not owned by the session pubkey from the wire frame | **ON** (secure-by-default; only explicit `0`/`false`/`off`/`no` disables) | `crates/visionclaw-domain/src/utils/visibility_filter.rs:31-55` (env constant `:31`, `parse_visibility_flag` `:34`, memoised `filter_enabled` `:46`; moved out of `position_updates.rs` by the visibility-filter extraction) |
| `PRESENCE_ADMIT_ANY_KEY` | ADR-2236: opens the presence rooms that are not private to any key, for a demonstration | **OFF** (fail-closed: only `1` or `true` opens; a room admits keys with a role) | `src/services/room_admission.rs` |
| `CO_ANALYSIS_EXPERIMENT` | ADR-2279: co-analysis candidates, an experiment whose methods have not passed their test | **OFF** (only `1` or `true` opens; ignored, and logged once, wherever `production_determination()` says production) | `src/config/co_analysis.rs` |
| `CO_ANALYSIS_OWNER_TRIAL` | ADR-2275: beside `CO_ANALYSIS_EXPERIMENT`, lets an administrator load co-analysis questions about the real corpus, for an informal trial by its owner. Everybody with a stored role of Editor or above can then read them. It governs loading only: what was loaded stays readable without it, until it is erased or the experiment is off | **OFF** (only `1` or `true` opens, and only if `CO_ANALYSIS_EXPERIMENT` is on; ignored, and logged once, wherever `production_determination()` says production) | `src/config/co_analysis.rs` |
| `RBAC_GATE_MODE` | `report` downgrades `/api` denials to logs instead of 401/403 | **enforce** (`report` refuses to activate in release without dated `RBAC_REPORT_MODE_ACK`) | `src/middleware/rbac_gate.rs:83-125` |
| `SETTINGS_AUTH_BYPASS` | Legacy dev auth bypass | Codepath `#[cfg]`-stripped in release; **presence hard-fails boot** (exit 2) | `src/main.rs:105-150` |
| `VISIONCLAW_DEV_MODE` | **ADR-2039** LAN-local full auth bypass: in dev/`dev-auth` builds, `=1`/`true` grants dev-admin (`dev-mode-local-admin`) to **every** request — no NIP-98/token/peer check — across REST (`verify_access`), settings extractor, and WS handshake. Peer-agnostic by design (Docker SNAT hides origin). | **OFF by default** (`${VISIONCLAW_DEV_MODE:-0}` in the `dev` service only; opt in with `VISIONCLAW_DEV_MODE=1`, ADR-2039 as accepted on 2026-11-16); codepath `#[cfg]`-stripped in release and **presence hard-fails boot** (exit 2). Loud boot banner when armed. | `src/utils/auth.rs` (`dev_full_bypass_active`), `src/main.rs:105-150` |
| `ALLOW_INSECURE_DEFAULTS` / `--allow-skip-auth` | Dev auth relaxations | Same release refusal as above | `src/main.rs:105-150` |
| `APP_ENV` | Production signal; drives strict env validation & CORS lockdown | unset ⇒ non-production (permissive) | `src/main.rs:72-90`, `src/main.rs:957` |
| `RBAC_OWNER_PUBKEY` | Bootstrap the Owner role at startup | unset ⇒ no owner bootstrapped | `src/main.rs:738`, `src/services/role_store.rs` (`bootstrap_owner_from_env`) |
| `POWER_USER_PUBKEYS` | Legacy pubkeys mapped to `Admin` when unassigned | unset ⇒ no power users | `src/services/role_store.rs:512-527` (`effective_role`) |
| `VISIONCLAW_DEV_TOKEN` | Dev session token (`.env:197`) | dev builds only | `.env:197` |
| `RUVECTOR_PG_CONNINFO` | ADR-2133 memory cloud: libpq conninfo for the RuVector sidecar; use the SELECT-only `ruvector_reader` role. Sessions also force `default_transaction_read_only=on` | unset ⇒ `/api/memory-cloud*` answer 503 (disabled) | `src/services/memory_cloud_service.rs:41,56` |
| `MEMORY_CLOUD_EXCLUDE_NAMESPACES` | ADR-2133 privacy exclusion: namespaces (globs) never sampled, searched, counted or named on the wire | `personal-context`; an empty value keeps the default (fail-closed) | `crates/visionclaw-memory-cloud/src/config.rs:18,201` |
| `MEMORY_CLOUD_QUERY_PER_MINUTE` | ADR-2133 per-pubkey budget on `POST /api/memory-cloud/query` (shared across workers, spent only by admitted power users) | `30`, clamped 1–600 | `src/handlers/memory_cloud_handler.rs:101,223` |
| `MEMORY_CLOUD_SAMPLE`, `MEMORY_CLOUD_REFRESH_SECS`, `MEMORY_CLOUD_EMBED_URL`, `MEMORY_CLOUD_EMBED_MODEL` | ADR-2133 snapshot size, refresh cadence, embedder endpoint/model (not security-relevant; listed so the family is complete) | `6000` (500–20000), `900` s (min 60), `http://xinference:9997/v1`, `bge-small-en-v1.5` | `crates/visionclaw-memory-cloud/src/config.rs:190` |

`POD_DEFAULT_PRIVATE` and a distinct `NIP98_OPTIONAL_AUTH` env var are **not
present in this repo's code** at this commit — Pod-privacy defaults and NIP-98
optionality are governed structurally, not by these named vars (see divergences).

### Default-role & RBAC lattice

- Effective role precedence: explicit assignment → `Admin` if power-user → else
  the configured unassigned-signer default: **`RBAC_DEFAULT_ROLE`**
  (`editor`|`viewer`, parsed fail-closed in `src/services/role_store.rs`
  `parse_default_role`), defaulting to **`Viewer`** when unset or empty
  (2026-12-20; it was `Editor` for pre-RBAC compatibility until then). Under
  `viewer`, an *unassigned but authenticated* pubkey reads only until an Admin
  grants a role; `editor` is an explicit opt-in that the demo-open and
  single-tenant profiles allow. Unrecognised values (including `admin`/`owner`) fail
  closed to `viewer` — the env var can narrow access, never widen it.
- Any error in role lookup **fails closed to `Viewer`**, never up
  (`src/services/role_store.rs:523-526`).
- `/api` gate policy (`rbac_gate.rs:144-190`): public allowlist
  (`/api/auth/*`, health probes); `/api/client-logs` needs any signed-in user;
  `/api/admin/*` needs `Admin` for every method; safe reads public iff `RBAC_PUBLIC_READS`; mutations need
  `WriteSettings` under `/api/settings` and for `/api/bots/settings-command`, else `WriteGraph` (denies Viewer writes).

### Who may approve a change to shared knowledge (2026-12-20)

- **`VISIONCLAW_DECISION_APPROVERS`** names the keys whose signed kind-31403
  decisions are accepted as attributed: comma- or space-separated entries,
  `<key>` for a human approver or `<key>:custodial` for a key an agent holds on
  the owner's behalf; a key is 64-hex (`did:nostr:` accepted) or an `npub`.
  **Default: empty, so nobody can approve by signature** until it is set (in
  the deployment's env file, which compose passes to the container). An unknown
  label or malformed entry refuses start-up (exit 2) and, at request time,
  means nobody (`src/services/signed_decision.rs`, ADR-2233).
- **Agent-only sign-off** (a custodial key approving a proposal signed by a
  custodial key or this service's agent key, no human anywhere): allowed by
  default in development, refused in production (`is_production_profile`).
  `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF` overrides either way; turning it on in
  production also needs `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION`
  or start-up is refused. Every such approval is marked `no_human_signer` and
  listed at `GET /api/broker/decisions/agent-only`.
- **Headset signing** (NIP-46): a headset decision is honoured only for a
  device key a human paired to their own remote signer
  (`/api/broker/headset-signer/pairings`; pairing store
  `data/headset-signer.sqlite3`, mode 0600, not encrypted at rest). Unavailable
  while `VISIONCLAW_DEV_MODE` is on. Signer wait:
  `VISIONCLAW_HEADSET_SIGNER_TIMEOUT_SECS` (default 120).
- The decide routes (`POST /api/enrichment-proposals/{id}/decide`, service key;
  `POST /api/broker/cases/{id}/decide`, power user) attribute a decision only
  from a `signed_decision` (kind 31403) that verifies with `nostr-bbs-core`,
  answers the signed kind-31402 (`signed_request`, or the server's own request
  journal) and the stored case, is not signed by the 31402's signer and is
  signed by a roster approver. Without one the decision is recorded
  unattributed and writes nothing back; a body `broker_pubkey` and the HTTP
  caller's identity are never attribution. A replay of the same signed event
  is a no-op.
- `POST /api/ingest/writeback`, `POST /api/decisions/record` and the
  `/api/ontology` writes to stored facts (`/derived` included) carry no
  human-signed decision and have no known caller, so each answers 403
  `unsigned_write_disabled` unless `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`
  (ADR-2245).
  The rules below and in ADR-2006 apply once they are enabled.
- `POST /api/ingest/writeback` requires an authenticated caller with Admin or
  Owner and attributes to that caller; a disagreeing `approvedBy` is refused.

### NIP-98 replay resistance (landing 2026-08-31)

Two-layer scheme (`src/utils/nip98.rs`): (1) a 60s freshness window
(`TOKEN_MAX_AGE_SECONDS`), and (2) a **single-use replay cache** — after
validation the event id is atomically claimed under a mutex
(`claim_event_id`) with a TTL of `2 × 60s`, closing the
previously-open replay-within-window gap. Concurrent presentations of the same id
cannot both win (single lock acquisition). The cache keys on a **monotonic
`Instant`** so a backward clock step cannot extend entry lifetimes, and enforces
a hard `REPLAY_CACHE_MAX_ENTRIES` ceiling (100 000): once full, new auth is
rejected fail-closed with `ReplayCacheFull` (mapped to 503) rather than evicting
a live id — evict-oldest would let a signature flooder purge a genuine id and
re-enable replay.

**Body.** When an event carries a `payload` tag, `src/middleware/signed_body.rs`
compares it with the body (at most 2 MiB) before any gate runs. A write whose event
has no such tag is still accepted, with its body unbound (ADR-2002, open). The web client and the headset
(since 2026-12-25) send the tag with every text body.

**Process-local scope:** the cache lives in one process's memory. Replay
protection does **not** span replicas; horizontal scaling requires shared
storage (e.g. Redis) or sticky routing so every presentation of a token lands on
the same process. The deployment runs one server process (four worker threads,
one cache), and start-up holds it to that: the server locks its data directory
(`src/utils/sole_process.rs`) and a second one that finds it locked exits.

The lock is on the file `visionclaw-server.lock` in `DATA_DIR`. A second lock, on
`.visionclaw-pods.lock` in `SOLID_DATA_ROOT`, stops a server or a command that has another
`DATA_DIR` but the same pods. Neither lock can see:

- a server whose `DATA_DIR` and `SOLID_DATA_ROOT` are both other directories, even ones whose
  files are links to the first one's, or copies, or on another machine;
- a server that started before the lock file was deleted. The first keeps its lock on
  the deleted file and the second makes a new one. Never delete it: it is empty, and a
  stopped server leaves no lock behind.

In both cases a signature could be used once on each server. Run one server for each
public address.

### Pubkey visibility filter (landing 2026-08-31)

Default **ON**: `parse_visibility_flag` (`crates/visionclaw-domain/src/utils/visibility_filter.rs:34`) is the single reader, consulted through `filter_enabled()` (`:46`) by every position path (the live stream and a client's catch-up chunk, `client_coordinator_actor.rs:657`, `:684`) and by the agent-action fan-out (`:614`). The
pure drop-set logic (`visibility_filter.rs`) is fail-closed: a missing session
pubkey drops every private node, yielding a public-only graph. Public nodes are
unaffected, so default-on is behaviour-neutral for all-public deployments.

### Outbound visibility surface (sweep 2026-11-06)

Every path that carries node ids, labels, metadata or per-node values to a caller goes through one policy: `visible_subgraph` / `NodeVisibility` (`crates/visionclaw-domain/src/utils/visibility_filter.rs`), reached from handlers through `src/handlers/graph_access.rs`. A hidden node gets exactly the reply a node that does not exist gets.

- **One gate API.** `caller_view` (`graph_access.rs:23`) for routes that read the graph; `gate_for_graph` / `caller_gate` for routes whose result comes from a whole-graph actor. Whether a caller sees everything is asked of the nodes (`node_is_visible`), never of whether their view is the same graph again: a view is another graph as soon as a link to an unpublished page is cut out of some text, also for somebody who sees every page (test `tests/a_private_note_leaves_the_whole_view_whole.rs`). No gate therefore says nothing about text; a route that gives out text takes it from the view, which the gate builds only when it is asked for. `CallerGate` (`:82`) carries the visible node ids (`VisibleIds`) and the visible GPU positions (`VisibleSlots`) as distinct types: GPU answers are filtered by position, id-keyed results (DBSCAN clusters, CPU answers) by id, and a position counts only while its node's id equals it (fail closed on drift; test `ids_and_positions_are_distinct_sets_on_a_non_compact_graph`). The four per-route variants it replaces (`pathfinding.rs` `gated_view`, `semantic_handler.rs` `visible_ids`, `clustering_handlers.rs` `caller_clusters`, `pagerank_handlers.rs` `gate_for`) are gone or now thin calls into it. A route that chooses between the whole-graph run and the caller's view asks again after the run (`whole_or_view`, `after_run`): a page may be hidden, or a hidden one added, meanwhile. The whole result goes only to a caller who sees everything then too, on a graph with the same numbers.
- **Computed over the view, not filtered after.** For a caller whose view hides nodes, SSSP, point-to-point, connected components, APSP (landmark rows, `k x n`), communities (modularity local moving), modularity and PageRank are computed on the CPU over that view and keyed by visible node id (`src/handlers/api_handler/analytics/visible_analytics.rs`; shortest paths through the one CPU Dijkstra, `src/services/pathfinding.rs` `single_source`). Structural anomalies (LOF / Z-score over layout positions) and semantic centrality are still filtered on the way out: their inputs are positions or analyser scores that hidden nodes shaped, and a recompute over the view would not remove that.
- **What a whole-graph grouping still tells, accepted.** The groups on the wire and in `/clustering/status` come from one run over the whole graph. Hidden members are cut out, but a group keeps its number, and its rank and colour follow its whole size; a missing number may be a group of which the caller sees nothing (ADR-2206); and a DBSCAN cluster smaller than `minPoints` tells of hidden neighbours.
- **People in a room (ADR-2260, proposed).** The id of a node somebody holds or has selected is sent to another person only if both may see it, decided for each receiver at each send (`src/actors/room_roster.rs`, over `src/services/node_sight.rs`). A graph that cannot be read names nothing. Labels are never sent. Test: `tests/desk_presence.rs`.
- **Finding a node by voice (ADR-2262, proposed).** The headset looks a spoken name up in the labels it was sent, so a hidden node is answered as one that does not exist. The server returns the words and looks nothing up. Speech needs the Editor role, read again when an utterance starts and when it ends; limits are 12 s of audio, one utterance at a time and 20 a minute for each user, over all their sockets. Audio goes only to `VISIONCLAW_ASR_URL`, which has no default. A socket signed in by the answer to a challenge, as on an unencrypted home network, may do held speech and nothing else (ADR-2075, amended 2026-12-25).
- **A task for an agent by voice (ADR-2262, proposed).** The server holds the proposal. The confirmation is an event signed with the headset's key over all that the card shows, and is compared with it, so the socket alone neither sends a task nor changes one (kind 27262, used for nothing else). It works once, within 60 s, on the same socket and for the same user, and the role is read at both steps. It is then signed by the person's own signer, never by the server or the headset, and sent to the forum, which applies its own rules. Neither the text nor the agent's name is logged; the log has the proposal's id, the asker's key and how it ended. Off unless `VISIONCLAW_TASK_BOARD` is set. The older voice ways, recordings and `voice_command`, give no agent work at all, whatever the speaker's role (`voice_authority.rs`; tests `a_recording_reads_and_gives_no_agent_work`, `a_spoken_settings_change_starts_no_agent`, `a_command_to_an_agent_is_answered_and_not_sent`).
- **An agent's result in the forum (ADR-2262, proposed).** `/api/broker/results` shows a board that the server reads with its own key, so it answers only a headset whose paired person the forum names as an admin, besides the scope's own power-user rule. An approval repeats what was shown and is refused if the board says otherwise before or after the signature. The headset takes no decision on one over an unencrypted connection. The decision is the person's signature, never the server's.
- **The position stream.** Which nodes a session is sent is worked out by number, once per identity, without a view and away from the coordinator's thread (`client_coordinator_actor.rs` `compute_node_sets`). At a graph change, and when a session signs in as somebody else, its set is void at once and it is sent nothing until the new one is there (tests `a_page_that_becomes_private_is_not_sent_while_the_new_set_is_computed`, `another_identity_does_not_inherit_the_node_set`).
- **Counts.** `/api/files/refresh_graph` and the `/wss` `state_sync` state the caller's view's counts (`graph_access::visible_counts`, `:200`); `/api/graph/positions` takes `numNodes` and the bounding box over the visible positions. `/api/analytics/stats`, `/gpu-status` and the analytics socket give the engine's node and edge counts only to a caller who sees everything, anyone else those of their view (`performance_handlers.rs` `stats_for`); the numbers of components and, on the socket, of clusters are left out for them. `/api/health/physics` does not tell the engine's node count to anyone. An empty graph, which is also what an unreachable graph actor yields, never counts as everything. Totals over the whole ontology store (validation reports, `/api/ontology-physics/constraints` and `/trust-status`) are `null` for a caller from whom something is hidden (`HiddenClasses::told_report`, `graph_access::sees_every_page`). Which classes are hidden is known from the pages only, so while no page is loaded every ontology read that names classes is refused to everybody with 503 (`graph_access::pages_not_loaded`), a report on `/wss` with `status: error`. The simulation's convergence telemetry (`settled`, `stableFrameCount`, `kineticEnergy`) is global and carries no node identity.
- **Routes gated by the sweep:** `GET /api/analytics/insights` and `/insights/realtime`, `POST /api/analytics/pathfinding/apsp`, `GET /api/semantic-forces/hierarchy-levels`, and the `0x23` agent-action frames (`ClientManager::broadcast_agent_actions`, per-identity drop-set as for positions). Each has a test pairing a hidden node with an absent one. The sweep table with every path, its gate and its test is in the lane report.
- **Shares.** A share is never created without an authenticated creator; its creator may delete it, and a power user may delete a legacy share recorded with no creator (`graph_export_handler.rs` `may_delete_share_as`).
- **Metadata scrub.** Besides `topic_counts`, `is_subclass_of`, `belongs_to_domain` and `tags`, wikilinks to hidden pages are cut out of the authored `definition` (row and node). Plain frontmatter text (`domain`, `source_domain`) is still left alone, by design.
- **Ontology store, per-caller deny-list (0.1.6).** `vault/mod.rs:168-170` admits a formal class page with `public: false` into the KG, so the Oxigraph ontology store holds classes the graph hides. Every `/api/ontology` read and every `/api/ontology-agent/*` route now builds a per-caller deny-list of the class IRIs of graph nodes hidden from that caller (`graph_access::caller_hidden_classes`, which fails closed with 503 when the graph cannot be read) and scrubs through `services/ontology_visibility.rs` (`HiddenClasses`, a pass-through when the set is empty). A hidden class answers exactly as a class never stored (same status and body); the class hierarchy shows gaps where hidden classes were (operator decision). Tests: `ontology_agent_handler::hidden_class_tests`, `ontology_handler` hidden-class tests, `graph_access` deny-list tests. Residuals, not filtered faithfully: SPARQL `ASK`, aggregates, queries that do not project the class, and literal forms (both SPARQL routes are power-user only); inferences computed over the whole store on routes outside per-view reasoning (the SPARQL routes over the inferred named graph, which still holds the whole-store closure; the OWL validator's `inferred_triples` in `GET /api/ontology/inferences` and the validation reports, scrubbed only of triples naming a hidden class; `POST /api/ontology/apply`, not reviewed); ontology nodes without `owl_class_iri` (stored under a slug-derived IRI the deny-list does not catch); `jev_nlq` and `natural_language_query_service`, which query the store outside these routes.
- **Ontology store, per-view reasoning (0.1.8).** The Whelk closure is computed over the whole store, so `A ⊑ H ⊑ B` yields `A ⊑ B` even with `H` hidden, and the deny-list scrub (which drops only pairs naming `H`) served it, placing `H` in the hierarchy. For a caller whose deny-list is non-empty, every inferred read is now re-derived over that caller's view: `services/ontology_view_reasoner.rs` (`ViewReasoner::closure`, `:203`) runs a fresh Whelk over the visible class declarations and asserted axioms (`HiddenClasses::axioms`, every axiom naming a hidden class dropped) plus the NarrativeGoldmine property hierarchy, the same input the post-sync reasoner uses. The reply serves only inferences both the view's closure and the whole-store closure hold, so a gated answer never states more than a full-access one. In the current wiring the agent routes' shared engine (`main.rs:553-565`) is never classified, so those routes serve no Whelk inference to any caller and no view is reasoned over for them. The live exposure was the stored-run reads. Routes: `/api/ontology-agent/check`, `/discover`, `/read`, `/traverse` (`ontology_query_service.rs` `hierarchy_for`, `:271`, through `loaded_hiding`, `:299`), `/api/ontology/inference/results` and `/api/ontology/inferred` (`ontology_handler.rs` `view_inference_results`, `:686`, and `view_inferred_graph`, `:1164`). The gated `/inferred` graph is the view's run written into a scratch in-memory store by the production writer and read back, so its `runId` and run activity are content-addressed over the view's run and the whole-store run id is never named. A full-access caller (empty deny-list) keeps the shared cached path, pinned by a golden captured before the change and by a reasoner that always fails and is never run. Fail closed: an unreadable store, a reasoner error or a reasoner panic answers 503 (`VIEW_REASONING_UNAVAILABLE`), never the whole-store result. Cost, measured on a synthetic corpus shaped like the live store (9,244 classes, branching ≈5, depth to 16, 10,243 axioms, 5% hidden; `dev` profile, `opt-level = 1`; `ontology_handler::per_view_reasoning_tests::per_view_reasoning_cost`, `#[ignore]`d): whole-store Whelk 0.88 s for 148,247 inferences, per-view Whelk 0.78–0.86 s (118,139 inferences). Over the ~500 ms threshold, so the closure is cached per view: one slot per deny-list (SHA-256 of the hidden set; no caller-view digest existed to reuse) holding the closure of one store state (SHA-256 over the visible input), up to 32 views with the oldest evicted. A store change replaces the view's slot, so a stale closure is neither served nor kept, and concurrent misses reason once. The derived replies are cached the same way, their state being the view's and the stored run id: a gated `/inference/results` costs 2.2 s on first read and 0.37 s after that, and a gated `/inferred` costs 10 s (the scratch render) on first read and 0.34 s after that. The warm cost is the repo reads that build the digest; full-access `/inferred` takes 0.05 s. Release-profile (`opt-level = 3`) timings are not measured. Tests: `ontology_agent_handler::per_view_reasoning_tests`, `ontology_handler::per_view_reasoning_tests`, `ontology_view_reasoner::tests`.

### Named validated profiles

Each profile is an **exact** flag set. Anything not listed takes its code default.

| Flag | `demo-open` | `single-tenant` | `multi-user-locked` |
|------|-------------|-----------------|---------------------|
| `RBAC_PUBLIC_READS` | `1` | `0` | `0` |
| `RBAC_ALLOW_OWNERLESS` | `1` | `1` | `0` |
| `RBAC_OWNER_PUBKEY` | unset | set (64-hex) | set (64-hex) |
| `RBAC_DEFAULT_ROLE` | `viewer` (or `editor`) | `viewer` (or `editor`) | `viewer` |
| `PUBLIC_DEMO` | `read-only` | any | any |
| `PUBKEY_VISIBILITY_FILTER` | `1` | `1` | `1` |
| `RBAC_GATE_MODE` | enforce | enforce | enforce |
| `APP_ENV` | `production` | `production` | `production` |
| `SETTINGS_AUTH_BYPASS` etc. | unset | unset | unset |
| `MEMORY_CLOUD_EXCLUDE_NAMESPACES` | ⊇ `personal-context` | ⊇ `personal-context` | ⊇ `personal-context` |

- **`demo-open`** — public read-only kiosk, held read-only by `PUBLIC_DEMO=read-only` (ADR-2245). Anonymous reads on, no owner required,
  visibility filter still on so only `public::true` nodes reach the wire. Every
  role is refused writes: under `/api`, moving and pinning over `/wss`, and the
  sockets that write (`/wss/agent-events`, `/ws/client-messages`). This is the closest profile to today's shipped
  compose posture.
- **`single-tenant`** — one operator, private graph. Reads require auth; an Owner
  is bootstrapped; ownerless boot tolerated for the legacy `POWER_USER_PUBKEYS`
  path. Setting `RBAC_DEFAULT_ROLE=editor` is acceptable here because the operator
  controls who can authenticate.
- **`multi-user-locked`** — hardened multi-tenant. Owner mandatory
  (`RBAC_ALLOW_OWNERLESS=0` ⇒ hard-fail without an Owner), no anonymous reads,
  visibility filter on, and `RBAC_DEFAULT_ROLE=viewer` so an unknown-but-valid
  NIP-98 signer is read-only until an Admin grants a role (least-privilege
  admission; closes the former open item where any valid signer was an Editor).

### Illegal combinations

| Combination | Why it is illegal | Enforcement |
|-------------|-------------------|-------------|
| `SETTINGS_AUTH_BYPASS` / `VISIONCLAW_DEV_MODE` / `ALLOW_INSECURE_DEFAULTS` set in a release build | Promotes dev auth relaxation to production | **Hard-fail at boot**, `src/main.rs:105-150` |
| `--allow-skip-auth` argv in release | Same | Hard-fail, `src/main.rs:107-113` |
| `NODE_ENV=development` + `DOCKER_ENV` both set | Dev config in a container image | Hard-fail, `src/main.rs:127-134` |
| `RBAC_GATE_MODE=report` in release without `RBAC_REPORT_MODE_ACK=<today UTC>` | Would silently disable `/api` auth | Refuses to activate, falls back to enforce, `rbac_gate.rs:96-111` |
| `RBAC_ALLOW_OWNERLESS=0` with no `RBAC_OWNER_PUBKEY` and no prior Owner | Permanent lockout / unmanageable RBAC | Refuses to start (`PermissionDenied`), `src/main.rs:746-768` |
| `RBAC_PUBLIC_READS=1` with `PUBKEY_VISIBILITY_FILTER=0` | Anonymous reads *and* private nodes on the wire = full data disclosure | **Machine-enforced — ADR-2043** (2026-09-05): an unconditional rule in `evaluate_effective_profile` (`src/config/security_profile.rs:422`) keyed on the pair itself, so it fires whether or not a profile is declared. Before ADR-2043 this pair was caught only *indirectly* — it matches no named profile, so it raised `ProfileDrift` when a profile was declared but merely classified as `Unnamed` when none was, and `Unnamed` is not itself fatal |
| `APP_ENV` unset in a public deployment | Skips strict env validation and CORS lockdown (`main.rs:72-90,957`) | Under a declared profile a release build refuses to start unless `APP_ENV` is exactly `production` (ADR-2038). A release build with no profile declared is refused anyway |

## Known divergences & open items

- **Shipped compose posture is open-by-default, and inverts two code defaults.**
  `docker-compose.unified.yml:111-112` sets `RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"`
  and `RBAC_ALLOW_OWNERLESS: "${RBAC_ALLOW_OWNERLESS:-1}"` — both are code-default
  **OFF/fail-closed** (`rbac_gate.rs:135-141`, `public_reads_enabled()` ending
  `.unwrap_or(false)`; `main.rs:746-768`, which refuses to start without an Owner
  unless the flag is set). The image therefore boots owner-less with anonymous
  reads unless an operator overrides the `.env`. `PUBKEY_VISIBILITY_FILTER=1`
  (`docker-compose.unified.yml:125`) matches the code default
  (`visibility_filter.rs:34`, `parse_visibility_flag` defaults ON). Net shipped
  posture ≈ `demo-open`. This is a deliberate compatibility trade-off (matches
  legacy ADR-142 open-by-default) and **stays**: the profile it realises is now
  named and ratified by ADR-2027, so the earlier "needs a named profile"
  condition is met. The running env is checked against the named profiles at
  boot (ADR-2038, built: `assert_effective_profile_or_exit`,
  `src/config/security_profile.rs`): any finding, a missing declaration
  included, stops a non-debug build before it listens.
  The code default and the compose default are two distinct facts and are cited
  separately here per ADR-2087.
- **What public reads show.** With `RBAC_PUBLIC_READS=1` anonymous callers read
  the graph and `/api/kpi/summary`. The routes that name who proposed or decided
  something need a power user in every profile: `/api/trace`,
  `/api/insight-loop/trace` (and `/{case_id}`), `/api/decisions/{urn}/trace`,
  `/api/kpi/lineage/{snapshot_id}` and `/api/broker/*`
  (`tests/governance_reads_auth.rs`).
- **Unassigned authenticated pubkey is a Viewer by code default**
  (`UserRole::default_authenticated`, `src/models/rbac.rs`). The development
  compose service has the same default (ADR-2245); `RBAC_DEFAULT_ROLE=editor`
  opts out, and an unrecognised value fails closed to `viewer`.
- **`?token=` on WebSocket upgrades: closed (2026-12-22).** No socket reads it, in
  any build (ADR-2058). `/wss/agent-events`, the last that did in a release build,
  takes a signed event only, as does `/ws/client-messages`.
- **`SETTINGS_AUTH_BYPASS=false` and `APP_ENV=development` sit in `.env`**
  (`.env:36,39`). Harmless in a dev build; in a release image the mere presence of
  `SETTINGS_AUTH_BYPASS` hard-fails boot — the `.env` must be scrubbed for release.
- **SOPS never executed** (legacy ADR-109, Accepted 2026-05-09): `.env` is
  plaintext today, no SOPS artifacts in-tree. Secrets management is an open item.
- **Agentbox** was retired on 19 December 2026; its open items are closed with it.
- **Key custody / rotation frozen** (legacy ADR-081) and **delegated admin frozen**
  (legacy ADR-094), both 2026-07-03. NIP-26 delegation not wired — the Nostr bridge
  re-signs under the bridge key (fail-closed NIP-26 deferred to unbuilt Phase 5).
- **`POD_DEFAULT_PRIVATE` / `NIP98_OPTIONAL_AUTH` absent** as named env vars — the
  brief's expected flags do not exist at this commit; Pod default-privacy and NIP-98
  optionality are structural, not flag-driven. Recorded so a future reader does not
  hunt for a non-existent switch.

## Questions for the owner — 2026-12-26

Nothing below has been changed on an assumption; an answer names the record that carries it. The register in VisionFlow (`docs/open-work/register.jsonl`; this repository's rows in [TODO-unified.md](TODO-unified.md)) keeps their state under the id given.

| Question | Today, and what is recommended | Id |
|---|---|---|
| Who may run direct ontology queries? | On hold by the owner since 2026-12-25. Nothing about it changes until the owner answers. | VC-DIRECT-QUERY-ACCESS |
| May the proxy pass the host with its port to the pod routes? | **Answered 2026-12-26 (ADR-2274):** yes. Every route of both nginx files keeps the port. | VC-POD-PROXY-PORT |
| What applies when the setting for signed proposals is missing? | **Answered 2026-12-26 (ADR-2274):** signatures are required. Only `0`, `false`, `no` or `off` makes them optional. | VC-PROPOSAL-SIGNATURE-DEFAULT |
| Does `GET /api/ontology/class-count` give everybody the full count? | **Answered 2026-12-26 (ADR-2274):** it stays as it is: the full count, hidden classes included. | VC-CLASS-COUNT-SCOPE |
| Does a release build start when a line of `.env` cannot be read? | Today it names the line, ignores the rest of the file and starts. No recommendation recorded. | VC-ENV-LINE-UNREADABLE |

## Invariants (must not silently change)

1. Absence of any security flag must **widen nothing** — every flag fails closed
   except `PUBKEY_VISIBILITY_FILTER`, which fails *safe* (filter on) with the same effect.
2. `default_authenticated()` (`Viewer` since 2026-12-20) and the `Editor`
   mapping are load-bearing: changing the default role silently re-grants or
   revokes write access estate-wide.
3. Release builds must retain the boot-time refusal of dev-auth env/argv
   (`main.rs:105-150`) and the report-mode acknowledgement gate.
   `tests/startup_refusals.rs` starts a real release build with each of them; the command, and which changes call for it, stand there above `release_build`.
4. NIP-98 must keep both layers — window **and** single-use cache. Removing the
   cache re-opens replay-within-60s. The cache is **process-local** by design:
   replay protection does not span replicas, so any multi-replica deployment must
   add shared-state (Redis) or sticky routing before it can rely on this
   invariant. The hard capacity ceiling must fail closed (reject, `ReplayCacheFull`
   → 503), never evict a live id.
   A token is verified **once per request**: layered checks (`RbacGate` over
   `/api`, an inner `RequireAuth`, a handler's `verify_*`) reuse the identity the
   first verification left in the request extensions and only narrow the level
   (`src/utils/auth.rs:265-289`). Re-verifying the same header answers 401
   "Token replayed" and locks NIP-98 callers out of every stacked scope
   (`tests/rbac_gate_require_auth_stacking_test.rs`).
   Payment handlers use this same verifier and `nip98_request_url`. Authenticated
   payment POSTs require a payload tag matching the transmitted JSON bytes;
   GET handlers use `BodyBinding::NoBody`. A token is spent after successful
   authentication even if the payment operation subsequently fails. Clients must
   sign the body and mint a fresh token for each attempt; a fresh-token retry is
   not an idempotency guarantee (`tests/pay_nip98_test.rs`). The cache remains
   process-local, and `/pay` currently maps capacity failures to 401 rather than
   the 503 availability signal specified above. Wallet migration and deployment
   qualification remain separate work.
5. `RBAC_PUBLIC_READS=1` and `PUBKEY_VISIBILITY_FILTER=0` must never coexist in a
   deployed profile (full-disclosure combination). Enforced at boot by ADR-2043
   as an unconditional rule, independent of whether a profile is declared.
6. The security profile is asserted **before any store is opened or the listener binds**
   (`assert_effective_profile_or_exit`, called from `main` once the data directory is claimed).
   A production artefact with any finding exits 2 (ADR-2038). Every row of the profile table
   is checked, `APP_ENV` and `MEMORY_CLOUD_EXCLUDE_NAMESPACES` included.
7. Every `/api/memory-cloud*` endpoint, health included, requires a
   **NIP-98-signed power user** (Admin role or a `POWER_USER_PUBKEYS` key)
   regardless of `RBAC_PUBLIC_READS` and `DEV_AUTH_LOOPBACK` (a header-chosen
   pubkey proves nothing), except under the dev bypass: `VISIONCLAW_DEV_MODE=1`
   admits every caller as a power user (ADR-2133 amendment, operator decision).
   That bypass is compiled out of release builds, which refuse to boot with the
   variable set, so production keeps the signed rule. With dev mode on, the
   dev host's published ports expose non-excluded memory to whatever they are
   bound to: `127.0.0.1` unless `VISIONCLAW_BIND` says otherwise.
   Clients see fixed error strings only, and the vectors blob is
   `Cache-Control: no-store` (ADR-2133).

## Change process

Any new security-relevant env var, or any change to a default in this matrix,
requires: (1) updating this table with the new file:line; (2) confirming the
fail-closed invariant; (3) adding it to the illegal-combinations table if it can
interact badly; (4) bumping `version` and re-recording `verified_commit`. Compose
default changes require an accompanying named-profile update. Legacy ADR prose is
evidence, not authority — cite it, do not defer to it.

## Replay closeout qualification — 2026-09-04

ADR-2002's bounded process-local cache remains implemented in the inspected source. [Isolated helper evidence](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/runtime-ingress.md#visionclaw-replay-and-operation-boundaries) confirms capacity and TTL semantics without certifying full authentication. Acceptance still needs combined clock boundaries, restart/replicas, route-specific payload binding and fresh-token/idempotent retries after downstream failure. Single-use authentication does not itself establish exactly-once mutation.

## Visibility closeout qualification — 2026-09-04

ADR-2003's default-on parser and both inspected initial/position output filters are present. Six domain filter tests pass. [Output coverage and acceptance](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#visibility-defaults-and-output-coverage) still require metadata write authority, canonical owner identity, alternate output inventory and client-state behaviour after visibility/owner changes. A flag default is not proof of every private-data boundary.

## Development/release acceptance qualification — 2026-09-04

ADR-2037/2038 remain proposed controls, not established release-image/profile assertions. Nine [extracted-helper build cases](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#development-bypass-and-release-identity) confirm that non-debug plus dev-auth still allows the full bypass, whereas non-debug without it rejects any present VISIONCLAW_DEV_MODE value. ADR-2039's dependency wording is corrected. Shipped feature identity, pre-listener profile validation, report-mode interaction and actual REST/WS/headset behaviour require separate receipts.

## Profile dependency reconciliation — 2026-09-04

ADR-2012 is partial: report mode is reachable with acknowledgement in a non-debug build and does not expire automatically in an existing middleware instance. ADR-2026's hygiene evidence applies only without debug/dev-auth; ADR-2027 remains a partial four-setting profile model. [Effective-policy requirements](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) add build features, full bypass, report mode, public prefixes and power-user fallback to release acceptance. Prior helper source hashes still match; no live profile was certified.

## Remediation — 2026-09-05

- **ADR-2087** — Correct the deployment-profile documentation to match the code
  defaults. Retires the stale "no flag exists to select the default role" bullet
  (`RBAC_DEFAULT_ROLE_ENV` is `role_store.rs:41`, parsed at `:195`, fail-closed at
  `:204`); re-cites the `?token=` WS path from `http_handler.rs:342-354` to the
  actual `:139-152` (query lookup at `:148`); re-cites the open-by-default bullet
  to `docker-compose.unified.yml:111-112` / `rbac_gate.rs:135-141` /
  `main.rs:746-768`; and records that ADR-2027 satisfies the "needs a named,
  ratified profile" condition. Machine selection was ADR-2038's open item then;
  it has since landed (below). Compose defaults are unchanged — demo-open is ADR-2027's decision.
- **ADR-2086** — Assert in CI that release images exclude the `dev-auth` cargo
  feature, implementing ADR-2037's decision as an actual gate in
  `.github/workflows/ci.yml`. `src/main.rs:154-156` remains the no-op hygiene stub
  under `#[cfg(any(debug_assertions, feature = "dev-auth"))]`, so the gate is what
  prevents such a binary reaching production.
- **ADR-2038 landed (vc-core, 2026-09-05)** — the profile matrix above is now
  **machine-asserted at boot**, not advisory prose.
  `src/config/security_profile.rs` resolves the profile from
  `VISIONCLAW_SECURITY_PROFILE` (`:55`) or classifies the observed flags when it
  is unset, and `assert_effective_profile_or_exit` (`:528`) exits 2 on any
  finding in a production artefact. Note the implementation tracks **seven**
  flags (`PROFILE_FLAGS`), not the four ADR-2027 originally named — it
  adds `RBAC_OWNER_PUBKEY` and `RBAC_GATE_MODE`, both of which the table above
  has always carried, and `PUBLIC_DEMO` (ADR-2245). ADR-2027 is corrected. The 2026-09-07 closeout now
  rejects both a missing declaration and an unsupported combination in every
  non-debug build, including a release build carrying `dev-auth`.

- **ADR-2043 (vc-core, 2026-09-05)** — makes the full-disclosure pair a
  first-class unconditional rule rather than an indirect profile mismatch. See
  the "Illegal combinations" row and Invariant 5.

## Required migration for 2026-09-07 profile admission

Before starting an updated release binary, explicitly set
`VISIONCLAW_SECURITY_PROFILE` to one of the three names in the table above and
set all seven matching flags. Compose forwards this variable without choosing a
profile. The Compose defaults match no profile by themselves: `demo-open` also
needs `PUBLIC_DEMO=read-only`; selecting that public-read posture must be intentional. For a
private deployment, use the complete `single-tenant` or `multi-user-locked`
column, including an operator-controlled Owner key. Missing/blank intent and
unnamed combinations now fail before listener binding; they are not silently
converted into a hardened profile.

Release binaries built with `dev-auth` are refused even on an otherwise valid
profile. Development sessions requiring that bypass must use a debug build;
promoted release images must be rebuilt without `dev-auth`. Existing source
checks alone do not certify every published image's feature configuration.


### Signed browser upgrades and session migration (2026-09-07)

Opaque session issuance, lookup and refresh default to disabled. An operator can
explicitly set `VISIONCLAW_LEGACY_SESSIONS=1` (or `true`) during migration; this
only restores validation of issued, unexpired sessions. It does not enable
`dev-session-token` or unsigned identities. No socket reads a token from the query
string in any build, and the agent and client-message sockets take a signed event
only.
The flag has the same strict parsing in debug and release and is captured when
the service is constructed. Remove it after migrating remaining MCP/session clients.

The graph browser signs each HTTP GET upgrade URL through its active NIP-07
signer or the key entered in this tab. It offers `visionclaw` and `nostr.<base64url event>` subprotocols;
the server verifies the latter before upgrading and negotiates only `visionclaw`
(or the existing compatibility protocol), never the signed event. Signed events
include a fresh nonce so requests within one second remain distinct. Missing or
declined browser signers abort connection. The browser signs the public HTTP(S)
URL corresponding to its WS(S) URL, including its query. The server compares it,
exactly, with its configured addresses (`VISIONCLAW_PUBLIC_ORIGINS`,
`CORS_ALLOWED_ORIGINS`, `VISIONCLAW_INTERNAL_URL`, loopback); a forwarded host only
chooses among them, for sockets and REST alike. Presence rooms are held to the same
addresses (ADR-2264, proposed), only to `VISIONCLAW_PUBLIC_ORIGINS` once that lists any,
and take a loopback one only from the machine itself.
Elsewhere any loopback address is taken from anybody, so what somebody signs for a
`localhost` address could be used at another server within its minute. Do not log the authentication subprotocol header.

Synthetic signing/replay tests do not prove a deployed proxy's forwarding policy
or reconnect flow. Remaining session-based MCP clients require migration or the
explicit compatibility setting; this change does not claim every transport has
completed sunset.

### Browser session keys (ADR-2205, 2026-11-19)

The browser binds one ephemeral key per session with a single signature from the
user's real signer and signs REST calls and WebSocket upgrades with it. Legacy
opaque sessions stay off; each request remains a fresh single-use NIP-98 event
under the same freshness window and replay cache. The binding is in memory, so a
restart or expiry gives `401 session_key_expired` and one client re-bind. A
session key is refused (`403 session_key_scope`) for binding keys, API-key
management and RBAC administration, and for the Solid proxy. The bind needs a proof of
possession signed by the session key, and revocation is
`DELETE /api/auth/nostr/session-key`, called on logout. The in-memory key is
exposed to XSS until it expires (TTL at most 3600 s), including export and
off-browser use; the deployment edge needs
no change. Not observed on a deployed proxy.

### Storage publication and recovery controls (2026-09-07)

Ontology pulls now stage a complete immutable generation and activate it through
an fsynced pointer replacement. The canonical index exposes `visionflow:generation`;
readers pin subsequent resources under `/public/ontology/@<generation>/...`.
The browser schema parser uses this pin for both JSON-LD and Turtle. Existing
canonical URLs remain valid but separate unpinned requests can straddle activation.
Pinned resources use the canonical resource's ACL. Private generation paths are
not accessible through the Solid handler. Old generations are retained; capacity
planning and a reader-safe retention policy remain required.

Setting `ONTOLOGY_CHECKPOINT_DIR` (or the older `ONTOLOGY_BACKUP_DIR`) enables an
Oxigraph checkpoint from the open writer, taken at start and then every
`ONTOLOGY_CHECKPOINT_INTERVAL_SECS` (default 6 hours; `0` disables). Its destination
must be outside the active data tree. A failed checkpoint is logged as a warning and
retried at the next interval; it no longer fails startup. This is opt-in and does not
certify an off-device recovery copy; the `visionclaw-backup` tool copies the checkpoint
off the host. The durable reconciliation journal records
explicit erase/restore operation IDs, selected store membership and per-store
receipts; destructive production adapters and subject selection remain outstanding.
