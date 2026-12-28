---
id: ADR-2109
title: Embody registry agents in XR with a single pose owner; demo mode only via the real ingest path
date: 2026-09-09
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 9 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `graph_scene.gd` names the role a refused write needs, limits where a teleport lands, and gained two readers of the work agents on show. Where agents stand, their beams and who owns a pose are untouched. The clauses hold.
- **`7e3f4b48e`, beam culling, agent picking, a colour (read 2026-12-28).** `graph_scene.gd` gives the beam layer (`AgentMulti`) the sort box of its graph with a cull margin, lets agent picking reach across the room, and builds the pick list only for a press or a stare. `agent_effects.gd` changes the done colour; `render_store.rs` changes only Codescape community hues. Where agents stand, the one pose writer, the beam anchors and the Agents switch are unchanged. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-08, `31bc3d3a1`.** `graph_scene.gd` drops the separation pump and the separation-0 rim-slot path: the layout is always separated, so work agents always rest at the centroid plus drift (`_apply_drift_rest_slots`, `_drift_rest_slot`). `AgentChoreography` still writes every work-layer pose; the scene only chooses the rest slot.
- **2026-11-01, `e99c16d31`.** Not verified: that the server never puts an agent id in a fold group; if it did, the agent would already be drawn at its representative by the edge and node packs.
- **2026-12-23, `22ae8dbfa`.** Decision 1 now holds for people as well as agents: neither is under `GraphRoot`.
- **2026-12-23, branch `revamp/quest-hands`.** `binary_protocol.rs`, `render_store.rs`: `77358b7fc` removes functions and signals that nothing called, among them `apply_agent_state`, which Decision 5 names and which nothing has called since the demo moved to the server.
- **2026-12-24, `c0768af8e`.** An agent no frame has named for a minute now leaves the registry, and its body with it (ADR-2266, proposed); decision 3 already says that an id that leaves the registry despawns. A finished agent is held as long as the keep-alives name it. `server_clock_ms` is gone: no producer runs on the headset any more (ADR-2142).

**Earlier wording.** This entry replaced 78 sections on 2026-12-26; 45 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2109-xr-agent-embodiment-single-pose-owner-and-demo-via-ingest.md`; a pointer elsewhere in this record to a re-verification means that text.
