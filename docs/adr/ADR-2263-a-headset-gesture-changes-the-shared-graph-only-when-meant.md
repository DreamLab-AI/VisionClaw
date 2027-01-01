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
verified_commit: 4082487311e0f248745d6ca2abf920b2fcc66eb9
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 13 clauses hold, 2 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Presses that come too early are ignored without a word. (VC-HEADSET-OFF-KEEPS-HOLD) **Settled at `69d9b11cc`:** every holder of the second press says it was too soon.
- Taking the headset off does not end a hold on a node. (VC-HEADSET-OFF-KEEPS-HOLD) **Settled at `69d9b11cc`:** it releases every hold.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** The second press moved to `second_press.gd`, used for every decision: it counts after three drawn frames and 0.6 s, lapses after 6 s, and an early press starts the wait again. The 0.8 s before a case can be decided and the reasons that block a decision are kept in `hud_decisions.gd`. The clauses hold, with the differences listed earlier.
- **`7e3f4b48e`, taken off, too soon, and reach (read 2026-12-28).** `graph_scene.gd`: a headset that is not worn releases its holds, ends box and panel grips and takes nothing up (rule 4). `second_press.gd` reports an early press and the panel, the node menu, the card and the connection panel show it; the 0.6 s rule is unchanged (rules 5 and 7). `interaction.rs` passes the reach into the picker and leaves the rule for the node under the ray (rule 8). The clauses hold.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `graph_scene.gd`: one more switch on Layout › Arrange, written like the others there: Editor role, one request at a time, kept only when the server took it; `hud.gd`: shows the state of the new switch. It takes one press, as the other reversible switches for everyone do, and its hint says "for everyone". The other clauses hold as before.
- **`860f6c503`, one group of cores (read 2026-12-29).** `graph_scene.gd`: the scene keeps its main thread to one group of processor cores as it starts, and logs it (docs/XR-client.md, CPU gate); nothing else changed. The clauses hold as before.
- **`22ba0b208`, the Questions page of co-analysis (read on 2026-12-29).** `graph_scene.gd` attaches the marks of an open co-analysis question (`candidate_mark.gd`, ADR-2282, proposed), and nothing else. `hud.gd` gains the Questions page under Find, which is there only where the server offers it (ADR-2282, proposed). A verdict changes nothing in the shared graph, so rule 5 does not ask two presses of it; the first one takes them all the same, because it cannot be taken back, and a revision takes one. It also waits the 0.8 s and heeds the reasons that hold up a decision (rule 7). The marks are drawn before the panel and hide none of it (rule 6), and nothing can point at them. The clauses hold.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main adds the switch "Rest when settled" and its request; ours attaches the marks once, at the start. In `hud.gd` main adds `set_rest_state`, which shows a switch on Layout › Arrange; ours builds a page under Find, configures it with the card and hides its tab where the server has none. The switch takes one press and a first verdict two, each by its own rule as said above. Nothing new for the clauses.
- **`39ae4268d`, merge of main `6a262f1b4` (read on 2026-12-29).** Both sets of changes read together. In `graph_scene.gd` main keeps the main thread to one group of processor cores as the scene starts; ours attaches the marks once, at the start, and has not changed since the line above. A first verdict still takes two presses. Nothing new for the clauses.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `graph_scene.gd`: the scene tells the page Find > Questions which room the wearer is in and what others there show, and passes on to the room the one question that the wearer chose to show; all of it on an event, none per frame. Showing a question and taking it back are one press each, because both can be undone and neither changes the graph. Nothing new for the clauses.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `d7320614c`.** The two presses, the 0.8 seconds, the shield under a card, drawing order and claims are as decided; Approve and Deny are in `hud_decisions.gd` now, and Later beside them takes one press because it decides nothing. Unpin All is gone. The demonstration and arranging the graph round a node now take the two presses too, unless the room has said that nobody else is in it. The node menu stands on the way to the node, at most 2 m off, and still takes every press aimed at it. A line to be read beside the panel stands above it.
- **2026-12-24, `cc4cb2e7d`.** A refused or ended drag is one more way in which a hold ends, and it too sends one end and nothing after. The two presses and the shields are untouched.
- **2026-12-25, `3f1100cc0`.** The range of a ray is given to the picking instead of fixed at 30 m, and the grips' ends are metres of the room. What changes the shared graph, and when, is untouched; both grips still change the wearer's own view only. Names and flight follow the size of the room; both change only what the wearer sees.
- **2026-12-25, `d238bd563`.** Decision 5 is refined as written there: the gap counts from when the question has been drawn. What takes two presses, and what forgets the first, is as before.
- **2026-12-25, `6d39237a8`.** `graph_scene.gd`: two readers give the voice control the agents that this wearer was sent, and the one selected. `hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. A result is decided by the same two presses as a case, and nothing is sent to the shared graph.
- **2026-12-31, `408248731`.** `graph_scene.gd`: selecting a node, or letting it go, tells the page Find > Questions which page it stands for (ADR-2282, point 9). That stays in the headset: nothing is sent, and what changes the shared graph, and when, is untouched.

**Earlier wording.** This entry replaced 30 sections on 2026-12-26; 24 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md`; a pointer elsewhere in this record to a re-verification means that text.
