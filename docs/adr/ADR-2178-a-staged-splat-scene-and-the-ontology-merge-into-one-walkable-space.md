---
id: ADR-2178
title: A staged splat scene and the ontology volume merge into one walkable space at viewer scale
date: 2026-11-05
decision_status: proposed
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 4082487311e0f248745d6ca2abf920b2fcc66eb9
verified_paths: [crates/visionclaw-splat/src/manifest.rs, xr-client/rust/src/splat_loader.rs, xr-client/scripts/space_portals.gd, xr-client/scripts/splat_volume.gd, xr-client/scripts/graph_scene.gd, xr-client/scripts/hud.gd, xr-client/scripts/hud_show_pages.gd, xr-client/scripts/xr_prefs.gd]
owner: jjohare
review_trigger: The first headset session in the merged space, a second staged asset, or any change to ADR-2170's placement or budget rules.
repo: visionclaw
domain: XR-client
evidence_class: source+test
acceptance_boundary: Rust unit tests (crate and gdext loader) in the agentbox container and headless GUT on the HP rig. No frame of the merged space has been judged in the headset; the default scale and the guest placement are measured from the capture, not from a person standing in it.
lineage: Amends ADR-2170 (its decision 2 placement rule and its reserved "1:1 metric view") and extends ADR-2166 (entered volume) with a second entered state; grabs follow ADR-2172.
---

# ADR-2178 — A staged splat scene and the ontology volume merge into one walkable space at viewer scale

## Context

ADR-2170 enters a splat scene as a 6 × 3 × 6 m room (ADR-2166) and reserves a 1:1 metric view for its own amendment. A trained capture of a place (the Sentinel hangar) only reads at the size it was captured: at room scale an 80 m hangar is a dolls' house. The owner wants one mode in which the splat scene is the space you stand and move in and the ontology graph hangs in it, between where you start and what the scene is about. Splat units are arbitrary (COLMAP), so the scale has to be measured per asset and tunable in the headset.

## Decision

1. **A stage per asset.** The manifest and the listing gain an optional `stage {metresPerUnit, focus}`. The asset is baked into its stage frame before decimation: the start is the floor point at the origin, +Y is up (levelled), the start faces −Z, and the focus is the point of interest in scene units. Validation: a positive finite scale, and the focus and the origin inside the bounds. Absent, the asset is only a bounded volume. The field is additive (`serde(default, skip_serializing_if)`); old clients ignore it.
2. **The merged space** is a second entered state of `SpacePortals`, toggled from the Layout page's Splat Scene group (**Merge with Ontology**, shown only for a staged scene):
   - the splat volume is the room, `BOUNDED`, with bounds = content extent × viewer scale, so the fit scale is exactly the viewer scale; it is placed so the stage start is the user's floor point and the stage −Z is the user's heading;
   - the ontology volume is the guest: a cube on the sight line from the eye to the focus, in plan between the user and the focus, centre at most 4 m from the start (the wand ray is 5 m), near face at least 1 m away, at least 0.3 m off the floor and at most 1.5 m above the eye, edge 1.2–3 m by distance; it keeps its own fit, has no membrane, and its nodes grab under ADR-2172;
   - every other volume is hidden and shown again on leave; there are no portals; the ring and bounds come back from the ADR-2166 snapshot;
   - entering, leaving and every scale change land in full dark (the room is tens of metres).
3. **Viewer scale** = `metresPerUnit` × a multiplier stepped by the HUD (0.25, 0.5, 0.71, 1, 1.41, 2), stored in `xr.merged_splat_scale`. A step re-scales about the user's floor point, so the scene point under the user stays under them. *Amended 2026-12-25:* both grips also turn, move and scale the space by hand (ADR-2166, item 5); that is on top of the multiplier, is not stored, is kept through a step, and goes with **Fit view**.
4. **Off by default**, as ADR-2170: the button appears only with the splat scene on (`XR_SPLATS=1` or the HUD toggle) and a staged asset loaded.

## Consequences

- **Amends ADR-2170 decision 2.** A graph box sits inside the splat box while merged. The entered splat stays the backdrop (`PRIORITY_ENTERED`), so opaque graph nodes are depth-correct against it, but the graph's transparent layers (edges, halos) draw over splat content that is nearer than they are. This is a named artefact of the merged space.
- The un-entered splat cap (tier 1) is lifted as for any entered room; the guest keeps a full budget weight.
- Locomotion (trackpad, 1.5 m/s) moves the user through the scene; nothing re-centres on them.
- A new asset must be baked into its stage frame and measured. The Sentinel stage: levelled 10.97° about X (the rig's up axis; both floor fits flat to within 1° afterwards), start at the panorama camera's floor point, focus the solar-array cluster at (0.06, 4.76, −12.02), 0.70 units of eye height → 2.25 m per unit at 1.6 m. Through `splat-transform` 3.10.3 the `-r`/`-t` actions act in the PlayCanvas frame (180° about Z from the PLY): X and Y rotations and X and Y translations take the opposite sign.

## Verification

- `cargo test -p visionclaw-splat --features cli`: 33 pass (stage round trip, listing pass-through, absent key, refusals).
- `cargo test --lib splat_loader` in `xr-client/rust`: 26 pass (a staged plan; a stageless server's listing).
- GUT on the HP rig (Godot 4.8-beta2, snapshot `~/mce-xr/vc-858cf136f`, gdext rebuilt there): 52 scripts, 609 tests, 608 pass on the first run. The one failure was `test_agent_edge_run.gd` reading `client/src/features/graph/utils/agentNudge.ts`, which the snapshot had not copied; with the file added that script passes 20/20. The guard saw no parse errors. New tests: `test_space_portals.gd` (room transform, guest placement, scale steps, enter/leave round trip, refusals, re-scale about the user), `test_splat_volume.gd` (stage from plan), `test_grab_client.gd` (the guest grabs).

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 9 clauses hold, 1 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Reset layout leaves the merged space in full view, without the dark (`space_portals.gd:550`). (VC-MENUS-PARTLY-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 1c. The asset is baked into its stage frame before decimation (origin start, +Y up, facing -Z)

**Holds**

- 1a. Manifest and listing gain an optional, additive stage {metresPerUnit, focus} (serde default, skip_serializing_if) (`crates/visionclaw-splat/src/manifest.rs:53-54`, `xr-client/rust/src/splat_loader.rs:116`)
- 1b. Validation: positive finite scale, focus and origin inside the bounds; absent means bounded volume only (`manifest.rs:247-262`, `splat_volume.gd:461-469`)
- 2a. Merged space is a second entered state of SpacePortals, toggled from the HUD, shown only for a staged scene (`space_portals.gd`, `graph_scene.gd`)
- 2b. The splat is the room: BOUNDED, bounds = content extent x viewer scale, start at the user's floor point, stage -Z along the heading (`space_portals.gd:209-218`, `spatial_volume.gd:107-112`)
- 2c. Guest cube on the sight line: centre at most 4 m out, near face at least 1 m, at least 0.3 m off the floor, at most 1.5 m above the eye, edge 1.2-3 m, own fit, no membrane, nodes grab (`space_portals.gd:92-99`, `graph_scene.gd:386-387`)
- 2d. Every other volume hidden and shown again on leave; no portals; ring and bounds restored from the snapshot (`space_portals.gd`, `test_space_portals.gd:1243`)
- 3a. Viewer scale = metresPerUnit x multiplier in {0.25, 0.5, 0.71, 1, 1.41, 2}, stored in xr.merged_splat_scale; a step re-scales about the user's floor point (`space_portals.gd:101`, `graph_scene.gd:2051-2062`)
- 3b. Amendment 2026-12-25: both grips also turn, move and scale the space, unstored, kept through a step, dropped by Fit view (`graph_scene.gd:4696-4698`, `space_portals.gd`)
- 4. Off by default: only with the splat scene on (XR_SPLATS=1 or the HUD toggle) and a staged asset loaded (`xr_prefs.gd:144-150`, `graph_scene.gd:1747`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** A teleport now stays within the walls of an entered room (`within_walls` in `space_portals.gd`). In the merged space no room counts as entered, so nothing is limited there, as before. The clauses hold, with the difference listed earlier.
- **`7e3f4b48e`, damaged cache and tier dim (read 2026-12-28).** `splat_loader.rs` and `splat_volume.gd` refuse a damaged cache file and dim before a smaller tier; the stage field and its checks are untouched. `graph_scene.gd`, `hud.gd` and `hud_show_pages.gd` change notices, the handling of a headset taken off and three control names, not the merge. `space_portals.gd` did not change. The clauses hold, with the difference listed earlier.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `graph_scene.gd`: one more switch on Layout › Arrange, written like the others there: Editor role, one request at a time, kept only when the server took it; `hud.gd`: shows the state of the new switch. The clauses hold as before.
- **`860f6c503`, one group of cores (read 2026-12-29).** `graph_scene.gd`: the scene keeps its main thread to one group of processor cores as it starts, and logs it (docs/XR-client.md, CPU gate); nothing else changed. The clauses hold as before.
- **`22ba0b208`, marks and a page under Find (read on 2026-12-29).** `graph_scene.gd` attaches the marks of an open co-analysis question (`candidate_mark.gd`, ADR-2282, proposed), and nothing else. `hud.gd` gains the Questions page under Find, which is there only where the server offers it (ADR-2282, proposed). Stage, merge, guest and viewer scale did not change. The clauses hold, with the difference listed earlier.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main adds the switch "Rest when settled" and its request; ours attaches the marks once, at the start. In `hud.gd` main adds `set_rest_state`, which shows a switch on Layout › Arrange; ours builds a page under Find, configures it with the card and hides its tab where the server has none. Neither touches stage, merge or guest. Nothing new for the clauses.
- **`39ae4268d`, merge of main `6a262f1b4` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main keeps the main thread to one group of processor cores as the scene starts; ours attaches the marks once, at the start, and has not changed since the line above. Neither touches stage, merge or guest. Nothing new for the clauses.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `graph_scene.gd`: the scene tells the page Find > Questions which room the wearer is in and what others there show, and passes on to the room the one question that the wearer chose to show; all of it on an event, none per frame. The staged scene and the merged space are untouched. Nothing new for the clauses.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `22ae8dbfa`.** The scale is not shared: people in the room see each other at life size whatever scale each has chosen.
- **2026-12-24, `5c73dea65`.** `graph_scene.gd`, `hud.gd`: a merged-space scale step lets go of a held node first (ADR-2263). Stage, merge and scale rules are unchanged.
- **2026-12-24, `d7320614c`.** The switch, Enter, merge and scale of the scanned scene stand under Show › Boxes (`hud_show_pages.gd`), with the same actions and steps. `space_portals.gd` as in ADR-2166.
- **2026-12-25, `c149ba9b8`.** `space_portals.gd`, `graph_scene.gd`: both grips move, turn and scale this space too, and a step of the viewer scale keeps that. `hud.gd`: the words of a hint. Placement, the guest and the stored multiplier are untouched; item 3 is amended.
- **2026-12-25, `21ba01c35`.** `graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. `space_portals.gd`: another server clears what was done to this space, and one that is stood in goes back in the dark. Placement, the guest and the stored multiplier are untouched.
- **2026-12-25, `3f1100cc0`.** The scanned scene keeps its 6 m as a room of its own, and the merged space its life size: neither follows the new room setting. The panel gains a Room size row on Show › In view. In the merged space names, flight and teleports go by its width as it stands.
- **2026-12-31, `408248731`.** `graph_scene.gd`: selecting a node, or letting it go, tells the page Find > Questions which page it stands for (ADR-2282, point 9). The merged space, its placement and its scale are untouched.

**Earlier wording.** This entry replaced 57 sections on 2026-12-26; 43 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md`; a pointer elsewhere in this record to a re-verification means that text.
