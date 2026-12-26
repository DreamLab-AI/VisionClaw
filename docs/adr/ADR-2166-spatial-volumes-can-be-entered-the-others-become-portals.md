---
id: ADR-2166
title: Spatial volumes can be entered; the others become portals
date: 2026-10-31
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2158]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/scripts/space_portals.gd, xr-client/scripts/spatial_volume.gd, xr-client/scripts/emulated_volume.gd, xr-client/scripts/volume_arrangement.gd, xr-client/scripts/graph_scene.gd, xr-client/scripts/hud.gd, xr-client/scripts/hud_show_pages.gd, xr-client/scripts/xr_prefs.gd, xr-client/materials/portal_membrane.gdshader]
owner: jjohare
review_trigger: the first headset session with Enter used (stereo membranes, 90 Hz with an entered 6 m room, comfort of the dim); or XE merging FrameBudgetPass.set_volume_weights
repo: visionclaw
domain: XR-client
depends_on: [ADR-2158]
relates: [ADR-2159, ADR-2164]
evidence_class: source+test
acceptance_boundary: the layout, state, refusal, comfort and wiring logic is covered by unit tests; whether the membranes read as portals in stereo, whether a 6 m room holds 90 Hz on the VIVE, and whether the dim is comfortable are not established and are the acceptance gates for activation_status staged
---

# ADR-2166 — Spatial volumes can be entered; the others become portals

## External review note, 2026-11-02

The scale-relative rearm finding remains open at `e78210c4d`:
`space_portals.gd:617` compares world distance to fixed REARM_DISTANCE 0.3.
The [reconciliation](../reference/external-review-2026-11-02.md) distinguishes this source
finding from the unchanged stereo, comfort and headset activation gates.

**Update, 2026-11-05 (`6b811f7a1`):** the rearm finding is closed in source. `distance_to_box` now returns world metres (the per-axis scale of the box is applied to the local overshoot) and `update_walkthrough` compares it with `REARM_DISTANCE` scaled by the arrangement's largest axis scale, so a scaled room or ring no longer rearms at the wrong distance. The first paragraph is kept as the record at `e78210c4d`. Stereo, 90 Hz and comfort gates are unchanged and still open; `test_space_portals.gd` carries the new cases.

## Context
- The operator's request of 2026-10-31: "inspect and improve the visionclaw spatial containers to add the portal effects such that a user works in one space and can see into and move into the others".
- ADR-2158 puts three 1 m volumes on a ring about the user (E3). The user sees them all from outside; there is no way to work *inside* one and look at the others.
- `IMMERSIVE` is 1:1 scale (graph units as metres, hundreds of metres wide) and the native shim maps it straight onto the container's mode, so it cannot mean "entered".
- Compatibility multiview has a history of a blank second eye, so render-to-texture portals are off the table.

## Decision
1. **"Entered" is a new arrangement state, not `IMMERSIVE`.** `SpacePortals` (`xr-client/scripts/space_portals.gd`) enters volume X: X stays `BOUNDED`, gets the size of a room (a setting, 60 × 30 × 60 m by default, ADR-2271; a constant 6 × 3 × 6 m until 2026-12-25) through `set_runtime_bounds` (past the emulated 4 m clamp), is centred on the user's floor position with the box bottom at the floor, and its frame and handles are hidden (`portal_room`). The room cannot be moved or resized. E7 holds for it. `IMMERSIVE` and the shim's mapping are untouched.
2. **Portals are the other volumes' real boxes.** Every other visible, open volume moves onto a ring about the user, facing the user at eye height. The ring radius is the room's XZ half-diagonal + the largest portal's XZ half-diagonal + 0.3 m, so no portal box can meet the room box (a unit test checks this with a separating-axis test, `boxes_intersect`, itself checked against hand-worked cases, including a resized 4 m portal and swaps; portals are also checked against each other at the maximum count, because the step between neighbours shrinks below 50° from 8 portals on so the ring never wraps). "Seeing in" is looking at the portal's real content through a membrane. There is no `SubViewport`, second camera, stencil, or screen or depth sampling.
3. **Membrane.** `materials/portal_membrane.gdshader` is unshaded, `blend_add`, `depth_draw_never`, `cull_disabled`, depth test on. It draws a rim and soft edge glow from the quad's UV edge distance plus a fresnel term, so the static look (reduced motion, the default) reads as a portal. The rim pulses only when the `motion` uniform is 1 (reduced motion off). All membranes are one `MultiMesh`: one draw call. Per-instance colour carries the tint (knowledge, ontology, Codescape) and, in alpha, the focus highlight.
4. **Moving in.** Trigger, grip and two-hand bindings are unchanged. Entering is an explicit action on the focused volume: HUD Session **Enter** (`volume_enter:<id>`), which reads **Leave** (`volume_leave`) while that volume is entered. The radial menu is generic and has no volume section, so it gets nothing. Entering another volume while inside swaps (the room becomes a portal, the target the room). Walk-through is optional and off by default (`xr.portal_walkthrough` in `xr_prefs`): the head inside a portal box for 0.25 s enters it, and it re-arms only after the head has been 0.3 m outside every portal.
5. **Leaving restores the ring exactly.** The first enter snapshots the arrangement (its own transform, and per volume the transform, bounds, mode, slot and moved flag). Leave restores it. While entered, `bring_to_front` is refused for every caller, box grips are ignored, and Reset Layout leaves first.
   *Amended 2026-12-25 (the owner asked for it back):* both grips, or two fists, move, turn and scale the entered room and its portals as they do the ring, but not while the view is dark for a change. Grips held through such a change, or through the headset losing focus or being taken off, must open before they take anything again. Each space keeps what was done to it for the session or until another server is used, about the floor point and heading of the next enter, and none of it reaches the ring. **Fit view** puts the room back to its own size and place, in the dark. Only the wearer's own view turns: other people stay life-size where they physically stand (ADR-2237). To show somebody at their place in the graph at any size would take their space's id and a scale on the wire, a rule for how a person looks to somebody in another space, and changes to ADR-2237 and Invariant 11 of `docs/XR-client.md`.
6. **Transitions.** Reduced motion on (the comfort default): one dim over the whole view (a black quad 0.2 m in front of the camera, 0.12 s), an instant snap while dark (the room's content fit is snapped too, so it does not grow in), then the dim back. Nothing around the user moves or scales while visible. That includes a portal being hidden, shown or resized while entered (the ring is re-laid in the dark) and the room going offline, hidden or closed (the space ends in the dark, from any phase of a dim in progress). Reduced motion off: Enter from the ring and a portal re-layout ease the boxes over 0.5 s through `VolumeArrangement.ease_volume_to` (smoothstep). **Leave and swap always take the dim path, in either setting**, because they shrink a room's content and E7 forbids an eased shrink (a shrink is immediate); an eased Leave would have cut the content to a sixth in one frame with the 1 m frame back around the user. An arrangement carrying a two-hand transform takes the dim path in both directions, because easing it would visibly rescale the world. Only Reset Layout leaves instantly. The flag is read from `visual_comfort_changed` via `_refresh_reduced_motion`.
7. **Refusals** return false and change nothing: the native container arm active or chosen but not started; the target unknown, closed, hidden or offline; the target already entered; a transition in flight. A room that is hidden, closed or offline while entered ends the space through the dim.
8. **The ring stays the default.** Portal mode is opt-in per action. E3's E7–E9 and the 90 Hz three-volume baseline are defined on the ring. E9 is unchanged: a Codescape `nodeDrag` is still refused locally (`claim_blocks_drag`, `BackendCaps.DRAG`), in portal mode too.
9. **Budget hook (stream XE).** On enter `graph_scene.gd` calls `FrameBudgetPass.set_volume_weights({entered: 1.0, others: 0.15})`; on leave all weights are 1.0. The call is guarded by `has_method`, so the branch works before and after the method exists.

## Consequences
- A user can work in one volume at room scale and see the others as real boxes on a ring. The ring layout, the shim, and the trigger/grip/two-hand bindings are unchanged.
- Portals are small: at 1 m boxes the ring is about 5.3 m out, so their detail reads at that distance only through the fit's content scale. Scaling a portal up is a follow-up, not decided here. (ADR-2271 does it for rooms wider than 6 m.)
- Two-hand moves of the arrangement while entered move room and portals together, and leaving discards them (the snapshot restores the arrangement transform).
- The shader has not been compiled by a real renderer in this change, and the 6 m room's draw cost (the fit grows content to fill it, so the near caps matter) is unmeasured. XE's weights are what keep the portals from taking budget.
- `spatial_volume.gd` gains `portal_room`, `set_portal_room` and `snap_fit`; `volume_arrangement.gd` gains `snapshot`, `restore`, `ease_volume_to` and `layout_locked`; `xr_prefs.gd` gains `portal_walkthrough`.

## Verification
- Evidence class: `source+test`, and the tests are headless GUT only (Godot 4.6.1 and 4.8-dev5, dummy renderer): no stereo render, no headset run, no fill-rate measurement, and the shader has not been compiled on a real renderer. `tests/unit/test_space_portals.gd` (48 tests) covers enter, leave and swap state; exact restore of slots, moved flags, bounds, modes and the arrangement transform; the ring invariant against an oblique-box separating-axis test (`boxes_intersect`, checked against hand-worked cases and by mutation) for portal against room and portal against portal at the maximum count; E7 for the room on every frame; each refusal (native, closed, hidden, offline, unknown, already entered, mid-transition) asserting nothing changed; walk-through dwell and hysteresis; no visible motion in reduced motion, including room loss and portal re-layout, and an eased ≤ 0.5 s move otherwise, with Leave and swap dimming in both; a Front ease in flight restored to its target; walk-through using the origin's floor; the grip guard during the dim back; one MultiMesh and one draw call; the shader free of screen and depth sampling; the budget hook; Codescape drag refused while Codescape is entered.
- Not verified: stereo rendering, the headset, fill rate, shader compilation on a real renderer, and the comfort of the dim. `implementation_status` stays `partial` and `activation_status` `inactive` until a headset session.
- `verified_commit` is the last code commit on the branch `xr/portals` (`f1edf742d`, after the R10 review fixes; first stamped at `e49db1836`); after the merge, re-stamp it to the merge commit if the governed paths moved.

Re-stamped to `8e92c5d5c` (2026-10-31, ADR-2167, the visual extras; merge of `main` at `dd09f66e7` into `xr/eye-candy`). Re-run: `git diff --stat f1edf742d8db725b610212e5e7097587f3c4dd4a 8e92c5d5c552164a9190424ef0cf637edc455455 -- xr-client/scripts/space_portals.gd xr-client/scripts/spatial_volume.gd xr-client/scripts/emulated_volume.gd xr-client/scripts/volume_arrangement.gd xr-client/scripts/graph_scene.gd xr-client/scripts/hud.gd xr-client/scripts/xr_prefs.gd xr-client/materials/portal_membrane.gdshader` gives only `xr-client/scripts/emulated_volume.gd | 106 ++++` (+102/-4). The change is the frame's build and material, not this record's decision: the frame can be a ribbon quad mesh instead of 1 px lines (`EmulatedVolume.set_ribbon_frames`, one call a frame either way), and `set_frame_hidden(bool)` is a second hide hook. `_on_state_changed` keeps `portal_room` in both `frame.visible` and `live`: `frame.visible = visible_state and bounded and not portal_room and not _frame_hidden`, so an entered room still shows no frame and no handles. **The review trigger "XE merging `FrameBudgetPass.set_volume_weights`" is met:** the method, its Rust split (`split_near_caps_weighted`, empty or equal weights identical to the unweighted split, `GEM_MIN` floor kept, NaN and negatives weigh 0) and their tests are in this merge (ADR-2167); the `has_method` guard in `graph_scene.gd` now takes the weighted path. GUT on the merged tree on the HP: `test_space_portals.gd` and every other script pass, 489 of 492 (3 pending), 48/48 scripts, no parse errors, on 4.6.1 and 4.8-beta2. Headless only for the portal tests, as before; stereo, fill rate and the headset are not re-asserted. The decision holds.

Re-stamped to `a4c07caed` (2026-10-31, ADR-2167 review fixes R11; first stamped at `8e92c5d5c`). Re-run: `git diff --stat 8e92c5d5c552164a9190424ef0cf637edc455455 a4c07caed3f05bc170a0096fdde878ceebbd19c1 -- xr-client/scripts/space_portals.gd xr-client/scripts/spatial_volume.gd xr-client/scripts/emulated_volume.gd xr-client/scripts/volume_arrangement.gd xr-client/scripts/graph_scene.gd xr-client/scripts/hud.gd xr-client/scripts/xr_prefs.gd xr-client/materials/portal_membrane.gdshader` gives only `xr-client/scripts/graph_scene.gd | 4 ++++`. The four lines are in `_tick_frame_budget`: for every volume the scene now adds `v.overhead_draw_calls()` (the volume frame's own call and the handle markers') to the draw calls it hands the frame-budget pass, so the volume frames are counted at every extras tier. It changes no portal, entry or weight behaviour (`budget_weights`, `_on_portal_entered_changed` and `set_volume_weights` are as before; the doc line on `set_volume_weights` says 1.0 is the neutral weight). The decision holds. Note: at production density the portal weights are mostly inert (open owner decision recorded in ADR-2167), so this record's line 46, "XE's weights are what keep the portals from taking budget", holds at the 1k fixture only.

Note (2026-10-31, owner decision on ADR-2167 R11 F5): the portal weighting is left as it is. The `GEM_MIN` floor and the `drawn x weight` split are unchanged, so at production density (gem cap 35) the weights remain nearly inert, and the line in Consequences that XE's weights keep the portals from taking budget holds at the 1k fixture only. The extras allowance (ADR-2167, amended) takes at most two gems at production density and does not touch the split. No code in this record's `verified_paths` changed, so `verified_commit` stays.

## Re-verification — 2026-10-31 (`ecd78b6cb`)

Re-verified 2026-11-01 at `ecd78b6cb`: the only change to the governed path is `xr-client/scripts/hud.gd`, where `KEY_EDGE_FLOW` (the Key page swatch mirroring the graph's flow-edge colour) moves from cyan to gold and its label gains "breathes slowly". It changes no HUD panel palette, no tab, and nothing this record decides. Evidence: `git diff 8e92c5d5c..ecd78b6cb -- xr-client/scripts/hud.gd` (2 lines).

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). Changes since `a4c07caed`: `graph_scene.gd` now lets a node be grabbed in the entered volume and in the ring, never in a portal, releases held nodes when a space is entered, swapped or left, and refuses a grab during a transition (ADR-2172, which amends this record); `hud.gd` has a two-line edge-key edit. Enter, Leave, the ring, the membranes and the transitions are unchanged. The decision holds; its line 8 (E9) still holds for Codescape.

Re-verified 2026-11-01 at `232130a64` (xr/grab-client, ADR-2172 review fixes). The changes to `graph_scene.gd` since `484d9392f` extend the portal rules without changing them: `_grab_locked` also holds while an arrangement ease runs (the first entry from the ring eases with no dim, R15 F4), and while a node is held the HUD Front action, a link press and a box grip on the holding volume move no volume (F8). `space_portals.gd` and the room rules are untouched. The decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

Re-verified 2026-11-01 at `03ddc61e1` (viz/edge-tracking). The only change to `xr-client/scripts/graph_scene.gd` is one comment in `_physics_process` (the far ribbon tier is now re-transformed every frame, not half per frame). Nothing this record decides changed. Evidence: `git diff 531df5ef7..03ddc61e1 -- xr-client/scripts/graph_scene.gd` (2 lines).

## Re-verification — 2026-11-01 (`0df96bc52`)

`xr-client/scripts/graph_scene.gd` changes one comment above `_tick_links`. The enter/portal behaviour this record governs is untouched.

## Re-verification — 2026-11-01 (`e99c16d31`)

`xr-client/scripts/spatial_volume.gd` gained `content_to_world() -> Transform3D`, and `world_from_content(p)` now returns `content_to_world() * p`. A pure refactor: both run `_ensure_built()` and `_content_world()` exactly as before, so entering a volume and the portals are unchanged. The link layer reads the transform once per volume per frame. Evidence: the full GUT suite, 49 scripts, 536 tests, 0 failing; `tests/gut_guard.sh` exit 0.

## Re-verification — 2026-11-01 at ef021a41d438d930559d9724006de56500388260

`ef021a41d` adds the pure static `SpatialVolume.edge_radius(box, world_scale)` to `spatial_volume.gd` (half the box diagonal, used as the scene edge for a finished agent, ADR-2109 / ADR-2135) and, in `graph_scene.gd`, two helpers that read the knowledge volume's `bounds` and global scale and one call that passes them to the choreography. Nothing in entering a volume, the portal ring, `fit_scale`, `fit_into` or the fit ease changes; the helpers only read. The decision holds unchanged. Evidence: the full GUT suite, 50 scripts, 552 tests, 542 passing, 7 failing, the same seven `test_memory_search` failures as the parent commit in the same harness; `tests/gut_guard.sh` exit 0.

## Re-verification — 2026-10-31 (`633423357`)

Re-verified 2026-11-01 after the inscribed-sphere edge change: `git diff df3e2aca5..6334233576941af20879a2b3d3d00b30ecb3c231 -- xr-client/scripts/spatial_volume.gd` replaces half the box diagonal with half its smallest extent (owner decision); this record's claims about volume bounds and agent edge placement hold.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `xr-client/scripts/graph_scene.gd` changes one doc comment (`_overlay_box`). Portals and volume entry are untouched. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

Re-verified again at `69b16867d`: A later commit adds only a `slots` argument to the `_tick_links` call in `graph_scene.gd`. Portals and volume entry are untouched. GUT on a fresh `.so`: 554 passed, 0 failed; `xr-client/rust` `cargo test`: 624 passed.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `69b16867d` are additive: `xr-client/scripts/graph_scene.gd`: the splat volume, built only when `XrPrefs.splat_scene()` is on (off by default) and kept out of VOLUME_BINDINGS, VOLUME_ORDER and GraphRoot; `xr-client/scripts/hud.gd`: a credits line shown only when a splat scene sets one, and an Enter/Leave Splat Scene button hidden until one is loaded; `xr-client/scripts/xr_prefs.gd`: the `xr.splat_scene` pref and `XR_SPLATS` env switch. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 69b16867d..5c94c3cbd -- <governed path>`.

Re-verified 2026-11-05 at `858cf136f` for ADR-2178: ADR-2178 adds a second entered state (`enter_merged`, `set_merged_scale`, `_apply_merged`) beside `enter`; `enter` is refused while merged, `portal_ids` is empty while merged, and leave restores the ring from the same snapshot and shows the volumes the merge hid. Also reviewed `ac0d68913` on these paths: the HUD Splat toggle leaves an entered splat space before hiding it (`leave_volume_space`), consistent with this record. GUT on the HP rig at this commit: 609/609 (`test_space_portals.gd` includes the merged round trip).

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path changes since the last stamp, both `6b811f7a1`: `space_portals.gd` (`distance_to_box` returns world metres, rearm margin arrangement-scaled) and `graph_scene.gd` (topology generation change releases active grabs). The first resolves the open rearm-scale finding in the note above; the second does not touch portal layout, state or refusal logic. **Claims otherwise unchanged; text amended above.** Headless only; no stereo or headset evidence.

Re-run: `git diff 858cf136f..81e711267 -- xr-client/scripts/space_portals.gd xr-client/scripts/spatial_volume.gd xr-client/scripts/emulated_volume.gd xr-client/scripts/volume_arrangement.gd xr-client/scripts/graph_scene.gd xr-client/scripts/hud.gd xr-client/scripts/xr_prefs.gd xr-client/materials/portal_membrane.gdshader`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `81e711267`:
- `graph_scene.gd` and `hud.gd`: the ADR-2188 overview path, the ADR-2189 seven-section HUD, and the headset quality filter.
- `spatial_volume.gd`: `refit()` (`:156`) for the HUD Fit button.
- `xr_prefs.gd` (+72): numeric and flag keys for the label budget, text scale, dwell, haptics, comfort and colour mode.

The portal mechanics are untouched.
- The HUD **Enter**/**Leave** button is still on the Session page and still emits `volume_enter:<id>` / `volume_leave` (`hud.gd:1625-1636`, page `_build_session_page` `:1565`).
- The scene dispatches those actions at `graph_scene.gd:2305-2307`.
- The budget hook still calls `set_volume_weights(_portals.budget_weights())` behind `has_method` (`graph_scene.gd:1590-1591`), and `OTHER_WEIGHT := 0.15` is unchanged (`space_portals.gd:75`).
- `xr.portal_walkthrough` is still `KEY_WALKTHROUGH` (`xr_prefs.gd:25`, getter `:102`).

**Decision unaffected; status stays `partial`/`inactive`.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff; GUT was not re-run for this stamp.

## Re-verification — 2026-11-10 (`f6fcca7e8`)

Governed-path changes since `7bd25427e` (slice 1 of the XR upgrade):
- `graph_scene.gd`: the dead edge re-rank is deleted, resume redials a down connection, a socket swap releases grabs (`_connect_graph` `:3022`), the quality toggle greys locally, and the build stamp is shown (`_show_build_stamp` `:2235`).
- `hud.gd`: the Session header row carries the build stamp (`:1568`).

The portal mechanics are untouched.
- The HUD **Enter**/**Leave** button is still on the Session page and still emits `volume_enter:<id>` / `volume_leave` (`hud.gd:1649`).
- The scene dispatches those actions at `graph_scene.gd:2317-2319`.
- The budget hook still calls `set_volume_weights(_portals.budget_weights())` behind `has_method` (`graph_scene.gd:1564-1565`).

**Decision unaffected; status stays `partial`/`inactive`.** Re-run: `git diff 7bd25427e..f6fcca7e8 -- <verified_paths>`; `f6fcca7e8` itself only corrects two `graph_scene.gd` comments (`_topo_ids` sizes the HUD's node readout, not a draw domain). Checked by reading that diff; `scripts/xr-gate.sh` passed at `f6fcca7e8` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff f6fcca7e8..b188b0397 -- xr-client/scripts/graph_scene.gd` removes the unused `GRAPH_REFIT_SETTLE_SEC` constant and rewrites one comment to point at `spatial_volume.gd` (ADR-2158). `spatial_volume.gd` (`refit()` `:156`, the entry rules) is not in the diff. Citations to `graph_scene.gd` below `:58` read two lines lower than stated; no claim depends on them. Decision holds.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`xr-client/scripts/hud.gd` (and `scenes/HUD.tscn`) changed only in the intervention panel (`c908096d5`): an attribution notice label, a decide body carrying the outcome alone, and an outcome notice. Nothing this record governs is touched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `xr-client/scripts/hud.gd` changed only in the intervention panel: the notice now says decisions are signed by the human's own signer, the intent goes to `/api/broker/cases/{id}/signer-decisions` with the action and the human's own reasoning, and the HUD polls and shows the signer states. Nothing this record governs is touched. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `xr-client/scripts/hud.gd` (`f8c55fa0f`): a pairing-code request and notice only (ADR-2233 note of 2026-12-21); volumes and portals are untouched. Not run.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

Entering, leaving and the portals are untouched. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. Entering volumes and portals is untouched. Read only: no Godot binary was available to run the headset tests.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `xr-client/scripts/graph_scene.gd`: a refused drag or pin shows the server's reason in the HUD, and a comment. Grabbing, portals and agent placement are unchanged.
- `xr-client/scripts/hud.gd`: Approve and Deny need a second press within six seconds (ADR-2033); the two buttons change their text while waiting. No tab, colour, layout or render setting changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`xr-client/scripts/graph_scene.gd`: `_auth_headers` no longer adds `X-Nostr-Pubkey` to the development fallback, since the server reads no such header. Nothing else in the file changes. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `xr-client/scripts/graph_scene.gd`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/scripts/space_portals.gd`: `change_in_dark` runs a caller's change at the dark point of the existing dim, and refuses while another transition runs.
- `xr-client/scripts/graph_scene.gd`: a reduced-motion teleport uses that dim; the two-hand gesture is refused in an entered or changing room; presses, hover and labels changed.
- `xr-client/scripts/hud.gd`: rail width, Key, Help and Pins text, and the case panel's growth. Enter and Leave are unchanged.

**The decision holds, with item 4 narrowed.** Item 4 says the two-hand binding is unchanged. It is now refused while a room is entered or changing, because it turned and scaled the room around the user; in the ring it works as before. That agrees with item 1, under which the room cannot be moved or resized. A grab still starts only in the entered volume.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`graph_scene.gd` changes in one comment only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `xr-client/scripts/graph_scene.gd`: other people are drawn under a new unit-scale `PeersRoot`, this headset's head and hands are sent to the room, and the reason the server gives for ending presence is shown (ADR-2237). Entering a volume and the portals are untouched. They move the volumes and not the person's origin, so entering does not move anyone in the shared room.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`graph_scene.gd`: bare hands now drive the controller nodes through a virtual tracker, a bare hand's pinch at nothing moves the user, and the address and key can come from the headset itself (ADR-2242). `hud.gd`: help text for hands. Trigger, grip and two-hand bindings are unchanged for controllers, and hands enter through the same code. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`graph_scene.gd`, `hud.gd`: a bare hand's teleport and turn now cancel a node-teleport glide and are refused near the panel, with the menu open or with the hand at rest. The teleport is still dimmed, and the refusal of two-hand turn and scale in an entered or changing room is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`graph_scene.gd`: it asks for a server when there is none, changes server on request, waits for the wearer over a certificate, and turns and teleports with a right thumbstick. `hud.gd`: a Server… button and the server's name on the Connection page, a "See the room" switch on the Headset page, two Help rows for the thumbstick, and a way to put the connection panel over the pages. `xr_prefs.gd`: one key, `passthrough`, off by default. Entering, leaving and portals are untouched; the stick's teleport moves the origin as a hand's does.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`cb026c9ca`, review of ADR-2246)

`graph_scene.gd`: the right stick no longer acts while pointing at the panel or menu, Reconnect puts a dismissed certificate question again, and a refused room is retried once a minute.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite under software GL (858 passed, 3 pending, of 861). No headset was used.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Bare hands (ADR-2242) and the shared room (ADR-2237) meet in `graph_scene.gd`. Entering, leaving and the portals are untouched by both.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite (806 passed on GitHub, on this commit). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`graph_scene.gd` marks the nodes other people point at, through each volume's drawn transform, so the marks go where a portal goes; the dim of a transition covers them. `hud.gd` names the people at desks. Entering and leaving are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`graph_scene.gd` leaves unmarked a node of a type switched off on the HUD. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (876 passed, 3 pending, of 879). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`hud.gd`: the Headset page gains two voice buttons and a line of text, and the microphone badge serves two uses. `graph_scene.gd`: a spoken command can change the volume in use through the existing calls. Entering and leaving a volume are not spoken commands and are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`graph_scene.gd` tells hold to talk when hands and controllers change over, and nothing else changes there. The volumes and portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`graph_scene.gd`, `hud.gd`: a held node is let go before Reset Layout or a box ease, and bring-to-front is instant under Reduce motion (ADR-2263). Enter, Leave, the ring and the portals are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`graph_scene.gd`, `hud.gd`: in an entered room its own nodes are picked before those of a portal, as they are for dragging, and no decision counts while a room is changing. Entering, leaving, the ring and the membrane are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`graph_scene.gd` lost a signal, a constant and a handler nothing used, charges the batched text's one draw call to the frame budget, and has two corrected comments. `hud.gd` lost two variables that were written and never read. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`graph_scene.gd` hands Mute to the beat, voice and the panel, keeps it, and puts the selected node's name under the limit on a text's size near the wearer. `hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on. `xr_prefs.gd` gains one key. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`graph_scene.gd` hands the aim rays to `held_view.gd`, counts selection marks and room marks in the frame budget, starts muted when the settings file is damaged, and looks for the camera in its own tree. `hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. `xr_prefs.gd` gains the question whether the headset starts muted. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`graph_scene.gd` shows an agent that has been silent for a minute as silent (ADR-2266). `hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`graph_scene.gd` adds `crowd_view.gd`, which draws the people's and agents' bodies, and gives the agents' badges room (ADR-2268). `hud.gd`: one more row in the Key. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`graph_scene.gd`: a blocked agent is amber, its badge and its Swarm row come first; the line in the view and hulls that are asked for count in the frame budget. `xr_prefs.gd`: every write names the mute state and replaces the file whole; no other key changes. Rooms and portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`graph_scene.gd`: the badges' places are looked for eight times a second instead of fifteen. Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`graph_scene.gd` hands the budget's answer about hulls to `graph_parity.gd`, which follows it after a pause (ADR-2268, decision 13). Entering, leaving and the portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

Enter and Leave stand in each box's row under Show › Boxes (`hud_show_pages.gd`). `space_portals.gd`: `leave` takes something to do in the same dark moment, which Back uses (`back_history.gd`), so nothing moves in the light. `xr_prefs.gd` changes how Mute is read at the start: a sound file that never mentions it is not muted, and a write no longer adds it; the file is still replaced whole.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_back.gd` holds the darkness.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`graph_scene.gd`: titles are chosen in Rust, and the 4 Hz chores take turns. Entering a volume, portals and what is visible are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`graph_scene.gd`: only the handling of a refused drag or pin. `xr_prefs.gd`: under test the settings are kept in a folder of that run, and what a killed run left is removed after a day; the file a wearer has is read and written as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`graph_scene.gd`: a refused drag opens the hand, and pins follow their page. `hud.gd`: the clock of a notice. `xr_prefs.gd`, from main: each test run has a file of its own. How a volume is entered is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`graph_scene.gd`: one line, which tells the texts when a memory route is shown. How a volume is entered is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`space_portals.gd`: each space keeps what both hands did to it (`remember_by_hand`). `graph_scene.gd`: both grips take the room one is in again (ADR-2166, item 5), and Fit view puts it back in the dark. `hud.gd`: the words of its hint. The refusal noted on 2026-12-23 is withdrawn; item 5 says what holds now. One grip still moves no box in a room, and leaving still restores the ring exactly.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`21ba01c35`, both grips turn about the boxes)

`graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. `space_portals.gd`: what was done to each space is cleared for another server (`forget_by_hand`), and the dim a leave uses is shared with it. Item 5 says so.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`graph_scene.gd`: the new Spoken replies switch reaches the voice control. `hud.gd`: one line that passes the state of the new Spoken replies switch to its page. `xr_prefs.gd`: one key for that switch. Boxes, rooms and portals are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

The merge joins two changes checked before, each above. The scripts now differ from main only by the Spoken replies switch and its key.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`graph_scene.gd`: a sensor that says "not worn" and never takes it back no longer keeps both grips off; both opened and closed again, seen and in focus, count as wearing it. That squeeze itself takes nothing. `hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. Entering, leaving and the portals are untouched.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

Decision 1 as amended above: the room's size is a setting (ADR-2271), no longer 6 × 3 × 6 m for everybody. Portals, rays and both grips follow it. Entering, leaving and the portals' meaning are as decided. In an entered room names, flight, teleports and the veil follow its size too.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`graph_scene.gd` signs a write for the text of its body and sends that text. What this record decides is untouched.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`graph_scene.gd`: the Spread, Spheres and distance buttons take step, range and default from the server's table; with LinLog on, Spread writes the scaling ratio. `hud.gd` passes on whether the hierarchy's spheres act. Entering a volume is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`graph_scene.gd`: a press on Spread moves the stored numbers by a ratio and the opposite press restores them; Spheres writes nothing in a layout mode that brings its own. Entering a volume is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies. `graph_scene.gd`: one side reads step and range of the layout buttons from the server's table, the other passes on the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 20 clauses hold, 3 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

40 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A room higher than 3 m does not have its bottom at the floor: its middle is never above 1.5 m, so the 60 m room reaches 13.5 m below it. (VC-RECORDS-PROPOSED-BUT-BUILT)
- Rooms wider than 6 m open in the dark also with motion allowed. (VC-RECORDS-PROPOSED-BUT-BUILT)
- A change of the room's width drops what the grips did. All three come from ADR-2271, still proposed. (VC-RECORDS-PROPOSED-BUT-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1a. 'Entered' is a separate SpacePortals state, not IMMERSIVE. The volume stays BOUNDED and gets room bounds through set_runtime_bounds (60 x 30 x 60 m by default, a setting under ADR-2271), past the … (`xr-client/scripts/space_portals.gd:301-342`, `emulated_volume.gd:21`)
- 1c. The room's frame and handles are hidden. (`xr-client/scripts/emulated_volume.gd:59-69`)
- 1e. E7 holds for the room; IMMERSIVE and the shim's mapping are untouched. (`spatial_volume.gd`, `native_container_shim.gd:55-69`)
- 2a. Every other visible, open volume moves to a ring about the user, facing them at eye height; radius = room half-diagonal + largest portal half-diagonal + 0.3 m. (`space_portals.gd`)
- 2b. No portal box can meet the room box or another portal, up to the maximum count (separating-axis test). (`space_portals.gd`, `test_space_portals.gd:209`)
- 2c. No SubViewport, second camera, stencil, or screen or depth sampling for portals. (`portal_membrane.gdshader`)
- 3. Membrane: unshaded, blend_add, depth_draw_never, cull_disabled, depth test on; rim, edge glow and fresnel; pulse only when motion = 1; one MultiMesh; tint in rgb and focus in alpha. (`xr-client/materials/portal_membrane.gdshader`, `space_portals.gd`)
- 4a. Entering is an explicit HUD action, volume_enter:<id>, which reads Leave (volume_leave) while entered; entering another volume swaps; the radial menu has no volume entry. (`hud_show_pages.gd:124-125`, `graph_scene.gd:2957-2960`)
- 4c. Trigger, grip and two-hand bindings are unchanged. (`graph_scene.gd`)
- 4d. Walk-through is off by default (xr.portal_walkthrough); 0.25 s dwell; re-arms after 0.3 m outside every portal (scaled by the arrangement since 2026-11-05). (`xr_prefs.gd:23`, `space_portals.gd`)
- 5a. The first enter snapshots the arrangement and Leave restores it exactly (arrangement transform and, per volume, transform, bounds, mode, slot, moved flag). (`volume_arrangement.gd`, `space_portals.gd`)
- 5b. While entered, bring_to_front is refused for every caller, box grips are ignored, and Reset Layout leaves first. (`volume_arrangement.gd:208-211`, `graph_scene.gd`)
- 5c. (2026-12-25) Both grips move, turn and scale the room and its portals, but not while the view is dark for a change; grips held through a change, loss of focus or taking the headset off must open … (`graph_scene.gd:4579-4620`, `test_grip_in_a_room.gd`)
- 5e. (2026-12-25) Only the wearer's own view turns; other people stay life-size where they stand. (`graph_scene.gd:4696`, `graph_scene.gd:1438-1439`)
- 6a. Reduced motion on: 0.12 s dim (black quad 0.2 m ahead), instant snap with content fit while dark, dim back; includes portal re-layout and the room going away, from any phase. (`space_portals.gd`)
- 6c. Leave and swap always dim; an arrangement carrying a two-hand transform dims; only Reset Layout leaves instantly. (`graph_scene.gd:911`)
- 6d. The reduced-motion flag is read through _refresh_reduced_motion. (`graph_scene.gd:5609-5616`)
- 7. Refusals return false and change nothing: native arm active or pending; unknown, closed, hidden or offline target; already entered; transition in flight. Room loss ends the space through the dim. (`space_portals.gd`, `graph_scene.gd:1848-1857`)
- 8. The ring stays the default, portal mode is opt-in, and Codescape drag is still refused locally in portal mode. (`backend_caps.gd`, `graph_scene.gd:362-383`)
- 9. Budget hook: weights 1.0 for the entered volume and 0.15 for the others, all 1.0 on leave, guarded by has_method. (`space_portals.gd`, `graph_scene.gd:1862-1868`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. `hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. Boxes, rooms and portals are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`space_portals.gd` gained `within_walls`, which only answers a question; `graph_scene.gd` and `hud.gd` changed elsewhere. Entering, leaving, the ring and its refusals are untouched. The clauses hold, with the differences listed earlier.
