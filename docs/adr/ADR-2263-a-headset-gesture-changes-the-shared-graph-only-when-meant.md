---
id: ADR-2263
title: A headset gesture changes the shared graph only when the wearer meant it
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2033, ADR-2172]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/scripts/graph_scene.gd, xr-client/scripts/hud.gd, xr-client/scripts/hud_decisions.gd, xr-client/scripts/xr_theme.gd, xr-client/rust/src/interaction.rs, xr-client/scenes/HUD.tscn, xr-client/scenes/RadialMenu.tscn]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first headset session with two people in one room; a change to the drag protocol
repo: visionclaw
domain: XR-client
depends_on: [ADR-2169, ADR-2172, ADR-2260]
relates: [ADR-2242]
evidence_class: source+test
acceptance_boundary: headless GUT drives the real scene with scripted controller trackers; it establishes what is and is not sent, which holds end and when a decision counts, not how 0.3 s, 5 cm, 2 degrees or the second press feel, nor how a Quest reports a controller it has lost
---

# ADR-2263 — A headset gesture changes the shared graph only when the wearer meant it

## Context
- Every trigger click on a node sent `nodeDragStart`: it pinned the node, applied the hold forces (ADR-2169) and moved it with the jitter of the hand, for everyone.
- Godot keeps `XRController3D.get_is_active` true after the pose is invalidated, so a lost controller went on pressing and holding at its last ray.
- A held node was carried across the graph when the boxes were refitted, reset or eased under the hand.
- A second person could take a node out of another's hand; one press on Reset Layout re-randomised everyone's graph.

## Decision
1. A controller without tracking data presses, grips, holds and points at nothing.
2. A press selects. The drag is sent after 0.3 s with the trigger in, or once the node has been carried 5 cm, or 2 degrees of the hand where that is more (beyond about 1.4 m): a trembling hand moves a far node further.
3. The headset does not take up a node the room says another person holds. It says who holds it. The wearer's own session at a desk is not another person.
4. A hold ends before anything but the hand moves or hides its node, and when the headset is taken off or the app pauses; node travel is refused while holding. Tracking may be lost for 0.15 s without ending it.
5. A control that changes the graph for everyone and cannot be undone takes two presses, 0.6 s to 6 s apart. That is longer than a double-click, and every early press starts the 0.6 s again, so no run of quick presses passes. The 0.6 s count from when the words "Press again" have been drawn for three frames (since 2026-12-25), not from the first press: a picture that stands still leaves nobody time to read them. Leaving the page, or a card opening over it, forgets the first.
6. Nothing in the graph covers what is to be read or pressed: the panel (and so the approval card), the node menu and the hand hint skip the depth test and draw over every node. They then write their own depth, and the wearer's hands and aim rays draw after them with the depth test on: a hand in front of the panel is seen in front of it.
7. Approve and Deny count only from a wearer who can read the card: 0.8 s after it opens, is uncovered or comes back from the reasoning keys; with the panel facing them within 45 degrees of where they look; with no node menu open and no room change running. The card says why a press did not count. A panel takes no press from behind. Reasoning belongs to the case it was written for.
8. Hovering, selecting, the node menu and dragging use one rule for the node under the ray (`reach` in `interaction.rs`): the one nearest the ray, within its own radius plus 2 cm, or 1.5 degrees where that is more.

## Consequences
- A panel drawn over a node that is physically nearer may be uncomfortable to fuse in stereo; only a headset can say. The panel also covers another person's avatar that passes in front of it: nobody can hide an approval card by standing before it.
- The panel and the node menu each cost two more draw calls, for the depth they write. The cost on a Quest is not measured.
- A click is now free of effect on the shared graph. A drag begins a fraction later, and a node on a moving graph may step back to the hand when it does.
- Item 3 is a courtesy of this client, not a lock: the server still takes the last write (ADR-2169), and the room's news lags by up to about a quarter of a second.
- A tracking dropout longer than 0.15 s drops the node; it stays where it was.
- Other shared controls (spread, hierarchy, flat, layout mode, forces, fold) still act on one press: they can be undone by pressing back.

## Verification
`xr-client/tests/unit/test_hand_safety.gd` and `test_press_ownership.gd`, headless GUT on Godot 4.8 beta 2; 21 faults planted in the guards: 20 were caught at once, and the one that was not has its own test now. A second review drove `test_decisions.gd`, `test_one_aim.gd` and `test_panel_order.gd` too and planted 30 more: 23 were caught, and the seven that were not have tests now that catch them. Before and after pictures of item 6 were rendered in software GL. No headset and no live server.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`graph_scene.gd` lost a signal, a constant and a handler nothing used, charges the batched text's one draw call to the frame budget, and has two corrected comments. `hud.gd` lost two variables that were written and never read. No gesture, hold or guard changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`graph_scene.gd` hands Mute to the beat, voice and the panel, keeps it, and puts the selected node's name under the limit on a text's size near the wearer. `hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on. No gesture and no second press changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`graph_scene.gd` hands the aim rays to `held_view.gd`, counts selection marks and room marks in the frame budget, starts muted when the settings file is damaged, and looks for the camera in its own tree. `hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. Hands and rays are still drawn after the panels with the depth test on. No gesture, hold or guard changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`graph_scene.gd` shows an agent that has been silent for a minute as silent (ADR-2266). `hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". No gesture, hold or guard changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`graph_scene.gd` adds `crowd_view.gd`, which draws the people's and agents' bodies, and gives the agents' badges room (ADR-2268). `hud.gd`: one more row in the Key. The guards are untouched; what a ray must hit gets smaller with a body near the wearer.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`graph_scene.gd`: a blocked agent is amber, its badge and its Swarm row come first; the line in the view and hulls that are asked for count in the frame budget. What a gesture may change is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`graph_scene.gd`: the badges' places are looked for eight times a second instead of fifteen. The guards are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`graph_scene.gd` hands the budget's answer about hulls to `graph_parity.gd`, which follows it after a pause (ADR-2268, decision 13). The guards are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The two presses, the 0.8 seconds, the shield under a card, drawing order and claims are as decided; Approve and Deny are in `hud_decisions.gd` now, and Later beside them takes one press because it decides nothing. Unpin All is gone. The demonstration and arranging the graph round a node now take the two presses too, unless the room has said that nobody else is in it. The node menu stands on the way to the node, at most 2 m off, and still takes every press aimed at it. A line to be read beside the panel stands above it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_decisions.gd`, `test_hand_safety.gd`, `test_press_ownership.gd`, `test_one_aim.gd` and `test_panel_order.gd` pass. No headset.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`graph_scene.gd`: titles are chosen in Rust, and the 4 Hz chores take turns. No gesture and no guard is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

A refused or ended drag is one more way in which a hold ends, and it too sends one end and nothing after. The two presses and the shields are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_hand_safety.gd` passes. No headset.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

A refused or ended drag opens the hand, and messages name the page. What a gesture must be to change the graph is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`graph_scene.gd`: one line, which tells the texts when a memory route is shown. No gesture changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`graph_scene.gd`: both grips take the room one is in again (ADR-2166, item 5), and Fit view puts it back in the dark. That is the wearer's own view: nothing is sent, and the shared graph is not changed by it. `hud.gd`: the words of a hint.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`21ba01c35`, both grips turn about the boxes)

`graph_scene.gd`: both grips turn and scale about the middle of the boxes at any size, and end when the space changes, the view goes dark, the server changes or the headset is taken off or loses focus; one must open before they start again. That is the wearer's own view: nothing is sent, and the shared graph is not changed by it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`graph_scene.gd`: the new Spoken replies switch reaches the voice control. `hud.gd`: one line that passes the state of the new Spoken replies switch to its page. Nothing is sent to the shared graph by it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

The merge joins two changes checked before, each above. The scripts now differ from main only by the Spoken replies switch and its key.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`graph_scene.gd`: a sensor that says "not worn" and never takes it back no longer keeps both grips off; both opened and closed again, seen and in focus, count as wearing it. That is the wearer's own view: nothing is sent. `hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

The range of a ray is given to the picking instead of fixed at 30 m, and the grips' ends are metres of the room. What changes the shared graph, and when, is untouched; both grips still change the wearer's own view only. Names and flight follow the size of the room; both change only what the wearer sees.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`graph_scene.gd` and `hud_decisions.gd` sign a write for the text of its body and send that text. When something is written is untouched.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`graph_scene.gd`: the Spread, Spheres and distance buttons take step, range and default from the server's table; with LinLog on, Spread writes the scaling ratio. `hud.gd` passes on whether the hierarchy's spheres act. Which gesture writes is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`graph_scene.gd`: a press on Spread moves the stored numbers by a ratio and the opposite press restores them; Spheres writes nothing in a layout mode that brings its own. Which gesture writes is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies. `graph_scene.gd`: one side reads step and range of the layout buttons from the server's table, the other passes on the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 13 clauses hold, 2 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

22 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Presses that come too early are ignored without a word. (VC-HEADSET-OFF-KEEPS-HOLD)
- Taking the headset off does not end a hold on a node. (VC-HEADSET-OFF-KEEPS-HOLD)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. A controller without tracking data presses, grips, holds and points at nothing (`xr-client/scripts/graph_scene.gd:476`)
- 2. A press selects; the drag is sent after 0.3 s, or at 5 cm, or 2 degrees where that is more (`graph_scene.gd:1059-1062`)
- 3. The headset does not take a node another person holds, says who holds it, and does not count the wearer's own desk (`graph_scene.gd:5123-5133`)
- 4a. A hold ends before anything but the hand moves or hides its node (by search)
- 4b. A hold ends when the app pauses or loses focus (by search)
- 4d. Node travel is refused while holding; tracking may be lost for 0.15 s (by search)
- 5. An irreversible shared control takes two presses 0.6 to 6 s apart; an early press restarts the wait; leaving the page or a covering card forgets the first (`xr-client/scripts/hud.gd:371-391`, `hud_decisions.gd`)
- 5 as later amended: the demonstration and arranging round a node take two presses unless nobody else is in the room (`hud_agents_pages.gd:68-71`, `node_menu.gd:63-76`)
- 6a. Panel and node menu skip the depth test, draw over nodes, then write depth; hands and rays draw after them, depth-tested (`xr_theme.gd:115-126`, `hud.gd:145`)
- 6b. The hand hint skips the depth test and draws over every node (`hand_input.gd:237-239`)
- 7a. Approve and Deny count only 0.8 s after the card opens, is uncovered or returns from the keys; panel within 45 degrees; no node menu, room change or voice card (`hud_decisions.gd`, `hud.gd:400`)
- 7c. A panel takes no press from behind; reasoning belongs to its case (`graph_scene.gd:4450`)
- 8. Hover, select, node menu and drag use one rule, reach: own radius plus 2 cm, or 1.5 degrees (`xr-client/rust/src/interaction.rs:81`, `graph_scene.gd:5032`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

Decision 5 is refined as written there: the gap counts from when the question has been drawn. What takes two presses, and what forgets the first, is as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. `hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. A result is decided by the same two presses as a case, and nothing is sent to the shared graph.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

The second press moved to `second_press.gd`, used for every decision: it counts after three drawn frames and 0.6 s, lapses after 6 s, and an early press starts the wait again. The 0.8 s before a case can be decided and the reasons that block a decision are kept in `hud_decisions.gd`. The clauses hold, with the differences listed earlier.
