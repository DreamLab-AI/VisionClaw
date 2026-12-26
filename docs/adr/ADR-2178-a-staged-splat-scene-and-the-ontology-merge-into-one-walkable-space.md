---
id: ADR-2178
title: A staged splat scene and the ontology volume merge into one walkable space at viewer scale
date: 2026-11-05
decision_status: proposed
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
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

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path changes since the last stamp (`6b811f7a1`): `space_portals.gd` (`distance_to_box` returns world metres; the rearm margin is arrangement-scaled) and `graph_scene.gd` (a topology generation change releases active grabs). The splat manifest, loader, `splat_volume.gd`, `hud.gd` and `xr_prefs.gd` are unchanged, and the walk-through entry and splat-room rules this record decides do not depend on the rearm unit. **Decision unaffected.**

Re-run: `git diff 858cf136f..81e711267 -- crates/visionclaw-splat/src/manifest.rs xr-client/rust/src/splat_loader.rs xr-client/scripts/space_portals.gd xr-client/scripts/splat_volume.gd xr-client/scripts/graph_scene.gd xr-client/scripts/hud.gd xr-client/scripts/xr_prefs.gd`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `81e711267`:
- `crates/visionclaw-splat/src/manifest.rs` (`bd170e81a`, `cargo fmt --all`): wrapping only. `Stage { metres_per_unit, focus }` and its validation are unchanged.
- `graph_scene.gd`, `hud.gd` and `xr_prefs.gd`: the ADR-2188 overview path, the ADR-2189 HUD, and new preference keys.

The merged space is still reached from the Layout page's Splat Scene group. **Merge with Ontology** is `hud.gd:887-891` (in `_build_layout_page`, `:833`) and emits `splat_merge`. Its label shows the multiplier (`:2504`). The viewer-scale multiplier is still stored as `xr.merged_splat_scale` (`KEY_MERGED_SCALE`, `xr_prefs.gd:31`; getter and setter `:137-146`). **Decision unaffected; status stays `proposed`/`partial`/`staged`.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`f6fcca7e8`)

Governed-path changes since `7bd25427e`: `splat_loader.rs` (`cargo fmt` reflow and one test's `vec!` turned into an array; `05a057268`, `f3d5acc43`), `graph_scene.gd` (dead edge re-rank deleted, resume redial, grab release on a socket swap, local quality toggle, build stamp) and `hud.gd` (the build stamp in the Session header, `:1568`). No staged-scene or splat line appears in the diff (the only "merge" hits are the edge-expansion comment); the splat credits line is still `hud.gd:360-362`. **Decision unaffected.** Re-run: `git diff 7bd25427e..f6fcca7e8 -- <verified_paths>`; `f6fcca7e8` itself only corrects two `graph_scene.gd` comments (`_topo_ids` sizes the HUD's node readout, not a draw domain). Checked by reading that diff; `scripts/xr-gate.sh` passed at `f6fcca7e8` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff f6fcca7e8..b188b0397 -- xr-client/scripts/graph_scene.gd` removes the unused `GRAPH_REFIT_SETTLE_SEC` constant and rewrites one comment (the fit lives in `spatial_volume.gd`). The staged splat scene and the ontology merge this record decides are untouched. Decision holds.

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

- `xr-client/scripts/hud.gd` (`f8c55fa0f`): a pairing-code request and notice only (ADR-2233 note of 2026-12-21); the staged scene is untouched. Not run.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

The merged space is untouched. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. The staged splat scene is untouched. Read only: no Godot binary was available to run the headset tests.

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

- `xr-client/scripts/space_portals.gd`: `change_in_dark`, which reuses the existing dim and refuses while another transition runs.
- `xr-client/scripts/graph_scene.gd`: presses, hover, labels and teleport; the two-hand gesture is refused in an entered or changing room, and the merged space is one.
- `xr-client/scripts/hud.gd`: rail width, Key, Help and Pins text, and the case panel's growth. The Splat Scene group is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Placement, the guest volume and the viewer scale are unchanged, and scale still changes only through the HUD steps, now without a two-hand gesture that could override it.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`graph_scene.gd` changes in one comment only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `xr-client/scripts/graph_scene.gd`: other people are drawn under a new unit-scale `PeersRoot`, this headset's head and hands are sent to the room, and the reason the server gives for ending presence is shown (ADR-2237). Placement, the guest volume and the viewer scale are untouched. The scale is not shared: people in the room see each other at life size whatever scale each has chosen.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`graph_scene.gd`: bare hands now drive the controller nodes through a virtual tracker, a bare hand's pinch at nothing moves the user, and the address and key can come from the headset itself (ADR-2242). `hud.gd`: help text for hands. A hand's teleport moves the user's origin and no volume. Placement, the guest volume and the viewer scale are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`graph_scene.gd`, `hud.gd`: bare-hand guards and Help wording. The splat staging and the merged space are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`graph_scene.gd`: it asks for a server when there is none, changes server on request, waits for the wearer over a certificate, and turns and teleports with a right thumbstick. `hud.gd`: a Server… button and the server's name on the Connection page, a "See the room" switch on the Headset page, two Help rows for the thumbstick, and a way to put the connection panel over the pages. `xr_prefs.gd`: one key, `passthrough`, off by default. The splat and merged spaces are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`cb026c9ca`, review of ADR-2246)

`graph_scene.gd`: the right stick no longer acts while pointing at the panel or menu, Reconnect puts a dismissed certificate question again, and a refused room is retried once a minute.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite under software GL (858 passed, 3 pending, of 861). No headset was used.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Bare hands (ADR-2242) and the shared room (ADR-2237) meet in `graph_scene.gd`. Splat staging, placement and the viewer scale are untouched by both.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite (806 passed on GitHub, on this commit). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`graph_scene.gd` marks the nodes other people point at; `hud.gd` names the people at desks. The splat scene, the merge and its scale are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`graph_scene.gd` leaves unmarked a node of a type switched off on the HUD. The splat scene, the merge and its scale are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (876 passed, 3 pending, of 879). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`hud.gd`: the Headset page gains two voice buttons and a line of text, and the microphone badge serves two uses. `graph_scene.gd` gains the hooks of hold to talk. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`graph_scene.gd` tells hold to talk when hands and controllers change over, and nothing else changes there. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`graph_scene.gd`, `hud.gd`: a merged-space scale step lets go of a held node first (ADR-2263). Stage, merge and scale rules are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`graph_scene.gd`, `hud.gd`: node picking and the guards on decisions (ADR-2263). The merged space, its scale steps and its guest volume are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`graph_scene.gd` lost a signal, a constant and a handler nothing used, charges the batched text's one draw call to the frame budget, and has two corrected comments. `hud.gd` lost two variables that were written and never read. `splat_volume.gd` lost one unread variable. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`graph_scene.gd` hands Mute to the beat, voice and the panel, keeps it, and puts the selected node's name under the limit on a text's size near the wearer. `hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on. `xr_prefs.gd` gains one key. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`graph_scene.gd` hands the aim rays to `held_view.gd`, counts selection marks and room marks in the frame budget, starts muted when the settings file is damaged, and looks for the camera in its own tree. `hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. `xr_prefs.gd` gains the question whether the headset starts muted. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`graph_scene.gd` shows an agent that has been silent for a minute as silent (ADR-2266). `hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`graph_scene.gd` adds `crowd_view.gd`, which draws the people's and agents' bodies, and gives the agents' badges room (ADR-2268). `hud.gd`: one more row in the Key. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`graph_scene.gd`: a blocked agent is amber, its badge and its Swarm row come first; the line in the view and hulls that are asked for count in the frame budget. `xr_prefs.gd`: every write names the mute state and replaces the file whole; no other key changes. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`graph_scene.gd`: the badges' places are looked for eight times a second instead of fifteen. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`graph_scene.gd` hands the budget's answer about hulls to `graph_parity.gd`, which follows it after a pause (ADR-2268, decision 13). The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The switch, Enter, merge and scale of the scanned scene stand under Show › Boxes (`hud_show_pages.gd`), with the same actions and steps. `space_portals.gd` as in ADR-2166.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_splat_volume.gd` passes.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`graph_scene.gd`: titles are chosen in Rust, and the 4 Hz chores take turns. The splat scene and the walk are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

As in ADR-2166; the merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`graph_scene.gd`: refused drags and pins by page. `hud.gd`: the clock of a notice. `xr_prefs.gd`, from main: a file for each test run. The staged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`graph_scene.gd`: one line, which tells the texts when a memory route is shown. The staged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`space_portals.gd`, `graph_scene.gd`: both grips move, turn and scale this space too, and a step of the viewer scale keeps that. `hud.gd`: the words of a hint. Placement, the guest and the stored multiplier are untouched; item 3 is amended.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`21ba01c35`, both grips turn about the boxes)

`graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. `space_portals.gd`: another server clears what was done to this space, and one that is stood in goes back in the dark. Placement, the guest and the stored multiplier are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`graph_scene.gd`: the new Spoken replies switch reaches the voice control. `hud.gd`: one line that passes the state of the new Spoken replies switch to its page. `xr_prefs.gd`: one key for that switch. The merged space is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

The merge joins two changes checked before, each above. The scripts now differ from main only by the Spoken replies switch and its key.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`graph_scene.gd`: a sensor that says "not worn" and never takes it back no longer keeps both grips off; both opened and closed again, seen and in focus, count as wearing it. `hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. The staged scene is untouched.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

The scanned scene keeps its 6 m as a room of its own, and the merged space its life size: neither follows the new room setting. The panel gains a Room size row on Show › In view. In the merged space names, flight and teleports go by its width as it stands.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`graph_scene.gd` signs a write for the text of its body and sends that text. What this record decides is untouched.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`graph_scene.gd`: the Spread, Spheres and distance buttons take step, range and default from the server's table; with LinLog on, Spread writes the scaling ratio. `hud.gd` passes on whether the hierarchy's spheres act. The splat scene is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`graph_scene.gd`: a press on Spread moves the stored numbers by a ratio and the opposite press restores them; Spheres writes nothing in a layout mode that brings its own. The splat scene is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies. `graph_scene.gd`: one side reads step and range of the layout buttons from the server's table, the other passes on the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 9 clauses hold, 1 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

41 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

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

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. `hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. The merged space is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

A teleport now stays within the walls of an entered room (`within_walls` in `space_portals.gd`). In the merged space no room counts as entered, so nothing is limited there, as before. The clauses hold, with the difference listed earlier.
