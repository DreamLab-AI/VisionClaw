---
id: ADR-2135
title: Graph Separation opens a ground-plane triangle of knowledge, ontology and memory, with agents drifting at its centre
date: 2026-10-07
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [xr-client/rust/src/memory_route.rs, crates/visionclaw-tri-layout/src, crates/visionclaw-tri-layout/fixtures, src/actors/gpu/display_projection.rs, src/handlers/memory_flash_handler.rs, client/src/features/graph/triLayout.ts, client/src/features/graph/agentDrift.ts, client/src/features/bots/agentDriftFeed.ts, client/src/features/graph/utils/agentNudge.ts, client/src/features/graph/utils/drawnPositions.ts, client/src/features/bots/agentMarkerPass.ts, client/src/features/visualisation/memoryCloud/cloudFrame.ts, client/src/features/graph/utils/sceneFitBounds.ts, client/src/features/visualisation/memoryCloud/cloudSprites.ts, xr-client/rust/src/cloud_frame.rs, xr-client/scripts/spatial_volume.gd]
owner: jjohare
review_trigger: "Activation (staged → live): the operator seeing the triangle live on a backend built from main. Review: a change of the default camera direction; a fourth body joining the separated layout; agent nodes leaving the GPU graph; the XR work-layer pose rules (ADR-2109) changing; the live graph's p99 radius passing LIVE_GRAPH_RADIUS (152)"
repo: visionclaw
domain: XR-client
---

# ADR-2135 — Graph Separation opens a ground-plane triangle of knowledge, ontology and memory, with agents drifting at its centre

## Context
The Motion › Layout Forces › Graph Separation slider (`graphSeparationX`, 0–400) only acted
with `enableDualDiscLayout` on, and then pushed two populations apart along Z (knowledge −sep,
ontology +sep, agents at 0) as facing X-Y discs. The memory cloud was framed on the merged
graph client-side (`cloudFrame.ts`, `cloud_frame.rs`) and ignored the slider. The operator
asked for the slider to separate knowledge, ontology *and* memory as a triangle along the
ground plane, with the centre left to the agents, which should move between the three graphs
as they work. The projection is display-only and undone before each physics step: feeding it
back lets ~56k knowledge↔ontology cross-links (rest length ~30) pull the populations together.

## Decision
- **One geometry, defined once.** `crates/visionclaw-tri-layout` (MIT, no dependencies) owns the
  triangle and the agent drift rule. The server projects with it, the XR client links it
  directly, and the desktop port `client/src/features/graph/triLayout.ts` is held to it by a
  committed fixture (`fixtures/tri_layout_fixture.json`, checked by the crate's
  `fixture_is_current` test, the vitest `triLayout.test.ts` and `cloud_frame.rs` tests).
- **Triangle.** Y is up, so the ground plane is X–Z. Vertex yaw θ is measured about +Y from +Z
  towards +X: **knowledge −60° (front-left), ontology +60° (front-right), memory 180°
  (back)**. The default camera sits on +Z looking at −Z, so neither graph hides the other, the
  cloud is the backdrop and the centre stays visible. Circumradius `R = separation × 2/√3`,
  so adjacent vertices sit `2 × separation` apart, the old knowledge↔ontology disc gap; saved
  values keep their meaning. Centroid = scene origin (the server re-centres every population
  on its median).
- **Orientation.** Each graph is yawed by `θ × s`, where `s` is a smoothstep from 0 at
  separation 0 to 1 at separation 100. At full strength a graph's disc normal (local +Z) lies on
  the line through the centroid. At separation 0 every vertex is the origin and every yaw is 0.
- **The slider alone opens the triangle.** The projection runs when `graphSeparationX > 0` **or**
  `enableDualDiscLayout` is on. Dual-disc now means "shape each graph as a disc facing the
  centre": it re-centres in-plane and rim-clamps (2600) at every separation. Without it the
  in-plane re-centre eases in with `s`; Z is re-centred with `s` in both modes. Separation 0
  with dual-disc off is the identity (or the plain Z-scale when `axisCompressionZ < 1`), and
  separation 0 with dual-disc on is the old coplanar pair, so the merged path is bit-for-bit
  what it was (`legacy_parity_at_separation_zero_in_every_mode`). No settings migration.
- **Memory cloud.** The client measures the graph on positions folded back into each graph's
  frame (nearest of the knowledge and ontology vertices), so the cloud keeps one graph's size,
  and places it at that centre plus the memory vertex. It glides there at the existing rate
  (0.8 s), snaps under reduced motion, and re-reads at once when the slider moves. The route,
  beads, bursts and camera rig live in the cloud's groups and follow it.
- **Agent drift is one rule, run where agents are drawn.** Every agent body is positioned
  client-side. Desktop demo agents are injected into the client graph, live swarm agents come
  from the separate bots graph (*superseded 2026-11-01: every agent, demo or real, reaches both
  clients only as `0x23` frames and is drawn on the ADR-2142 marker or registry path*), and XR avatars are placed by `agent_choreography.gd`. None of
  them passes through the GPU projection, so the server keeps GPU-graph agent nodes at the
  centroid and leaves the drift to the clients. Both clients run `DriftField` from the shared
  crate: XR links it in the render store; the desktop uses `agentDrift.ts`, which replays the
  crate's scripted run in the fixture. A `0x23` action credits the vertex of its target's
  population (desktop: the server's `Node::population` mirrored in `agentDriftFeed.ts`; XR: the
  node's wire-flag class). A `memory_flash` credits memory: it goes to the agent named by the
  new optional `agentId` (accepted by `POST /api/memory-flash` and relayed in the frame), and
  is otherwise shared equally by every agent present. Credit halves every 6 s. The target
  `0.6 × Σ wᵥ·vertexᵥ / (1 + Σ wᵥ)` stays inside the triangle, short of the graphs, and the
  shown offset follows it through a first-order lag (τ 1.5 s): no overshoot or oscillation,
  and a calm glide home when idle. Drift is stored as vertex coefficients, so slider moves
  carry agents with the triangle. Agents spawn at the centroid. On the desktop the offset is
  added to the agent's position once a frame by `DrawnPositions.applyAgents` (the one drawn-positions
  array every desktop consumer reads; 2026-11-01). That includes the bots overlay: each agent's
  membrane, nameplate, trail, collaboration edges and payment labels ask `agentDrawnPosition` for the
  position in their own frame, and the overlay keeps no position, smoothing or nudge of its own.
  *Superseded 2026-11-01 (ADR-2142 amendment):* `applyAgents` and `agentDrawnPosition` are deleted; the
  offset is added by the one marker pass (`agentMarkerPass.ts`), which every agent visual reads. In XR it moves the slot a work agent rests at
  (centroid plus drift, on an 0.18 m ring), and a new avatar materialises at the centroid.
  The choreography stays the only pose writer (Invariant 8).
- **Done rule (both clients) and desktop nudge.** ~~Working agents converge on their target node, so they visit the graph they
  act on.~~ *Amended 2026-11-01:* a working agent hovers beside its target on the marker pass, with no
  convergence; only the done run and the idle relax below act on it. **A finished agent reaches the edge of the scene in about 30 seconds and stops there
  (owner decisions, 2026-11-01).** The edge is the bounding sphere the camera already frames
  (`sceneFitBounds`, `sceneFitBounds.ts:57`, taken from the server positions and refreshed twice a
  second by GraphManager), not a constant of its own. The motion runs on time, not frames: from the
  moment the agent is recorded as `done` its distance from the scene centre is
  `r0 + (edge - r0) * easeOutCubic(elapsed / 30 s)`, where `r0` is its distance at that moment
  (`AGENT_EDGE_SECONDS`, `agentNudge.ts`). It therefore takes the same 30 s at 60 or 120 fps, slows
  as it arrives, never passes the edge (an agent already beyond it is put straight onto it), and
  once there its offset is constant: the drawn position is bit-identical and the edge skip gate
  skips. Going back to work, or losing its work record, restarts the clock for its next finish. An
  agent with no work on record relaxes back to its server position (`AGENT_RELAX_SNAP` ends that
  tail), and with no known scene edge a finished agent holds still. The nudge is applied once a
  frame by `DrawnPositions.applyAgents` (`agentNudge.ts`) from the frame's `performance.now()`,
  not in `GemNodes`. It reads the agent's base and its work target from the drawn copy, after any
  layout-transition LERP, so agents move with the rest of the graph during a transition.
- **Camera.** On the desktop the auto-fit frames the sphere enclosing all three bodies whenever
  separation is above 0: each graph is one graph's folded extent at its vertex, and the cloud is
  where and as large as `cloudPlacement` puts it (only while it is on and loaded). At separation
  0 the fit is the old `robustBounds` fit. The camera refits once, after the slider has been still
  for 900 ms, never on every tick of a drag (`sceneFitBounds.ts`). XR has no camera auto-fit.
- **Display-only stays the rule.** The main loop, the bad-frame fallback and the immediate
  snapshot share `project_display`; the physics buffer is restored before every step.

## Consequences
- With dual-disc on, a non-zero separation no longer means ±Z: the discs sit on the triangle.
  Anyone who relied on the depth pair must use separation 0 with dual-disc on.
- The XR work layer keeps its single pose writer (Invariant 8). Avatars travel to their target
  nodes, which now sit on the separated graphs, and rest at centroid + drift while separated
  (a lapsed work record relaxes onto that slot); a finished agent runs out to the scene edge in 30 s (the done rule above, ADR-2109 amendment).
- The two clients run the drift independently from the same events and rule, so they agree up
  to event arrival timing. There is no drift wire frame.
- Memory activity is attributed per agent only when producers send `agentId`. Until then a
  flash pulls the whole swarm towards the cloud a little.

## Verification
At 96d9c426d, on main f95dc554f (code commits f275173a3, 08a3e2a41 and 96d9c426d):

- `cargo test -p visionclaw-tri-layout`: 22 passed, plus 2 doc tests. `fixture_is_current` holds the
  committed fixture (geometry plus a scripted drift run) to the code.
- Server `cargo test --lib`: 1,565 passed, 0 failed, 6 ignored. The `display_projection` tests
  check parity with the pre-ADR code at separation 0 in all eight dual-disc × compression cases.
  They also check that populations sit on their vertices, discs face the centroid, the projection
  is continuous in the slider, and agent nodes stay at the centroid. A handler test covers the
  `agentId` relay.
- xr-client `cargo test --workspace`: 527 passed. `cloud_frame` is checked against the fixture and
  parses `cloudFrame.ts` and `EmbeddingCloudLayer.tsx`. The render-store drift tests cover the
  target class, memory attribution and the return home.
- Client vitest: 112 files, 1,264 tests. `agentDrift.test.ts` replays the crate's drift run.
  `sceneFitBounds.test.ts` checks the camera fit: it is the old fit at separation 0, contains both
  graphs and the cloud once separated, and the settle trigger fires once per settle, never during
  a drag. `triLayout`, `cloudFrame`, `agentDriftFeed`, `agentNudge` and `registry` are covered too.
- `tsc --noEmit`, `vite build`, `cargo fmt --check` and clippy `-D warnings` are clean (server lib
  and tests, the new crate, the xr-client workspace).

A browser check of this design (before the camera fix) against the live backend (still on main's server) confirmed
the cloud group's world position at separation 0, 200 and 400 (z −45, −446, −908) and the
desktop agents' drift towards the ontology vertex during the agent demo. GUT tests were added
(`test_memory_cloud_layer.gd`, `test_graph_parity.gd`, `test_beat_pulse.gd`,
`test_tri_layout_rest.gd`) but not run: there is no Godot in the build container. Activation stays
`staged` until the operator has seen the triangle live on a backend built from this change.

## Amendment — 2026-10-08: always separate, memory ×10 (operator decision)
From the headset: "the headset memory paths render way too small an area, x10 them and move
them away from the main graph. we don't need a separation slider, we need totally separate 100%
of the time." This amendment replaces the slider-driven parts of the decision above.

- **No separation setting.** The triangle is permanent on the server, the desktop and XR at one
  fixed `SEPARATION` (`visionclaw-tri-layout`), derived rather than chosen:
  `separation_for_radii(LIVE_GRAPH_RADIUS, LIVE_GRAPH_RADIUS) = CLEARANCE × (r₁ + r₂)/2 = 190`,
  with `LIVE_GRAPH_RADIUS = 152` and `CLEARANCE = 1.25`. The radius is the ontology's p99
  distance from its median, measured on the live backend on 2026-10-08: 9,473 nodes (9,367
  ontology, p99 152, robust 93; 106 knowledge, p99 106, robust 92). The graph centres sit 380
  apart, so the live bodies leave about 120 units of empty margin between them. `TriangleFrame::separated()` is
  the frame every reader uses; `TriangleFrame::new(s)` stays as general geometry.
- **`graphSeparationX` is retired.** It is gone from `PhysicsSettings`, `SimulationParams`, the
  settings DTO, `LayoutModeConfig`, `data/settings.yaml`, the client settings types, the Motion
  group (54 fields; manifest regenerated) and the XR physics read-back. Serde ignores unknown
  keys, so stored blobs and PUTs that still carry it (either spelling) load, and the value is
  dropped and never written back
  (`test_retired_graph_separation_x_loads_and_is_ignored`). The XR HUD Layout row and
  `separation_control.gd` are deleted; the desktop text command no longer sets it.
- **Projection.** `display_mode` is the triangle whenever the population table is present.
  Each population is fully re-centred on its median, Z-compressed and placed on its vertex.
  Dual-disc adds only the rim clamp. Z-scale and identity remain the fallback before the
  table arrives. The separation-0 parity tests no longer describe a reachable state; they are replaced by
  permanent-mode, vertex, disc-facing, rim-clamp and no-overlap tests (two populations drawn
  in one shared ball of the live radius come out disjoint).
- **Memory body ×10.** `MEMORY_BODY_SCALE = 10`: at the default `cloudScale` the cloud's robust
  radius is ten times one graph's. Such a cloud on the memory vertex would swallow the
  triangle, so it sits at `TriangleFrame::memory_centre(graph_r, memory_r)`. That point is on the
  memory vertex's ray, never nearer than the vertex, and as far out as it takes for its sphere to
  clear each graph sphere by `CLEARANCE`. At live scale that is about 1,155 units behind the centroid for a
  930-unit cloud. The desktop (`cloudFrame.ts`) and XR (`cloud_frame.rs`) share the rule through
  the fixture (`memory_centre` cases). Route tubes, beads, comet and rings are cloud-local, so
  they grow ×10 with the body. XR guide dots grow towards the answer to half the answer ring,
  and the hover label, its lift and its reach are ×10. Triangle counts do not change with
  scale, so FrameBudget is untouched.
- **Camera.** The desktop fit frames the sphere around both graphs and the cloud, and refits once
  when the cloud's framing input settles (cloud on, new snapshot, new `cloudScale`) instead of
  when the slider settles. XR has no camera fit. The cloud lies beyond the graphs in front of
  the user, its near side past the near clip and the HUD.

Verification for this amendment at 31bc3d3a1 (code commits 903792f65, 1535bfe1e, 31bc3d3a1):
`cargo test -p visionclaw-tri-layout` passes 27 tests and 3 doc tests, and the fixture is
current. Server `cargo test --lib` passes 1,568 (6 ignored); `visionclaw-domain` passes 280,
including the retired-key test. The xr-client workspace passes 549. Client vitest passes 112 files
and 1,264 tests, and `tsc --noEmit` is clean. Clippy `-D warnings` and `cargo fmt --check` are
clean on the server and the xr-client. On HP, GUT runs 218/218 and the guard reports 31/31 scripts
with no parse errors. The HP benchmark (13,164 nodes, 20k memory rows) is unchanged by the ×10
scale: query route 34 draw calls, 94,566 triangles, p99 2.78 ms; relay route 33, 94,558,
2.78 ms; every gate passes.
Citations at 31bc3d3a1: `crates/visionclaw-tri-layout/src/lib.rs:101` (`SEPARATION`), `:105`
(`MEMORY_BODY_SCALE`), `:226` (`memory_centre`); `src/actors/gpu/display_projection.rs:110`,
`:204`, `:324`; `crates/visionclaw-domain/src/models/simulation_params.rs:732`;
`client/src/features/visualisation/memoryCloud/cloudFrame.ts:53`,
`client/src/features/graph/utils/sceneFitBounds.ts:57`, `xr-client/rust/src/cloud_frame.rs:137`.

## Amendment — 2026-10-08: memory body at half its clear distance (operator decision)

Operator, from the headset: "bring the memories about 50% closer to the centre
and make the bloomed connecting lines about 1/10 the thickness/brightness in
the headset. keep the scale of the memory clouds about the same."

Decision. `MEMORY_DISTANCE_FACTOR = 0.5`: the memory body's centre sits on the
memory vertex's ray at half of `memory_clear_distance`, the distance at which
its sphere would clear both graph spheres by `CLEARANCE`. `MEMORY_BODY_SCALE`
stays 10. This is shared geometry, so the desktop explorer and the headset move
together (parity kept); the server does not place the memory body, and its
layout (`SEPARATION`) is unchanged.

Consequence, stated, not hidden. The clearance guarantee of the previous
amendment no longer holds for the memory body. At live scale (graph robust
radius 93, cloud 930) the centre moves from 1,155 to 577 units from the
centroid; each graph's centre is then 713 units from the cloud's centre, so
both graph spheres sit inside the cloud's robust sphere with 124 units to
spare (at the 152 design radius: 986, 1,112 and 256). The graphs are drawn
inside a translucent cloud of additive points. Knowledge and ontology stay
clear of each other (`SEPARATION` unchanged). The desktop camera fit still
frames every body; with the cloud enclosing the graphs the cloud's own sphere
is the bound. The headset line factor (the second half of the ask) is
XR-only and recorded in `docs/XR-client.md` (`XR_ROUTE_THICKNESS_SCALE`,
`XR_ROUTE_GLOW_SCALE`).

Tests: `crates/visionclaw-tri-layout/src/lib.rs:542`
(`at_live_scale_the_closer_memory_body_encloses_both_graphs`) pins the overlap;
the clear-distance tests keep the old clearance maths; the TS port and the
XR cloud frame follow the regenerated fixture.

Citations at c54ab03cb: `crates/visionclaw-tri-layout/src/lib.rs:115`
(`MEMORY_DISTANCE_FACTOR`), `:234` (`memory_centre`), `:244`
(`memory_clear_distance`); `client/src/features/graph/triLayout.ts:95`;
`xr-client/rust/src/memory_route.rs:72`, `:75` (the XR line factors), `:806`
(`build_route_mesh`), `:1130` (`bead_buffer`).

## Amendment — 2026-10-08: the desktop cloud draws on WebGPU and the fit avoids the overlays

Operator report: on the desktop the memory cloud looked switched off. It was on and loaded, but
on the WebGPU renderer it drew nothing: three r183 draws a `THREE.Points` there as unsized
one-pixel primitives with no point coordinate, so the disc sprite `map` sampled its transparent
corner and `alphaTest` discarded every point. The blobs the operator saw at the bottom right were
graph nodes. On WebGPU the cloud now draws as one instanced `Sprite` with a
`PointsNodeMaterial` over the same position and colour buffers, the disc computed from the quad's
UV; the `<points>` object stays for hover picking, and WebGL keeps `THREE.Points`. Point size
stays relative to the cloud (`pointSize` × placement scale) with a 2 px screen floor.

The fit still frames the sphere around all three bodies, but now inside the largest rectangle of
the canvas that no overlay marked `data-scene-occluder` covers (the memory explorer panel, the
control dock), with an exact sub-frustum sphere fit; before, the centred fit put the right of the
cloud under the explorer panel. The explorer's namespace dropdown applies the headset's preset
rule (two sampled rows, no whitespace, largest first), dropping sentence-length stray values.

Tests: `sceneFitBounds.test.ts` projects the fitted camera and holds both graphs and the cloud's
robust box, at every yaw, inside the unoccluded rectangle; `cloudSprites.test.ts`,
`cloudFrame.test.ts` (`cloudPointWorldSize`), `cloudData.test.ts` (`namespaceOptions`).

Citations: `client/src/features/graph/utils/sceneFitBounds.ts:127` (`unoccludedRect`), `:190`
(`fitPose`); `client/src/features/visualisation/memoryCloud/cloudSprites.ts:48`;
`client/src/features/visualisation/memoryCloud/cloudFrame.ts:100`;
`client/src/features/visualisation/memoryCloud/cloudData.ts:205`.

## Re-verification — 2026-10-08 at 43838bf00

The walk fix (470dd26ae) changed `xr-client/rust/src/memory_route.rs`. It adds a separate headset scale for the animated walk (XR_WALK_THICKNESS_SCALE 1.0, XR_WALK_GLOW_SCALE 0.5, a comet minimum of 0.5° at 15 m) while settled route lines keep XR_ROUTE_THICKNESS_SCALE and XR_ROUTE_GLOW_SCALE at 0.1, and makes the walk replay for every route source (relay, preset, typed). The geometry, the query point and the rank-order route are unchanged, so this decision holds.

## Re-checked at b4a175412 (2026-10-19)

**Holds.** Governed changes since 43838bf00: `src/actors/gpu/display_projection.rs` gains `unproject_point` (`:239`), the exact inverse of the display projection for one node, used by `force_compute_actor.rs:608` so that a pin taken from a client (which sees and drags in display space) lands at the commanded position instead of at `projection(command)`. That is consistent with "display-only stays the rule": the physics buffer is still restored before every step, and the triangle placement, the Z-scale and identity all invert exactly (the dual-disc rim clamp does not, and only matters beyond `DISC_RIM_RADIUS`). `xr-client/rust/src/memory_route.rs` changes are a reload-loop guard on `RouteGate` (`reloaded_for`, `:595`, cleared on Apply and Clear, estate ER-26); the memory cloud's sRGB colour conversion in `cloudData.ts:101-113` is a colour fix. None moves the geometry. Opened at HEAD:
- **Geometry:** `SEPARATION` is `separation_for_radii(152, 152)` = 190 (`crates/visionclaw-tri-layout/src/lib.rs:84-106`); `MEMORY_BODY_SCALE` 10 (`:110`); `MEMORY_DISTANCE_FACTOR` 0.5 (`:115`); `VERTEX_ANGLES_DEG` [-60, 60, 180] (`:128`); `TriangleFrame::separated` (`:226`), `memory_centre` (`:234`), `memory_clear_distance` (`:244`), `at_live_scale_the_closer_memory_body_encloses_both_graphs` (`:542`).
- **Drift:** `HALF_LIFE_S` 6, `REACH` 0.6, `FOLLOW_S` 1.5 (`drift.rs:47-58`).
- **Server:** `display_mode` is `Triangle` whenever the population table is present, else Z-scale or identity (`display_projection.rs:110-118`); `agentId` is accepted and relayed by `POST /api/memory-flash` (`memory_flash_handler.rs:27-46`).
- **Retired setting:** `graphSeparationX` is gone from the settings structs; the retired-key test is at `crates/visionclaw-domain/src/models/simulation_params.rs:741`, and `data/settings.yaml` mentions it only in a comment.
- **XR:** the scene still chooses only the rest slot (`graph_scene.gd:2665-2690`, `_choreo.set_rim_slot`); the desktop fit is `unoccludedRect` (`sceneFitBounds.ts:127`) and `fitPose` (`:190`); `namespaceOptions` is `cloudData.ts:214`; the line factors are `memory_route.rs:74-86`.

**Defect noted, outside the ADR's claims.** `src/actors/gpu/display_projection.rs:349-350` carries a doubled `#[test]` on `the_triangle_is_always_on_once_populations_are_known` (introduced together with `unproject_point`'s tests); one of the two attributes should go. Not re-run: no build was permitted, so whether this compiles was not tested.

## Re-verification — 2026-10-31 (`46c77c465`)

Re-verified 2026-11-01 at `46c77c465` (three.js 0.183 → 0.187.0, owner-approved): the only change to a governed path is a type-only cast in `cloudSprites.ts`, which passes `instancedBufferAttribute(colAttr)` as `TslNode<'vec3'>` to satisfy 0.187's stricter TSL typings. The runtime node graph is unchanged and nothing this record decides is affected. Evidence: `git diff 46c77c465^..46c77c465 -- '*cloudSprites.ts'` (2 lines). R17 review: tsc 0, vitest 140/1462, vite build OK.

## Re-verification — 2026-11-01 (finished-agent drift)

`client/src/features/graph/utils/agentNudge.ts` runs a finished agent's drift on time: it reaches the scene edge (`sceneFitBounds`) in `AGENT_EDGE_SECONDS` (30 s), easing out, and holds there. An agent with no work relaxes home and snaps to zero. The nudge runs in `DrawnPositions.applyAgents` (once a frame, on the single drawn-positions array). The Done rule (both clients) bullet and the 2026-11-01 amendment record the rule, which the headset shares. Tests: `agentNudge.test.ts` and `drawnPositions.test.ts` (arrival at 60 and 120 fps, never past the edge, the edge gate skipping once every finished agent has arrived).

## Re-verification — 2026-11-01 (one drawn position for the bots overlay)

R20 found the bots overlay (`BotsVisualization`, `BotsNode`, `BotsEdges`, `ChainPaymentLabels`, `AgentTrail`) drawing agents from the server position with its own 0.35 nudge and 0.15 smoothing, so a finished agent's body and its gem could end a scene radius apart. The overlay now resolves every agent through `agentDrawnPosition` (`client/src/features/bots/agentDrawnPosition.ts`, which calls `resolveNodeWorldPosition` on the drawn array); the nudge plumbing and the smoothing are deleted. An agent with no slot in the drawn array is hidden, not drawn elsewhere. The same change moved the drag override into the drawn array (`DrawnPositions.applyDrag`, called by GraphManager after the agent pass), so the gem, its edges, labels and inferred edges agree during a drag, and made the agent pass read its base and target from the drawn copy. Tests: `singleDrawnSource.test.ts` (no `agent.position`, `nudgeTargets` or `lerpVector3` in the overlay) and `drawnPositions.test.ts` (D1 to D3, D5).

## Amendment — 2026-11-01: the drift and the done run live on the one agent path

Agents are not graph nodes (ADR-2142 amendment, 2026-11-01).

**What moves.** The desktop agent offset no longer runs in `DrawnPositions.applyAgents` over graph-node agent slots. That pass is deleted, along with the bots overlay's `agentDrawnPosition`. One marker pass per frame computes each registry agent's position, and every agent visual reads it:
- the base is the hover point beside its target or, with no target, a slot on an id-hashed ring around the scene centre (at the exact centre a done agent would have no outward direction);
- plus the `DriftField` offset (`agentDriftFeed`, unchanged);
- plus the done run (`stepAgentOffset`, unchanged: 30 s to the scene edge, then stop).

**What changes in meaning.**
- `done` is the agent's explicit `done` state from the registry. For a real agent that comes from the server's state frame on a `Completed` or `Failed` roster status.
- A 15 s idle no longer counts as done: resting demo agents (18–26 s rests) would otherwise run for the edge.
- A working agent's marker is not pulled into its target node: only the done-run and relax branches of `stepAgentOffset` act on the marker.

~~The headset keeps ADR-2109's park on done.~~ *Superseded 2026-11-01 (one done rule):* the headset runs the same rule, see the done-rule bullet and the amendment below.

**Evidence moved.** The arrival-at-the-edge pins at 60 and 120 fps, previously in `drawnPositions.test.ts`, are now in `client/src/features/bots/__tests__/agentMarkerPass.test.ts`. That file also pins the run-then-hold for a real `task-1` agent decoded from `tests/fixtures/agents/real-agent-frames.v1.json`. `singleDrawnSource.test.ts` pins the single path: no bots component reads a position other than the marker map, and `applyAgents` and `agentDrawnPosition.ts` do not exist. The "Re-verification" paragraphs above cite the old files and are history.

## Amendment — 2026-11-01: one done rule for both clients

**The single definition.** A finished agent eases out from where it was to the edge of the visual scene in `AGENT_EDGE_SECONDS = 30` and stops there. Its distance from the scene centre at elapsed time `t` since it was recorded done is `r0 + (edge - r0) * easeOutCubic(t / 30 s)`, with `easeOutCubic(u) = 1 - (1 - u)^3`, `u` clamped to 0..1, along the outward direction it had when it finished. It is a function of time, never of frames, never passes the edge (an agent beyond it, or whose edge shrinks, is put straight onto it) and is constant once on it. Going back to work restarts the clock. These two values, 30 s and `easeOutCubic`, are defined here and cited by both clients:

| Client | Where | The edge |
|---|---|---|
| Desktop | `agentNudge.ts` (`AGENT_EDGE_SECONDS`, `stepAgentOffset`) | the camera's bounding sphere (`sceneFitBounds`) |
| Headset | `agent_choreography.gd` (`EDGE_SECONDS`, `ease_out_cubic`, `PH_EDGE`) | the overlay volume's box: `SpatialVolume.edge_radius`, half the `bounds` diagonal in world metres, about the volume origin |

They are in different languages and cannot share code, so the pin is a test: `test_agent_edge_run.gd` reads `AGENT_EDGE_SECONDS` out of `agentNudge.ts` and fails if it differs from `EDGE_SECONDS`. Changing either number means changing this record and both files.

**Governed change.** `agent_choreography.gd`, `spatial_volume.gd`, `graph_scene.gd`, `agentNudge.ts` (comment only). ADR-2109's park beat is deleted outright (see its amendment for the list and the verification).

**What the owner should know.**
- The headset run also stops at the head-exclusion sphere (1 m) if the user's head is on its outward ray, found once at the start of the run (ADR-2109 amendment); the desktop has no head.
- The headset edge is the box's *inscribed* sphere (half its smallest extent), so a finished agent always stops inside the drawn knowledge-volume box. This is the owner's choice (2026-11-01) over the circumscribed sphere, which could leave an agent standing outside a box face.
- The headset edge is the knowledge (overlay) volume's box, not the whole arrangement of three volumes: the agents' centre is that volume's origin, and an edge about a different centre would not be reached along the agent's outward line.
- Not measured on the headset.

**Re-verified at b9aed414334b9d7898e49ff399962b36ff38e084.** What ran: `cargo test` in `xr-client/rust` (620 passed, 0 failed); the full GUT suite on x86 headless Godot 4.6.1 (50 scripts, 555 tests, 545 passing, 7 failing, all in `test_memory_search.gd` and the same seven as on the parent commit in the same harness; `tests/gut_guard.sh` exit 0), including all of `test_agent_edge_run.gd` (19) and `test_agent_choreography.gd` (9); `adr-index-gen --check` (only the four baseline stale records) and the ratchet. Not repeated: the HP-Desktop VIVE run and the `--all-features` build named in the original Verification paragraph; nothing was measured in the headset.

## Re-verification — 2026-10-31 (`633423357`)

Re-verified 2026-11-01 after the inscribed-sphere edge change: `git diff df3e2aca5..6334233576941af20879a2b3d3d00b30ecb3c231 -- xr-client/scripts/spatial_volume.gd` replaces half the box diagonal with half its smallest extent (owner decision); this record's claims about volume bounds and agent edge placement hold.

## Amendment — 2026-11-01: the finished agent holds at the edge until it leaves the roster

(Owner decision.) The done rule above ends at the scene edge and does not end there in time: a finished agent holds on the edge, bit-constant, until it leaves the roster. Nothing retires it on arrival. The server's separate 30 s retirement timer (`DONE_RUN_MS`) is deleted; `retired` is sent only when the agent leaves the roster (ADR-2142 amendment of the same date), and both clients remove it on that frame. The 30 s remains defined here once, in `AGENT_EDGE_SECONDS` and `EDGE_SECONDS`, pinned equal by `test_agent_edge_run.gd`. The desktop's dead working nudge (`AGENT_NUDGE_SPEED`, the `target` parameter) and the parallel `agentWorkTargets` tracker are deleted.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. The hold-at-the-edge amendment is recorded above. `agentNudge.ts` drops the working branch, `target` and `AGENT_NUDGE_SPEED`; `agentMarkerPass.ts` drops the `null` target argument. The done rule is unchanged. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

## Amendment — 2026-11-07: the Camera clause, as ADR-2180 D5 requires (re-verified at `7bd25427e`)

ADR-2180 (accepted, `complete`, 2026-11-05) said in D5 that ADR-2135's Camera clause would be amended "in the same change". The amendment was never written. The code is now ahead of this record. `3618dc33f` (2026-11-06) gives `sceneFitBounds` a `target: FitTarget` parameter (`client/src/features/graph/utils/sceneFitBounds.ts:113`). Its scopes are `'knowledge'`, the default (`DEFAULT_FIT_TARGET`, `:63`), which frames the knowledge body's robust bounds alone (`knowledgeBodyBounds`); `'graphs'`; and `'scene'`. The desktop camera fit passes the stored `visualisation.graphView.fitTarget` (`useCameraAutoFit.ts`, `requestFit`).

**The Camera clause therefore reads, from ADR-2180's acceptance:** "the *Whole scene* fit scope frames the sphere enclosing all three bodies". The default fit frames the knowledge body. The rest of the clause still holds under *Whole scene*: the 900 ms settle, the old `robustBounds` fit at separation 0, and no XR camera auto-fit. The separation itself and every other clause stand. This record is amended, not superseded (ADR-2180 D5).

**The Done rule holds.** The scene edge a finished agent runs to is still the whole-scene sphere. `sceneFitBounds`'s `target` defaults to `'scene'`, and `GraphManager.tsx:465` calls it with no target.

Other governed changes: `xr-client/scripts/spatial_volume.gd` gains `refit()` (`:156`) for the HUD Fit button (ADR-2189 §3). It refits a volume's content to its box and is not a camera fit. Current anchors: `unoccludedRect` `sceneFitBounds.ts:186`, previously cited at `:127`; `fitPose` `:249`, previously `:190`. Re-run: `git diff abcf36db1..7bd25427e -- <verified_paths>`. Checked by reading that diff and the call sites; vitest was not re-run for this stamp.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `7bd25427e..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `memory_flash_handler.rs`: `memory_flash` goes only to sessions that may read the memory cloud (ADR-2136). `agentId` is still relayed.

The triangle and the drift are unchanged for those sessions. **For any other session the drift by `memory_flash` no longer happens,** because the frame that drives it carries a memory key. The decision holds.

## Amendment — 2026-12-23: a frozen layout is placed about fixed centres (re-verified at `79ce9dde5`)

`src/actors/gpu/display_projection.rs`: the projection can now be given the centres to place each population about (`project_display_about`). While `physics.enabled` is off, `ForceComputeActor` passes the centres it found when the layout froze, so moving a held node does not shift its whole graph. While physics runs, each population is still re-centred on its live median, as the Triangle clause says. The geometry, the yaws and the drift are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`cloud_frame.rs` and `memory_route.rs` each lose one unused getter. The triangle layout and the cloud frame are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`cloud_frame.rs`, `memory_route.rs`: `77358b7fc` removes functions and signals that nothing called, here `default_cloud_scale` and `query_text`. The triangle and the frame arithmetic are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verification — 2026-12-23 (`ec724b979`)

`sceneFitBounds.ts`: the `'knowledge'` scope now takes the body that holds the graph and frames its outline (ADR-2243, proposed). The `'graphs'` and `'scene'` results, which the Camera and Done-rule clauses rest on, are unchanged. **The decision holds.** Checked by reading the diff; `sceneFitBounds.test.ts` passes.

## Re-verification — 2026-12-23 (`cc2c20111`)

`sceneFitBounds.ts`: the `'knowledge'` scope keeps all but far strays and leaves room for labels, and the file gains the framing of a selected node with its neighbours (ADR-2243, proposed). `sceneFitBounds()` and `fitPose()`, which the `'graphs'` and `'scene'` scopes use, are unchanged. **The decision holds.** Checked by reading the diff; `sceneFitBounds.test.ts` passes.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

`sceneFitBounds.ts` is as checked at `cc2c20111`; the headset's frame arithmetic is as checked on `revamp/quest-hands`.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree; the client suite passed (2,490 tests).

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`memory_route.rs`: comments and one test name. No constant or code changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`memory_route.rs` lost `held_render_priority`, a door only a constant's test used. No layout or placement code changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`memory_route.rs`: a route's rings are marked, so that they are drawn with its beads. Where the three bodies stand is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`d63370f06`, the size of a room is a setting)

`spatial_volume.gd` gains one value, a volume's own room size. The three bodies and what separates them are untouched.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`cloudScale` (5 = ten graph radii) became `radiusInGraphs` (10), the cloud's radius counted in graph radii; where this record says `cloudScale`, read that. The old value is converted once, tests hold the placement before and after equal, and a screenshot shows the same cloud.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3519d59f4`, feat(client): Fit frames what a filter leaves)

While a clause of Explore is active the dock's button reads Fit matches and frames the nodes that pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`793521f42`, fix(client): Fit matches frames the rows the Explore panel counts)

From the review of 216e4ed8a: the camera followed a changed filter, a shown path or an all-passing clause
left the button without effect, and the tests did not notice an inverted mask.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`a98a849c0`, perf(client): no needless recolouring and measuring twice a second)

The analysis store makes a new version only when a value changes, the gems are coloured again only then, and the scene's edge is measured only while there are agents.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`1492ab7f7`, fix(client): cycle colours follow each report; silent agents no longer count)

From the reviews of #182 and #183: a new cycle report of the same size is painted, the scene is not measured for agents that are only still listed, and a test for a change that an unchanged node follows.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 25 clauses hold, 2 differ, 0 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

12 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- The default fit frames the ontology body when knowledge pages are few. That is ADR-2243, still proposed. (VC-RECORDS-PROPOSED-BUT-BUILT)
- WebGL draws sprites too; `THREE.Points` only until they are built. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- One geometry, defined once in crates/visionclaw-tri-layout (MIT, no dependencies); server and XR link it; the TypeScript port is held to it by a committed fixture (`crates/visionclaw-tri-layout/Cargo.toml`, `src/actors/gpu/display_projection.rs:23`)
- Triangle in the X-Z plane: knowledge -60, ontology +60, memory 180 degrees; R = separation x 2/sqrt3; centroid at the origin; each population re-centred on its median (`lib.rs`, `display_projection.rs`)
- Each graph is yawed by theta x smoothstep strength, full at separation 100 (`lib.rs`)
- Amendment: no separation setting; fixed SEPARATION = separation_for_radii(152,152) = 190; the retired key loads, is ignored and is never written back (`lib.rs`, `data/settings.yaml:148`)
- Amendment: each population fully re-centred, Z-compressed and placed; dual-disc adds only the rim clamp; Z-scale and identity only before the population table arrives (`display_projection.rs`)
- Display-only: the main loop, bad-frame fallback and immediate snapshot share the projection; physics is restored before every step (`src/actors/gpu/force_compute_actor.rs:2937`)
- Amendment 2026-12-23: a frozen layout is placed about fixed centres (`force_compute_actor.rs:261-265`)
- Memory body: ten graph radii wide, on the memory ray at half its clear distance (factor 0.5) (`lib.rs`, `client/src/features/graph/triLayout.ts`)
- The cloud is sized from positions folded into one graph's frame, glides over 0.8 s and snaps under reduced motion; route, beads and camera rig live in its groups (`cloudFrame.ts`, `client/src/features/visualisation/components/EmbeddingCloudLayer.tsx:74-76`)
- Agent drift: one rule, credit halves in 6 s, reach 0.6, lag 1.5 s, stored as vertex coefficients, home when idle (`crates/visionclaw-tri-layout/src/drift.rs`, `client/src/features/graph/agentDrift.ts`)
- A 0x23 action credits the target population's vertex; a memory_flash credits the named agentId or is shared equally by all agents (`client/src/features/bots/agentDriftFeed.ts`, `crates/visionclaw-domain/src/models/node.rs:302`)
- POST /api/memory-flash accepts and relays agentId; frames go only to sessions that may read the memory cloud (note 2026-12-21) (`src/handlers/memory_flash_handler.rs`)
- The server keeps GPU-graph agent nodes at the centroid; clients apply the drift (`display_projection.rs`)
- One desktop marker pass computes every agent position (hover base or centre ring, plus drift, plus done run) and every visual reads it (`client/src/features/bots/agentMarkerPass.ts`, `client/src/features/graph/components/GraphManager.tsx:438-452`)
- Done rule, desktop: r0 + (edge - r0) x easeOutCubic(t/30 s), never past the edge, constant on it, clock restarts on work, explicit done state only (`client/src/features/graph/utils/agentNudge.ts:29`, `agentMarkerPass.ts`)
- The desktop scene edge is the whole-scene sphere from sceneFitBounds, refreshed about twice a second (`GraphManager.tsx:439-440`, `sceneFitBounds.ts:185-190`)
- Done rule, headset: same 30 s and easing; edge is the inscribed sphere of the knowledge volume box; stops at the 1 m head sphere (`xr-client/scripts/agent_choreography.gd`, `xr-client/scripts/spatial_volume.gd:122-128`)
- XR: a work agent rests at centroid plus drift on a 0.18 m ring; a new avatar materialises at the centroid; choreography is the only pose writer (`graph_scene.gd:5383`)
- XR layout, as amended by ADR-2158 D7/D9: the triangle is the default arrangement of volumes (-60, +60, Codescape 0; memory stays world furniture) (`xr-client/scripts/volume_arrangement.gd:43`)
- Camera: the Whole scene scope frames the sphere enclosing both graphs and the cloud (`sceneFitBounds.ts:185-205`, `useCameraAutoFit.ts`)
- Camera: refits once, 900 ms after the cloud's framing input settles (`client/src/features/graph/hooks/useCameraAutoFit.ts:199`)
- Fit uses the largest canvas rectangle not covered by data-scene-occluder overlays (`sceneFitBounds.ts`, `useCameraAutoFit.ts`)
- On WebGPU the cloud draws as an instanced Sprite with PointsNodeMaterial, point size with a 2 px floor; <points> stays for picking (`client/src/features/visualisation/memoryCloud/cloudSprites.ts`, `cloudFrame.ts`)
- Namespace dropdown: at least two sampled rows, no whitespace, largest first (`client/src/features/visualisation/memoryCloud/cloudData.ts:214`)
- XR scales: hover label, lift and reach x10; guide dots grow to half the answer ring; route lines at 0.1 (`xr-client/scripts/memory_cloud_layer.gd:209`, `xr-client/rust/src/memory_route.rs:74-77`)
