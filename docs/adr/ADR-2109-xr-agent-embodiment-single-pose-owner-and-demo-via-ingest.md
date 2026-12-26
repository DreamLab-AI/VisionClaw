---
id: ADR-2109
title: Embody registry agents in XR with a single pose owner; demo mode only via the real ingest path
date: 2026-09-09
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/scripts/agent_choreography.gd, xr-client/scripts/agent_effects.gd, xr-client/scripts/agent_role.gd, xr-client/scripts/graph_scene.gd, xr-client/scenes/GraphScene.tscn, xr-client/rust/src/render_store.rs, xr-client/rust/src/binary_protocol.rs, xr-client/scripts/spatial_volume.gd]
owner: jjohare
review_trigger: a DID↔wire-id bridge lands (ADR-140 §5), or a second embodiment consumer (Quest build) ships
repo: visionclaw
---

# ADR-2109 — Embody registry agents in XR with a single pose owner; demo mode only via the real ingest path

> **Current state, 2026-12-21.** Decision 5 and the Verification name `agent_demo_director.gd` and its test. Both were deleted: the demo is one server-side producer (ADR-2142, `src/actors/agent_demo_director.rs`). The single pose owner still holds.

## Context
The XR client had an agent avatar (orb + gaze cone + DID badge, ADR-130 D4) that only the demo ever spawned; live swarm agents rendered as 1–3 cm spheres. The avatar spawner sat under `GraphRoot`, so avatars inherited the ~0.03 fit scale (0.15 m orb → ~5 mm). Three code paths wrote each avatar's position every frame (proxemics arc on head-pose change, a nudge lerp, an idle radial drift); demo targets were random coordinates, beams required the agent id in the node index, and the fade path needed 15 s idle against an 8 s demo idle. In the headset this read as "tiny dots fly in from behind, do nothing, retreat, repeat". ADR-140 D5 keeps a work layer (wire-id keyed) and a conversation layer (did:nostr keyed) deliberately separate.

## Decision
1. **Unit-scale roots.** Embodiments live under `AgentsRoot`, work-cue effects under `AgentEffectsRoot`; neither is a child of `GraphRoot`. Positions are converted with `graph_root.to_global(node_position(id))`; avatar geometry is never scaled by the graph fit.
2. **One pose writer.** `agent_choreography.gd` is the sole owner of a work-layer embodiment's position and alpha (materialise → travel → arrive → work → done run to the scene edge; a lapsed work record relaxes onto the rest slot). The proxemics arc places conversation-layer avatars only. Server owns *which* node, status and task; the client owns *where in the room* (ADR-140 motion-authority split).
3. **Registry is the source of embodiment.** Every id in the Rust agent registry is embodied at ~4 Hz (`_reconcile_embodiment`), keyed `agent_<wireid>`; ids that leave the registry despawn. Explicit completion (`status == done`) fires the completion burst and starts the **done run** (amendment 2026-11-01 below): the agent eases out to the edge of the scene in 30 s, holds there at 0.3 alpha and stays selectable; the 30 s evidence TTL is the only other exit from "working" and relaxes the agent onto its rest slot.
4. **Beam origin follows the body.** The scene publishes server-space anchors per embodied agent each frame (`set_agent_anchors`); the anchor is the beam's only source: `build_beam_buffer` never looks an agent's id up as a graph node (amended 2026-11-01), so an agent with no anchor has no beam. Anchors are visual-only; node positions and physics are never touched.
5. **Demo mode is a producer, not a branch.** `agent_demo_director.gd` is the only demo code. It encodes real `0x23 AGENT_ACTION` frames (wire ids `0x80000000|0xD001..0xD006`, reserved range `0xD001–0xD0FF`, payload `{"intent":…}`) into `ingest()`, reports completion through `apply_agent_state(id,"done",…)`, stamps timestamps from `server_clock_ms()`, and on Stop calls `retire_agents(ids)`. No fake position frames. The synthetic agents play as real agents — names, frames, roster rows and captions carry no demo marker; the Start/Stop Agent Demo button is the only visible sign of the demo, and provenance is the reserved id range in code. The scene contains no demo-specific rendering path.
6. **Layer toggle is visual.** "Agents" hides `AgentsRoot` + `AgentEffectsRoot` and the render-store class; choreography, registry, handles and physics keep running.

## Consequences
- Live agents are embodied for the first time; the demo exercises exactly that path, so a demo regression is a production regression and vice versa.
- Two narrowly named Rust `#[func]`s exist for lifecycle honesty: `set_agent_anchors` and `retire_agents`; `server_clock_ms` exposes the ADR-2034 clock anchor to producers.
- The deleted paths (`_agent_nudge_targets`, idle radial drift, `_random_graph_point`, GDScript-only demo cycle) must not return; any new motion goes through the choreography.
- Body (P1, shipped with this ADR's second verification): six procedural role frames + accent + two-letter badge (`agent_role.gd`, inferred from name then task), a 0.09 m pointer cone for work-layer avatars (the social gaze cone stays for the conversation layer), world-size badges with a gated task caption, hand-off packet beads along the real edge and a 600 ms arrival flash (both off under reduced motion). Remaining follow-ups: a travel trail ribbon, orbiting capability badges, and desktop parity of the loop grammar (plan §2.7a/2.8).
- Reduced motion (default on) replaces travel with fade/relocate/fade and disables hover; judge the demo with the comfort toggle in mind.

## Verification
- `cargo test -p visionclaw-xr-gdext --all-features` — `beam_starts_at_the_embodiment_anchor_when_one_is_published`, `retire_agents_removes_records_and_anchors_outright` (66 render_store tests green).
- GUT (Godot 4.3 in CI): `tests/unit/test_agent_choreography.gd` (in-place materialise, head turns never move a working agent, explicit done → the 30 s edge run, re-task without snap, head exclusion, reduced motion), `tests/unit/test_agent_demo_director.gd` (byte-exact `0x23` layout, real-node targets, keep-alive under TTL, 150 s loop completes/rests/re-tasks along real edges, Stop retires exactly the demo ids).
- HP-Desktop VIVE, Godot 4.6.1: headless `--check-only` on all six scripts exit 0; `/tmp/godot-xr-fresh.log` shows `XR_SESSION_STATE_FOCUSED`, 0 script errors, 0 HUD overflow, 89–90 FPS with the demo loop running.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `3eb2ffae5`:**
`xr-client/scripts/agent_demo_director.gd` (role labels lose their `Demo-`
prefix, the action payload drops `"demo": true`, `scene_id_for` is deleted, the
provenance comment rewritten) and `xr-client/scripts/graph_scene.gd` (the roster
row drops its `demo` field and signature component, `_scene_id_for` no longer
special-cases demo ids).

**Decision unaffected — this *is* the decision.** D5 as written already says the
synthetic agents play as real agents, that names, frames, roster rows and
captions carry no demo marker, that the Start/Stop button is the only visible
sign, and that provenance lives in the reserved id range in code. The changes
remove the last markers that contradicted that text. The load-bearing parts are
intact at HEAD: wire ids are still `0x80000000 | 0xD001..0xD006`, Stop still
calls `retire_agents(ids)` so no demo state outlives the demo, frames still go
through `ingest()` with timestamps from `server_clock_ms()`, and the scene still
has no demo-specific rendering branch. `verified_commit` moved to the CI-repair
commit.

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `xr-client/scripts/graph_scene.gd` changes only `_describe_write_failure`: the 401/403 text and its comment now name an Owner/Admin `XR_NOSTR_SECRET` as the remedy and mark `VISIONCLAW_DEV_MODE` as dev-only (owner decision 2026-10-02, Q1 and Q3). **Decision unaffected.** No pose ownership, agent rendering or ingest path changed. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:**
- `render_store.rs` packs the desktop beam encoding into `INSTANCE_CUSTOM.rgb` (action code and taper; `.a` is still status, stride 16), and attention heat brightens the colours of touched nodes.
- `binary_protocol.rs` advances the heat clock.
- `graph_scene.gd` creates `BeatPulse`, whose `MemoryBursts` effects live under the unit-scale `AgentEffectsRoot`.

**Decision unaffected.** The beam origin still prefers the embodiment anchor (D4, test `beam_starts_at_the_embodiment_anchor_when_one_is_published`). Bursts sit under a unit-scale root, never `GraphRoot` (D1, GUT `test_scene_creates_the_beat_node_with_bursts_under_the_unit_scale_root`). Choreography remains the only pose writer. Demo `0x23` frames enter through `ingest()`, as before, and now also colour their beams by action and heat their targets like real ones, with no demo branch (D5). Verified with `cargo test -p visionclaw-xr-gdext` (264 + 83) and GUT on HP (123 pass).

## Re-verification — 2026-10-07 at 39f580e93 (merged XR parity tree)

The merge of `feat/xr-cloud` (1c03ffb2a; it carries `feat/xr-graph`) brings these into one tree with the ADR-2134 work:
- xr-cloud's memory cloud and route layers (WP6/7);
- xr-graph's palette, settings sync, hulls and node LOD (WP1/2/4).

Those branches did not move this record's `verified_commit`, so the combined state is re-verified here. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 105 integration tests, and GUT on HP Godot 4.6.1 (`--xr-mode off`) passes 149 tests.

`render_store.rs` adds xr-graph's palette, filter, hull and LOD state in separate fields and impl blocks. `build_beam_buffer`, `agent_anchors` and `set_agent_anchors` are unchanged by the merge. `graph_scene.gd` parents the memory cloud, a data layer and not an embodiment, under `GraphRoot`. Bursts and avatars stay under the unit-scale roots. **Decision unaffected.**

## Re-verification — 2026-10-07 at 944cba88c (xr-graph halo quads and edge LOD merged)

The merge of `feat/xr-graph` (944cba88c) brings in xr-graph's halo quad layer (`NodesHaloMulti`, `node_halo_quad.gdshader`), its edge LOD (near cylinders plus far camera-facing ribbons sharing `edge_flow_common.gdshaderinc`) and the avatar quaternion slerp. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 111 integration tests; GUT on HP Godot 4.6.1 (`--xr-mode off`) runs 161 tests, 158 passing and 3 GL-only tests pending headless.

`render_store.rs` adds the LOD packers in their own impl block. `build_beam_buffer` and the embodiment anchors are unchanged, and avatars and bursts stay under the unit-scale roots. The avatar rotation fix keeps `agent_choreography.gd` as the only pose writer. **Decision unaffected.**

## Re-verification — 2026-10-07 (feat/xr-graph pack plans)

The merge of `feat/xr-graph` at e6c4b0fb5 (merge 015bd642f) changed governed files without updating this ADR, so its changes were checked against the decision. `render_store.rs` now caches node colour in a pack plan and calls `touch()` from mutating setters (agent expiry included); attention heat moved from `emit_node` to the per-frame `live_tint`. Beam anchors, the single pose writer and the demo-via-ingest path are unchanged; the beam and embodiment tests pass. **Still holds.**

## Re-verification — 2026-10-07 (feat/xr-graph 4978356e5)

The merge of `feat/xr-graph` 4978356e5 (c5723490b) moves one `graph_scene.gd` declaration and adds a heat test to `render_store.rs`; no pose writer, beam anchor or demo-ingest code changed. **Still holds.**

## Re-verification — 2026-10-07 (integration merge)

At 8f375c132, which merges `feat/xr-graph` (f1ef384dc) and `feat/xr-pulse` into the memory-cloud-explorer integration branch. Governed changes since c5723490b are confined to `graph_scene.gd` (both packs every frame, plus the FrameBudget pass `_tick_frame_budget` at `:1976`) and `binary_protocol.rs` (pack timing, recorded under ADR-2018). `agent_choreography.gd`, `agent_demo_director.gd`, `agent_effects.gd`, `agent_role.gd`, `GraphScene.tscn` and `render_store.rs` are unchanged. The FrameBudget pass only counts `agent_multi` as a draw call. It never caps or moves an embodiment, and `frame_budget_pass.gd` has no agent reference.

**Decision unaffected.**
- **D1:** `AgentsRoot` and `AgentEffectsRoot` are still unit-scale siblings of `GraphRoot` (`:420-422`).
- **D3:** `_reconcile_embodiment` is at `:2411`.
- **D4:** the anchors are still published through `set_agent_anchors` (`:2627-2628`; Rust `:1478`).
- **D5:** `retire_agents` and `server_clock_ms` are still present (`:1493`, `:1504`).

`beam_starts_at_the_embodiment_anchor_when_one_is_published` and `retire_agents_removes_records_and_anchors_outright` pass. One code comment has gone stale: `graph_scene.gd:1410-1412` still contrasts the beams with "the 45 Hz alternation" that this merge removed. That is a code-comment fix, outside this record. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext --offline` passes 363 library + 118 integration tests across 17 integration binaries, 0 failed, including `wire_freshness_and_frame_policy.rs`. GUT was not re-run in this pass; the HUD and FrameBudget GUT receipts are those recorded on the sprint branches (f65c69e24, 5f53cba68).

At 37eb1a24b, `graph_scene.gd` changes only in a comment: the beam-refresh note no longer cites the removed 45 Hz alternation. No code changed. **Still holds.**

## Re-verification — 2026-10-07 (35bd7c6bc)

Governed changes since 37eb1a24b all come from 48e1bf327:
- `binary_protocol.rs` +12, the `graph_robust_bounds` `#[func]` (`:1778`);
- `render_store.rs` +7, `RenderStore::robust_bounds` (`:1936`), a read-only reduction over `positions`;
- `graph_scene.gd` +6, the memory-cloud bounds source and HUD route line (`:544`, `:546`).

None of them writes an embodiment transform, moves a beam anchor or touches the demo ingest doors. `agent_choreography.gd`, `agent_demo_director.gd`, `agent_effects.gd`, `agent_role.gd` and `GraphScene.tscn` are unchanged. Suite at 35bd7c6bc: `cargo test --offline` in `xr-client/rust` passes 384 library + 118 integration tests, 0 failed. **Decision unaffected.**

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `xr-client/rust/src/binary_protocol.rs`: `chunks_exact` becomes `as_chunks` (same 52-byte records); a module-level allow for gdext's generated `CallError` closures. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record); `cargo test --workspace` in `xr-client/rust`: 495 passed, 0 failed, before and after. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 (b63d35f8a)

Merging fix/xr-held-above-route touches this record's paths only with a benchmark-only `#[func] pin_thread_to_l3` (no wire, tag, record-size or decode change) and aim-ray/priority wiring in `graph_scene.gd` (no settings key, physics write or pose-owner change). Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 changes `binary_protocol.rs` and `render_store.rs` to fold the graph bounds for the memory cloud and to keep an agent drift field. The field is fed by applied `0x23` actions and memory flashes and read through `agent_drift_offset`. While the layout is separated, `graph_scene.gd` moves the slot each work agent parks at to the triangle centroid plus its drift (`_apply_drift_rest_slots` → `AgentChoreography.set_rim_slot`), and new avatars materialise there. `agent_choreography.gd` still writes every work-layer pose; the scene only chooses the rest slot, as it already did for the front-arc rim. Demo mode still enters only through `ingest`. Decision holds. The GUT test `test_tri_layout_rest.gd` was not run (no Godot in the build container). Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at ed4c9db3c

`graph_scene.gd` changes are the separation write pump and the memory-search route hand-off; agent pose ownership and demo-via-ingest are untouched. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`graph_scene.gd` drops the separation pump and the separation-0 rim-slot path: the layout is always separated, so work agents always rest at the centroid plus drift (`_apply_drift_rest_slots`, `_drift_rest_slot`). `AgentChoreography` still writes every work-layer pose; the scene only chooses the rest slot. `render_store.rs` and `binary_protocol.rs` read the drift from the fixed frame. Demo mode still enters only through `ingest`. Decision holds. GUT `test_tri_layout_rest.gd` passed on HP. Citations at 31bc3d3a1: `xr-client/scripts/graph_scene.gd:2488` (`_apply_drift_rest_slots`), `:2496` (`set_rim_slot` with the drift slot), `:2501` (`_drift_rest_slot`); `xr-client/rust/src/render_store.rs:1005` (`agent_drift_offset`, fixed frame).

## Amendment — 2026-10-19 (D5: the demo producer moved to the server, ADR-2142)

Checked at b4a175412 against `git diff 31bc3d3a1..HEAD` over the governed paths. **D5 as written no longer matches the code; D1-D4 and D6 still hold.**

**What changed, and why.** `agent_demo_director.gd` and `tests/unit/test_agent_demo_director.gd` are deleted (b112b0fc8, ADR-2142). The demo existed once per client and each copy fed only its own screen, so it became one server-side producer, `AgentDemoDirector` (`src/actors/agent_demo_director.rs`), whose `0x23` frames reach every connected client through the client coordinator. The decision's intent is unchanged and now enforced harder: the demo is a producer, not a branch. Read D5 with these substitutions:
- The only demo code on the headset side is no longer a GDScript director. The headset has none: it holds the HUD button (`_post_demo`, `graph_scene.gd:4032`, `POST /api/agents/demo`, which follows the server's state, polled) and the display-name table for the six role ids (`graph_scene.gd:2586-2595`).
- The reserved ids are unchanged, `0x80000000 | 0xD001..0xD006` in the reserved range `0xD001-0xD0FF` (`src/actors/agent_demo_director.rs:49`, `:207`). Frames still enter through `ingest()` as ordinary `0x23` frames. There are still no position frames and no demo marker in names, frames or roster rows.
- Stop no longer originates in the scene. When the polled server state flips to stopped, `graph_parity.gd:388-392` calls `retire_agents(ids)` for exactly the six reserved ids and then `_reconcile_embodiment()`; the 30 s evidence TTL (`render_store.rs:489`) remains the backstop.
- Timestamps come from the server, so `server_clock_ms` (`binary_protocol.rs:1596`) is no longer a producer dependency on the headset; it is still exposed.

**Still true, with fresh anchors at b4a175412.** D1: `AgentsRoot` and `AgentEffectsRoot` are siblings of `GraphRoot` (`GraphScene.tscn:145,149`; `graph_scene.gd:443-445`). D2: only `_choreo.pose` writes a work-layer `global_position` (`graph_scene.gd:2794`); the proxemics solve at `:2507` places conversation-layer avatars only; `_spawn_work_agent` sets the initial position at `:2713`. D3: `_reconcile_embodiment` at `:2627`, called from the ~4 Hz label tick (`:1602`), key `agent_%d` (`:2613`). D4: `set_agent_anchors` called at `:2842-2843`; Rust `binary_protocol.rs:1570`, `render_store.rs:1051`; `build_beam_buffer` prefers the anchor (`render_store.rs:2002`); tests `beam_starts_at_the_embodiment_anchor_when_one_is_published` (`:2557`) and `retire_agents_removes_records_and_anchors_outright` (`:2598`). D6: the Agents toggle hides both roots (`graph_scene.gd:985-987`). The later ADR-2135 rest-slot logic is `_apply_drift_rest_slots` (`:2665`), `_drift_rest_slot` (`:2678`) and `set_rim_slot` (`:2673`); it chooses the slot only.

Stale in this record's older sections, left as history: the Verification bullet naming `test_agent_demo_director.gd`, and the earlier re-verification notes that cite `agent_demo_director.gd` and `_scene_id_for`. Two code comments are also stale: the doc comments on `retire_agents` and `server_clock_ms` (`binary_protocol.rs:1580-1596`) still name "the demo director" as their caller, and no script calls `server_clock_ms` any more. Both are comment-only fixes outside this record. Governing document `docs/XR-client.md` already states the server-producer model (Agent embodiment section; invariant 9); it was re-checked and only its `graph_scene.gd` size and anchor citation were refreshed in the same change.

Re-verified 2026-10-30 at c75004696: `xr-client/scripts/graph_scene.gd`, `render_store.rs` and `binary_protocol.rs` gain the backend capability gate and the Codescape colour mode (ADR-2143 A6). Single pose owner is unchanged: `_choreo.pose` is the work-layer writer (`graph_scene.gd:2883`), `_reconcile_embodiment` `:2718` (called at `:1691` and `:4165`), `_spawn_work_agent` `:2777`, `_apply_drift_rest_slots` `:2756`, `_drift_rest_slot` `:2769`, `agents_root`/`agent_effects_root` `:448-450`, Agents toggle `:1064`, `set_agent_anchors` call `:2933-2934`, `_post_demo` `:4136` (now behind `_gate(DEMO)`); Rust `set_agent_anchors` `render_store.rs:1075` and `binary_protocol.rs:1578`, `retire_agents` `render_store.rs:1099` and `binary_protocol.rs:1594`, `server_clock_ms` `binary_protocol.rs:1606`, `build_beam_buffer` `render_store.rs:2007`, `AGENT_EVIDENCE_TTL_MS` `:513`; stop retires via `graph_parity.gd:397`. The decision holds.

Re-verified 2026-10-30 at feb3c81a3 (merge of `xr/p1-a`, phase-1 XR: two backend connections, three volumes, pack slots; ADR-2158/2159/2164). Source reading, no cargo or Godot run.

Re-verified 2026-10-30 at b1835a4d0. The only change since feb3c81a3 is two reset calls in `connect_to_url` (`binary_protocol.rs`), which touch no agent pose path; agent bodies are still driven only by the VisionClaw connection. xr-client lib tests 460/0 on the HP.

Re-verified 2026-10-30 at 2a763c423 (merge of `xr/ux-pick` 3b8babe89 plus `xr/ux-wire`, spatial-volume UX). `render_store.rs` and `binary_protocol.rs` gain read-only per-slot render readers (`render_ids_for_slot` / `render_positions_for_slot`, plus their gdext wrappers). These read the parked or active pack output, never switch slots, and do not touch anchors or the agent registry. `graph_scene.gd` adds volume trigger and grip interaction and selection markers. None of it writes an agent pose, and agent selection (`_update_selection`) is unchanged. xr-client lib tests 461/0, GUT 414/411 on the HP.

**Single pose owner survives two connections.** `_build_connections` (`graph_scene.gd:810-820`) makes one `BackendConnection` each for VisionClaw and Codescape. Each owns its client, assigned once at `backend_connection.gd:86`. `_binary_client` is `_vc_conn.client` (`:820`). Every embodiment input reads `_binary_client` only: `_reconcile_embodiment` `:2915` (`agent_ids` `:2919`, called from the ~4 Hz label tick `:2033` and at `:4375`), `set_agent_anchors` `:3130-3131`, `build_beam_buffer` `:2512`, and `_apply_drift_rest_slots` `:2953`. The Codescape client's agent registry is never read. Its only scene uses are `hunt` (`:2001-2002`; Rust `binary_protocol.rs:1801` eases that client's own `RenderStore`, with no agent registry or anchor) and as the argument to `join_code_links` (`:221`). The work-layer writers are unchanged: the initial rim position in `_spawn_work_agent` (`:2974`, `:3001`), then `_choreo.pose` (`:3080-3082`). The proxemics arc (`:2794`) iterates `_agent_order`, which only `spawn_agent` appends to (`:2710`, conversation layer). No new script (`connection_volume_source.gd`, `backend_connection.gd`, `emulated_volume.gd`, `link_layer.gd`, `native_container_shim.gd`) writes an agent position, and no volume mask includes the agent class (`VOLUME_BINDINGS` `:88-92`: `0b0001`, `0b0010`, `0b1000`).

**D1, D4, D6 anchors at HEAD.** `GraphRoot`, `AgentsRoot` and `AgentEffectsRoot` are siblings (`GraphScene.tscn:117,146,150`; `@onready` `graph_scene.gd:600,602`). `GraphRoot` now follows the knowledge volume's Content transform (`:933-936`), and avatars stay outside it. `_server_to_world` = `graph_root.to_global` `:2903`. Agents toggle `:1406-1410`. Rust: `render_store.rs` `set_agent_anchors` `:1147`, `retire_agents` `:1171`, `build_beam_buffer` `:2079` (anchor preferred), `AGENT_EVIDENCE_TTL_MS` `:513`, tests `:2695`, `:2736`. `binary_protocol.rs` `set_agent_anchors` `:1743`, `retire_agents` `:1759` (now also prunes the class side-map), `server_clock_ms` `:1776`. `_post_demo` `:4346`, gated by `_gate_for_volume(_focused_volume, DEMO)` `:4349`. Stop retires via `graph_parity.gd:397`. Pack slots (`render_store.rs`, +111) swap only per-volume pack outputs. Anchors and the agent registry are not slotted.

**Open items, not breaches.** (1) `build_beam_buffer` requires the target in the active slot's `drawn` set, and `_pack_volumes` packs the knowledge overlay (mask `0b0001`) last (`:960-971`). A beam whose target is an ontology node is therefore not drawn. (2) Travel targets go through `_server_to_world` in the knowledge volume's frame (`:2931`), so an agent working on an ontology node travels to where that node would sit in the knowledge volume, not where the ontology volume draws it. Neither changes who writes the pose. The decision holds.

Re-stamped to `b4b399760` (2026-10-31, ADR-2166 and its review follow-up; first stamped at `e49db1836`). Re-run: `git diff --stat 2a763c423cff1fc63e0db2813a64a8a29562e118 b4b39976065fe958a1a33ebda5c090dc2b770a54 -- xr-client/scripts/agent_choreography.gd xr-client/scripts/agent_effects.gd xr-client/scripts/agent_role.gd xr-client/scripts/graph_scene.gd xr-client/scenes/GraphScene.tscn xr-client/rust/src/render_store.rs xr-client/rust/src/binary_protocol.rs` gives only `xr-client/scripts/graph_scene.gd | 91 +++`. The additions are the `SpacePortals` wiring and the entered-space actions. None writes an agent pose, touches the agent registry, or changes `_update_selection`, and the Rust files are unchanged. Agent bodies are still driven only by the VisionClaw connection. **Decision unaffected.**

Re-stamped to `a4c07caed` (2026-10-31, ADR-2167 review fixes R11; first stamped at `b4b399760`). Re-run: `git diff --stat b4b39976065fe958a1a33ebda5c090dc2b770a54 a4c07caed3f05bc170a0096fdde878ceebbd19c1 -- xr-client/scripts/agent_choreography.gd xr-client/scripts/agent_effects.gd xr-client/scripts/agent_role.gd xr-client/scripts/graph_scene.gd xr-client/scenes/GraphScene.tscn xr-client/rust/src/render_store.rs xr-client/rust/src/binary_protocol.rs` gives only `xr-client/scripts/graph_scene.gd | 4 ++++`. The four lines are in `_tick_frame_budget`: for every volume the scene now adds `v.overhead_draw_calls()` (the volume frame's own call and the handle markers') to the draw calls it hands the frame-budget pass, so the volume frames are counted at every extras tier. It writes no agent pose and touches neither the agent registry nor `_update_selection`. The decision holds.

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). Changes since `a4c07caed`: `binary_protocol.rs` and `render_store.rs` gain `hunt_grabs`, with `hunt` kept as a one-node wrapper; `graph_scene.gd` holds per-hand node grabs (ADR-2172). Agent poses, the single pose owner and the demo-through-ingest rule are untouched: the hunt still hovers active agents and only pins the nodes a hand holds. The decision holds.

Re-verified 2026-11-01 at `232130a64` (xr/grab-client, ADR-2172 review fixes). The changes to `graph_scene.gd` since `484d9392f` are grab-path only (candidate merge, per-hand double-click and catch offset, ease and box locks), and the `binary_protocol.rs` change is the held-node refit exclusion. Neither touches agent poses, the one pose writer (`agent_choreography.gd`) or the demo ingest door. The decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

Re-verified 2026-11-01 at `03ddc61e1` (viz/edge-tracking). `xr-client/rust/src/render_store.rs` gains seven edge/node coincidence tests, appended after the last test so no cited line moves, and `render_store_pack.rs` and `tests/node_lod.rs` re-transform the far-tier ribbons every frame instead of half per frame. Nothing this record decides changed. Evidence: `git diff 531df5ef7..838e06c13 -- xr-client/rust/src/render_store.rs xr-client/rust/src/render_store_pack.rs`; xr-client `cargo test` passes (486 library tests).

## Re-verification — 2026-11-01 (`0df96bc52`)

`render_store.rs` loses the dead `edge_frame` counter (the field, its `PackSlot` twin, the swap and the increment; it was never read, so no behaviour changes) and `graph_scene.gd` gains a comment edit only. The agent pose, anchor and beam claims are untouched; `cargo test` (xr-client/rust): 610 passed, 0 failed.

## Re-verification — 2026-11-01 (`e99c16d31`)

`RenderStore::position_of` and the gdext `node_position` now return the drawn position through the fold-aware resolver (`drawn_position_of`, the `edge_endpoint` remap); the fold animation reads a private `raw_position_of`. The answer differs from before only for a node that is fully folded into a representative, which is not drawn. The choreography stays the only pose writer; an agent node is placed by its pose slot and the fold plan is a knowledge-graph plan applied by id, so nothing in the pose rules changes. Not verified: that the server never puts an agent id in a fold group; if it did, the agent would already be drawn at its representative by the edge and node packs. Evidence: `cargo test` 618 passed, 0 failed.

## Amendment — 2026-11-01: state frames and real roster agents (ADR-2142 amendment)

**Governed change:**
- `binary_protocol.rs`: `0x23` decoding reads a payload `state` and `name` (`extract_action_state`). One pure ingest function, `apply_agent_actions`, applies a batch for demo, real and hub agents alike.
- `render_store.rs`: `apply_agent_state_frame`. `working`/`done` go through the timestamped state channel (`set_agent_state_at`), a non-zero target becomes the work node, `name` labels the agent, and `retired` calls `retire_agents`. `label_of` falls back to the registry name for an agent with no graph node.

**Decision kept, and extended.**
- D3 (the registry is the source of embodiment) now covers real swarm agents. The server's real-agent producer sends their presence, `done` and `retired` as `0x23` state frames, so `status == done` drives the completion beat and park for a real agent too.
- A retired agent leaves the registry at once, as the demo's ids do on Stop.
- State frames add no heat and no drift credit; only actions do.
- D2 holds: the choreography is still the only pose writer, and no GDScript changed.
- D5 holds: the demo producer is unchanged.

**Verification.** `cargo test` in `xr-client/rust`:
- `a_real_roster_agent_is_embodied_on_the_registry_path_and_retired` decodes the shared fixture written by the server's `RosterFeed`;
- `a_state_frame_is_presence_not_work` covers the no-heat rule.

Before the change both fail to compile (no state path: `ag-xr-fail-before.txt` in the change record).

## Amendment — 2026-11-01: the headset's done beat is the desktop's (one done rule, ADR-2135)

**Governed change.** `agent_choreography.gd`, `spatial_volume.gd`, `graph_scene.gd` (and `agentNudge.ts`, comment only).

**Decision 2 and 3, replaced where they named a park.** The owner decided that a finished agent behaves the same on both clients: it eases out to the edge of the visual scene in about 30 s, then stops. The park beat (completion hold of 1.2 s, then a head-avoiding move to the rest slot at 0.10 m/s, a rest at 0.3 alpha) is deleted, with no flag left behind: `PH_PARK`, `PH_COMPLETE`, `PARK_SPEED`, `PARK_MIN_SEC`, `PARK_MAX_SEC`, `COMPLETE_SEC`, `_begin_park`, the `park` event and the `parking` move flag no longer exist.

- **The rule** is ADR-2135's, stated once there: radius `r0 + (edge - r0) * easeOutCubic(elapsed / 30 s)` from the scene centre, `r0` its distance when it was recorded done, along the direction it was in then, never past the edge, constant once on it. `EDGE_SECONDS = 30` in `agent_choreography.gd` is the same number as `AGENT_EDGE_SECONDS` in `agentNudge.ts`; `test_agent_edge_run.gd` reads the TypeScript and fails if they differ.
- **It starts at the done transition from any phase.** `update_registry` begins the run when `status` becomes `done` in travel, arrive, work or rest; an agent that is already done when it first appears runs from the end of its materialise. The `complete` event (the burst) fires at the start of the run. There is no hold before it, because the desktop has none.
- **The edge is the existing extent of the overlay volume.** `SpatialVolume.edge_radius(bounds, world_scale)` is half the smallest extent of the volume's `bounds` box in world metres, the sphere about the volume origin inscribed in it (owner, 2026-11-01: an agent stops inside the drawn box); the fit puts the content's centre on that origin and inside the box (`spatial_volume.gd` header). `GraphScene` passes the knowledge volume's `bounds` and global scale each frame (the same volume whose origin is the choreography's graph centre, `_graph_centre_world`), so a resized or rescaled volume moves the edge. No constant is added. An unknown edge (volume not in the tree) holds a done agent where it is, as the desktop does.
- **The run is stored as a direction and `r0` from the live centre**, so moving the volume carries a held agent with it, as the desktop offset follows its base. An agent already beyond the edge, or one whose edge shrinks, is put straight onto it and never further out.
- **Reduced motion does not change it.** `reduced_motion` is the headset default, and a gated run would show the owner nothing. The run is a straight radial line (no lift, no head bulge) at about 3 cm/s at its fastest, so the comfort rule against darting travel still holds.
- **A lapsed work record is not a done agent.** An idle agent, or one whose evidence expired (30 s TTL), relaxes onto its rest slot (ADR-2135: the centroid plus its activity drift) by a frame-rate-independent 3 %-per-90 Hz relaxation, the headset counterpart of the desktop's relax to base. It does not run for the edge. An agent named again during the run leaves it and travels as before; its next finish restarts the clock.
- **The run respects the head.** The old park kept its destination 1 m off the user's head; the run stops at the nearer of the edge and the point where its outward ray enters `HEAD_EXCLUSION` (1 m), found once when the run begins and frozen, so a head turn moves nothing and the hold stays bit-constant. With the default 1 m box (edge 0.87 m) a volume 1.63 m from the head would otherwise leave an agent running towards the user 0.76 m from it. An agent that begins inside the sphere is left alone. The clock stays at zero while the edge is unknown, as on the desktop, so a late edge starts the run from where the agent is.
- **Unchanged:** one pose writer (D2), the registry as the source of embodiment (D3), the head-exclusion sphere for travel and work slots, the 0.3 alpha for a finished or resting agent (now `ALPHA_FADED`).

**Verification.** `tests/unit/test_agent_edge_run.gd` (19 tests) and the amended `test_agent_choreography.gd`: outward then constant at the edge; never past it, including an agent beyond it and a shrinking edge; arrival within one frame of the closed form at 72 and 90 Hz, and the same radius 10 s in; an agent named again leaves the run and restarts the clock; a run begun mid-travel or on first appearance; reduced motion; a moved volume; the head-exclusion stop; the clock held while the edge is unknown; the inscribed-sphere edge (half the smallest extent; amended below); the source pins (30 s equal to the desktop's, no park left). Fail-first: against the old code with the new names stubbed, 14 of the first 16 failed on behaviour; `ease_out_cubic` and "never passes the edge" for a start inside the edge passed on the stub (the old park target was inside the edge), so the never-past-the-edge evidence is the "beyond the edge" and "shrinking edge" tests, which did fail first. The head-exclusion and late-edge tests were added after review and failed against `ef021a41d` (`xd-fail-before-head-exclusion.txt`). Not run: the headset. The edge radius is the box's circumscribed sphere, so a finished agent can sit outside the drawn box on the faces; the owner may prefer the inscribed sphere (half the smallest extent).

**Re-verified at b9aed414334b9d7898e49ff399962b36ff38e084.** What ran: `cargo test` in `xr-client/rust` (620 passed, 0 failed); the full GUT suite on x86 headless Godot 4.6.1 (50 scripts, 555 tests, 545 passing, 7 failing, all in `test_memory_search.gd` and the same seven as on the parent commit in the same harness; `tests/gut_guard.sh` exit 0), including all of `test_agent_edge_run.gd` (19) and `test_agent_choreography.gd` (9); `adr-index-gen --check` (only the four baseline stale records) and the ratchet. Not repeated: the HP-Desktop VIVE run and the `--all-features` build named in the original Verification paragraph; nothing was measured in the headset.

## Re-verification — 2026-10-31 (`633423357`)

Re-verified 2026-11-01 after the inscribed-sphere edge change: `git diff df3e2aca5..6334233576941af20879a2b3d3d00b30ecb3c231 -- xr-client/scripts/spatial_volume.gd` replaces half the box diagonal with half its smallest extent (owner decision); this record's claims about volume bounds and agent edge placement hold.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. Decision 4 is amended above: `build_beam_buffer` no longer falls back to a graph node with the agent's id (R23 F4); `render_store.rs` gains the one `is_drawn` predicate and the registry now holds a done agent until a `retired` frame, with tests `a_beam_never_starts_on_a_graph_node_that_shares_the_agents_id` and `a_done_real_agent_is_held_until_a_retired_frame` and the GUT hold test. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

Re-verified again at `69b16867d`: A later commit makes the one drawn predicate slot-aware (`is_drawn_in_slot`; the link pack asks each end's own volume slot, `LinkVolume.slot`, `LinkPacker.pack` `vol_slot`) after a review found `is_drawn` alone dropped bridge links across pack slots; GUT `test_each_end_is_drawn_when_its_own_volumes_pack_slot_drew_it` and the Rust test `a_link_between_volumes_that_share_one_store_asks_each_volumes_own_pack_slot` pin it. Decisions unchanged. GUT on a fresh `.so`: 554 passed, 0 failed; `xr-client/rust` `cargo test`: 624 passed.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `69b16867d` are additive: `xr-client/scripts/graph_scene.gd`: the splat volume, built only when `XrPrefs.splat_scene()` is on (off by default) and kept out of VOLUME_BINDINGS, VOLUME_ORDER and GraphRoot. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 69b16867d..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `5c94c3cbd`, in `graph_scene.gd`, `render_store.rs`, `binary_protocol.rs` and `spatial_volume.gd`:
- the external-audit repair `6b811f7a1` (already recorded on the records it governs);
- the splat toggle and merged space (`ac0d68913`, `858cf136f`);
- the ADR-2188 overview path: highlight byte, label budget and dropped-edge count (`d4e5da63d`, `415c0d6d3`);
- the ADR-2189 HUD wiring and the headset quality filter (`5bd403f26`, `b33934535`, `75c94eeda`, `30b1e8de2`, `1351c17bb`).

None of these moves agent pose ownership.
- `AgentsRoot` and `AgentEffectsRoot` are still scene roots outside `GraphRoot` (`GraphScene.tscn:146-150`, `graph_scene.gd:1194-1196`).
- `_reconcile_embodiment` is `graph_scene.gd:4231`.
- `build_beam_buffer` (`binary_protocol.rs:1893`) still reads only `set_agent_anchors` (`:1902`).
- The new filter path leaves agents alone: `render_store.rs:2564` says "Agents are never filtered", so a quality grey-out cannot dim or hide an embodiment.
- The agent task line still wins the label (`graph_scene.gd`, label pool).

**Decision unaffected.** Re-run: `git diff 5c94c3cbd..7bd25427e -- <verified_paths>`. Checked by reading that diff and grepping for agent, beam, anchor and choreography lines in it; the tests were not re-run for this stamp.

## Re-verification — 2026-11-10 (`f6fcca7e8`)

Governed-path changes since `7bd25427e`, in `graph_scene.gd`, `render_store.rs` and `binary_protocol.rs` (slice 1 of the XR upgrade): the dead GDScript edge re-rank and its centrality mirror are deleted (`881b5cd43`; the scene no longer connects `node_visuals_updated`), `cargo fmt` (`05a057268`, layout only) and the clippy clean-up (`f3d5acc43`), the `stream_live` signal, resume redial and grab release on a socket swap (`4a87ce14b`), the local quality toggle (`d969c2142`) and the build stamp (`614f0b9b6`). None of these moves agent pose ownership.
- `AgentsRoot` and `AgentEffectsRoot` are still scene roots outside `GraphRoot` (`graph_scene.gd:1169-1171`).
- `_reconcile_embodiment` is `graph_scene.gd:4238`.
- `build_beam_buffer` (`binary_protocol.rs:1964`) still reads only `set_agent_anchors` (`:1973`).
- The local quality toggle goes through the same filter pass, which still skips agents (`render_store.rs:2603`), so it cannot dim or hide an embodiment.

**Decision unaffected.** Re-run: `git diff 7bd25427e..f6fcca7e8 -- <verified_paths>`; `f6fcca7e8` itself only corrects two `graph_scene.gd` comments (`_topo_ids` sizes the HUD's node readout, not a draw domain). Checked by reading that diff; `scripts/xr-gate.sh` passed at `f6fcca7e8` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff f6fcca7e8..b188b0397 -- xr-client/scripts/graph_scene.gd` removes the unused `GRAPH_REFIT_SETTLE_SEC` constant (`d5de54a38`) and rewrites the comment above `GRAPH_TARGET_SPAN` to say the fit lives in `spatial_volume.gd` (ADR-2158). Nothing about pose ownership or the ingest-based demo path is touched. Line citations below `:58` in this file read two lower than the figures above; no claim depends on them.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `b188b0397..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

The avatar's single pose owner is untouched. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. Agent embodiment is untouched. Read only: no Godot binary was available to run the headset tests.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `xr-client/scripts/graph_scene.gd`: a refused drag or pin shows the server's reason in the HUD, and a comment. Grabbing, portals and agent placement are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`xr-client/scripts/graph_scene.gd`: `_auth_headers` no longer adds `X-Nostr-Pubkey` to the development fallback, since the server reads no such header. Nothing else in the file changes. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `xr-client/scripts/graph_scene.gd`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/rust/src/binary_protocol.rs`, `xr-client/rust/src/render_store.rs`: masked nearest-node query, drawn node scale, grey for community 0. The agent registry, anchors and beam builder are untouched.
- `xr-client/scenes/GraphScene.tscn`: the empty `OntologyMulti` node is gone; `AgentsRoot` and `AgentEffectsRoot` are as they were.
- `xr-client/scripts/graph_scene.gd`: presses, picking, hover, labels and teleport. An agent nearer than a node now keeps the trigger press.

**Not checked clause by clause** (corrected 2026-12-26). `agent_choreography.gd` is still the only writer of an embodiment's pose, and there is still no demo branch in the scene.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

The scene still ingests `0x23` actions through the store. The unused `last_agent_action_age_ms`, `agent_actions_total` and `apply_agent_state` functions are gone. Agent state still arrives through `apply_agent_state_frame`, as this record describes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `xr-client/scripts/graph_scene.gd`: other people are drawn under a new unit-scale `PeersRoot`, this headset's head and hands are sent to the room, and the reason the server gives for ending presence is shown (ADR-2237). `GraphScene.tscn` gains `PeersRoot`. Decision 1 now holds for people as well as agents: neither is under `GraphRoot`. `agent_choreography.gd` is still the only writer of an embodiment's pose, and there is no demo branch.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`binary_protocol.rs`, `render_store.rs`: `77358b7fc` removes functions and signals that nothing called, among them `apply_agent_state`, which Decision 5 names and which nothing has called since the demo moved to the server. `graph_scene.gd`: bare hands now drive the controller nodes through a virtual tracker, a bare hand's pinch at nothing moves the user, and the address and key can come from the headset itself (ADR-2242). `agent_choreography.gd` is still the only writer of an agent's pose, and `AgentsRoot` is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`graph_scene.gd`: for bare hands only, what is sent as this user's hand pose, when travel may start, when the panel may be picked up or summoned, and release on loss of focus; lowered bare hands no longer start gaze-dwell selection. The pose message is unchanged, and `agent_choreography.gd` is still the only writer of an agent's pose.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`binary_protocol.rs`: a failed dial now reports its reason (a new inbox item and the `connection_failed` signal). `graph_scene.gd`: it asks for a server when there is none, changes server on request, waits for the wearer over a certificate, and turns and teleports with a right thumbstick. The agents' poses, their single writer and `AgentsRoot` are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`cb026c9ca`, review of ADR-2246)

`graph_scene.gd`: the right stick no longer acts while pointing at the panel or menu, Reconnect puts a dismissed certificate question again, and a refused room is retried once a minute.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite under software GL (858 passed, 3 pending, of 861). No headset was used.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Bare hands (ADR-2242), the shared room (ADR-2237) and the new avatars meet in `graph_scene.gd` and `GraphScene.tscn`. `agent_choreography.gd` is still the only writer of an agent's pose.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite (806 passed on GitHub, on this commit). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`graph_scene.gd` marks the nodes other people point at. The marks are not agents and move none: `agent_choreography.gd` is still the only writer of an agent's pose.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`graph_scene.gd` leaves unmarked a node of a type switched off on the HUD. Agent embodiment, its single pose owner and ingest are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (876 passed, 3 pending, of 879). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`graph_scene.gd`, `render_store.rs` and `binary_protocol.rs` gain hold to talk and a search by name. Agents' bodies, their one pose writer and the demo producer are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`graph_scene.gd` tells hold to talk when hands and controllers change over, and nothing else changes there. `render_store.rs` and `binary_protocol.rs` gain that same on-screen question. Agents' bodies, their pose writer and the demo producer are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`graph_scene.gd`: the changes are to presses, holds and the node menu (ADR-2263). Agent poses, choreography and the layer toggle are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`graph_scene.gd`: which node a press takes, when a hold ends, when a decision counts, and the draw order of the aim rays. Agent bodies, their one pose owner and their beats are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

An agent no frame has named for a minute now leaves the registry, and its body with it (ADR-2266, proposed); decision 3 already says that an id that leaves the registry despawns. A finished agent is held as long as the keep-alives name it. `server_clock_ms` is gone: no producer runs on the headset any more (ADR-2142). `graph_scene.gd` lost a signal, a constant and a handler nothing used, charges the batched text's one draw call to the frame budget, and has two corrected comments. The one pose owner is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`graph_scene.gd` hands Mute to the beat, voice and the panel, keeps it, and puts the selected node's name under the limit on a text's size near the wearer. Who places an agent, and the demo's one door, are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`graph_scene.gd` hands the aim rays to `held_view.gd`, counts selection marks and room marks in the frame budget, starts muted when the settings file is damaged, and looks for the camera in its own tree. `render_store.rs`: a comment on community 0 and a test. Agent bodies and their one pose owner are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`graph_scene.gd` shows an agent that has been silent for a minute as silent (ADR-2266). The choreography stays the one pose owner: it holds such a body still at its node. `binary_protocol.rs` (headset) reads one more optional key, `quiet_s`, from the JSON payload of a `0x23` state frame.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`graph_scene.gd` adds `crowd_view.gd`, which draws the people's and agents' bodies, and gives the agents' badges room (ADR-2268). The choreography is still the one owner of a work agent's position and alpha; `crowd_view.gd` only reads them. `agent_role.gd` gives the struts and hoops of a frame instead of a mesh. The beam still starts at the body's position.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`binary_protocol.rs`: the payload key `blocked` of a `0x23` state frame is read (ADR-2266, decision 8). No byte of any frame's layout changes. `render_store.rs`: a blocked state and the wording of silence. `graph_scene.gd`: a blocked agent is amber, its badge and its Swarm row come first; the line in the view and hulls that are asked for count in the frame budget. Poses still have one owner, and agents still come in through the one ingest path.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`graph_scene.gd`: the badges' places are looked for eight times a second instead of fifteen. `agent_avatar.gd` sets its badge and pointer only when they move. The choreography is still the one owner of a work agent's position and alpha.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`graph_scene.gd` hands the budget's answer about hulls to `graph_parity.gd`, which follows it after a pause (ADR-2268, decision 13). `binary_protocol.rs`: the dictionary of a hull mesh says how many clusters there are. The choreography is untouched.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`binary_protocol.rs` and `render_store.rs`: the pin message, comments that name the Agents place, and a new topology drops the names of nodes that it leaves out. `graph_scene.gd`: how the panel, the node menu, Back and the voice card are wired, and the agents go when the connection is lost. No pose writer, avatar root or way in for the demo changes; the demo is started under Agents › Options.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

Titles are chosen in Rust; agents farther off than the nearest ten have a simpler shape, and rings, beams and beads fewer triangles (ADR-2268, decision 14). A change of an agent's look alone packs the nodes anew, and no longer every state frame. Bringing the bodies up to date at 4 Hz has a physics step to itself. The pose still has one owner and nothing is made up on the client.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`binary_protocol.rs` and `render_store.rs`: outbound layout messages name the page, and a page can be looked up by name. `graph_scene.gd`: a drag that the server refuses opens the hand. No pose writer, avatar root or way in for the demo changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

Agents' frames, hoops and glows share draws in `crowd_view.gd` and `agent_role.gd`; a question ends with its page (ADR-2266, decision 8). The choreography still owns where an agent is, and a demo still comes in as frames.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

Pointers are drawn with the role frames, in one call, and the struts of a hoop meet without overlapping. Who owns a pose is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`graph_scene.gd`: both grips take the room one is in again (ADR-2166, item 5), and Fit view puts it back in the dark. Agents and people are placed as before.

## Re-verified 2026-12-25 (`21ba01c35`, both grips turn about the boxes)

`graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. Agents and people are placed as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`graph_scene.gd`: the new Spoken replies switch reaches the voice control. Agents and people are placed as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

The merge joins two changes checked before, each above. The scripts now differ from main only by the Spoken replies switch and its key.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52a604146`, agents that leave and sources that stop)

One comment in `xr-client/rust/src/binary_protocol.rs` names the desktop's payload reader by its present name. No code changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`76a417af1`, The seventh bundle: agent figures and agent status)

The two merges leave what these records decide unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`968e831b4`, Seventh bundle: main with #166)

Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`graph_scene.gd`: a sensor that says "not worn" and never takes it back no longer keeps both grips off; both opened and closed again, seen and in focus, count as wearing it. Agents and people are placed as before.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

`graph_scene.gd` opens a room at the size set, and `spatial_volume.gd` holds a volume's own room size, if it has one. Agents' poses and their owner are untouched. Names, flight and teleports go by the size of the room, and the edge of the view darkens in fast flight.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`graph_scene.gd` signs a write for the text of its body and sends that text. What this record decides is untouched.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`graph_scene.gd`: the Spread, Spheres and distance buttons take step, range and default from the server's table; with LinLog on, Spread writes the scaling ratio. No agent's pose is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`graph_scene.gd`: a press on Spread moves the stored numbers by a ratio and the opposite press restores them; Spheres writes nothing in a layout mode that brings its own. No agent's pose is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `graph_scene.gd`: one side reads step and range of the layout buttons from the server's table, the other passes on the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 9 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

43 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- D1: agents and their effects live in the room, outside GraphRoot, as siblings of it; server positions are converted into the room frame (`GraphScene.tscn:117`, `graph_scene.gd:5460-5461`)
- D2: one owner of an agent's position (the choreography), with the phases materialise, travel, arrive, work, rest (`graph_scene.gd`, `agent_choreography.gd`)
- D3 as amended: 4 Hz reconcile of avatars from the action records; spawn, keep and despawn by agent id; a done run goes to the edge of the volume and fades, then is removed (`graph_scene.gd:5496`, `agent_choreography.gd`)
- D3: a working record with no new evidence for 30 s goes idle (`render_store.rs:467`)
- D4 as amended: beams start only at a drawn agent; no fallback to a graph node (`graph_scene.gd:5723-5724`, `render_store.rs:2216-2247`)
- D5 as amended by ADR-2142: one demonstration, produced by the server through the ordinary 0x23 path; headset has one ingest and no local director (`agent_demo_director.gd`, `src/actors/agent_demo_director.rs`)
- D6: the Agents switch hides avatars and effects together while choreography carries on (`graph_scene.gd:3153-3178`, `crowd_view.gd:286-291`)
- Invariant: deleted paths do not return (_agent_nudge_targets, _random_graph_point, radial drift, the headset director) (by search)
- Consequence: with reduced motion an agent fades, relocates and fades in, and does not hover; reduced motion is the default (`graph_scene.gd:5395`, `agent_choreography.gd`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. Agents are placed and shown as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`graph_scene.gd` names the role a refused write needs, limits where a teleport lands, and gained two readers of the work agents on show. Where agents stand, their beams and who owns a pose are untouched. The clauses hold.
