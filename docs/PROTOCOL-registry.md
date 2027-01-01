---
title: Protocol Registry — Wire Frames, Endpoints & Version Policy
doc_id: VC-PROTOCOL
version: 0.1.60
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.1.60 (2027-01-01): `/api/candidates/runs` takes a bundle of the real corpus too while `CO_ANALYSIS_OWNER_TRIAL` is on beside `CO_ANALYSIS_EXPERIMENT` (ADR-2275, proposed; off by default, never in production). Without it the answer is as before. No frame changes."
  - "0.1.59 (2026-12-29): a seat can begin to show a `candidate` once in 2 s; one sent sooner is passed on when the time is up, and only the newest. Taking it back is at once. No frame changes."
  - "0.1.58 (2026-12-29): optional `candidate` in `roomState`, `participant_state` and the participants of both lists, additive: the co-analysis question that somebody shows the room (ADR-2282, point 7, proposed; off by default). `room` in a verdict is taken only from somebody who is in that room now. The invariant about candidates names the one exception."
  - "0.1.57 (2026-12-29): `/api/candidates`: an administrator's erasure takes the key in its signed body (`POST …/verdicts/erase`) and not in the path; a headset's key neither erases nor administers; what a refused caller gets; 429. No frame changes."
  - "0.1.56 (2026-12-29): `/api/candidates`: which sync ends the 503 after a start, and the 401 of an unsigned write. No frame changes."
  - "0.1.55 (2026-12-28): `/api/candidates` answers 503 until the first sync since the start has finished; a refused bundle says where it cannot be read; a removed verdict is a yes or no (`verdictRemoved`). No frame changes."
  - "0.1.54 (2026-12-28): the routes of `/api/candidates` (ADR-2281, proposed), mounted only while `CO_ANALYSIS_EXPERIMENT` is on, and an invariant that nothing about candidates is announced. No frame changes."
  - "0.1.53 (2026-12-28): `GET /api/graph/settlement` gains `switchedOff`, additive: a settled layout now rests by itself, which is not the same as physics switched off (ADR-2169 item 16)."
  - "0.1.52 (2026-12-28): three routes that answer success and change nothing, and three layout writes that rely on the gate alone, are listed as open items; an unassigned signer is a Viewer, not an Editor (external review of 2026-12-28). No frame or endpoint changed."
  - "0.1.51 (2026-12-28): two connections that hold the same node: the first keeps it, no longer the last (ADR-2169 item 15). `layoutWriteRefused` gains `requires: free_node`, additive."
  - "0.1.50 (2026-12-28): `/ws/mcp-relay` and `/api/multi-mcp/ws` are withdrawn (ADR-2238); they answer 410 and upgrade nobody."
  - "0.1.49 (2026-12-28): `0x44` and `agent_presence_expired` are listed as superseded by ADR-2142: nothing sends `0x44` and the handler refuses it. No frame changes."
  - "0.1.48 (2026-12-28): `0x02` voice data on `/wss` is listed. The settings codec, which no socket used, is deleted with its tags (ADR-2238). No frame of a live socket changes."
  - "0.1.47 (2026-12-26): `tasks` in `utterance_status` is `false` on a socket signed in by the answer to a challenge, which may send no `task_*` (ADR-2262). No format changed."
  - "0.1.46 (2026-12-25): `warning` in a `task` that is `proposed`, additive; `task_cancel` of a task that never came is answered `never_confirmed` or `task_not_known`, no longer `too_late` (ADR-2262, proposed)."
  - "0.1.45 (2026-12-25): `voice_command` on `/ws/speech` sends nothing and is answered with `voice_intent_error`, which gains `code` (ADR-2262, decision 15, proposed)."
  - "0.1.44 (2026-12-25): `task_propose`, `task_confirm`, `task_cancel`, `task_again`, `task_last` and `task` on `/ws/speech`, and `tasks` in `utterance_status` (ADR-2262, proposed), all additive. Kanban cards (30302) and agent intents (38000) are sent to the forum's relay, signed by the person. `GET /api/broker/results` and `POST /api/broker/results/{request}/signer-decisions`; three more states of `GET /api/broker/signer-decisions/{id}`: `recorded`, `kept`, `decided_in_forum`."
  - "0.1.43 (2026-12-25): `speak`, `speak_stop` and `spoken` on `/ws/speech`, and `speaks` in `utterance_status` (ADR-2262, proposed), all additive."
  - "0.1.42 (2026-12-25): `challenge` on `/ws/speech` (ADR-2075, amended), additive; an event with a `challenge` tag is refused wherever that challenge was not set. A socket signed in with one takes held speech only."
  - "0.1.41 (2026-12-24): optional node metadata key `approval_state` and optional `approvals` in the `POST /api/admin/sync` answer (ADR-2267, proposed), both additive. Nodes no longer come from `metadata.json`."
  - "0.1.40 (2026-12-24): the payload keys of a `0x23` state frame are written down, with the new `blocked` (ADR-2266, decision 8), additive. No frame layout changes."
  - "0.1.39 (2026-12-24): optional `metadataId` on the `/wss` node hold and pin frames, additive (ADR-2169 item 13, proposed); `layoutWriteRefused` gains `requires: page_in_graph`."
  - "0.1.38 (2026-12-24): `community_id @44` of VisionClaw is the community's stable id (ADR-2206 amendment), no longer its rank by size: kept from run to run, with gaps. No frame changes."
  - "0.1.37 (2026-12-24): the `0x43` room frame has one encoder and decoder, `room_frame.rs`; the web decoders are held to frames the wire crate wrote; the open item on web wire parity is closed. No byte on the wire changes."
  - "0.1.36 (2026-12-24): **breaking** for `/ws/presence` (ADR-2264, proposed): `auth` carries a signed NIP-98 event in `event` in place of `did` and `signature`, and `challenge` gains `sign_in`. Neither side accepts the old sign-in. Every frame after `joined` is unchanged."
  - "0.1.35 (2026-12-24): held speech on `/ws/speech` (ADR-2262, proposed): `utterance_*` frames, additive. Service notices on that socket have their own type, `speech_notice`, and no longer arrive as `transcription`. Signing in is unchanged."
  - "0.1.34 (2026-12-24): people at desks in presence rooms (ADR-2260, proposed): `room*` text frames on `/wss`, `participants` and `participant_state` on `/ws/presence`, all additive. No existing frame and no sign-in changes."
  - "0.1.33 (2026-12-23): `/ws/presence`: a room admits only keys with a role (ADR-2236); close code 4410 added; the `0x43` fan-out runs on a timer, leaves out the receiver's own pose, and is followed by a WebSocket ping that carries its sequence (ADR-2237). No frame layout changes."
  - "0.1.32 (2026-12-23): with physics off, a graph not yet laid out gets one initial layout (ADR-2241, proposed); no frame changes."
  - "0.1.31 (2026-12-23): node holds while physics is switched off (ADR-2169 item 12); no frame changes."
  - "0.1.30 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.1.29 (2026-12-23): optional `topologyRevision` on `/wss` `filter_update` and `filter_update_success`, additive; the graph is now sent before the counts; a `filter_update` that leaves out the linked-page scope keeps the session's, which starts as the stored `nodeFilter` setting; optional `lastRun` on `GET /api/analytics/communities/labels`, additive. Corrections: `0x44` is staged and not accepted by the handler; slots 28 and 32 carry no path data on the live stream; the settings protocol lives in `crates/visionclaw-protocol`. No frame layout changes."
  - "0.1.28 (2026-12-22): every socket route passes the shared check in `ws_upgrade`; `/ws/mcp-relay` has no default target; `/api/client-logs` needs a signed-in user."
  - "0.1.26 (2026-12-21): four text frames on `/wss` go only to sessions that may read their source over REST (ADR-2136): `memory_flash` to power users; `enrichment_decision`, `broker:new_case` and `broker:case_decided` to sessions the broker routes accept. Every other session received them before. No wire format changes."
  - "0.1.27 (2026-12-21): `/ws/presence` row: room admission and member cap, close codes 4403 and 4409 (ADR-2157, first step)."
  - "0.1.25 (2026-12-08): PROPOSED only, nothing implemented. ADR-2232 adds a Proposed subsection: the Nostr social graph as a third producer of V3/V5 on :4200 (no tag byte, no flag bit, no new format; proposed field mapping; interned ids; a left-out count as a new key in the initialGraphLoad metadata). Current-state tables and Invariants untouched. Drafted against fc6ead2e0."
  - "0.1.24 (2026-11-20): ADR-2206 — `GET /api/analytics/communities/labels`, additive. Per community of the detection run the wire currently carries: `stableId` (Jaccard>=0.5 identity across runs), `size`, `coreSize`, `coreIds` (visible core members), a c-TF-IDF `label` with `terms`, `domainMix`, `crossDomain`, `exemplars`, `hasHull`; top-level `generation`. Computed over the caller's view only (tests `a_private_node_contributes_nothing_to_an_anonymous_callers_labels`, `a_hidden_term_never_reaches_a_visible_label_or_shifts_idf`). No frame change: `community_id` at offset 44 keeps the run's own numbering."
  - "0.1.23 (2026-11-07): ontology-agent answers name their reasoner state. `AnswerScope` (the `scope` on `/api/ontology-agent/{check,traverse,discover,query}` replies) gains `inference_loaded: bool` (additive; `serde(default)` reads an older payload as `false`). `false` means the answer rests on asserted axioms alone because no Whelk closure was loaded, so an inferred fact may read `not_asserted`; `true` once the shared engine holds a closure. The routes now read the engine the sync loads (startup load before the boot sync, swap after every sync) instead of a never-loaded one. TypeScript: `generate_types.rs` `AnswerScope`. Tests: `ontology_agent_handler::shared_engine_tests`."
  - "0.1.22 (2026-11-06): ontology reads follow the caller's view. `/api/ontology` GETs, `/query`, `/sparql` and `/api/ontology-agent/{discover,read,query,traverse,validate,check}` answer a class hidden from the caller exactly as one never stored (same status and body), and drop it from lists, axioms, property domains and ranges, hierarchy, graph (ids renumbered without gaps), inference, provenance, metrics, validation and SPARQL rows. An unreadable graph answers 503 under the visibility filter. Parity tests: `ontology_agent_handler::hidden_class_tests`, `ontology_handler` hidden-class tests."
  - "0.1.21 (2026-11-06): full-access analytics and health. `POST /api/analytics/community/detect` and `/api/analytics/pagerank/{compute,result,clear}` for a caller who sees every node now reach the GPU through the GPU manager (`analytics/gpu_routes.rs`); both previously always failed (community went to `ForceComputeActor`, which refused it; PageRank read an actor address nothing set). The community reply lists graph node ids, not GPU buffer slots (test `gpu_communities_are_reported_in_graph_node_ids_not_buffer_slots`). GPU and CPU agree on the same graph (`visible_analytics::gpu_parity`, `--ignored`, needs CUDA). `GET /api/health` (`services.nodes_count`, `edges_count`, `metadata_count`) and `GET /api/health/physics` (`details`) state the caller's view counts; full-access callers keep the whole-graph numbers (`consolidated_health_handler::caller_count_tests`). `POST /api/graph/share` from an anonymous caller now answers 401 and creates nothing, since every share must have a creator (`SqliteShareRepository::insert` refuses one without, test `a_share_without_a_creator_is_refused`); `DELETE /api/graph/share/{id}` additionally lets a power user delete a legacy share that has no creator (`delete_unowned`, test `only_a_legacy_unowned_share_is_deleted_without_its_creator`), and every other refusal still reads as not found. `ComputeSSP.publish` is removed (its map went with cx-server's `node_sssp` removal)."
  - "0.1.20 (2026-11-06): visibility sweep. Every gated analytics answer is computed over the caller's view and keyed by visible node id: communities (with modularity and dense numbering), PageRank, APSP, semantic communities and shortest paths join SSSP and components (shapes below). `GET /api/pages`, `/api/analytics/insights` and `/insights/realtime`, `/api/semantic-forces/hierarchy-levels`, `/api/constraints/list` and the `0x23` agent-action frames are gated (they were not). `/api/files/refresh_graph`, `/wss` `state_sync` and `/api/graph/positions` state the caller's view's counts and bounding box. The scrub also cuts wikilinks to hidden pages out of `definition`."
  - "0.1.19 (2026-11-06): server consolidation. Temporal keys: one writer (`TemporalKeys::write`); a `metadata.json` row without a modification time now omits `last_modified` instead of carrying its load time; key names and formats unchanged. A 200 GraphQL history reply carrying only `errors` is a failed batch (warned). `filter_update` keys the frame omits take the shipped node-filter defaults (quality 0.4, include_linked_pages false), not 0.7/true. Graph shares: `share_url` is `/api/graph-export/shared/{id}` (was a non-existent `/api/graph/shared/{id}`), and a share is found on every worker and after restart. Wire slot 28 unchanged; the unread `node_sssp` map and `FastWebSocketServer` are removed."
  - "0.1.18 (2026-11-06): visibility follow-ups from the security review. Gated callers of `/analytics/pathfinding/sssp` and `/connected-components` get id-keyed visible-only results (shape below); ungated callers are byte-identical. `visible_subgraph` scrubs hidden page names from visible metadata (`topic_counts`, `is_subclass_of`, `belongs_to_domain`, node keys `is_subclass_of`/`tags`; plain `domain`/`source_domain` text is never scrubbed, since its vanishing would reveal a hidden page; `/wss` `initialGraphLoad` takes the same scrub). `GET /api/files/get_content` serves only pages public by frontmatter under the filter; hidden and unknown share one 404. The shared `node_sssp` map is written only for runs over a graph that hides nothing (`ComputeSSP::publish`); point-to-point `algorithm: sssp` answers gated callers over their view."
  - "0.1.17 (2026-11-06): ADR-2184 precondition closed. The REST `/api/graph` reads applied no visibility gate: the parity test `handlers::api_handler::graph::visibility_parity_tests` failed for anonymous, non-owner and owner callers, then passed once every `/api/graph` node-bearing read went through the `/wss` policy (`visible_subgraph`). Nodes built from the `Metadata` store gain the node `metadata` keys `last_modified`, `last_commit` (RFC 3339 UTC) and `change_count` (integer string), new keys in an existing object; local-vault corpus-sync nodes carry them from git history, and a source with no history omits them. Semantic communities, centrality and shortest-path responses are filtered per caller. No tag, frame or endpoint change."
  - "0.1.16 (2026-11-06): ADR-2189 phase 2 — settings wire removal: `qualityGates.gnnPhysics`, `qualityGates.maxNodeCount` and `visualisation.graphs.<graph>.nodes.enableMetadataShape` are no longer part of the server model (nothing read them). Persisted documents and PUTs from older clients that still carry the keys deserialise unchanged (the keys are ignored; no `deny_unknown_fields`), and a path write naming `enableMetadataShape` is accepted and ignored. No frame or endpoint change."
  - "0.1.15 (2026-11-05): PROPOSED only, nothing implemented. ADR-2184 adds a Proposed subsection: the desktop node table is built client-side from the existing graph load and the live V3/V5 analytics fields, with no new endpoint or read path; any column it needs is a new key in the existing node object (ADR-2164 precedent). No tag, frame or endpoint change."
  - "0.1.14 (2026-11-01): ADR-2169 — /wss node hold and pin text frames: nodeDragStart/Update/End are holds owned by the connection (the released node rejoins the simulation; two holds per connection; last write wins across connections), new nodePin frame with nodePinAck, nodeUnpin unchanged; drag timeout 2 s; no binary frame change"
  - "0.1.13 (2026-10-30): PROPOSED only, nothing implemented. ADR-2157 and ADR-2161 add a Proposed section: presence text-frame table (room_meta, room_kicked) a pointer for Nostr kinds, and the initial-load `urn` field with the server-side federated-read connection mode (audit round 2: `rev`/`proj` tag conventions, D = 90 s kick bound, selector ∩ visibility ∩ acl). No binary opcode is allocated. Current-state tables and Invariants untouched. Drafted against e74bcddc7."
  - "0.1.12 (2026-10-19): ADR-2133 re-verified at b4a175412 — the /api/memory-cloud rows now state that every endpoint, health included, is PowerUser in the handler (the health row wrongly said the central read policy), that VISIONCLAW_DEV_MODE admits every caller as a power user in debug/dev-auth builds only, and that rows past metadata.expires_at are hidden from counts, samples, searches and the recall probe (estate ER-11); citation refresh to memory_cloud_handler.rs:65"
  - "0.1.11 (2026-10-17): ADR-2143: Codescape recorded as a second producer of V3/V5 on :4100 (no new tags or flag bits, field mapping, 0x23 mapping, 404 list); citation refresh: routes main.rs:1093-1123, 0x23 :1792/:1561/:1571/:1534-1541, batch framing stated"
  - "0.1.10 (2026-10-13): ADR-2138 — /api/analytics/cycles row (GET, optional edgeType, default subsumption edges); layout-mode whitelist gains spectral and clustered; REST only, no frame change"
  - "0.1.9 (2026-10-08): ADR-2136 amendment — each MemoryCloudHit in the /api/memory-cloud/query response gains optional position [x,y,z] | null, the hit's own embedding projected with the snapshot's PCA basis (on its row when sampled); additive"
  - "0.1.8 (2026-10-08): ADR-2136 — /api/memory-cloud/query response gains optional query.position [x,y,z] | null, the query vector projected with the snapshot's own PCA basis and scale (a sampled row lands on its row); additive, older clients ignore it. ADR-2135 amendment — graphSeparationX retired from PUT/GET /api/settings/physics: a sent or stored value is accepted and ignored, never returned"
  - "0.1.7 (2026-10-07): ADR-2135 — /api/memory-flash{,/batch} rows; optional agentId (alias agent_id) accepted and relayed in the memory_flash frame (omitted when absent) so clients drift that agent towards the memory cloud; additive"
  - "0.1.6 (2026-10-07): ADR-2134 amendment — memoryRoute gains optional sidecarTotal/sidecarAgree, relayed only as a consistent pair (sidecar.len() ≤ total, agree ≤ sidecar.len()) else both dropped; additive, older peers unaffected"
  - "0.1.5 (2026-10-07): ADR-2134 — /wss beatClock and memoryRoute client text frames relayed to the same pubkey's other sessions; JSON pong gains serverTime"
  - "0.1.4 (2026-10-07): ADR-2133 — /api/memory-cloud{,/vectors,/query,/health} rows; memory cloud wire types; PowerUser gate on private memory reads"
  - "0.1.3 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.1.2: 2026-09-05 remediation — ADR-2057 compile-time 52-byte and V5-seq locks (assertion language corrected); ADR-2058 header-only WS auth (?token= divergence resolved); ADR-2060 citation corrections after line drift (V5 :513→:592, 0x23 :1354/:1125-1135/:1501→:1721/:1490/:1500, 52B asserts :712,809→compile-time :93 plus tests :1077,1174); TS client V5/V2 parity recorded as open"
  - "0.1.1: correct RBAC_PUBLIC_READS citation (rbac_gate.rs/compose, not main.rs — code fails closed); reword WIRE_V3_ITEM_SIZE asserts as unit-test (not static) assertions; cite /ws/presence route registration at main.rs:996 not construction at :816"
sources:
  - src/utils/binary_protocol.rs
  - src/handlers/socket_flow_handler/http_handler.rs
  - src/handlers/socket_flow_handler/position_updates.rs
  - src/actors/client_coordinator_actor.rs
  - src/handlers/socket_flow_handler/filter_auth.rs
  - src/actors/presence_actor.rs
  - src/utils/nip98.rs
  - src/main.rs
  - crates/visionclaw-xr-presence/src/wire.rs
  - crates/visionclaw-xr-presence/src/agent_presence.rs
  - xr-client/rust/src/binary_protocol.rs
  - xr-client/rust/src/presence.rs
  - src/handlers/socket_flow_handler/session_relay.rs
  - xr-client/rust/src/beat.rs
date: 2026-08-31
---

# Protocol Registry

## Purpose

Single owning document for every live wire frame, endpoint, and version-negotiation rule
in the DreamLab estate. It supersedes the scattered protocol prose in legacy ADR-011/031/061
and is the authoritative home for the V5 broadcast envelope, which no legacy ADR owns.

## Current State

### Frame tag registry

Every binary frame leads with a single tag byte. Tags are allocated per socket: `/wss` and
`/ws/presence` are demultiplexed on their own, so the same number on both is no clash. The
registry below is the source of truth for tag allocation.

| Tag | Name | Socket / path | Direction | Owning module (file:line) |
|-----|------|---------------|-----------|---------------------------|
| `0x02` | Voice data | `/wss` | client→server | `src/utils/binary_protocol.rs` `decode_message`; the server answers `voice_ack` and does not process it, and no client here sends it | `[0x02][audio bytes]`. The old position frame version 2 used the same byte, so such a frame is read as voice data |
| `0x03` | Graph position frame **V3** | `/wss` | server→client | `src/utils/binary_protocol.rs` `PROTOCOL_V3`, `WireNodeDataItemV3`; decoded only, the server sends V5 |
| `0x04` | **RETIRED — V4 delta position frame** (reserved, never reuse) | `/wss` | none | no encoder exists; decoders refuse it (ADR-2139): web `types/binaryProtocol.ts` `PROTOCOL_V4` branch, XR `DecodeError::BadVersion` |
| `0x05` | Graph position frame **V5 envelope** (wraps V3) | `/wss` | server→client | `src/utils/binary_protocol.rs` `encode_position_frame`, `decode_node_data` (`PROTOCOL_V5` branch); `xr-client/rust/src/binary_protocol.rs:29` |
| `0x34` | `BROADCAST_ACK` position acknowledgement (ADR-2141) | `/wss` | client→server | `src/utils/binary_protocol.rs` `decode_broadcast_ack`; fixture `wire_fixtures::broadcast_ack_frame` | `[0x34][u64 sequence][u32 nodes][u64 timestamp_ms]` LE, 21 bytes, **no generic header**; sent after a chunk is applied; asserted against one golden frame by the server, web and XR tests |
| `0x23` | `AGENT_ACTION` beam event | `/wss` (fanned by ClientCoordinator) | server→client | `src/utils/binary_protocol.rs` (`MessageType::AgentAction`) |
| `0x43` | Avatar pose (`OPCODE_AVATAR_POSE`) | `/ws/presence` | bidirectional | `crates/visionclaw-xr-presence/src/wire.rs` (one pose, headset to server), `room_frame.rs` (the room, server to headset) |
| `0x44` | Agent co-presence (`OPCODE_AGENT_PRESENCE`) | `/ws/presence` (sibling channel) | **superseded by ADR-2142; nothing sends it, the handler refuses it** | `crates/visionclaw-xr-presence/src/agent_presence.rs:40` (codec); fan-out in `presence_actor.rs` |

### `0x03` — Graph position frame V3 (52 bytes/node)

Canonical struct `WireNodeDataItemV3` (`src/utils/binary_protocol.rs`). One header byte
`0x03` then N fixed **52-byte** records, little-endian throughout. Field-by-field
(the layout comment block immediately below the `WIRE_*_SIZE` constants, cross-checked
against `encode_position_frame` and the client decoder at
`xr-client/rust/src/binary_protocol.rs`):

> Citations in this section were re-derived against the working tree by ADR-2060 and then
> again after ADR-2057 inserted the const assertions, which shifted every later line in
> `binary_protocol.rs`. Prefer the symbol name over the line number when they disagree.

| Offset | Bytes | Type | Field | Notes |
|--------|-------|------|-------|-------|
| `@0`  | 4  | u32 | `id` | bits 0-25 node id; bits 26-31 type flags (below) |
| `@4`  | 12 | f32×3 | `position` | x,y,z metres |
| `@16` | 12 | f32×3 | `velocity` | vx,vy,vz |
| `@28` | 4  | f32 | `sssp_distance` | `f32::INFINITY` when absent, which is **always** on the live stream (below) |
| `@32` | 4  | i32 | `sssp_parent` | `-1` when absent, so always on the live stream |
| `@36` | 4  | u32 | `cluster_id` | K-means/DBSCAN, 1-based, 0=unclustered |
| `@40` | 4  | f32 | `anomaly_score` | LOF, 0.0–1.0 |
| `@44` | 4  | u32 | `community_id` | Community (Leiden by default): its stable id, 0 for none |
| `@48` | 4  | f32 | `centrality` | PageRank score |

**Slot 28 carries no distance.** The live `/wss` stream does not feed path results into the
record (`client_coordinator_actor.rs`, `pump_one` passes none), so clients read `INFINITY` and
`-1` in the two `sssp` slots. The slots stay reserved for this meaning. Path results come from
`POST /api/analytics/pathfinding/sssp`.

Total **52 bytes**. `WIRE_V3_ITEM_SIZE == 52` is locked at **compile time** by
`const _: () = assert!(...)` (`binary_protocol.rs:87`), so changing any `WIRE_*_SIZE`
constant fails the build rather than a test run (ADR-2057). The original unit-test
`assert_eq!`s remain as a redundant second check (`binary_protocol.rs`, tests); they are
no longer the primary guard. The V5 sequence-prefix width is locked the same way
(`WIRE_V5_SEQ_SIZE == 8`, `binary_protocol.rs:96`).

**Type flag bits** in the `@0` id (`binary_protocol.rs:14-25`, mirrored client-side at
`xr-client/rust/src/binary_protocol.rs:37-43`): `NODE_ID_MASK = 0x03FF_FFFF` (26-bit id, max
67,108,863); `AGENT = 0x8000_0000`; `KNOWLEDGE = 0x4000_0000`; ontology sub-types in bits 26-28
(`CLASS 0x0400_0000`, `INDIVIDUAL 0x0800_0000`, `PROPERTY 0x1000_0000`, mask `0x1C00_0000`).

The encoder strips flag bits before SSSP/analytics map lookups (`encode_position_frame`) — a real bug class if
skipped, since the maps are keyed by compact id.

### `0x05` — V5 broadcast envelope

Layout: `[0x05][u64 broadcast_seq LE][ V3 body ]` where the V3 body is the exact 52-byte-per-node
stream above (no inner `0x03` header byte). Server decode in `decode_node_data` (the `PROTOCOL_V5` match arm) skips
the 8-byte sequence then delegates to `decode_node_data_v3`. Client constants at
`xr-client/rust/src/binary_protocol.rs:29-32` (`PROTOCOL_V5 = 0x05`, `V5_SEQ_BYTES = 8`,
`NODE_RECORD_BYTES = 52`). The envelope is **optional** and additive: a receiver distinguishes
`0x03` from `0x05` by the leading byte and unwraps accordingly. `broadcast_seq` gives clients a
monotonic ordering/drop-detection handle. **This document is the owner of the V5 envelope** — no
legacy ADR defines it.

**Client parity (ADR-2078, 2026-09-05).** All three decoders are at parity. The web client's live
path is `openPositionFrame` (`client/src/types/binaryProtocol.ts:220-240`) — it reads the u64 LE sequence,
rejects a frame shorter than 9 bytes (the client-side equivalent of the server's
`payload.len() < WIRE_V5_SEQ_SIZE` reject in `decode_node_data`), decodes the body from
offset 9, and surfaces the sequence as the broadcast-ack sequence at
`client/src/store/websocket/binaryProtocol.ts:232`. The web decoder now also **declines** V2 and
any unrecognised version instead of decoding them: it previously parsed 36-byte V2 records and,
in its `default` arm, re-read an unknown frame from offset 0 as 36-byte records whenever the
length divided by 36 — **fabricating nodes at arbitrary positions from arbitrary payloads. That
hazard is closed.** `client/src/types/__tests__/wireFixtures.test.ts` reads V3, V5, `0x34` and `0x23`
frames from `client/src/types/__tests__/fixtures/`. The example `desktop_fixtures` in
`crates/visionclaw-wire` writes those files, and a test there fails when they and the encoder differ.

### `0x23` — AGENT_ACTION beam event

`MessageType::AgentAction = 0x23` (`binary_protocol.rs`). Frame =
`[0x23][u16 count LE]( [u16 event_len LE][event_len bytes] )*`, each event a 15-byte header plus
optional variable payload (`encode_agent_actions` `:1652`, `decode_agent_actions` `:1675-1697`;
fixture `crates/visionclaw-protocol/src/wire_fixtures.rs:52`). Header
(`AgentActionEvent` and `AGENT_ACTION_HEADER_SIZE = 15`, `binary_protocol.rs`):
`source_agent_id u32 @0`, `target_node_id u32 @4`, `action_type u8 @8`
(`AgentActionType` Query/Update/Create/Delete/Link/Transform, `:1534-1541`), `timestamp u32 @9` (ms),
`duration_ms u16 @13`, then variable `payload`. Multiple actions coalesce into one frame
(`src/actors/agent_beam_actor.rs`). A payload that is a JSON object with a `state` of `working`, `done` or
`retired` makes the event a state frame: it says that the agent is there and how, and is no action (no beam, no heat; ADR-2142). Its other
keys are optional: `name`, `intent` (roster agents and the demo only), `quiet_s` (whole seconds since the
agent's last action, from 60 on; 0 would mean just now) and `blocked` (`true`: it cannot go on without its user, and
stays so until its next action; never together with `quiet_s`). Both are keys beside `state: "working"` and not states of their
own, because a client that does not know a state takes the frame for an action and draws a beam for
each keep-alive; one that does not know a key ignores it (ADR-2266, decisions 7 and 8). Identity-blind by design — carries agent-id-space numeric ids
only.

### `0x43` — Avatar pose

`OPCODE_AVATAR_POSE = 0x43` (`crates/visionclaw-xr-presence/src/wire.rs`). Per-pose layout
(`encode_pose_frame`): `[0x43][u16 frame_len LE][u8;16 room_id_hash][u8 avatar_id_len][avatar_id
utf8][u64 timestamp_us LE][u8 transform_mask]` then present transforms (28 bytes each) in
head/left/right order. `transform_mask` bits: `head 0b001`, `left 0b010`, `right 0b100` — a presence bitmask, not a count, so asymmetric hand presence round-trips.
Server to headset, the room frame: `[0x43][u64 broadcast_seq LE][u8;4 room tag][u16 count LE]`, then
for each person `[u32 local_id LE][u64 timestamp_us LE][u8 transform_mask]` and the transforms as above
(`crates/visionclaw-xr-presence/src/room_frame.rs`, written by `PresenceActor::poses_for` and read by the
headset's `read_room_frame`). `crates/visionclaw-xr-presence/tests/golden/room_frame_0x43.bin` holds the
bytes the server wrote before the codec was shared; another repository that reads this frame can copy
that file and test against it. The frame holds the poses of members other than
the receiver that are newer than the last it was sent. The server follows it with a WebSocket `Ping` whose
payload is `broadcast_seq` (u64 LE); the standard `Pong` echoes it and is the only acknowledgement
(ADR-2237).

### `0x44` — Agent co-presence

**Superseded by ADR-2142; nothing sends it, the handler refuses it.** The codec below and the room
actor's fan-out (`presence_actor.rs`, `IngestAgentPresence`) remain in the code and only tests send
that message; agents reach the clients as `0x23` frames.
`/ws/presence` decodes every binary frame as a `0x43` pose, so an inbound `0x44` is refused as a
decode violation, and repeated ones close the session.

`OPCODE_AGENT_PRESENCE = 0x44` (`agent_presence.rs:40`). Additive sibling of `0x43` carrying
social state, not skeleton. Layout (`agent_presence.rs:19-32`): `[0x44][u16 body_len LE][u64 seq
LE][u16 agent_count LE]` then per agent `[u32 local_id LE][u8 field_mask]` with mask-gated fields
— `bit0 state` (`u8` activity 0 idle/1 working/2 awaiting_approval/3 speaking), `bit1 gaze`
(`i16×3` quantised unit dir, scale `32767.0`), `bit2 attention` (`u8` tag 0 none/1 user/2 node,
`+u32 node_id` when tag==2). Two logical channels (reliable for state/attention, high-rate
10–20 Hz for gaze-only) share this one codec (`agent_presence.rs:6-12`).

### `/wss` JSON text frames — same-user relay and clock (ADR-2134)

The graph socket also carries JSON text frames routed by `type`
(`message_routing.rs`). Two of them are **client→server→same user's other
sessions** relays. They exist so the desktop memory explorer can drive the
user's headset. They are never delivered to a different or unauthenticated
pubkey (`ClientManager::relay_text_to_pubkey`, `client_coordinator_actor.rs`).

| `type` | Direction | Fields (validated, `session_relay.rs`) | Relayed as |
|--------|-----------|-----------------------------------------|-----------|
| `beatClock` | desktop → server → same-pubkey sessions | `bpm` 40–220, `phaseAt` epoch ms ≥ 0 (0 = not locked), `confidence` 0–1, `source` ∈ off\|file\|tap\|spotify, `sentAt` sender ms (optional) | same fields plus `serverTime`; `phaseAt` rebased to the server clock as `phaseAt − sentAt + serverNow` when `sentAt` is present |
| `memoryRoute` | desktop → server → same-pubkey sessions | `snapshotId` 1–128 chars, non-blank; `path` ≤ 64 snapshot row indices, root → answer (`[]` clears; any bad entry rejects the frame); `sidecar` ≤ 64 rows (bad entries dropped); `query` ≤ 120 chars (truncated); `seq`, `sentAt` finite ≥ 0; optional `sidecarTotal` / `sidecarAgree` whole numbers, kept only as a pair with `sidecar.len()` ≤ `sidecarTotal` and `sidecarAgree` ≤ `sidecar.len()` (else both dropped; the frame still relays) | same fields (the agreement pair only when it passed) plus `serverTime`; the headset orders frames by (`sentAt`, `seq`) and resolves rows against its own copy of the snapshot (`xr-client/rust/src/memory_route.rs`) |
| `ping` / `pong` | client → server → client | `{type:"ping",timestamp}` | `{type:"pong",timestamp,serverTime}`; `serverTime` (server Unix ms) is additive, so old clients ignore it |

Relay rules:
- the raw frame is at most 16 KiB;
- the server and headset agree on `memoryRoute` validity through one shared case file, `xr-client/rust/tests/fixtures/memory_route_cases.json`, read by both suites;
- frames are rebuilt from the validated fields, so unknown keys are dropped;
- each session and kind is throttled to 4 Hz, with the newest held frame flushed at the interval end;
- a sender without an authenticated pubkey receives one `error` frame.

A session authenticated at the upgrade now reports its pubkey to the coordinator on `SetClientId`, so pubkey scoping covers it.

### `/wss` JSON text frames — node filter and `topologyRevision`

| `type` | Direction | Fields | Notes |
|--------|-----------|--------|-------|
| `filter_update` | client → server | the filter fields, in one place: the `filter` object if there is one, else the `data` object (desktop), else the frame itself (headset). Beside them, optional **`topologyRevision`** (string) | the revision from the last `filter_update_success` whose graph the client still holds; absent, empty or not a string means none (`filter_auth.rs` `claimed_revision`). It is read only from the place the filter fields are read from: a desktop frame carries it as `data.topologyRevision`, not `data.filter.topologyRevision` |
| `filter_update_success` | server → client | `data: {visible_nodes, total_nodes, topologyRevision?}` | ADR-2192 counts. `topologyRevision` names the graph this filter and identity yield; it is present only in the answer to a `filter_update` |

Rules (`client_coordinator_actor.rs`, `answer_filter_update` and `holds_graph`):
- The answer is `initialGraphLoad`, then the counts. If the client's revision certainly still names its graph, the answer is the counts alone. A client that sends no revision always gets the graph, as before.
- The string is opaque. It changes when the server restarts, on every graph change, and when what this caller may see or has filtered in changes. Positions are not part of it.
- The graph is also sent when this connection was sent a different graph since; when `enabled` and `server_remove` are both on; and when the capped load that starts each connection may have replaced the held graph.
- Counts sent because the graph changed carry no revision, since no graph comes with them.
- A client stores a revision only once it holds the graph it names: it applied the `initialGraphLoad` that came just before, or no graph came and the revision equals the one it sent. If it skipped that load (the desktop skips one smaller than its own graph unless removal is on), it drops its revision; otherwise every later answer would be counts alone and it would keep the old graph. After a reconnect the desktop then loads the graph over REST (`graphReload.ts`).
- A client drops its revision when it clears its graph or replaces it from another source.
- `include_linked_pages` (or `includeLinkedPages`) left out keeps the session's scope. That starts as the stored `nodeFilter.includeLinkedPages` and follows it until the client states its own. The scope decides which nodes are streamed even when `enabled` is false. The other fields left out take their shipped defaults.

### `/wss` JSON text frames — a seat in a room (ADR-2260, proposed)

Every field is under `data`. Types: `crates/visionclaw-xr-presence/src/participants.rs`; handler:
`src/handlers/socket_flow_handler/desk_seat.rs`.

| `type` | Direction | Fields | Notes |
|--------|-----------|--------|-------|
| `roomJoin` | client → server | `room` (room URN), `name?` | needs a key proved at the upgrade; admission as for `/ws/presence` |
| `roomState` | client → server | `selected?` (`u32`), `held?` (at most 2 `u32`), `candidate?` | the whole state each time; ignored outside a room; passed to the room at most ten times a second, the newest winning |
| `roomLeave` | client → server | none | |
| `roomJoined` | server → client | `room` | |
| `roomRefused` | server → client | `reason`: `not_admitted`, `room_full`, `bad_room`, `too_soon`, `unavailable` | nothing about the room or who is in it; a seat the connection had is given up |
| `roomLeft` | server → client | `reason`: `left`, `not_admitted`, `replaced`, `signed_out`, `unavailable` | |
| `roomParticipants` | server → client | `participants[]`: `did`, `name`, `surface` (`desk` or `headset`), `selected?`, `held?`, `candidate?` | everybody else in the room; replaces the last list; sent when it changes, and never before `roomJoined` |
| `roomHeads` | server → client | `heads[]`: `did`, `position` `[x,y,z]` in display space | headset users only; replaces the last |

A node id is left out for a receiver who may not see that node, and for everybody if its holder may not. The
receiver is not told that anything was left out.

`candidate` (ADR-2282, point 7, proposed) is the identifier of the question this person shows the room as open. It is
sent on only to receivers with a stored Editor role who may see the question, and only if its holder is one too;
otherwise it is left out without a sign, and causes no message. A question that no newest run finds is passed on to
nobody, because only those who have judged it can open it. A seat can begin to show one once in 2 s (`SHOWN_SPACING`,
`src/actors/room_roster.rs`): another that comes sooner is held back until then, the newest winning, and the sender gets no
sign of it; leaving one out takes it back at once. Anything that is not such an identifier is read as none.
Verdicts are never in a room message. Who may be told is `src/services/question_sight.rs`, answered by
`candidate_handler.rs`; the cases both sides must read alike are in `tests/room-candidate-parity.json`.

### `/ws/speech` JSON text frames — held speech (ADR-2262, proposed)

Handler: `src/handlers/speech_socket_handler.rs`; recogniser: `src/services/speech_recogniser.rs`.

| `type` | Direction | Fields | Notes |
|--------|-----------|--------|-------|
| `utterance_status` | client → server | none | answered with the same type: `configured`, `speaks` (a speech service is set), `tasks` (`VISIONCLAW_TASK_BOARD` is set and usable, and this socket may send them: `false` on one signed in by the answer to a challenge), `maxSeconds` (12) |
| `utterance_start` | client → server | `id`, `format` (`pcm_s16le`), `sampleRate` (24000) | mono. The binary frames that follow are its audio |
| `utterance_end` | client → server | `id` | only now does audio go to the recogniser |
| `utterance_cancel` | client → server | `id` | the audio is dropped |
| `challenge` | client → server | none | allowed before the sign-in (ADR-2075, amended 2026-12-25); answered with the same type: `challenge`, 64 hex. The next `authenticate` event must carry it in a `challenge` tag. A headset without encryption signs in this way only. The socket is then good for held speech only: any other `type` is answered with `error` |
| `utterance` | server → client | `id`, `state`: `listening`, `recognising`, `heard`, `failed`, `cancelled`; `text` with `heard`; `code` and `message` with `failed` | only to the socket that sent the speech |
| `speak` | client → server | `id`, `text` (600 characters at most) | has a sentence spoken to this socket. It takes the place of the one before |
| `speak_stop` | client → server | none needed | ends the one being spoken |
| `spoken` | server → client | `id`, `state`: `audio`, `end`, `failed`; `audio` with `audio` (base64 of 24 kHz mono `pcm_s16le`, a fifth of a second); `code` with `failed`. Sound is followed by pings with content; at most 256 KB of it is sent before the pong that answers them, as every WebSocket client does by itself | only to the socket that asked, unlike the binary frames of `tts`, which go to every socket of the user |
| `task_propose` | client → server | `id`, `agent` (wire id), `text` (400 characters at most) | proposes a task. Starts nothing, and takes the place of the proposal before |
| `task_confirm` | client → server | `proposal`, `signed` | sends the task as proposed, once, within 60 s, from the same socket and user. `signed` is an event of kind 27262 with empty content by the key that is signed in, and exactly these tags in this order: `u` (the address of this socket), `proposal`, `node` (the wire id that was asked for, 0 after `task_again`), `agent` (key), `agent-name`, `text`, `board`, `column`, each as the client showed it. Anything else is `not_confirmed` and ends the proposal |
| `task_cancel` | client → server | `proposal`, nothing else | withdraws it. After a confirmation: sends nothing more, and takes a card that is already on the board off again. `too_late` is said only of a task that the server has. One that it never had is `never_confirmed`, and is refused if its confirmation still comes; one it may have had before a restart or a later task is `task_not_known` |
| `task_again` | client → server | `id`, `proposal` (the kept task) | proposes what was signed and not accepted once more, under a new `proposal` and with `again` naming the kept one. Sends nothing, except for a task that is being taken off the board |
| `task_last` | client → server | none | how this user's last confirmed task stands |
| `task` | server → client | `state`: `proposed`, `not_sent`, `awaiting_signer`, `sent`, `kept`, `taking_back`, `none`; `id` in the answer to a proposal, else `proposal`; `agent`, `key` (the agent's), `warning` (what is odd about the agent's name, or empty), `text`, `to` (`board`, `column`), `again` and `seconds` with `proposed`; `event` with `sent`; `code` and `message` with `not_sent` and `kept` | only to this socket |
| `speech_notice` | server → client | `data`, as in `transcription` | something the server has to say, never the user's words |

A `voice_command` to an agent is answered with `voice_intent_error`, whose `code` is `needs_confirmation`, `role` or `read_only_demo`; nothing is sent (ADR-2262, decision 15). `voice_response` and `voice_clarification` are no longer sent.

`code`: `not_configured`, `unreachable`, `slow`, `busy`, `unusable`, `nothing_heard`, `still_working`,
`too_many`, `too_long`, `bad_format`. Of `spoken`: `not_configured`, `bad_text`, `unreachable`, `unusable`. The words are only returned: no command, agent or graph is reached by them. An agent is reached only by `task_confirm`.
After its first `utterance_start`, `utterance_end` or `utterance_cancel`, readable or not, a socket's binary frames outside an utterance are dropped. The socket's frame allowance (200 frames or 4 MiB in 10 s) covers this audio too, so a client sends it in pieces of 100 ms or more.

### `/wss` JSON text frames — node hold and pin (ADR-2169)

Client→server frames from an **authenticated** session (an unauthenticated one is ignored with a warning).
`nodeId` is a `u32`; `position` is `{x,y,z}` in display space, finite and within ±10,000, else the frame is
rejected. Handlers: `position_updates.rs` (`handle_node_drag_*`, `handle_node_pin`, `handle_node_unpin`).
Each frame may also carry `metadataId`, the page meant. The page then decides which node it is, as a number
can go to another page at a reload; a page that is missing or hidden from the caller is answered
`layoutWriteRefused` with `requires: "page_in_graph"`, and the number is not used instead. Without it the
number decides; one that no node has, or that belongs to a page hidden from the caller, is answered alike. Replies repeat the `nodeId` that was sent.

| `type` | Fields | Effect | Reply |
|--------|--------|--------|-------|
| `nodeDragStart` | `nodeId`, `position` | the connection takes **hold** of the node at `position`; the GPU keeps it there and the graph springs around it | `nodeDragStartAck` |
| `nodeDragUpdate` | `nodeId`, `position`, `timestamp` (ignored) | moves the hold; more than one per 16 ms per node is coalesced (newest kept, applied by a trailing timer), not dropped; an update with no start is an implicit start | none |
| `nodeDragEnd` | `nodeId` | applies the newest coalesced position, then **releases** the hold: the node rejoins the simulation and the graph settles | `nodeDragEndAck` |
| `nodePin` | `nodeId`, `position` | **explicit pin**: anchors the node until `nodeUnpin`; survives any drag before, during or after it | `nodePinAck` |
| `nodeUnpin` | `nodeId` | clears the explicit pin; a node still held stays held until its hand lets go | `nodeUnpinAck` |

Rules:
- a connection holds at most **2** nodes at once (one per hand); a third `nodeDragStart` is refused with a warning;
- any number of connections may hold different nodes at once; if two want the **same** node the first keeps it until its hold ends, and the other is answered `layoutWriteRefused` with `requires: "free_node"` once and must grab again (ADR-2169 item 15); `nodeDragStartAck` only says that the frame was read, and may come before the refusal; a pin set while a node is held does not move it;
- a hold ends on `nodeDragEnd`, after 2 s without an update (drag timeout), or when the connection closes; the node then rejoins the simulation. An explicit pin on it is untouched;
- while physics is switched off and the graph is laid out no step runs (a graph not yet laid out first gets one initial layout, in which holds act as with physics on: ADR-2241, proposed): a held node follows the hand, every other node keeps still, and the released node stays where it was put (ADR-2169 item 12, owner-accepted 2026-12-23);
- while physics is on and nothing is held, released less than 2 s ago, on its way home after a release, or being worked in, a settled layout runs no steps (ADR-2169 item 16); a hold by any connection starts it, and it goes on until the last hold has ended;
- while physics is on and any node is held, by any connection, the GPU steps every tick (no stability skip, no equilibrium pause) and the stored `globalSpeed` is floored at 2.0 (ADR-2169 decision 6, owner-accepted 2026-11-01); the same holds for 2 s after the last release. While held, an elastic spring term runs with `spring_k` and `max_force` multiplied by 20 and the Verlet integrator; at release the springs end (the node is placed, nothing pulls it back to its pre-grab shape) and Verlet runs on for the 2 s (ADR-2169 items 8 and 9). Damping is always the stored value. Every client receives the result in the ordinary position stream (V3/V5, paced per client by the ack protocol, ADR-2141); the drag path broadcasts nothing itself.

### Second producer: Codescape (`:4100`, ADR-2143)

Codescape is a second, independent producer of the frozen contract above, in its own Cargo
workspace (the `codescape/` submodule). It allocates **no** tag byte and **no** flag bit. Encoders and
their fixture-pinned tests exist now (`codescape/crates/codescape-model/src/wire.rs`; the record
layout comes from the `visionclaw-wire` crate, which `visionclaw-protocol` re-exports). Serving is phased:
`/ws/positions`, ack pacing and the 404 list land in P1, `/wss` emulation in P4.

- **Frames.** V3 records inside V5 envelopes (`[0x05][u64 seq][52 B × n]`) on `/ws/positions`,
  and from P4 on `/wss` behind an `initialGraphLoad` text frame so the XR client is unchanged.
  It honours `0x34` acks for pacing (ADR-2141); ack bytes match the shared fixture (`wire.rs:174-181`).
- **Ids.** 26-bit interned ids, never hashed, never reused within an epoch (ADR-2024;
  `codescape-model/src/ids.rs`). Code nodes carry **no flag bits** (`wire.rs:34`); actors carry
  `AGENT = 0x8000_0000` (`wire.rs:29,48`). Bit 29 stays unallocated.
- **Field mapping** (`wire.rs:32-44`):

| V3 field | Codescape meaning |
|---|---|
| `cluster_id @36` | structural cluster: crate / top-level directory |
| `anomaly_score @40` | activity heat 0..1 (recent agent/human touches) |
| `community_id @44` | Leiden community, stable-matched across recomputes |
| `centrality @48` | importance 0..1 |
| `sssp_distance @28` / `sssp_parent @32` | BFS hop distance and parent from the current focus |
| `velocity @16` | layout velocity |

- **`0x23`.** Same batch framing and existing `AgentActionType` values, no new ones
  (`wire.rs:100-126`): Read/Grep/Glob → `Query 0`; Edit (existing file) → `Update 1`; Write of a
  new file → `Create 2`; file removed in a delta → `Delete 3`.
- **`ontology_refs`** (ADR-2164 D3): an optional string key in the `initialGraphLoad` node `metadata`, present only on nodes that carry an `@ontology` annotation, as `<iri>#L<line>` tokens space-separated, sorted by IRI then line, at most 32; a file node carries the roll-up of its symbols. It is a new key in an existing object, not a new wire format (no tag, no flag bit); the same data is on `GET /api/graph/ontology-refs?repo=` (`codescape/crates/codescape-server/src/xr.rs`, `codescape/crates/codescape-ingest/src/annotations.rs`; both resolve once the submodule pin includes codescape `e3b76f6`).
- **Knowledge routes are never served.** `/api/memory-cloud/*`, `/api/analytics/*`,
  `/api/graph/fold` and `/api/canary/*` return 404 on `:4100`. `:4101` (hook ingest, bearer
  token) is never published.
- **Scope of the invariants below.** The fail-closed visibility filter and the ADR-2139/2141
  entitlement rules govern the `:4000` producer. Codescape serves no knowledge graph; its
  entitlement is the P6 NIP-98 pubkey allowlist on every route. Until P6 `:4100` is unpublished.

### REST + WebSocket endpoints and auth

Routes registered in `src/api_routes.rs:48-92` (`configure_root`):

| Path | Method | Auth | Notes |
|------|--------|------|-------|
| `/wss` | WS upgrade | NIP-98 Bearer **or** `?token=` query (`http_handler.rs:139-150`) | graph position stream; Origin header required (`:130`) |
| `/wss/agent-events` | WS | inherits `/wss` seam | agent-event hub (`api_routes.rs:67`) |
| `/ws/presence` | WS | `NostrIdentityVerifier` proves the key by a NIP-98 event for this address, room and challenge (ADR-2264), then `RoomAdmission` admits a key with a role, or for a private room one on its list (close 4403), and the room's member cap applies (close 4409); a newer session of the same key closes the older (4410) (`api_routes.rs:84` route → handler `ws_presence`; state built at `main.rs:819-836`) | `0x43`/`0x44` traffic |
| `/ws/speech`, `/ws/client-messages` | WS | the shared check (`ws_upgrade::SOCKET_ROUTES`), `WriteGraph` | `api_routes::configure_root` |
| `/ws/mcp-relay` | any | none | withdrawn (ADR-2238): answers 410 `feature_withdrawn` and upgrades nobody |
| `/api/multi-mcp/ws` | any | signed in | withdrawn (ADR-2238): answers 410 `feature_withdrawn` to a signed-in caller and upgrades nobody |
| `/healthz`, `/readyz` | GET | none (probes) | `api_routes.rs:54,58` |
| `/api/client-logs` | POST | `RbacGate` (any signed-in user) | `api_routes::configure` |
| `/api/memory-cloud` | GET | `PowerUser` in handler (`require_power_user`, `memory_cloud_handler.rs:65`), regardless of `RBAC_PUBLIC_READS`; `VISIONCLAW_DEV_MODE=1` admits every caller as a power user in debug and `dev-auth` builds only (a release build refuses to boot with it set) | live stratified snapshot JSON (ADR-2133); 503 without `RUVECTOR_PG_CONNINFO`; rows past `metadata.expires_at` are never counted, sampled or searched |
| `/api/memory-cloud/vectors?snapshot=<id>` | GET | as above | `application/octet-stream`, LE f32 `count*dim`, unit rows, snapshot row order; 409 on a stale id |
| `/api/memory-cloud/query` | POST | `RbacGate` (`WriteGraph`) **and** `PowerUser` in handler | sidecar HNSW top-k (namespace-restricted = exact scan); `query.position` = the query's point and each hit's `position` = the hit's own point in the snapshot's PCA cloud, or `null` (ADR-2136); validation 400 |
| `/api/memory-cloud/health` | GET | `PowerUser` in handler (as above), not the central read policy | always 200; aggregates only, excluded namespaces omitted, cached recall probe |
| `/api/memory-flash`, `/api/memory-flash/batch` | POST | central `/api` policy | `{key, namespace?, action?, agentId?}` (batch: `{events: [...]}`) → `memory_flash` text frame `{type, data: {key, namespace, action, timestamp, agentId?}}` to the sessions that may read the memory cloud (power users; the frame carries the memory key, ADR-2136); `agentId` (an agent wire id, flag bits allowed) is relayed only when given and names the agent the clients drift towards the memory cloud (ADR-2135) |
| `/api/analytics/cycles[?edgeType=<type>\|all]` | GET | public read inside the `/analytics` scope (`mutations_only`) | `{nodeCount, edgeCount, edgeFilter, cyclicNodeIds, components}`; default = edges asserting subClassOf (`Edge::asserts_subsumption`, the DAG ranker's predicate); `layout::scc` shared with the CPU layout engine (ADR-2138) |
| `/api/analytics/communities/labels` | GET | public read inside the `/analytics` scope (`mutations_only`); `OptionalAuth`, computed over `caller_view` | `{generation, communities:[{communityId, stableId, size, coreSize, coreIds[], label, terms[], domainMix[{domain,share}], crossDomain, exemplars[{id,label}], hasHull}], lastRun?}`. Optional `lastRun` `{algorithm, resolution, modularity, accepted, communityCount, unassignedCount, computedAt, executionPath}` describes the detection run; it is absent from servers that do not record one, so a client must not require it. `communityId` is the wire `community_id` (offset 44) of the run the client holds; `generation` counts detection runs since start and `size` is the caller's own member count, so a client applies an entry only when `size` equals its local count for that id and ignores a response older than the one applied. `coreIds` are the members whose 15 nearest layout neighbours are >=50% the same community (topology fallback when positions are unusable); `hasHull` is `coreSize > 5`. Labels: c-TF-IDF over member label+definition (English plural stemming, uni+bigrams, top 3). 20 s per-(generation, caller) cache (ADR-2206) |
| `/api/candidates[?after=<id>&limit=<n>]` | GET | signed by a person's own key, a session key bound to it or a headset paired with it; that person has a **stored** role of Editor or above (`candidate_caller.rs`), regardless of `RBAC_PUBLIC_READS` | ADR-2281, proposed. The questions, sorted by identifier; `limit` 20, at most 50; `more`, never a total. Every route here answers 503 until a sync since the start has seen a complete, non-empty corpus and finished its erasure (ADR-2280), and whenever what is public cannot be checked. Without `CO_ANALYSIS_EXPERIMENT`, and always in production, no route of `/api/candidates` is mounted. Whoever may not use them gets the answer of an unknown path: 404 for a read; for a write 401 unsigned, 403 from a key below the level of a writer, else 404. 429 after 120 requests of one person in a minute. No address under `/api/candidates` is in a log |
| `/api/candidates/{id}` | GET | as above | `CandidateReply`: `blind` until the caller has given a verdict, then `revealed`. Unknown, erased and hidden are the same 404 |
| `/api/candidates/{id}/verdicts` | POST | as above, `payload` tag required (else 401); `room` only if this person is in that room now and it admits them (else 403 `not-in-room`) | `{verdict, basis, revision?, room?}`; answers the revealed form. 409 for a second blind verdict, a revision without one, or a `basis` that a newer run has replaced, the last with the candidate as it is now |
| `/api/candidates/{id}/proposal` | GET | as above, and the caller's latest verdict is `worth-pursuing` (else 409) | `ProposalDraft`, input for `vault propose`. The server posts nothing |
| `/api/candidates/verdicts/mine` | DELETE | the key the verdicts were given under, or a session key bound to it, whatever the role now; else as above. A headset's key gets 403 `own-key-only` | erases the caller's verdicts; 204 |
| `/api/candidates/verdicts/erase` | POST | as above, stored role Admin or above (else 403), not by a headset's key (403), `payload` tag required | `{person: <64 hex>}`; erases that person's verdicts; 204 |
| `/api/candidates/runs` | POST | as above, stored role Admin or above, not by a headset's key, `payload` tag required | loads a bundle of a made-up corpus, or with `CO_ANALYSIS_OWNER_TRIAL` on also one of the real corpus (else 422 `bundle-not-synthetic`), all or nothing, at most 2 MiB; 204. A refused one is answered 422 with a fixed code, for one that cannot be read also line, column and kind of error, and nothing of its text. 503 while a sync runs |

**RBAC posture (open by *deployment*, fail-closed in code).** `RbacGate` middleware enforces
Owner>Admin>Editor>Viewer on NIP-98 pubkeys. The enforcement code **fails closed**:
`public_reads_enabled()` returns `false` when `RBAC_PUBLIC_READS` is unset
(`src/middleware/rbac_gate.rs:116-128`, `unwrap_or(false)` — its own doc-comment states this), and
startup **aborts** with no Owner assigned unless `RBAC_ALLOW_OWNERLESS=1` (`main.rs:746-768`,
`RBAC_ALLOW_OWNERLESS_ENV` at `src/services/role_store.rs:33`). The permissive posture is therefore
a *deployment* choice, not a structural code default: the shipped compose sets reads default-on via
`RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"` (`docker-compose.unified.yml:78`), and an unassigned
authenticated pubkey resolves to Viewer unless the deployment sets `RBAC_DEFAULT_ROLE=editor`
(`src/services/role_store.rs:294-309`; it was Editor until 2026-12-20). `RBAC_PUBLIC_READS` appears **nowhere** in `src/main.rs`.
This is a deliberate compatibility trade-off; see [VC-SECURITY] for the named profile that must gate
a public deployment. Legacy: ADR-142.

**NIP-98 token validation** (`src/utils/nip98.rs`): ±60 s age window (`TOKEN_MAX_AGE_SECONDS = 60`,
`:168`) **plus** a process-wide single-use replay cache keyed on event id (`:161-184`) — replay
inside the 60 s window is now closed (landing 2026-08-31).

**Visibility filter** `PUBKEY_VISIBILITY_FILTER` now defaults **ON / fail-closed**
(`position_updates.rs:34-43`): private nodes without an owner match are dropped from the wire for
everyone. Enabling requires only absence of a falsy token. Legacy ADR-050/060.

### Settings wire removals (ADR-2189, 2026-11-06)

Three settings keys left the server model because nothing read them: `qualityGates.gnnPhysics`,
`qualityGates.maxNodeCount` (`GET`/`PUT /api/settings/quality-gates`) and
`visualisation.graphs.<graph>.nodes.enableMetadataShape` (settings document and the
`NodeSettings` DTO). Responses no longer carry them. Compatibility is one-way tolerant: stored
documents and request bodies that still name the keys deserialise (unknown keys are ignored), and
`PUT /api/settings/path` and the batch path update accept a write to `...nodes.enableMetadataShape`
as a no-op (`RETIRED_SETTING_KEYS`, `src/config/path_access.rs`) rather than answering 4xx.

### Graph payload edge fields (ADR-2204 S1–S3, 2026-11-19)

Edges in `/api/graph/data` and `initialGraphLoad` gain an optional `provenance` field
(`asserted` | `inferred` | `derived`); it is omitted when unknown (edges stored before S1 reload
without it until the next sync rewrites them). Edge labels, predicate IRIs and
`weight` values come from the relation schema (`crates/visionclaw-domain/data/relations.yaml`);
in the default `weightingMode: legacy` the values are unchanged. The `relations` field and the
physics-weight meaning change of ADR-2204 D10 are not yet on the wire (slice S5). Older clients
ignore `provenance`; nothing is removed.

### Version negotiation & compatibility policy

Legacy ADR-061 mandated "one binary protocol, no versioning". That doctrine is retired: the wire
already versions itself via the leading tag byte, and the decoder branches on it
(`binary_protocol.rs`, `decode_node_data`). The live, enforced policy is:

1. **Tag byte is the version.** Every graph frame's first byte selects the codec: `0x03` (bare
   V3) or `0x05` (V5 envelope + V3 body). Receivers MUST branch on byte 0 and MUST reject unknown
   tags with an explicit error, never a silent reinterpret (`decode_node_data`, client `BadVersion` at
   `xr-client/rust/src/binary_protocol.rs:54`).
2. **Additive envelopes only.** A new envelope (like V5) wraps an existing body rather than
   re-laying fields. The inner body layout is frozen once shipped; new per-node analytics extend
   the record only by a new tag with a new documented length.
3. **Fixed record length is a hard invariant.** Payload length not divisible by the record size
   is a decode error (`decode_node_data_v3`, client `Misaligned` at `xr-client/.../binary_protocol.rs:56`), so a
   length change cannot be silently absorbed.
4. **Removed versions fail loud.** V1 and V2 return explicit "upgrade client" errors
   (`:610-611`); they are not silently accepted.
5. **Registry-gated allocation.** New tag bytes are allocated only in this document, per socket,
   to prevent cross-feature collision.
6. **Every entitled node is eventually delivered and acknowledged; frames carry absolute positions; there are no deltas (ADR-2139, ADR-2141).** A `0x03`/`0x05` position frame is one *chunk* of a client's stream: the nodes that client is entitled to see and has not acknowledged (or that have since moved past `streamMoveThreshold`, or whose analytics changed), most-displaced first (a quarter of a full chunk is reserved for the longest-waiting candidates so small movers are not starved), at most `streamChunkNodes`. Each chunk is absolute and freshly built under a new, increasing sequence; one is in flight per client; the next is built when the client acknowledges the sequence (`0x34`) or after `streamAckTimeoutMs` (doubled for each consecutive timeout, up to 8x, and reset by any acknowledgement; a late acknowledgement for one of the last eight chunks is still honoured, `src/actors/position_stream.rs`). Entitlement (the visibility drop-set) is applied identically to every chunk and nothing is sent until the policy has loaded. Tag `0x04` (the retired V4 delta frame) stays reserved: no encoder exists and every decoder refuses it.

### Deprecation process

- Mark the tag *deprecated* in this registry with the replacement and a removal date; keep the
  decoder branch returning data for one release.
- Next release: replace the decoder branch with an explicit "upgrade client" error (the V1/V2
  pattern at `:510-511`), never a silent drop.
- Only after telemetry shows zero live senders may the tag byte be freed — and it stays reserved
  in this table so it is never reused for a different meaning.

## Known divergences & open items

- **Three routes answer success and change nothing** (read at `80f844877`,
  [external review of 2026-12-28](reference/external-review-2026-12-28.md)).
  `POST /api/analytics/params` and `POST /api/analytics/focus`
  (`src/handlers/api_handler/analytics/params_handlers.rs:52`, `:169`) send
  `UpdateVisualAnalyticsParams`, whose only handler logs "no-op" and returns `Ok`
  (`src/actors/gpu/force_compute_actor.rs:4114-4125`), and the caller is told `success: true`;
  where there is no GPU actor they answer 503 (`params_handlers.rs:96-103`).
  `POST /api/layout/zones` answers `success: true` with the number of zones it was sent and
  forwards none; `GET /api/layout/zones` always answers an empty list
  (`src/handlers/layout_handler.rs:311-326`). The same fault in `/api/constraints/apply` and
  `/remove` was settled on 2026-12-28 by answering 410 (`src/handlers/retired_handler.rs:66-76`, `cb1c345ca`);
  these three have had no such decision.
- **Three writes under `/api/layout` name no caller of their own.** `set_zones`,
  `set_radial_layout` and `reset_layout` take no authenticated-user extractor
  (`src/handlers/layout_handler.rs:311`, `:196`, `:328`); only `set_layout_mode` does (`:45-46`).
  They are held to `WriteGraph` by `RbacGate` alone, which the route-table test checks
  (`src/api_routes.rs:436-452`), so none is open today. A handler-level check would be a second
  guard, and `/zones` would need the caller if it is ever given an effect. Read at `80f844877`.
- **28B and 48B figures are retired.** Legacy ADR-061 ("28B forever") and ADR-031 ("48B") are both
  stale prose. 28 bytes survives only as the *internal* server-side `BinaryNodeData` struct,
  never on the wire; 48 was an interim analytics count. The wire is **52 bytes/node**, now locked
  at compile time — *Resolved — ADR-2057 (2026-09-05)*.
- **V5 envelope had no owning ADR** — *Resolved — ADR-2057 (2026-09-05)*, which is now the owning
  record for the envelope layout and the `broadcast_seq` contract. This document remains the
  registry of record for the tag allocation itself.
- **`?token=` query auth contradicts legacy ADR-011** — *Resolved — ADR-2058 (2026-09-05)*. The
  `Authorization` header is now the only accepted carrier in a release build; the query-string
  path is compiled out of release entirely and survives only behind the dev-auth gate, logging a
  `SECURITY:` warning when used. A release build that receives `token=` logs a rejection warning.

## Proposed (ADR-2157, ADR-2160; proposed, not implemented): presence text frames and Nostr kinds

Nothing below is emitted or parsed at `e74bcddc7`. **No binary opcode is allocated**: the tag table above is unchanged, and the frozen `visionclaw-wire` crate does not change.

### `/ws/presence` JSON text frames

This registry did not previously tabulate the presence socket's text frames. Today they are the handshake `challenge`, `auth` and `joined` (`src/handlers/presence_handler.rs:78-88`) and the live room events, the `RoomEventEnvelope` enum (`src/actors/presence_actor.rs:216-238`), which `presence_handler.rs:491-498` forwards as JSON text. The first six rows are current, the next two are built and await ADR-2260; the last two are proposed.

| `type` | Direction | Status | Fields | Notes |
|--------|-----------|--------|--------|-------|
| `challenge` | server→client | current | `nonce`, `ts`, `sign_in` (`"nip98"`) | handshake; a client answers none without `sign_in` |
| `auth` | client→server | current | `event` (base64 NIP-98 event with the tags `room` and `challenge`), `room_id`, `metadata` | handshake (ADR-2264) |
| `joined` | server→client | current | `room_id`, `avatar_id`, `members[]` | handshake reply |
| `avatar_joined` | server→client | current | `avatar_id`, `did`, `display_name`, `local_id` | live |
| `avatar_left` | server→client | current | `avatar_id`, `did` | live |
| `agent_presence_expired` | server→client | superseded by ADR-2142; never sent, as nothing sends `0x44` | `local_id` | ADR-2020: an agent's `0x44` co-presence went stale (`presence_actor.rs:541`) |
| `participants` | server→client | built (ADR-2260, proposed) | `participants[]`, as in `roomParticipants` on `/wss` | sent after `joined`, then when it changes, but not again until the client has answered with `participant_state` |
| `participant_state` | client→server | built (ADR-2260, proposed) | `selected`, `held[]`, `head` (`[x,y,z]` in display space, or null), `candidate?` as in `roomState` | the whole state; only after a `participants`, because an older server closes on any text (4400). Counts towards the frame rate limit |
| `room_meta` | server→client | **proposed** | name, about, picture from the home relay's 39000 | sent after `joined` for a space-bound room and on change |
| `room_kicked` | server→client | **proposed** | reason | sent on 9001 removal, ban or a stale snapshot; the server then closes the socket within D = 90 s of removal at the home (voice is bounded separately, D_voice = 150 s, ADR-2160) |

Both new frames are low-rate control traffic, which is why they are text. The client's live room-event handler decodes into a closed `ServerMessage` enum (`xr-client/rust/src/presence.rs:75`) and, on a decode failure, logs a warning and carries on (`xr-client/rust/src/transport.rs:296-322`), so an unknown `type` does not end a session. That is also today's behaviour for `agent_presence_expired`, which the client enum lacks, so those frames are dropped with a warning (a current divergence, not introduced here). The client must learn `room_meta` and `room_kicked` before they have any effect. Fixtures and parity tests follow the `memory_route_cases.json` pattern when the code lands.

### Nostr kinds

This registry tabulates binary tags, not Nostr kinds. Kinds used by the estate are registered in the forum repository's `docs/BASELINE-architecture.md` "Nostr kinds in use" table (the table is a forum-side deliverable and was not present when this was drafted). The spatial-rooms work allocates no new kind: it uses NIP-29 39000/39002 and 9001 (read by the bridge adapter), NIP-53 30312 (discovery of the call endpoint, ADR-2160), NIP-42 22242 (bridge AUTH) and, for ADR-2161, NIP-78 30078 (the signed data-space catalogue). No kind is newly defined. Round 2 adds tag conventions only. Every 3900x the home emits carries `["rev", <u64>]` (consumers order state changes by it; `created_at` orders only identical-content equal-`rev` heartbeats, which replace a snapshot to renew freshness, and never events of different `rev`), and a 39002 for a zone-backed group also carries `["proj", <cohort-rev>]`. A 30312 `service` tag is used by a client only if it equals the configured SFU URL and passes signature, pinned-home, group and latest-`rev` validation. The 30078 catalogue is replaceable and carries `rev`; the forum relay's revision-aware storage covers 3900x, 30312 and kind 30078 only in the `visionclaw:dataspace:*` d-tag namespace, and other kinds keep NIP-01 ordering. The catalogue's own watermark is (`rev`, event id), separate from the group-state watermark (`rev`, `created_at`, event id, content digest).

### Initial graph load: `urn` field and data-space read gate (ADR-2161, proposed)

- For **linkable** nodes only, the initial graph load (REST, not a binary frame) carries each node's `urn`. Nodes without one carry no field. The client builds a per-source `id`-to-`urn` table and resolves cross-space link endpoints against it. Wire node ids stay ephemeral and per-source (ADR-2024); no binary tag or flag bit changes.
- **Federated-read connection mode (server-side).** The existing `/wss` upgrade auth and per-node visibility filter run first. The server then binds the connection to (authenticated viewer DID, one dataspace). Every output and lookup (nodes, edges, counts, positions, search) is filtered by **selector ∩ object visibility ∩ `acl`**, where `acl` is `public`, `dids`, or `space:<nip29-room-urn>` via `RoomAdmission` and ADR-2157's registry. A viewer outside the `acl` receives no node of the space and no count. Mutations are refused by the server in this mode; `BackendCaps` is UX only. ACL, selector and visibility changes are re-evaluated on change and at least every 10 s, and a connection that loses access is closed. The viewer authenticates with their own NIP-98 key, never a node key or a node-issued token.
- **Origin** (`/wss` requires one) is browser policy only. The home derives its allowed Origins from the pinned peer set and the native XR client sends one, but an Origin is never node provenance.
- A read is possible only against a pinned peer (catalogue signed by a pinned key, endpoint exactly equal to the configured one). That is necessary, not sufficient: the viewer's own NIP-98 identity and the `acl` decide it.
- The client keeps one connection per (source node, dataspace), and `id`-to-`urn` tables keyed by (node key, dataspace, stream generation). A link is drawn only if the viewer is authorised for both ends; otherwise nothing is drawn.
- The data-space catalogue (NIP-78 30078) is replaceable and carries `["rev"]`; beyond the contract fields (`d`, `rev`, `endpoint` or withdrawal `status`, id, pubkey, signature), a public entry's descriptive metadata is only the space id and `acl` kind. `space:` takes the exact registered room-URN form, `space:<nip29-room-urn>`, resolved through ADR-2157's registry. The node-to-node control envelopes are exactly `dataspace_announce`, `link_notice` and `retraction`; the catalogue is the separately signed 30078 event that `dataspace_announce` references.
- `/v1/uri` 410 emission for erased subjects is a prerequisite and is not wired today.

### Desktop node table: no new read path (ADR-2184, proposed)

- **Sources.** The desktop explore layer (ADR-2184, ADR-2185) builds its node table (typed arrays, ADR-2184 D1 as amended 2026-11-06) in the client, from two things clients already receive:
  - the `/api/graph/data` / `initialGraphLoad` node objects;
  - the analytics fields of the live `0x03`/`0x05` stream, joined by wire id.
- **No new endpoint.** **No new endpoint, tag or frame is added.** The table therefore exposes nothing beyond what the client already receives.
- **Visibility parity (precondition of ADR-2184, verified 2026-11-06).** REST graph reads and `/wss` `initialGraphLoad` apply one policy, `visionclaw_domain::utils::visibility_filter::visible_subgraph` (`crates/visionclaw-domain/src/utils/visibility_filter.rs:184`), built on `node_is_visible` (`:173`) and `NodeVisibility::of_node` (`:101`), the only reader of the `public` and `owner_pubkey` keys. With `PUBKEY_VISIBILITY_FILTER` on (the default), a caller sees the public nodes and their own private nodes, nothing else. Edges survive only when both endpoints do, and a `metadata` row survives only when a visible node names it. A bad or absent credential reads as anonymous (`OptionalAuth`). The `/wss` side is `initial_graph_load_projection` (`src/handlers/socket_flow_handler/types.rs:488`). On the REST side, `/data` applies it in `graph_data_projection` (`src/handlers/api_handler/graph/mod.rs:306`), and `caller_view` (`src/handlers/graph_access.rs:23`, imported into `graph/mod.rs`) applies it for `/data/paginated` (whose counts are computed after the gate), `/refresh`, `/positions`, `/fold` (a gated view never enters the shared plan memo), `/node/{id}/relations` (a node the caller cannot see is a 404), `/node/{id}/expand` and `/query/pattern`. Outside `/api/graph`, the same `caller_view` (`src/handlers/graph_access.rs`) gates graph export and share, semantic pathfinding (path, query and chunk traversal), analytics cycles and point-to-point pathfinding. Evidence: `handlers::api_handler::graph::visibility_parity_tests`, three callers over one fixture, red before the fix and green after.
- **Gated analytics shapes (0.1.18).** For a caller whose view hides nodes (`PUBKEY_VISIBILITY_FILTER` on, at least one node hidden), `POST /api/analytics/pathfinding/sssp` returns `result.distances` as an object keyed by node id holding only visible nodes reachable within `maxDistance` (unreachable and capped nodes are absent, never `INFINITY`/`f32::MAX`), and `POST /api/analytics/pathfinding/connected-components` returns `result.labels` as an object keyed by visible node id with component labels numbered densely from 0 in order of each component's smallest member. Every other field keeps its name. A caller who sees every node gets the actor's per-index arrays unchanged (`SsspPayload`/`ComponentsPayload`, `src/handlers/api_handler/analytics/pathfinding.rs`; tests `gated_sssp_json_names_only_visible_reachable_ids`, `gated_components_json_labels_only_visible_ids_densely`). Graph-view node ids are still compact `0..N-1` with gaps where nodes are hidden; that residual (a count of hidden nodes) is documented, not renumbered. **Wire slot 28 (SSSP distance).** No viewer receives per-node SSSP: the live `/wss` broadcaster encodes slot 28 with no SSSP map (`sssp_data = None` in `client_coordinator_actor.rs`), so every viewer gets `(INFINITY, -1)`. The shared `node_sssp` map that `ShortestPathActor` used to fill, and `SetNodeSSSP` that delivered it, were removed on 2026-11-06 with their only reader, the never-constructed `FastWebSocketServer`. Every SSSP run, GPU or CPU, is returned to its caller only. The slot itself is frozen wire and is unchanged; filling it again would need a per-viewer gate.
- **Gated analytics shapes (0.1.20).** For a caller whose view hides nodes, every per-node analytics answer is computed on the CPU over that view (`src/handlers/api_handler/analytics/visible_analytics.rs`) and names visible node ids only; ungated callers keep the actor's shapes byte for byte. `POST /api/analytics/community/detect` returns Louvain communities of the view (`src/utils/communities.rs`, the search ungated callers get too; the `algorithm` value keeps its old name), `label` `Community 0..k-1` numbered densely, `modularity` and each `modularityContribution` over the view, `algorithm: "louvain_local_moving"` and `executionPath: "CpuVisibleSubgraph"` (test `communities_and_modularity_are_computed_over_the_view`). `POST /api/analytics/pagerank/compute` returns `result.pagerank_values` as an object keyed by visible node id (no `null` slot for a hidden node) with `top_nodes`, `stats` and `execution_path` over the view; `GET /pagerank/result` answers a gated caller `cached: false` (test `pagerank_is_computed_over_the_view_and_keyed_by_visible_id`). `POST /api/analytics/pathfinding/apsp` returns `node_ids` (visible, ascending), `landmarks` (visible ids, at most 256) and `landmark_distances`, a row-major `landmarks x node_ids` matrix of exact distances over the view (`null` when unreachable); the pair bound `min_l d(l,i) + d(l,j)` is left to the client, so a gated call is linear in the view, never `n x n` (test `apsp_rows_are_visible_ids_and_never_route_through_a_hidden_node`). `POST /api/semantic/communities` and `/semantic/shortest-path` answer over the view: modularity is the view's, and a visible target reachable over visible edges keeps its visible distance and path (tests `gated_communities_and_modularity_are_the_views`, `a_visible_target_behind_a_hidden_shortcut_keeps_its_visible_distance`). `GET /api/semantic-forces/hierarchy-levels` returns `nodeLevels` keyed by visible node id with `maxLevel`/`levelCounts` recounted, for every caller since ADR-2256. Parity tests pairing a hidden node with an absent one: `a_hidden_page_is_listed_exactly_as_a_page_that_does_not_exist` (`/api/pages`), `a_hidden_node_reads_in_insights_exactly_as_an_absent_one`, `a_hidden_node_reads_in_hierarchy_levels_exactly_as_an_absent_one`, `a_constraint_on_a_hidden_node_reads_exactly_as_one_that_does_not_exist`, `a_hidden_node_counts_exactly_as_one_that_does_not_exist` (`refresh_graph`, `state_sync`), `a_hidden_node_shapes_no_positions_aggregate`, `agent_actions_on_a_private_node_reach_only_sessions_that_may_see_it` (`0x23`), `a_definition_never_names_a_hidden_page`.
- **Approval state (ADR-2267, proposed).** A node built from a corpus page may carry `approval_state` in its `metadata` map, a string: `approval_claimed` (the latest `vault apply` stamp is well formed, matches this text and names a human of the roster; it binds neither file name nor identity, so a copied or renamed page keeps it), `approval_mismatch` (the stamp names a human of the roster but does not match this text: the page was edited, or the stamp was typed by hand or copied from elsewhere), `never_approved` (no stamp cites a decision) or `unconfirmed` (a stamp that is malformed or names no human of the roster). It is the offline check, so it is a claim: no signature is read. The key is absent when no sync has checked the page. It is on `/api/graph/data` and `initialGraphLoad` under the node's own visibility. A reader must accept its absence and values it does not know.
- **Temporal columns (landed).** A node built from the `Metadata` store (`metadata.json`) carries `last_modified` and `last_commit` in its `metadata` map, as RFC 3339 UTC strings (whole seconds, `Z`, for example `2026-11-06T09:30:00Z`), and `change_count` as a base-10 integer string. The keys appear on both `/api/graph/data` and `initialGraphLoad`. A key whose `Metadata` field is absent is omitted. One writer serves every source: `TemporalKeys::write` (`crates/visionclaw-domain/src/models/metadata.rs`), with one rule, a present value writes its key and an absent one removes it; `Metadata::temporal_keys` and `PageHistory::temporal_keys` only build its input (2026-11-06; before that the corpus sync had a second writer, `PageHistory::write_keys`). It is called from the `GraphStateActor` Metadata builders (`src/actors/graph_state_actor.rs:525`, `:625`, `:649`). **Corpus sync nodes.** A page synced from the local vault (`CORPUS_SOURCE=local`, the default) carries all three keys from its real git history: one `git log` over the vault per sync gives the newest commit time (`last_commit`, and `last_modified` set to it) and the number of commits that touched the page (`change_count`, renames not followed). A page synced from GitHub (`CORPUS_SOURCE=github`, the production default) gets the same keys from batched GraphQL `history(path:)` queries (100 paths per query, 1 rate-limit point, four in flight). Both run once per sync, for the pages that sync builds only. This is `CorpusSource::page_history` (`src/services/corpus_source/history.rs`, `EnhancedContentAPI::commit_history`), and both page builders in `github_sync_service` stamp it. A local vault with no git binary (the production images ship none) or no repository, or a failed GraphQL batch (transport error, non-200, or a 200 reply carrying only GraphQL `errors`, such as a rate limit; each logs a warning, and a partial reply keeps the aliases it answered), stamps nothing for the pages concerned, and their keys are omitted. Neither the sync time nor a file mtime is ever used. An incremental sync does not rewrite unchanged pages, so existing nodes gain the keys at the next full sync. Evidence: `tests/corpus_local_sync.rs` `synced_pages_carry_their_commit_history`, `without_history_synced_pages_omit_the_temporal_keys`. Nodes persisted before this change keep the earlier `last_modified` form (`2026-11-06 09:30:00 UTC`, chrono `Display`) until they are rebuilt. `Metadata::last_modified` is optional: a `metadata.json` row without one gets no `last_modified` key (until 2026-11-06 it deserialised to its load time, which the wire then carried as if it were a modification time).
- **The rejected alternative.** A dedicated `/api/graph/table` Arrow endpoint was considered and rejected. It would be a second read path that must re-apply every gate.
- **Adding columns.** A column the table needs that the load does not carry (for example a page's `last_commit`) is added as a **new key in the existing node object**, following the `ontology_refs` precedent (ADR-2164 D3), and is listed here when it lands. Landed so far: the temporal columns above.

### Third producer: Nostr social graph (`:4200`, ADR-2232, proposed)

**Proposed only; nothing is implemented and no port is bound.** ADR-2232 proposes a third, independent producer of the frozen contract above, in its own Cargo workspace (`social/`) and compose service, following the Codescape pattern.

- It allocates **no** tag byte and **no** flag bit, and adds no wire format. It would emit the V3 record in V5 envelopes on `/ws/positions` and emulate `/wss` with `initialGraphLoad`.
- Wire ids are interned from pubkeys by a persisted monotonic interner, never hashed (ADR-2024). Node records carry no flag bits.
- Proposed field mapping: `sssp_distance`/`sssp_parent` = follow distance from the root and the BFS parent; `centrality` = normalised PageRank over the bounded graph; `cluster_id` = follow-distance band; `community_id` = 0; `anomaly` = 0.
- `initialGraphLoad` metadata would state how many nodes and edges the bound (30,000 / 180,000) left out. This is a new key in an existing object (ADR-2164 D3 precedent).
- Mutes, reports and any derived negative-trust value never appear in a frame or a route response.
- `:4200` binds to loopback and is not proxied or published until NIP-98 is required on every route.

Current-state tables and Invariants are untouched.

## Invariants (must not silently change)

- Byte 0 of every binary frame is the tag/version; unknown tags are rejected, not reinterpreted.
- V3 record is exactly 52 bytes with the field offsets above; `WIRE_V3_ITEM_SIZE == 52` is
  enforced by a compile-time `const _: () = assert!(...)` (`binary_protocol.rs:87`), so a width
  change fails the build (ADR-2057). The V5 envelope's 8-byte `broadcast_seq` prefix is locked
  the same way (`binary_protocol.rs:96`).
- `NODE_ID_MASK = 0x03FF_FFFF`; flag bits 26-31 are stripped before analytics/SSSP map lookups.
- All multi-byte fields are little-endian.
- Tag allocation happens only in this registry, scoped per socket.
- A drag is a hold owned by the connection and ends with it: only an explicit `nodePin` outlives a `nodeDragEnd`, the timeout or a disconnect (ADR-2169).
- `beatClock` / `memoryRoute` are delivered only to other sessions holding the sender's exact
  authenticated pubkey, and only as re-serialised validated fields (ADR-2134).
- The visibility filter default is fail-closed (ON).
- Memory-cloud wire types (`client/src/features/visualisation/memoryCloud/types.ts`) change only
  together with `crates/visionclaw-memory-cloud/src/wire.rs`, whose field-name test pins them; the
  vectors blob is little-endian f32 with no header (ADR-2133). `query.position` uses the same PCA
  basis and scale as the snapshot it names (ADR-2136).
- Namespaces in `MEMORY_CLOUD_EXCLUDE_NAMESPACES` (default `personal-context`) never appear in any
  memory-cloud response, and the private memory-cloud reads never drop below `PowerUser`.
- Nothing about co-analysis candidates is sent on a socket or as a broker event (ADR-2280, ADR-2281), except the
  optional `candidate` of a room participant, an identifier and nothing else (ADR-2282, point 7). They are asked for over HTTP, and each answer is checked against what is public at that moment.

## Change process

This is a living ground-truth document, not an ADR. Amend it in the same PR that changes any
wire-facing code, cite `file:line`, and bump `version`. Any new frame tag, field, offset, or
endpoint auth change MUST update the tables here before merge. Removals follow the deprecation
process above. Ratification: reviewed against the code at the recorded `verified_commit`.

## Estate closeout qualification — 2026-09-04

See the [rendered-state review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md) and [source/test receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/xr-render-snapshot.json). XR discards V5 sequence values; envelope compatibility is not consumer ordering enforcement. Its 0x23 parser accepts complete events before truncation, whereas malformed position framing is rejected. Codec-specific rejection and freshness policies need explicit tests. The 0x44 codec remains staged without a located live integration. Agent-events transport authenticates a session, but frame processing does not receive that session identity; structural provenance alone does not bind the claimed agent to the sender.

## Remediation — 2026-09-05

- **ADR-2057** — The 52-byte V3 record and the 8-byte V5 sequence prefix are locked at compile
  time with `const _: () = assert!(...)`; the former test-only assertions remain as a redundant
  check. This ADR is the owning record for the V5 envelope layout and the `broadcast_seq`
  contract. `PROTOCOL_V5` and `WIRE_V5_SEQ_SIZE` replace bare literals in the decode branch.
- **ADR-2078** (vc-clients) — The web TypeScript decoder fails closed on V2 and on unknown
  versions, the size-autodetect node-fabrication hazard is removed, and the decoder is
  fixture-pinned against `wire_fixtures.rs`. Amends ADR-2057, whose Finding 1 ("the TS client has
  no V5 support") was wrong — the live path always had it, including the short-payload guard.
- **ADR-2058** — WebSocket bearer tokens are accepted only from the `Authorization` header in a
  release build. The `?token=` query path is compiled out of release and survives only behind
  the dev-auth gate with a `SECURITY:` warning; a release build receiving `token=` logs a
  rejection.
- **ADR-2060** — Citation corrections after line drift in `binary_protocol.rs`, and the
  `0x05` caution above (a mis-citation of the settings tag as the graph envelope had already
  occurred in BASELINE).
- **ADR-2099** (vc-clients) — The bare-tag `[0x23][count:u16]…` decoder is the sole
  agent-action path in the web client. The framed-header branch was unreachable — `parseHeader`
  reads its type byte from offset 0, the same byte the tag check has already consumed — so it is
  deleted rather than kept as a fallback, and the suite now asserts `extractPayload` is never
  reached for a 0x23 frame. Unknown-version fail-closed behaviour (ADR-2078) is unchanged.
- **Open** — TypeScript client V5 parity and V2 de-advertisement, routed to the vc-clients
  lead under ADR-2057; and the settings binary protocol is still not enumerated here.
