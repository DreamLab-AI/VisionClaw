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
verified_commit: 860f6c5038eb804b649ab3d7e2e63c4b477371b4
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 20 clauses hold, 3 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `space_portals.gd` gained `within_walls`, which only answers a question; `graph_scene.gd` and `hud.gd` changed elsewhere. Entering, leaving, the ring and its refusals are untouched. The clauses hold, with the differences listed earlier.
- **`7e3f4b48e`, a headset taken off, three control names (read 2026-12-28).** `graph_scene.gd`: a headset that is not worn takes no box grip or node, and taking it off releases what was held, which agrees with item 5 as amended. `hud_show_pages.gd` renames three controls and leaves Enter and Leave. `hud.gd` gains notices. `space_portals.gd` did not change. The clauses hold, with the differences listed earlier.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `graph_scene.gd`: one more switch on Layout › Arrange, written like the others there: Editor role, one request at a time, kept only when the server took it; `hud.gd`: shows the state of the new switch. The clauses hold as before.
- **`860f6c503`, one group of cores (read 2026-12-29).** `graph_scene.gd`: the scene keeps its main thread to one group of processor cores as it starts, and logs it (docs/XR-client.md, CPU gate); nothing else changed. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-31, `ecd78b6cb`.** Changes since `a4c07caed`: `graph_scene.gd` now lets a node be grabbed in the entered volume and in the ring, never in a portal, releases held nodes when a space is entered, swapped or left, and refuses a grab during a transition (ADR-2172, which amends this record); `hud.gd` has a two-line edge-key edit. The changes to `graph_scene.gd` since `484d9392f` extend the portal rules without changing them: `_grab_locked` also holds while an arrangement ease runs (the first entry from the ring eases with no dim, R15 F4), and while a node is held the HUD Front action, a link press and a box grip on the holding volume move no volume (F8). `space_portals.gd` and the room rules are untouched.
- **2026-11-04, `5c94c3cbd`.** Also reviewed `ac0d68913` on these paths: the HUD Splat toggle leaves an entered splat space before hiding it (`leave_volume_space`), consistent with this record. GUT on the HP rig at this commit: 609/609 (`test_space_portals.gd` includes the merged round trip).
- **2026-11-05, `81e711267`.** Governed-path changes since the last stamp, both `6b811f7a1`: `space_portals.gd` (`distance_to_box` returns world metres, rearm margin arrangement-scaled) and `graph_scene.gd` (topology generation change releases active grabs). The first resolves the open rearm-scale finding in the note above; the second does not touch portal layout, state or refusal logic. Headless only; no stereo or headset evidence.
- **2026-12-23, `3cfb03d1c`.** Item 4 says the two-hand binding is unchanged. It is now refused while a room is entered or changing, because it turned and scaled the room around the user; in the ring it works as before.
- **2026-12-24, `d7320614c`.** Enter and Leave stand in each box's row under Show › Boxes (`hud_show_pages.gd`). `space_portals.gd`: `leave` takes something to do in the same dark moment, which Back uses (`back_history.gd`), so nothing moves in the light. `xr_prefs.gd` changes how Mute is read at the start: a sound file that never mentions it is not muted, and a write no longer adds it; the file is still replaced whole.
- **2026-12-25, `c149ba9b8`.** `space_portals.gd`: each space keeps what both hands did to it (`remember_by_hand`). `graph_scene.gd`: both grips take the room one is in again (ADR-2166, item 5), and Fit view puts it back in the dark. `hud.gd`: the words of its hint. The refusal noted on 2026-12-23 is withdrawn; item 5 says what holds now. One grip still moves no box in a room, and leaving still restores the ring exactly.
- **2026-12-25, `21ba01c35`.** `graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. `space_portals.gd`: what was done to each space is cleared for another server (`forget_by_hand`), and the dim a leave uses is shared with it. Item 5 says so.
- **2026-12-25, `3f1100cc0`.** Decision 1 as amended above: the room's size is a setting (ADR-2271), no longer 6 × 3 × 6 m for everybody. Portals, rays and both grips follow it. Entering, leaving and the portals' meaning are as decided. In an entered room names, flight, teleports and the veil follow its size too.

**Earlier wording.** This entry replaced 65 sections on 2026-12-26; 42 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md`; a pointer elsewhere in this record to a re-verification means that text.
