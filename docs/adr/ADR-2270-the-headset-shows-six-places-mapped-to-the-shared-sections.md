---
id: ADR-2270
title: The headset shows six places of its own, each mapped to the shared sections
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 3cf4f3c1479e4631cad6fa036bf6d04593b52727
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 15 clauses hold, 3 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Several controls have other words than the desktop, among them "Demonstration" and "Space between planes". (VC-MENUS-PARTLY-BUILT) **In part settled at `aa72b55a3`:** those two are now "Agent demo" and "Plane spacing"; not every control was compared again.
- Some messages of a failure do not say what to do. (VC-MENUS-PARTLY-BUILT) **In part settled at `aa72b55a3`:** the failures changed there now say what to do; not every message was compared again.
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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `hud.gd`, `radial_menu.gd` and `ia.json` changed without a new place or page, and the node menu's positions are the same. Clause 7 now names its one exception, a confirmed task, which puts a card on the forum's board (ADR-2262, decision 11). The other clauses hold, with the differences listed earlier.
- **`7e3f4b48e`, the desktop's words, Motion and next steps (read 2026-12-28).** `hud.gd` and its pages rename controls, add the Motion stepper to Layout, say what to do after a failure and when a press came too soon. `radial_menu.gd` shows "too soon" on the button and keeps "for everyone"; its places are unchanged. `ia.json` drops three rows removed from the desktop and keeps all seven sections. The clauses hold, with the differences listed earlier.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `ia.json`: the new switch, in both copies; `hud.gd`: shows the state of the new switch. The clauses hold as before.
- **`22ba0b208`, the Questions page of co-analysis (read on 2026-12-29).** `hud.gd` gains the Questions page under Find, which is there only where the server offers it (ADR-2282, proposed). `hud_ia.gd` lists it as the fourth page of Find, in the section Explore; the six places are the same, and without the feature Find shows the three pages it had. The words of the verdicts are the desktop's, from one source. No spoken command opens the page or gives a verdict, which adds to the third difference listed earlier. The other clauses hold, with the differences listed earlier.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. In `hud.gd` main adds `set_rest_state`, which shows a switch on Layout › Arrange; ours builds a page under Find, configures it with the card and hides its tab where the server has none. Main's new entry in `ia.json` belongs to Layout; the Questions page is listed in `hud_ia.gd` and not in `ia.json`. Six places still. Nothing new for the clauses.
- **`3cf4f3c14`, what a page rests on (read on 2026-12-30).** `ia.json` gains one switch of the desktop's browser, in the section Agents. No script of the headset changed; places and pages are the same. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `cc4cb2e7d`.** `node_menu.gd`: pins are kept by page, so a pin follows its page to a new number; only a refusal that names a role reads as a missing role, and none ends a known pin; an answer that comes late still counts, and two pages never wait for one under the same number. Places and words of the menu are as decided.
- **2026-12-25, `9ab044389`.** `node_menu.gd`: a pin belongs to its page, and an unpin that is refused leaves the pin before it known. The places and their words are untouched.
- **2026-12-25, `d63370f06`.** The shared section Look gains a row that the headset shows on Show › In view, as its own Room size. The six places are unchanged.
- **2026-12-25, `2175efee9`.** The glow was a fixed blue or violet, dimmed by quality, age and authority; it hid the colour scale. Gem Glow and Gem Pulse act now, four controls without effect are gone, and Gem IOR is called Edge Reflection, since it acts on edges alone (ADR-2273).
- **2026-12-25, `4260f9274`.** From the review of 12d882001: the strength of the glow follows Gem Glow and Gem Pulse alone, the brightening by an agent's touch is no longer capped, five controls nothing reads are gone, and GemNodes and GlassEdges have tests that catch the reviewer's plants.
- **2026-12-26, `3170d10ce`.** Edge memory budget showed 0 while the renderer used 65,536. Label Layout Cadence is removed: nothing has read it since ADR-2186.

**Earlier wording.** This entry replaced 19 sections on 2026-12-26; 14 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md`; a pointer elsewhere in this record to a re-verification means that text.
