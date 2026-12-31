---
id: ADR-2172
title: A node is grabbed with either hand, up to two at once, in any VisionClaw volume
date: 2026-11-01
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2158, ADR-2166]
verified_commit: 4082487311e0f248745d6ca2abf920b2fcc66eb9
verified_paths: [xr-client/scripts/graph_scene.gd, xr-client/scripts/spatial_environment.gd, xr-client/scripts/backend_connection.gd, xr-client/scripts/connection_volume_source.gd, xr-client/rust/src/render_store.rs, xr-client/rust/src/binary_protocol.rs, xr-client/materials/edge_flow_common.gdshaderinc, xr-client/materials/edge_flow.tres]
owner: jjohare
review_trigger: the first headset session grabbing in the Ontology volume and inside an entered room (reach, depth feel, two-hand comfort); or the server's drag-release unpin (stream GS) merging
repo: visionclaw
domain: XR-client
depends_on: [ADR-2158, ADR-2166]
relates: [ADR-2159]
evidence_class: source+test
acceptance_boundary: the gate, the per-hand state, the routing and transform arithmetic, the portal refusal, the release-without-pin rule and the breathe parameters are covered by headless GUT (Godot 4.6.1 and 4.8-beta2) and a Rust unit test; whether a grab feels right in the headset (ray reach, depth, two wands), whether it holds inside a scaled room at 90 Hz, how the server settles two simultaneously pinned nodes, and whether the 36 s breathe at depth 0.8 reads well on the VIVE are not established
---

# ADR-2172 — A node is grabbed with either hand, up to two at once, in any VisionClaw volume

## External review note, 2026-11-02

At `e78210c4d`, same-connection topology changes invalidate selections and
sources but do not release active grabs (`graph_scene.gd:4224`); disconnects do
release them (`:4207`). Treat generation invalidation of active grabs as open.
The [reconciliation](../reference/external-review-2026-11-02.md) also qualifies hold ownership:
the GPU messages carry holder identity, while the orchestrator bookkeeping is
still node-only. This source check does not establish headset acceptance.

**Update, 2026-11-05 (`6b811f7a1`):** both are closed in source. `_on_conn_topology_changed` calls `_release_grab` for every volume bound to the connection before it invalidates sources, because wire ids are scoped to a topology generation and an active hold must not outlive the ids it names. The orchestrator's hold set is now owner-aware (see ADR-2169). The text above is kept as the record at `e78210c4d`. The link-instance budget is also now a total: the Rust pack admits at most 512 instances including deduplicated endpoint markers (`render_store.rs` `highlighted_link_budget_includes_endpoint_instances`: 170 links plus 340 markers). Headset acceptance is still not established.

## Context
- Owner finding, 2026-11-01: in the Ontology room a trigger on a node turns the wands green and shows its label, but nothing is grabbed. Node grab is a key feature of the platform.
- Cause: `claim_blocks_drag` refused a node pick in every volume except `OVERLAY_VOLUME` (`knowledge`), and the ray candidates, the drag frames and the hand-to-server conversion all followed that one volume's connection slot and Content transform.
- Knowledge and ontology are two filtered views of one `visionclaw` connection: one render store, one wire id per node, a node in exactly one volume by class mask (`0b0001` / `0b0010`), one simulation. The server's `nodeDrag*` handlers take an id and a position only, with a per-client cap of five.
- Only one node could be held, because the grab state was a single id, controller, depth and target.
- Release recorded the node for Unpin All, although the server (stream GS) now unpins on release, so a released node should rejoin the simulation.
- The gold-edge breathe (32 s, depth 0.45 on an alpha of 0.16) swung by about 0.07 of alpha and was invisible; 32 s does not divide Godot's 3600 s `TIME` rollover.

## Decision
1. **Any VisionClaw volume drags.** `claim_blocks_drag(kind, volume)` blocks a link, and a node or frame in a volume whose connection lacks `BackendCaps.DRAG` (Codescape, ADR-2158 E9). Knowledge and ontology both serve `DRAG` and drag. The old third argument is kept and unused.
2. **One node per hand.** Grab state is per hand (`_grab_id`, `_grab_vol`, `_grab_dist`, `_grab_target`). Each controller holds at most one node and releases independently; one node cannot be held by both hands. The Rust `hunt_grabs(ease, ids, positions)` pins every held node to its hand each frame; `hunt` stays as a one-node wrapper, and the scene falls back to it on a gdext without `hunt_grabs`.
3. **Routed by volume.** A press that claimed a node or frame grabs in that volume only; an unclaimed press lets the Rust tube catch a node in any draggable volume of the ring, or only the entered volume inside a room. Candidates are read from the volume's own pack slot and mapped to world through its drawn Content transform. `nodeDragStart/Update/End` go to that volume's connection, and the world-to-server conversion inverts the same transform, so a grab works in a ring box and in a room whose content is scaled to room size.
4. **Portals never grab.** `grab_volume_allowed(volume, entered)`: the entered volume, or any volume when none is entered. No grab starts during a room transition, and entering, swapping or leaving a space releases every held node, because the Content transform snaps.
5. **Unchanged.** Double-click opens the node's document; the HUD and radial pointers do not grab; haptics are as before; the two-hand graph gesture keeps its own binding (both grips) and never runs while a node is held, so two trigger grabs never start it.
6. **Release rejoins the physics.** A drag release no longer writes `_pinned_ids`. Explicit Pin and Unpin All are unchanged. `BackendConnection.send_drag_end` records nothing either (review R15 F3): the server releases the node, so `close()` has no pin to undo and no longer sends a `nodeUnpin` (and a reheat) for every node ever dragged. **Consequence for the HUD:** nothing in `xr-client/scripts` writes `_pinned_ids` now and no client-side `nodePin` sender exists, so the Unpin All count stays 0, the Pins page stays empty and the fold request's `?pinned=` stays empty until a client-side Pin exists; a node just dragged may therefore fold away. The Pins page is kept for that future Pin (R15 F5).
7. **Review fixes (R15, F1-F8).**
   - **F1, no runaway.** A held node is pinned to the hand, and the E7 refit read the full extent including it: a hand held beyond the box face made the box refit around the node, the same hand map to a farther server point, and the node move again (measured 35 -> 1146 server units in 1 s, content scale 0.03 -> 0.001). `render_aabb_ids` now takes a `PackedInt32Array` of exclusions, `ConnectionVolumeSource.grabbed_ids` is a set, and `_begin_grab` / `_end_grab` write it from the nodes held in that volume. A stale gdext without the array signature fails the probe test, so the deploy needs the gdext rebuilt.
   - **F2, merge cost.** The unclaimed-press candidate merge ran a method call, a held check and a Dictionary write per node, 8 ms per hand per frame at 13k nodes. `_merge_grab_candidates` hoists the Content transform per volume, transforms the whole run with one native `Transform3D * PackedVector3Array`, drops held ids by `find` / `remove_at`, and resolves a node's volume afterwards from per-volume end offsets (`_grab_volume_of`).
   - **F4, F8, locks.** No grab starts while an arrangement ease is in flight (the first room entry eases with no dim). While any node is held a link press, the HUD Front action and a box grip on the holding volume move no volume.
   - **F6.** The double-click state is per hand, so interleaved presses do not defeat a double-click and a hand-off to the other hand grabs.
   - **F7.** The hand-local catch offset (lateral x / y, depth) is stored at grab and applied by the drive, so a node caught up to 5 cm off the aim axis no longer snaps onto it.
   - **Depth control (2026-12-30).** The holding wand's vertical primary axis changes depth, bounded by the existing minimum and room reach. Lateral offset and the other hand are independent. The same axis cannot fly until released. The shared drag still uses ADR-2263's movement and time thresholds. The orange selection label now shows an attributed phrase for a matching ontology page in the local trial. The ordinary title and HUD identify the node.
8. **Edge opacity rises and falls over one minute** (updated 2026-12-30). All four relation styles move together on a cosine curve. The shader reduces alpha by up to 80% while keeping the tint steady. Modulating both once left only 4% of the original strength. Near cylinders and far ribbons share the period and depth through `NodeLod.EDGE_FLOW_PARAMS`. Sixty seconds divides Godot’s 3600-second clock rollover exactly. Reduced motion sets the depth to zero.

## Consequences
- Both hands can rearrange nodes in the Ontology volume and in a room. Two simultaneous server pins stress the GPU force kernel in a way a single drag did not; this has not been run live.
- The server pins a node at drag-end today. Until stream GS's release-unpin lands, a released node stays pinned server-side and the client no longer lists it for Unpin All. Since R15 F3 the connection's `close()` no longer sends a `nodeUnpin` for dragged nodes either, so before GS lands the client has no way at all to release a dragged node. The two changes must merge together.
- A press that claimed nothing and points into a portal's node from inside a room grabs nothing.
- `spatial_environment.gd`'s focus marker follows the first held node, in that node's volume frame; with two nodes held only one carries the marker.
- The gdext gains `hunt_grabs`; a stale `.so` degrades to a single-node echo.

## Verification
- Evidence class `source+test`, headless only: `tests/unit/test_grab_client.gd` (28 tests) covers the gate, the per-hand state, release of one hand keeping the other, refusal of a node held by the other hand, drag frames per volume with each Content transform (including a scaled room), the Codescape refusal sending nothing, the portal refusal, release on entering a room, the two-hand gesture staying off, no pin recorded on release, the hunt echo for two nodes, no jump on grab with the real client and real packed slots (both volumes, both hands, and a scaled entered room), the labels and focus marker following the node's own volume, and the breathe parameters; and for the R15 fixes a probe-shaped test (a hand held 0.4 m beyond the +X face for 90 frames: the drag target stays bounded and the content scale stable), the exclusion set per volume, the merge's volume resolution and held-id filter, a 13k-candidate timing bench (loose bound 2.5 ms per hand; 8.1 ms before, 0.17 ms after on the HP), the ease lock, the link press with a node held, per-hand double-click, the off-axis catch and the true trough. `render_store::tests::hunt_grabs_*` and `binary_protocol::tests::render_aabb_ids_*` cover the Rust side. Updated existing tests: `test_volume_ux.gd`, `test_backend_switch.gd`, `test_node_lod.gd`, `test_backend_connection.gd` (a drag end records no pin), `test_connection_volume_source.gd`.
- Not verified: the headset (reach, depth, comfort), a live server with two simultaneous pins, the effect on readability in the headset, 90 Hz inside an entered room with grabs.
- `implementation_status` stays `partial` and `activation_status` `inactive` until a headset session.

## Note — 2026-12-24: when a grab reaches the server (ADR-2263)

A trigger press still selects and takes up a node at once, but the drag is sent only after 0.3 s or 5 cm of movement, and not at all for a node another person holds. Items 4 and 7 gain more releases: Fit, Reset Layout, a box ease or room transition, a hidden type and a fold end a hold, as does a controller losing tracking.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 20 clauses hold, 1 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Taking the headset off does not end a hold on a node; it ends the two-hand grip only (`graph_scene.gd:3889`). (VC-HEADSET-OFF-KEEPS-HOLD) *(Settled at `69d9b11cc`; see "Read since".)*

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D5: haptics are as before (2026-12-23 note: no tick on an idle hover, tick under a squeezed trigger as before)

**Holds**

- D1: any VisionClaw volume drags; links, and nodes or frames in a volume without DRAG (Codescape), are blocked; third argument unused (`xr-client/scripts/graph_scene.gd:363-381`, `backend_caps.gd`)
- D2: per-hand grab state, one node per hand, independent release, no node held by both hands (`graph_scene.gd:1048-1055`, `test_grab_client.gd:113`)
- D3: a claimed press grabs in that volume only; an unclaimed press may catch in any draggable ring volume, or only in the entered volume (`graph_scene.gd`)
- D3: candidates come from the volume's own pack slot, mapped through its drawn Content transform; drag frames go to that volume's connection through the inverse transform (`volume_picker.gd:96-103`, `graph_scene.gd:5001-5034`)
- D4: portals never grab; no grab starts in a room transition; entering, swapping or leaving a space releases held nodes (`graph_scene.gd:386-387`, `test_grab_client.gd:213`)
- D5: double-click opens the document; HUD and radial pointers do not grab; the two-hand gesture never runs while a node is held (`graph_scene.gd`, `test_grab_client.gd:368`)
- D6: a drag release records no pin in the scene or in BackendConnection; close() sends no nodeUnpin; the server lets the node rejoin (`graph_scene.gd:5174-5191`, `backend_connection.gd:348-357`)
- D7 F1: every held node is excluded from its volume's refit (`graph_scene.gd:215-219`, `connection_volume_source.gd:56`)
- D7 F2: the merge transforms each volume's run natively, drops held ids by find/remove_at, and resolves the volume afterwards (`graph_scene.gd:5001-5034`, `test_grab_client.gd:600`)
- D7 F4: no grab starts while an arrangement ease is in flight (`graph_scene.gd`)
- D7 F8: while a node is held, a link press and HUD Front move no volume, and a box grip does not move the holding volume (`graph_scene.gd:624`, `test_grab_client.gd:660`)
- D7 F6: double-click state is per hand (`graph_scene.gd:1150-1151`, `test_grab_client.gd:698`)
- D7 F7: the hand-local catch offset is stored at grab and applied by the drive (`graph_scene.gd:5102-5107`)
- D7 (2026-12-30). `test_grab_client.gd` checks pull, push, neutral return, the other hand, phrase lookup and clearing a stale match.
- D8 (2026-12-30). `test_instance_color_space.gd` samples the shared shader on OpenGL at 0, 15, 30, 45 and 60 seconds. With pulse and style dimming neutralised, the relative alpha is 1, 0.6, 0.2, 0.6 and 1. The tint remains steady.
- 2026-11-05 note: a topology change releases grabs on that connection; links plus endpoint markers are capped at 512 instances (`graph_scene.gd`, `xr-client/rust/src/render_store_pack.rs:793`)
- 2026-11-10 note: a socket swap releases grabs first, on the old socket (`graph_scene.gd`, `test_grab_client.gd:756`)
- 2026-12-23 note: a grab starts only on the rising edge of a press; a nearer agent keeps the press; idle hover works in any drawn volume including Codescape (`graph_scene.gd`)
- 2026-12-24 note (ADR-2263): the drag is sent only after 0.3 s or 5 cm of movement, and not for a node another person holds (`graph_scene.gd:1059-1062`)
- 2026-12-24 note: Fit, Reset Layout, a box ease or room transition, a hidden type and a fold end a hold, as does lost tracking after 0.15 s (`graph_scene.gd:2582`)
- 2026-12-25 notes: a refused drag opens the hand; a node in hand keeps the depth it was caught at; nothing can be taken with the connection down (`graph_scene.gd:184-188`, `volume_picker.gd:79-89`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `graph_scene.gd` changed in teleporting, the words of refusals and the wiring for tasks, not in grabbing. The clauses hold, with the difference listed earlier.
- **`7e3f4b48e`, a headset taken off, the sort box (read 2026-12-28).** `graph_scene.gd`: taking the headset off now releases the node in each hand (`_release_grab`), and no grab starts while it is off (`_grab_locked`); the difference listed earlier is settled. `connection_volume_source.gd` gives the layers of a graph one sort box, which takes in held nodes. Which volumes drag, one node per hand and the refit exclusion are as decided. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `binary_protocol.rs`, `render_store.rs`, `connection_volume_source.gd`: the box that orders a graph's layers comes from the positions the last pack wrote (`drawn_aabb`), a held node included. What is drawn, decoded and sent is the same. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `graph_scene.gd`: one more switch on Layout › Arrange, written like the others there: Editor role, one request at a time, kept only when the server took it. The clauses hold as before.
- **`860f6c503`, one group of cores (read 2026-12-29).** `binary_protocol.rs`: one comment, on the function that keeps the main thread to a group of cores; no code changed; `graph_scene.gd`: the scene keeps its main thread to one group of processor cores as it starts, and logs it (docs/XR-client.md, CPU gate); nothing else changed. The clauses hold as before.
- **`22ba0b208`, marks and page readers (read on 2026-12-29).** `graph_scene.gd` attaches the marks of an open co-analysis question (`candidate_mark.gd`, ADR-2282, proposed), and nothing else. `render_store.rs` gains three readers, which say which nodes stand for a page and whether a node is itself drawn, and a counter that moves when names change. Nothing can point at a mark or take it up. Grabbing, its releases and what is sent for a drag did not change. The clauses hold.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main adds the switch "Rest when settled" and its request; ours attaches the marks once, at the start. The marks follow the drawn nodes on the headset's own frames, not on layout steps, so they also follow a node held while the layout was at rest. Nothing new for the clauses.
- **`39ae4268d`, merge of main `6a262f1b4` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main keeps the main thread to one group of processor cores as the scene starts; ours attaches the marks once, at the start, and has not changed since the line above. In `binary_protocol.rs` main changed one comment. Grabbing, its releases and what is sent for a drag did not change. Nothing new for the clauses.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `graph_scene.gd`: the scene tells the page Find > Questions which room the wearer is in and what others there show, and passes on to the room the one question that the wearer chose to show; all of it on an event, none per frame. Rays, hands and what a grab sends are untouched. Nothing new for the clauses.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-01, `e99c16d31`.** `RenderStore::position_of`, the gdext `node_position` and `render_aabb_ids` now answer with the node's drawn position through the fold-aware resolver. Grab start reads them (`graph_scene.gd`, `node_position` at the grab, hover and select sites): the answer differs from before only for a node fully folded into a representative. Such a member is not drawn, so it cannot be hit by a ray, and search and proximity results already map it to its representative (`canonical_visible`), so a grab never starts on one (read from the code, not exercised end to end).
- **2026-11-05, `81e711267`.** The topology item the note above called open is closed; the grab, volume and two-hand rules decided here are unchanged.
- **2026-11-10, `f6fcca7e8`.** **A socket swap releases grabs** (audit D11, `4a87ce14b`). HUD Reconnect and the new resume redial replace the socket without a Disconnected event, so the release-on-disconnect path never ran. `_connect_graph` (`graph_scene.gd:3022`) now calls `_release_grab` (`:164`) first, while the old socket can still carry `nodeDragEnd`. **Reconnect** (`backend_connection.gd`): the backoff resets on the first applied position frame (`_on_client_stream_live` `:446`), with 20% jitter; `resume` (`:187`) redials a down connection at once. The client pings and has a 10 s read deadline (`transport.rs`, `liveness.rs`).
- **2026-12-21, `ed35652a5`.** Grabbing is unchanged, except that the hand that has just clicked the radial menu cannot grab until its trigger is released, which keeps decision 5 (the radial pointer does not grab).
- **2026-12-23, `3cfb03d1c`.** Item 3: a grab starts only on the rising edge of a press. A press on empty space, a panel or an agent that later sweeps over a node grabs nothing. Item 3: the grab tube is the volume's node radius plus 2 cm, instead of a fixed 5 cm. At the largest radius the two are equal. Item 3: an agent nearer than the node keeps the press, also when only the tube catches the node. Item 5: a node is hovered with the trigger untouched, in any drawn volume including Codescape, and without a haptic tick. The tick under a squeezed trigger is as before. Item 7, F2: the volume comes from the index of the hit (`XrInteraction.hit_index`), not from a search by id, because two connections may use one id for different nodes (GUT `test_hover_on_codescape_is_not_credited_to_a_visionclaw_node_with_the_same_id`).
- **2026-12-24, `1c09c7041`.** `graph_scene.gd`: item 3's grab tube and the cone of the press are one rule now, the node's radius plus 2 cm or 1.5 degrees where that is more, so the drag takes the node the press selected. A hold also ends when the headset is taken off, and outlives 0.15 s of lost tracking. Which volumes serve a drag, one node per hand, and what is sent for a drag are untouched.
- **2026-12-24, `d7320614c`.** `connection_volume_source.gd` changes a comment. In `graph_scene.gd` a grab is as it was; a pin is now asked for in the node's menu and counts when the server acknowledges it, and a bare fist takes the panel within 8 cm of its face, not 10. A released node still rejoins the physics.
- **2026-12-24, `cc4cb2e7d`.** A drag names the page beside the number and keeps that page until the hand opens, and a drag that the server refuses or ends opens the hand. Which hand may hold what is as decided. With the connection down nothing can be taken.
- **2026-12-25, `9ab044389`.** A drag, a pin and an unpin name the page (ADR-2169, item 13), and a refused drag lets go. Either hand still grabs in any VisionClaw volume; `test_layout_messages.gd` reads what the client sends.
- **2026-12-25, `3f1100cc0`.** A node in hand stays as far off as it was caught; one caught beyond 6 m used to leap to 6 m. Rays reach as far as the room is wide. Which hand, which volumes and what is sent are untouched. A flight takes a held node along as before, only faster in a wide room.
- **2026-12-31, `408248731`.** `graph_scene.gd`: selecting a node, or letting it go, tells the page Find > Questions which page it stands for (ADR-2282, point 9). A press selects as before; which hand may hold what, and what a drag sends, are untouched.

**Earlier wording.** This entry replaced 67 sections on 2026-12-26; 47 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md`; a pointer elsewhere in this record to a re-verification means that text.
