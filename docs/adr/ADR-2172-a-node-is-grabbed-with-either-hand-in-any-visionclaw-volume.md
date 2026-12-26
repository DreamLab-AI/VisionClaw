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
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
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
   - **F7.** The hand-local catch offset (lateral x / y, depth) is stored at grab and applied by the drive, so a node caught up to 5 cm off the aim axis no longer snaps onto it. The breathe comment states the true trough: albedo and alpha are both scaled, so at depth 0.8 the trough is (1 - 0.8)^2 = 0.04 of peak (the owner approved that depth; decision 8 has since changed it).
8. **The breathe is slight** (changed 2026-12-24). `breathe_period` 36 s (divides 3600 exactly), and the swell scales albedo as well as alpha, whole-edge, with nothing travelling. `breathe_depth` is 0.25, so a link keeps at least 56 % of its strength, and 0 under Reduced motion, which is the default. It was 0.8, on under reduced motion too: links fell to 4 % every 36 s, and to somebody studying the graph, or in a picture taken then, links that are there looked as if they were not. The far ribbons copy both values through `NodeLod.EDGE_FLOW_PARAMS`.

## Consequences
- Both hands can rearrange nodes in the Ontology volume and in a room. Two simultaneous server pins stress the GPU force kernel in a way a single drag did not; this has not been run live.
- The server pins a node at drag-end today. Until stream GS's release-unpin lands, a released node stays pinned server-side and the client no longer lists it for Unpin All. Since R15 F3 the connection's `close()` no longer sends a `nodeUnpin` for dragged nodes either, so before GS lands the client has no way at all to release a dragged node. The two changes must merge together.
- A press that claimed nothing and points into a portal's node from inside a room grabs nothing.
- `spatial_environment.gd`'s focus marker follows the first held node, in that node's volume frame; with two nodes held only one carries the marker.
- The gdext gains `hunt_grabs`; a stale `.so` degrades to a single-node echo.

## Verification
- Evidence class `source+test`, headless only: `tests/unit/test_grab_client.gd` (28 tests) covers the gate, the per-hand state, release of one hand keeping the other, refusal of a node held by the other hand, drag frames per volume with each Content transform (including a scaled room), the Codescape refusal sending nothing, the portal refusal, release on entering a room, the two-hand gesture staying off, no pin recorded on release, the hunt echo for two nodes, no jump on grab with the real client and real packed slots (both volumes, both hands, and a scaled entered room), the labels and focus marker following the node's own volume, and the breathe parameters; and for the R15 fixes a probe-shaped test (a hand held 0.4 m beyond the +X face for 90 frames: the drag target stays bounded and the content scale stable), the exclusion set per volume, the merge's volume resolution and held-id filter, a 13k-candidate timing bench (loose bound 2.5 ms per hand; 8.1 ms before, 0.17 ms after on the HP), the ease lock, the link press with a node held, per-hand double-click, the off-axis catch and the true trough. `render_store::tests::hunt_grabs_*` and `binary_protocol::tests::render_aabb_ids_*` cover the Rust side. Updated existing tests: `test_volume_ux.gd`, `test_backend_switch.gd`, `test_node_lod.gd`, `test_backend_connection.gd` (a drag end records no pin), `test_connection_volume_source.gd`.
- Not verified: the headset (reach, depth, comfort), a live server with two simultaneous pins, the shader on a real renderer, 90 Hz inside an entered room with grabs.
- `implementation_status` stays `partial` and `activation_status` `inactive` until a headset session.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

Re-verified 2026-11-01 at `03ddc61e1` (viz/edge-tracking). `xr-client/rust/src/render_store.rs` gains seven edge/node coincidence tests, appended after the last test so no cited line moves, and `render_store_pack.rs` and `tests/node_lod.rs` re-transform the far-tier ribbons every frame instead of half per frame. Nothing this record decides changed. Evidence: `git diff 531df5ef7..838e06c13 -- xr-client/rust/src/render_store.rs xr-client/rust/src/render_store_pack.rs`; xr-client `cargo test` passes (486 library tests).

## Re-verification — 2026-11-01 (`0df96bc52`)

`render_store.rs` loses the dead `edge_frame` counter and `graph_scene.gd` gains a comment edit; the two-hand grab path (`hunt_grabs`, `_grab_id`) is untouched. `cargo test` (xr-client/rust): 610 passed, 0 failed.

## Re-verification — 2026-11-01 (`e99c16d31`)

`RenderStore::position_of`, the gdext `node_position` and `render_aabb_ids` now answer with the node's drawn position through the fold-aware resolver. Grab start reads them (`graph_scene.gd`, `node_position` at the grab, hover and select sites): the answer differs from before only for a node fully folded into a representative. Such a member is not drawn, so it cannot be hit by a ray, and search and proximity results already map it to its representative (`canonical_visible`), so a grab never starts on one (read from the code, not exercised end to end). The held-node pack path reads the raw slots through `hunt_grabs`, unchanged. Evidence: `cargo test` 618 passed, 0 failed; the full GUT suite (including `test_grab_client.gd`, 49 scripts, 0 failing).

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` changes `xr-client/rust/src/binary_protocol.rs` and `render_store.rs` only on the `0x23` agent-action ingest and agent records (state frames, pure `ingest_agent_actions`, fixture tests). Nothing this record decides is touched. The decision holds unchanged.

## Re-verification — 2026-11-01 at ef021a41d438d930559d9724006de56500388260

`ef021a41d` changes `xr-client/scripts/graph_scene.gd` for the agent done run (a `SpatialVolume` preload, two read-only volume helpers, one `set_scene_edge` call in `_update_agents`, comment text). No grab, hold or pick code is touched; the decision holds unchanged. A claim read from the diff, not exercised separately: the grab GUT tests are in the full suite, which passes as at the parent apart from the seven baseline `test_memory_search` failures.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `binary_protocol.rs` (a doc comment, one test), `render_store.rs` (`is_drawn`, the beam-source fallback removed) and `graph_scene.gd` (a doc comment). The grab path reads `position_of`, which is unchanged. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

Re-verified again at `69b16867d`: A later commit adds `is_drawn_in_slot` to `render_store.rs` and a `slots` argument to the `_tick_links` call in `graph_scene.gd`. The grab path reads `position_of`, which is unchanged. GUT on a fresh `.so`: 554 passed, 0 failed; `xr-client/rust` `cargo test`: 624 passed.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `69b16867d` are additive: `xr-client/scripts/graph_scene.gd`: the splat volume, built only when `XrPrefs.splat_scene()` is on (off by default) and kept out of VOLUME_BINDINGS, VOLUME_ORDER and GraphRoot. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 69b16867d..5c94c3cbd -- <governed path>`.

Re-verified 2026-11-05 at `858cf136f` for ADR-2178: `grab_volume_allowed` takes the merged space's guest: the ontology volume grabs while the splat stage is entered (ADR-2178); a hidden volume never does. `ac0d68913` does not touch the grab paths. GUT `test_grab_client.gd` passes on the HP rig at this commit.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path changes since the last stamp, all `6b811f7a1`: `graph_scene.gd` (topology change releases active grabs), `render_store.rs` (a test for the total 512-instance link budget; the pack itself is in `render_store_pack.rs`, outside this record's paths) and `binary_protocol.rs` (provenance fields and a type alias, no wire change). The topology item the note above called open is closed; the grab, volume and two-hand rules decided here are unchanged. **Claims otherwise unchanged; text amended above.**

Re-run: `git diff 858cf136f..81e711267 -- xr-client/scripts/graph_scene.gd xr-client/scripts/spatial_environment.gd xr-client/scripts/backend_connection.gd xr-client/scripts/connection_volume_source.gd xr-client/rust/src/render_store.rs xr-client/rust/src/binary_protocol.rs xr-client/materials/edge_flow_common.gdshaderinc xr-client/materials/edge_flow.tres`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `81e711267`:
- **ADR-2188 overview path.** `render_store.rs` and `binary_protocol.rs` gain the highlight byte, label ranking and edge-count helpers. `connection_volume_source.gd` sizes each volume's edge limit from its edge count (`OverviewLod.edge_draw_limit`) and reports dropped edges, replacing the fixed 20 000 `EDGE_CEILING`. `backend_connection.gd` gains `edge_count_for_mask` and `send_filter_update`. The headset filter only greys and never sends `server_remove`.
- **Comfort.** `spatial_environment.gd` persists the comfort choices.
- **HUD.** `graph_scene.gd` carries the HUD and overview wiring.

The grab model is untouched:
- `claim_blocks_drag` is `graph_scene.gd:313` and `grab_volume_allowed` is `:324`.
- `hunt_grabs` (`binary_protocol.rs:1974`) still pins each held node.
- `_merge_grab_candidates` is `graph_scene.gd:3764`.
- `send_drag_end` (`backend_connection.gd:299`) still records no pin.

**Decision unaffected; status stays `partial`/`inactive`.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff; GUT and the xr-client tests were not re-run for this stamp.

## Re-verification — 2026-11-10 (`f6fcca7e8`)

Governed-path changes since `7bd25427e` (slice 1 of the XR upgrade):
- **A socket swap releases grabs** (audit D11, `4a87ce14b`). HUD Reconnect and the new resume redial replace the socket without a Disconnected event, so the release-on-disconnect path never ran. `_connect_graph` (`graph_scene.gd:3022`) now calls `_release_grab` (`:164`) first, while the old socket can still carry `nodeDragEnd`. GUT: `test_a_reconnect_releases_held_grabs_on_the_old_socket_first`.
- **Reconnect** (`backend_connection.gd`): the backoff resets on the first applied position frame (`_on_client_stream_live` `:446`), with 20% jitter; `resume` (`:187`) redials a down connection at once. The client pings and has a 10 s read deadline (`transport.rs`, `liveness.rs`).
- **Quality toggle** (`set_quality_filter` `:300`; `render_store.rs:2560`; `binary_protocol.rs:1749`): greys locally at once, then sends `filter_update` as before, still never `server_remove`.
- `graph_scene.gd`: the dead edge re-rank is deleted; `render_store.rs` and `binary_protocol.rs` also carry `cargo fmt` (`05a057268`, layout only) and the clippy clean-up (`f3d5acc43`).

The grab model is untouched:
- `claim_blocks_drag` is `graph_scene.gd:311` and `grab_volume_allowed` is `:322`.
- `hunt_grabs` (`binary_protocol.rs:2045`) still pins each held node.
- `_merge_grab_candidates` is `graph_scene.gd:3771`.
- `send_drag_end` (`backend_connection.gd:348`) still records no pin.

**Decision unaffected; status stays `partial`/`inactive`.** Re-run: `git diff 7bd25427e..f6fcca7e8 -- <verified_paths>`; `f6fcca7e8` itself only corrects two `graph_scene.gd` comments (`_topo_ids` sizes the HUD's node readout, not a draw domain). Checked by reading that diff; `scripts/xr-gate.sh` passed at `f6fcca7e8` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff f6fcca7e8..b188b0397 -- xr-client/scripts/graph_scene.gd` removes the unused `GRAPH_REFIT_SETTLE_SEC` constant and rewrites one comment (fit lives in `spatial_volume.gd`). The grab path, the pinned-node refit exclusion (F1) and the cited `:311`, `:313`, `:3022`, `:3764`, `:3771` anchors are untouched in logic; anchors below `:58` read two lines lower than stated. Decision holds.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `b188b0397..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

Grabbing is unchanged, except that the hand that has just clicked the radial menu cannot grab until its trigger is released, which keeps decision 5 (the radial pointer does not grab). The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. Which hand may grab which node is untouched; the server now lets go of a node whose holder may no longer drag. Read only: no Godot binary was available to run the headset tests.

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

- `xr-client/rust/src/binary_protocol.rs`, `xr-client/rust/src/render_store.rs`: masked nearest-node query, drawn node scale, grey for community 0. `hunt_grabs` is untouched.
- `xr-client/scripts/connection_volume_source.gd`: a node radius per volume. The exclusion of held nodes from the fit is unchanged.
- `xr-client/scripts/graph_scene.gd`: see below.
- `xr-client/scripts/spatial_environment.gd`: the size of the focus bracket.

**The decision holds, with these details changed:**

- Item 3: a grab starts only on the rising edge of a press. A press on empty space, a panel or an agent that later sweeps over a node grabs nothing.
- Item 3: the grab tube is the volume's node radius plus 2 cm, instead of a fixed 5 cm. At the largest radius the two are equal.
- Item 3: an agent nearer than the node keeps the press, also when only the tube catches the node.
- Item 5: a node is hovered with the trigger untouched, in any drawn volume including Codescape, and without a haptic tick. The tick under a squeezed trigger is as before.
- Item 7, F2: the volume comes from the index of the hit (`XrInteraction.hit_index`), not from a search by id, because two connections may use one id for different nodes (GUT `test_hover_on_codescape_is_not_credited_to_a_visionclaw_node_with_the_same_id`).

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `xr-client/scripts/backend_connection.gd`: the quality toggle's `filter_update` leaves out `include_linked_pages`. The drag senders are untouched, and `send_drag_end` still records no pin.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `xr-client/scripts/backend_connection.gd`: only the quality toggle's `filter_update`, described above. The hold and release senders are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

Grabbing, holding and releasing are untouched. The changes are removed getters, the unused percentile box and comments.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the full `xr-gate.sh` passed with the change.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `xr-client/scripts/graph_scene.gd`: other people are drawn under a new unit-scale `PeersRoot`, this headset's head and hands are sent to the room, and the reason the server gives for ending presence is shown (ADR-2237). Grabbing, holding and releasing a node are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`graph_scene.gd`: bare hands now drive the controller nodes through a virtual tracker, a bare hand's pinch at nothing moves the user, and the address and key can come from the headset itself (ADR-2242). A bare hand grabs and releases through the same per-hand state, and a hand that is lost releases what it held. `binary_protocol.rs`, `render_store.rs`: `77358b7fc` removes functions and signals that nothing called. `backend_connection.gd` reads its HTTP override through `HeadsetConfig`. `spatial_environment.gd`: low-cost visuals now default on for Android; the focus marker is untouched. Which nodes may be grabbed, and what a release does, are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`graph_scene.gd`: the node grab itself is untouched. A bare fist now picks the panel up only at its face, so it no longer takes a two-hand squeeze from the graph; bare hands release what they hold when the headset takes the focus.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`binary_protocol.rs`: a failed dial now reports its reason (a new inbox item and the `connection_failed` signal). `backend_connection.gd`: its HTTP requests get the confirmed certificate, and a refused or questioned dial no longer retries quickly. `graph_scene.gd`: it asks for a server when there is none, changes server on request, waits for the wearer over a certificate, and turns and teleports with a right thumbstick. `spatial_environment.gd`: while the real room shows, the drawn floor is hidden and links are stronger; otherwise the values are as before. Grabbing is untouched; the stick does nothing while something is held.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`cb026c9ca`, review of ADR-2246)

`graph_scene.gd`: the right stick no longer acts while pointing at the panel or menu, Reconnect puts a dismissed certificate question again, and a refused room is retried once a minute. `backend_connection.gd`: its HTTP requests follow no redirect.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite under software GL (858 passed, 3 pending, of 861). No headset was used.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Bare hands (ADR-2242) and the shared room (ADR-2237) meet in `graph_scene.gd`. Hands grab through the same per-hand state as controllers, and the room does not take part in a grab.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite (806 passed on GitHub, on this commit). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`graph_scene.gd` reads the per-hand grab state to tell the room what is held, for VisionClaw volumes only, and never writes it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`graph_scene.gd` leaves unmarked a node of a type switched off on the HUD. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (876 passed, 3 pending, of 879). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`graph_scene.gd`, `render_store.rs` and `binary_protocol.rs` gain hold to talk and a search by name. The grab path is untouched: the voice control is the right stick's centre click, which grabs nothing.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`graph_scene.gd` tells hold to talk when hands and controllers change over, and nothing else changes there. `render_store.rs` and `binary_protocol.rs` gain that same on-screen question. The grab path is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Note — 2026-12-24: when a grab reaches the server (ADR-2263)

A trigger press still selects and takes up a node at once, but the drag is sent only after 0.3 s or 5 cm of movement, and not at all for a node another person holds. Items 4 and 7 gain more releases: Fit, Reset Layout, a box ease or room transition, a hidden type and a fold end a hold, as does a controller losing tracking.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`graph_scene.gd`: the drag is deferred and more events end a hold, as the note above records (ADR-2263). Routing, one node per hand and release are otherwise unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`graph_scene.gd`: item 3's grab tube and the cone of the press are one rule now, the node's radius plus 2 cm or 1.5 degrees where that is more, so the drag takes the node the press selected. A hold also ends when the headset is taken off, and outlives 0.15 s of lost tracking. Which volumes serve a drag, one node per hand, and what is sent for a drag are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

The comments that said a drag end pins a node are corrected in the direction of this record. `send_unpin`, which nothing called, is gone from `backend_connection.gd`; `release_pins` stays. `graph_scene.gd` lost a signal, a constant and a handler nothing used, charges the batched text's one draw call to the frame budget, and has two corrected comments. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`graph_scene.gd` hands Mute to the beat, voice and the panel, keeps it, and puts the selected node's name under the limit on a text's size near the wearer. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`graph_scene.gd` hands the aim rays to `held_view.gd`, counts selection marks and room marks in the frame budget, starts muted when the settings file is damaged, and looks for the camera in its own tree. The breathing is slight, as decision 8 now says (`edge_flow.tres`, `edge_flow_common.gdshaderinc`, `spatial_environment.gd`). `backend_connection.gd` lost `_pinned`, `pinned_ids` and `release_pins`, which nothing filled: decision 6 already says a release leaves no pin. `render_store.rs`: a comment and a test. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`graph_scene.gd` shows an agent that has been silent for a minute as silent (ADR-2266). Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`graph_scene.gd` adds `crowd_view.gd`, which draws the people's and agents' bodies, and gives the agents' badges room (ADR-2268). An agent drawn smaller is as much smaller to hit, so it takes fewer presses from the nodes behind it. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`binary_protocol.rs`: the payload key `blocked` of a `0x23` state frame is read (ADR-2266, decision 8). No byte of any frame's layout changes. `render_store.rs`: a blocked state and the wording of silence. `graph_scene.gd`: a blocked agent is amber, its badge and its Swarm row come first; the line in the view and hulls that are asked for count in the frame budget. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`graph_scene.gd`: the badges' places are looked for eight times a second instead of fifteen. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`graph_scene.gd` hands the budget's answer about hulls to `graph_parity.gd`, which follows it after a pause (ADR-2268, decision 13). `binary_protocol.rs`: the dictionary of a hull mesh says how many clusters there are. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`connection_volume_source.gd` changes a comment. In `graph_scene.gd` a grab is as it was; a pin is now asked for in the node's menu and counts when the server acknowledges it, and a bare fist takes the panel within 8 cm of its face, not 10. A released node still rejoins the physics.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_grab_client.gd` and `test_hand_safety.gd` pass.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

Titles are chosen in Rust, a fade changes the pack plan in place, and the 4 Hz chores take turns. Which node a hand takes, holding and letting go are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

A drag names the page beside the number and keeps that page until the hand opens, and a drag that the server refuses or ends opens the hand. Which hand may hold what is as decided. With the connection down nothing can be taken.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_grab_client.gd` and `test_hand_safety.gd` pass, and the Rust tests of what is sent, which catch a page left out or read anew. No headset.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

A drag, a pin and an unpin name the page (ADR-2169, item 13), and a refused drag lets go. Either hand still grabs in any VisionClaw volume; `test_layout_messages.gd` reads what the client sends.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`graph_scene.gd`: one line, which tells the texts when a memory route is shown; `binary_protocol.rs`: one test. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`graph_scene.gd`: both grips take the room one is in again (ADR-2166, item 5), and Fit view puts it back in the dark. A node in the hand still keeps the two-hand gesture from starting, and a grab in a turned and scaled room follows the hand (`test_grip_in_a_room.gd`).

## Re-verified 2026-12-25 (`21ba01c35`, both grips turn about the boxes)

`graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. A node in the hand still keeps the gesture from starting, and is let go in the same cases as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`graph_scene.gd`: the new Spoken replies switch reaches the voice control. Taking a node is untouched.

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

`graph_scene.gd`: a sensor that says "not worn" and never takes it back no longer keeps both grips off; both opened and closed again, seen and in focus, count as wearing it. Grabbing a node is untouched.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

A node in hand stays as far off as it was caught; one caught beyond 6 m used to leap to 6 m. Rays reach as far as the room is wide. Which hand, which volumes and what is sent are untouched. A flight takes a held node along as before, only faster in a wide room.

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

`graph_scene.gd`: the Spread, Spheres and distance buttons take step, range and default from the server's table; with LinLog on, Spread writes the scaling ratio. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`graph_scene.gd`: a press on Spread moves the stored numbers by a ratio and the opposite press restores them; Spheres writes nothing in a layout mode that brings its own. Grabbing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `graph_scene.gd`: one side reads step and range of the layout buttons from the server's table, the other passes on the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 20 clauses hold, 1 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

45 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Taking the headset off does not end a hold on a node; it ends the two-hand grip only (`graph_scene.gd:3889`). (VC-HEADSET-OFF-KEEPS-HOLD)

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
- D7 F7: the hand-local catch offset is stored at grab and applied by the drive; the breathe comment states the true trough (`graph_scene.gd:5102-5107`)
- D8 as changed 2026-12-24: period 36 s, depth 0.25, albedo and alpha both scaled, 0 under Reduced motion (the default), copied to the ribbons through EDGE_FLOW_PARAMS (`spatial_environment.gd:14`, `node_lod.gd:20-23`)
- 2026-11-05 note: a topology change releases grabs on that connection; links plus endpoint markers are capped at 512 instances (`graph_scene.gd`, `xr-client/rust/src/render_store_pack.rs:793`)
- 2026-11-10 note: a socket swap releases grabs first, on the old socket (`graph_scene.gd`, `test_grab_client.gd:756`)
- 2026-12-23 note: a grab starts only on the rising edge of a press; a nearer agent keeps the press; idle hover works in any drawn volume including Codescape (`graph_scene.gd`)
- 2026-12-24 note (ADR-2263): the drag is sent only after 0.3 s or 5 cm of movement, and not for a node another person holds (`graph_scene.gd:1059-1062`)
- 2026-12-24 note: Fit, Reset Layout, a box ease or room transition, a hidden type and a fold end a hold, as does lost tracking after 0.15 s (`graph_scene.gd:2582`)
- 2026-12-25 notes: a refused drag opens the hand; a node in hand keeps the depth it was caught at; nothing can be taken with the connection down (`graph_scene.gd:184-188`, `volume_picker.gd:79-89`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. Taking a node is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`graph_scene.gd` changed in teleporting, the words of refusals and the wiring for tasks, not in grabbing. The clauses hold, with the difference listed earlier.
