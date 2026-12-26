---
id: ADR-2270
title: The headset shows six places of its own, each mapped to the shared sections
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/scripts/hud_ia.gd, xr-client/scripts/hud.gd, xr-client/scripts/hud_widgets.gd, xr-client/scripts/hud_state_button.gd, xr-client/scripts/node_menu.gd, xr-client/scripts/radial_menu.gd, xr-client/scripts/back_history.gd, xr-client/scripts/voice_card.gd, xr-client/data/ia.json]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first person to use the panel in a headset; a section added to or taken from ia.json; a control that finds no place
repo: visionclaw
domain: XR-client
relates: [ADR-2033, ADR-2189, ADR-2238, ADR-2242, ADR-2262, ADR-2263, ADR-2266]
evidence_class: source+test
acceptance_boundary: headless and software-GL evidence of layout, words, presses and draw calls; nobody has worn a headset to judge size, distance or reach
---

# ADR-2270 — The headset shows six places of its own, each mapped to the shared sections

## Context

- ADR-2189 gave desktop and headset the same seven sections. On the panel they became seven tabs, three more buttons in another style, and a rail. "Encode", "Look" and "Layers" name how the settings registry is divided; somebody standing in the graph wants to find a node, see who is there or be left alone by the microphone.
- Each state had a look of its own ("off ×", a tick, a tiny switch, a coloured button), some text was 13 px, and the most-used controls stood along the top edge.
- The owner said of the headset's menus: "you can change whatever makes sense to change". This record is an engineer's proposal of the shared rule that follows; the panel is built to it.

## Decision

1. **Shared are the sections, not the tabs.** `ia.json` stays the one map, generated from the desktop's registry. The headset has six places: **Show, Find, Agents, Room, Layout, Settings** (`hud_ia.gd` `PLACES`). Each page names the section or sections its controls belong to, and every section is covered; tests hold both. Pointing at a page's button says where its controls are on the desktop.
2. **A control has the desktop's word where the desktop has the control**, and stands in one place. Two levels at most, as in ADR-2189, and at most eight choices of a kind at once; longer lists scroll or turn pages.
3. **Back, Fit view, Mute and Legend are on every page**, in the lower half. Back undoes the last jump, Enter, Fit view or box brought to the front, however it was asked for, only what that step changed, and only what its hint names, and moves nobody except in the dark. No control names a node that the present graph does not have.
4. **One look for a state**: the name left, a sign and a word right. ☑ On, ☐ Off, the value of a choice, or a dash and why not. The microphone is "☐ Mic idle", "● Mic on", "▲ Sending" or "× Muted", in those words on the panel and the voice card. A message of something gone wrong says what to do.
5. **The node menu has fixed places**: page above, Go there upper right, Relations lower right, Close below, Mark lower left, Pin left, Arrange upper left. What makes no sense for a node leaves its place empty. Names are never in the wheel; they are a list of whole lines. It keeps its size to the eye at any distance, and the node stays visible in the middle.
6. **Pin is for everyone and counts when the server says so.** The menu shows "asking…" until then, and why not where the server refuses. There is no Unpin all: it would undo other people's pins. Arranging the graph round a node and the demonstration take a second press unless the room has said that nobody else is in it (a room that is not connected or has not answered may hold somebody); layout mode, rings and forces take one and say "for everyone".
7. **What can be pressed can be said**, within ADR-2262: voice shows, hides, moves, opens and mutes. It does not unmute, and changes nothing that others see. One exception (added 2026-12-26): a spoken task for an agent, once confirmed, puts a card on the forum's board (ADR-2262, decision 11).
8. **Sizes are given in degrees** (`docs/XR-client.md`, *Sizes*). Summoned by a bare hand the panel stands at 0.46 m, not 0.55 m.

## Consequences

- ADR-2189's table of XR tabs, its rail and its header buttons no longer describe the headset. Its sections, `ia.json`, the scopes and the desktop are untouched.
- The desktop can gain or rename a section only together with `hud_ia.gd`; `test_hud_ia.gd` fails otherwise.
- Gone, with the commit to mine, are the controls listed in ADR-2238: the list of pins and Unpin All, which nothing filled; the MTP figure, which nothing measured; and the pulsing case lamp, for which the Agents tab now has a count.
- Pins set by others are not known to the headset: the server does not send them to it. Such a node offers "Pin here", which the server accepts again.
- Neither server nor client keeps names of rooms. The list has the main room, the one this headset is set up for and those joined since the start, called by the end of their id.

## Alternatives

- **Seven tabs with better words.** The words are the desktop's, so they would change there too, and "Room" would still be deep in System.
- **Generating the headset's places from `ia.json`.** Its fields are registry paths. The headset has a small part of them, and some controls the desktop has not.

## Verification

`test_hud_ia.gd` (places, sections, sizes, words, 532 px), `test_radial_menu.gd`, `test_node_menu.gd`, `test_back.gd`, `test_stale_names.gd`, `test_voice_control.gd`, `test_xr_visual_accessibility.gd` (4.5:1 for all text). `tests/visual/menu_capture.gd` makes a picture of every place through the headset's camera. No headset.

Old tests that went without a replacement, each with the thing it tested:

- `test_hud_set_mtp_ms`: the MTP figure.
- `test_the_count_on_unpin_all_is_right_after_the_first_press_lapses`: Unpin All. That a first press lapses is still tested on Reset layout.
- `test_check_buttons_draw_their_switch_from_the_atlas`: the panel has no `CheckButton` any more.
- `test_a_live_fps_readout_cannot_move_the_compared_layout`: the header shows no frame rate any more.

All others were rewritten for the new places.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`node_menu.gd`: pins are kept by page, so a pin follows its page to a new number; only a refusal that names a role reads as a missing role, and none ends a known pin; an answer that comes late still counts, and two pages never wait for one under the same number. Places and words of the menu are as decided.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_node_menu.gd` passes.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`node_menu.gd`: a pin belongs to its page, and an unpin that is refused leaves the pin before it known. The places and their words are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`hud.gd`: the words of the hint on Fit view. It says that both hands' turn and scale are undone. Places, pages and buttons are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`hud.gd`: one line that passes the state of the new Spoken replies switch to its page. The switch stands on Settings, under Voice & beat; no place or page is added.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`ia.json`: three settings left the list and the hierarchy's words changed. `hud.gd` passes on whether the hierarchy's spheres act. The six places are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. Places, pages and buttons are unchanged.

## Re-verified 2026-12-25 (`d63370f06`, the size of a room is a setting)

The shared section Look gains a row that the headset shows on Show › In view, as its own Room size. The six places are unchanged.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2175efee9`, feat(client): page and ontology nodes shine in their own colour)

The glow was a fixed blue or violet, dimmed by quality, age and authority; it hid the colour
scale. Gem Glow and Gem Pulse act now, four controls without effect are gone, and Gem IOR is
called Edge Reflection, since it acts on edges alone (ADR-2273).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4260f9274`, fix(client): one glow for pages and ontology nodes, and a touch that shows on every colour)

From the review of 12d882001: the strength of the glow follows Gem Glow and Gem Pulse alone, the
brightening by an agent's touch is no longer capped, five controls nothing reads are gone, and
GemNodes and GlassEdges have tests that catch the reviewer's plants.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`3170d10ce`, fix(client): a setting without a value shows what acts)

Edge memory budget showed 0 while the renderer used 65,536. Label Layout Cadence is removed: nothing has read it since ADR-2186.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`32872641c`, fix(settings): colour rows show the colour drawn; four that did nothing are gone)

A kind of agent without a set colour shows its own colour, not white. "Default / Other" colours every kind without one. The three edge colours per mode and the agents' base colour had no effect.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 15 clauses hold, 3 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

11 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Several controls have other words than the desktop, among them "Demonstration" and "Space between planes". (VC-MENUS-PARTLY-BUILT)
- Some messages of a failure do not say what to do. (VC-MENUS-PARTLY-BUILT)
- Not everything that can be pressed can be said. (VC-MENUS-PARTLY-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1a. ia.json is the one map, generated from the desktop's registry (`client/scripts/emit-settings-manifest.ts:18-29`, `xr-client/data/ia.json`)
- 1b. Six places (Show, Find, Agents, Room, Layout, Settings); each page names its sections and all seven are covered; tests hold both (`xr-client/scripts/hud_ia.gd`, `xr-client/tests/unit/test_hud_ia.gd:67`)
- 1c. Pointing at a page's button says where its controls are on the desktop **But:** not where a page has one section only. (`xr-client/scripts/hud.gd`, `test_hud_ia.gd:83`)
- 2b. Two levels at most, at most eight choices at once, longer lists scroll or turn pages (`hud_ia.gd`, `node_menu.gd`)
- 3a. Back, Fit view, Mute and Legend are on every page, in the lower half (`hud.gd`, `test_hud_ia.gd:116`)
- 3b. Back undoes the last jump, Enter, Fit view or box brought to the front, only what that step changed and what its hint names, and moves nobody except in the dark (`graph_scene.gd:1890`, `space_portals.gd:438`)
- 3c. No control names a node that the present graph does not have (`graph_scene.gd`, `test_stale_names.gd`)
- 4a. One look for a state: name left, sign and word right, or a dash and why not (`xr-client/scripts/hud_state_button.gd`, `hud_widgets.gd`)
- 4b. The microphone is "☐ Mic idle", "● Mic on", "▲ Sending" or "× Muted" on the panel and the voice card (`xr_theme.gd:29-32`, `hud.gd`)
- 5. The node menu has fixed places, leaves out what makes no sense, lists names as whole lines, keeps its size to the eye and leaves the node visible (`node_menu.gd`, `radial_menu.gd`)
- 6a. Pin is for everyone and counts when the server says so; "asking…" until then, and why not on refusal; no Unpin all (`node_menu.gd`)
- 6b. Arranging round a node and the demonstration take a second press unless the room has said that nobody else is in it (`node_menu.gd`, `hud_agents_pages.gd`)
- 6c. Layout mode, rings and forces take one press and say "for everyone" (`hud_layout_pages.gd:49`)
- 7. Voice shows, hides, moves, opens and mutes; it does not unmute and changes nothing that others see (`xr-client/rust/src/voice_command.rs:14-36`, `voice_control.gd`)
- 8. Sizes are given in degrees, and a panel summoned by a bare hand stands at 0.46 m (`docs/XR-client.md:1374-1387`, `graph_scene.gd:4181-4185`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

Four rows were added under Forces > Advanced in `ia.json`; the six places and their mapping are the same.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. No place or page is added.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`hud.gd`, `radial_menu.gd` and `ia.json` changed without a new place or page, and the node menu's positions are the same. Clause 7 now names its one exception, a confirmed task, which puts a card on the forum's board (ADR-2262, decision 11). The other clauses hold, with the differences listed earlier.
