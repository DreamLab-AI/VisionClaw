---
id: ADR-2260
title: People at a desk and people in headsets share a room
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [crates/visionclaw-xr-presence/src/participants.rs, src/actors/presence_actor.rs, src/actors/room_roster.rs, src/handlers/presence_handler.rs, src/handlers/socket_flow_handler/desk_seat.rs, src/services/node_sight.rs, client/src/features/room-presence, xr-client/scripts/room_marks.gd]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the presence sign-in changes; the first session with a real headset and a desk
repo: visionclaw
relates: [ADR-2157, ADR-2169, ADR-2236, ADR-2237, ADR-2239, ADR-2246]
---

# ADR-2260 — People at a desk and people in headsets share a room

## Context
- Presence rooms held headsets only. Somebody at a desk could not tell who was in the room, or be seen by them.
- `/ws/presence` signs a raw digest. A browser extension (NIP-07) signs events only, so a desk cannot sign in there without a new sign-in, and whether to change that sign-in is an open owner decision (ADR-2246, Consequences).
- `/wss` already knows a desk's key: it is proved at the upgrade by a signed subprotocol.
- A selected node may be hidden from others in the room, and its id alone says that it exists.

## Decision
1. **A desk joins over its `/wss`**, with the key proved at the upgrade, so there is no signature, no prompt and no change to a sign-in. A key that was only asserted (development bypass) has not been proved and cannot join.
2. **The same door.** `RoomAdmission` is asked before the room is touched, and again every second. The member cap counts people, at desks and in headsets together. A refusal says only why: no count, no names.
3. **Joining is a press of Join.** Nothing about a selection is sent before it, and it is not remembered across a reload. Leave, a sign-out (also in another tab of the same browser) or a lost role ends it, and so does a refused join, which leaves no earlier seat behind. A closed connection ends the seat; the page takes it again when its socket returns, until Leave. A join that is not answered within 15 s is given up. A key has one desk seat, and the newest has it; it may be in a headset at the same time.
4. **A node is named only to those who may see it**, decided by the server for each receiver when it sends (`NodeVisibility::is_visible_to`), and only if the holder may see it too, so that nobody can name a node by guessing its id. If visibility cannot be read, no node is named. Agents are never named. Only ids are sent; each client uses the label it already has.
5. **Frames are additive**: `room*` on `/wss`, `participants` and `participant_state` on `/ws/presence`. A headset says what its user points at only after it has been sent `participants`, because an older server closes on any text. An older headset is sent one `participants` and no more.
6. **What is drawn.** A ring (desk) or a shell clear in the middle (headset) round the node in the person's avatar colour with a pale edge, and their name; stronger when held. A node this view does not draw is not marked, and the desk panel says so and offers no flight. A visor where a headset user's head is, at desks only. There are only eight colours, so a person is never told apart by colour alone: a mark has a name, two people of one name have the end of their key added, and the chip that opens the panel shows initials and a count. A name that draws nothing is no name, and characters that reorder or hide text are removed. Marks do not pulse, and the camera jumps rather than flies under Reduce motion.
7. **A head's place is sent in the graph's coordinates**, since each headset sizes and places its own volumes. The room's metric poses (ADR-2237) are not sent to desks.

## Consequences
- People at desks take places in a room: `PRESENCE_MAX_MEMBERS_PER_ROOM` may need raising.
- An older headset works as before, but its user is not told about people at desks, and desks see that person without a selection or a head.
- A selection arrives within about a quarter of a second. A desk's state is passed to the room at most ten times a second, the newest winning. A node made private stays named for up to about three seconds.
- A name is the person's own choice, so the end of the key is always shown with it at the desk.
- The sign-in of `/ws/presence` can still be relayed (ADR-2246). *Closed by ADR-2264 (proposed), 2026-12-24.* A desk does not use it. Two people holding one node is still last-write-wins (ADR-2169), and `0x44` is still staged.

## Verification
Run on 2026-12-24 at the `verified_commit`, after a review of the branch.

- `tests/desk_presence.rs` (18): a real room, desks and headsets. A selection named per receiver, also when a node turns private or changes owner; a guessed id; a graph that stops answering; a refused joiner, also one seated elsewhere; a role taken away; an unreadable private list; before Join and after Leave; a dropped connection; late words from a replaced session; an older headset; the cap; a flood. `tests/speech_socket_auth.rs` seats a desk over the real `/wss`, and refuses one that has switched to an asserted identity. `tests/xr_room_admission.rs` (14) and the server's library tests (2,294 passed, 43 ignored) pass.
- Faults were planted one at a time. Server, 25: all but one are caught by the tests above; the one left, a closing socket that does not give up its seat, changes nothing, since the room drops a seat whose holder has stopped. Client, 19, and headset, 5: all caught.
- `xr-client/rust/tests/desk_participants.rs`: the headset says nothing to a server that does not ask, and its sign-in has the same fields as before. `tests/unit/test_room_marks.gd`; both clients read `tests/fixtures/person_looks.json`, so a key has one colour. Rust 804 passed (3 ignored), GUT headless 876 of 879 (3 pending), client vitest 2,703 passed.
- Images of both clients with synthetic people, in software rendering, were looked at.

**Partial**: no headset and no deployed server has run this, and no real desk and headset have met in one room. The marks were looked at over 4,000 nodes, not 10,000.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

The sign-in of `/ws/presence` changes. A desk does not use it, and joins over `/wss` as before. `participants` and `participant_state` are unchanged. An older headset can no longer enter a room at all, so what this record says of one applies only until ADR-2264.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `desk_presence` (18) and `desk_participants` pass.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

`presence_handler.rs`: only the reasons of a refused sign-in. Desks, `participants` and `participant_state` are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `desk_presence` (18) and `desk_participants` pass.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`presence_actor.rs` writes the room frame through the shared codec and `presence_handler.rs` changes one comment. Seats, `participants` and what they point at are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`room_marks.gd`: the name over a node somebody holds or has selected no longer grows without end when the wearer comes near it. Who is told what is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`room_marks.gd`: the names over its marks are drawn by the text batch, still over everything. Only a comment changed in this file. What a mark says and who sees it are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`e48fe44e3`)

`RoomStrip.tsx`: the open room panel is marked as covering the canvas, so labels and a framed selection stay clear of it. Joining, leaving and what is sent are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed (2,769 tests). No server or headset test was run again, as neither changed.

## Re-verified 2026-12-24 (`1e06fe6f2`, the desktop branch with main merged in)

Only what the notes above describe: `RoomStrip.tsx` marks the open panel as covering the canvas, and the server and headset files are main's. **The decision holds.** Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`b00727da4`, the desktop after a reconnect)

`useRoomLink.ts`: when the selected page gets another number, the room is told the new one, as for any change of the selection. Joining, leaving and who is told what are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`room_marks.gd`: a mark has its person's own colour again; it was drawn darker, because the shader converted it for a renderer that works in linear light. Who is marked, and where, is unchanged.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`room_marks.gd`: the panel now names everybody in the room, at a desk or in a headset, not only those at desks. The node whose menu is open gets a ring among the marks, seen by the wearer only. Other people's marks and what is told to the room are untouched. While the room has not said who is in it, the panel says that this is not known instead of “nobody else”.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5c5f84165`, the reconnect branch with main)

`useRoomLink.ts` is this branch's and `room_marks.gd` main's, each as described above. Who is told what is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`da419449e`, what waits when the person changes)

`RoomStrip.tsx`, `rememberedJoin.ts`: the name and room last used are kept for the person who used them and removed when they sign out. `useRoomLink.ts`: a comment. Joining, leaving and who is told what are unchanged; the headset files are main's.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-26 (`b8f6cae05`, fix(client): the corner panels open above the dock)

KPIs, Status, Governance and Headset signer lay on the dock's controls and moved the other chips. All six
now share CornerPanel, one is open per side, and the KPIs say when they could not be loaded.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`f4be20865`, fix(client): a corner panel that gives way keeps what was typed)

From the review of 339843958: the reason for a decision was lost, the left panels covered the settings, and
in a narrow window panel and legend left the screen.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`3e62796ae`, test(client): each reason stays with its own case)

From the last review of #171: words written for one case could have been signed for another without a test noticing.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`6f05b4b00`, fix(client): Escape closes the corner panel one is in)

And Layout Mode names its choices in words.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`a16131db8`, fix(client): what the review of the sign-in card found)

The key form stays open when an extension is found late, the texts say what is true, and an extension that does not answer no longer blocks the key.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 10 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

15 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- 1. A desk joins over its /wss with a proved key and no new signature; an asserted development key cannot join (`src/handlers/socket_flow_handler/http_handler.rs:125-127`, `desk_seat.rs`)
- 2. RoomAdmission is asked before the room is touched and every second; the cap counts people; a refusal gives only the reason (`desk_seat.rs`, `presence_handler.rs:44`)
- 3. Joining is a press of Join, nothing of a selection is sent before it, not remembered over a reload; Leave, sign-out (also in another tab), lost role or refused join end it (`client/src/features/room-presence/roomStore.ts`, `useRoomLink.ts`)
- 3. The page rejoins when its socket returns, gives up after 15 s, and the newest desk seat of a key wins while a headset may coexist (`roomStore.ts`, `presence_actor.rs`)
- 4. A node is named per receiver, only if receiver and holder may both see it; unreadable visibility names nothing; agents are never named; ids only (`src/actors/room_roster.rs`, `presence_actor.rs`)
- 5. Frames are additive; a headset speaks only after it has been sent participants (`desk_seat.rs`, `presence_handler.rs`)
- 6. Ring or shell in the avatar colour with a pale edge and a name, stronger when held; undrawn node unmarked, said so in the panel, no flight to it; visor at desks only; no pulse; camera jumps under … (`client/src/features/room-presence/RoomMarks.tsx`, `RoomStrip.tsx`)
- 6. Eight colours shared by both clients; same names get the end of the key; chip shows initials and a count; blank names and reordering or hidden characters removed **But:** the end of the key is always shown in the panel only. (`personLook.ts`, `person_look.gd:13-16`)
- 7. A head's place is sent in graph coordinates; metric poses are not sent to desks (`xr-client/scripts/graph_scene.gd`, `presence_actor.rs`)
- Later note (d7320614c): the headset panel names everybody in the room and says when that is not known; the menu's node has a ring only its wearer sees (`xr-client/scripts/room_marks.gd`, `graph_scene.gd`)
