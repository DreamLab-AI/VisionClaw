---
id: ADR-2260
title: People at a desk and people in headsets share a room
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: ec0f1129d45a62e6a115c6d5160c85cef8f1bba9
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
3. **Joining is a press of Join.** Nothing about a selection is sent before it, it is not remembered across a reload, and Leave, a closed connection, a sign-out or a lost role ends it. A key has one desk seat, and the newest has it; it may be in a headset at the same time.
4. **A node is named only to those who may see it**, decided by the server for each receiver when it sends (`NodeVisibility::is_visible_to`), and only if the holder may see it too, so that nobody can name a node by guessing its id. If visibility cannot be read, no node is named. Agents are never named. Only ids are sent; each client uses the label it already has.
5. **Frames are additive**: `room*` on `/wss`, `participants` and `participant_state` on `/ws/presence`. A headset says what its user points at only after it has been sent `participants`, because an older server closes on any text. An older headset is sent one `participants` and no more.
6. **What is drawn.** A ring (desk) or soft ball (headset) round the node in the person's avatar colour, with their name; stronger when held. A visor where a headset user's head is, at desks only. Marks do not pulse, and the camera jumps rather than flies under Reduce motion.
7. **A head's place is sent in the graph's coordinates**, since each headset sizes and places its own volumes. The room's metric poses (ADR-2237) are not sent to desks.

## Consequences
- People at desks take places in a room: `PRESENCE_MAX_MEMBERS_PER_ROOM` may need raising.
- An older headset works as before, but its user is not told about people at desks, and desks see that person without a selection or a head.
- A selection arrives within about a quarter of a second. A node made private stays named for up to about three seconds.
- A name is the person's own choice, so the end of the key is always shown with it at the desk.
- The sign-in of `/ws/presence` can still be relayed (ADR-2246). A desk does not use it. Two people holding one node is still last-write-wins (ADR-2169), and `0x44` is still staged.

## Verification
Run on 2026-12-24 at the `verified_commit`.

- `tests/desk_presence.rs` (11): a real room, desks and headsets. A selection named per receiver, also when a node turns private; a guessed id; a refused joiner; a role taken away; before Join and after Leave; a dropped connection; an older headset; the cap. `tests/speech_socket_auth.rs` seats a desk over the real `/wss`.
- Eight faults were planted in the seat and the roster, one at a time. Seven were caught. The eighth, a leaver who does not tell the room, changes nothing: the room drops a seat whose holder has stopped.
- `xr-client/rust/tests/desk_participants.rs`: the headset says nothing to a server that does not ask, and its sign-in has the same fields as before. `tests/unit/test_room_marks.gd`; both clients read `tests/fixtures/person_looks.json`, so a key has one colour.
- Images of both clients with synthetic people, in software rendering, were looked at.

**Partial**: no headset and no deployed server has run this, and no real desk and headset have met in one room. The marks were looked at over 4,000 nodes, not 10,000.
