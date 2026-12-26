---
id: ADR-2236
title: Presence rooms admit only keys with a role
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/services/room_admission.rs, src/handlers/presence_handler.rs, crates/visionclaw-xr-presence/src/ports/mod.rs, tests/xr_room_admission.rs]
owner: jjohare
review_trigger: the NIP-29 source of membership in ADR-2157 being built; a change to what a role means or to who may be given one
repo: visionclaw
domain: IDENTITY-authority-chain
depends_on: [ADR-2157]
amends: [ADR-2157]
relates: [ADR-2237]
evidence_class: source+test
acceptance_boundary: Library tests and tests over a real presence socket with real signatures and an in-memory role store. It does not establish a run against a live server, a live role store or a headset.
---

# ADR-2236 — Presence rooms admit only keys with a role

> **Accepted by the owner, 2026-12-23.** Asked whether headset rooms should let in only people with a role on the server, in place of the rule confirmed on 2026-10-30 (ADR-2157 decision 7: any signed-in key), because rooms now share everyone's movements, the owner answered yes.

## Context
- A headset now sends the position of its wearer's head and hands to everyone in the room (ADR-2237). Before that a room showed no more than names.
- Every room not named in `PRESENCE_PRIVATE_ROOMS` admitted any key that signed the challenge, and a key costs nothing to make. The default room's name is in the public source.
- The client chooses the room name, so a rule for the default room alone would be stepped round by naming another.
- ADR-2157 decision 7 keeps unbound rooms open to any authenticated DID until rooms are bound to spaces, which is not built.

## Decision
1. A room that is not private admits a key only if the role store holds a role for that key. Any role will do.
2. `RBAC_DEFAULT_ROLE` and `POWER_USER_PUBKEYS` do not count. The first is what a key gets when nobody knows it.
3. It fails closed: no role store, an error or no answer in five seconds admits nobody.
4. A member is looked at again every second, and put out when the role has gone. An error puts nobody out until five looks in a row have failed, as for private rooms.
5. `PRESENCE_ADMIT_ANY_KEY` set to `1` or `true` opens these rooms to any key, for a demonstration. Any other value leaves them shut. It never opens a private room.
6. Private rooms are unchanged: their list decides, and a role does not get anyone in.

## Consequences
- A stranger can neither watch nor be watched.
- **People who used to get in are refused until they have a role**, power users named only in the environment included. A headset without `XR_NOSTR_SECRET` makes a new key at each start and is always refused.
- A demonstration needs the setting, in the environment file the server loads.
- Giving somebody any role, for whatever reason, lets them into every room that is not private.

## Verification
`tests/xr_room_admission.rs`: `the_default_room_admits_only_keys_with_a_role`, `a_member_who_loses_their_role_is_put_out_of_the_default_room`, `without_a_role_store_the_default_room_is_shut`, `a_demonstration_can_open_the_rooms_to_any_key`. `src/services/room_admission.rs`: `the_default_role_of_an_unknown_signer_opens_no_room`, `only_a_plain_yes_opens_the_rooms_and_never_a_private_one`. Run at the verified commit.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

The admission rule is untouched, and is now also asked for a person at a desk, before they enter and every second (ADR-2260). `presence_handler.rs`: getting or making a room became a function, and a joined headset may send one kind of text. `xr_room_admission.rs`: its client moved to a file that `desk_presence.rs` shares; its checks are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

The key is proved by a signed event that names this server, the room and the challenge, in place of a signature on the challenge. Who is admitted, and when that is asked, is untouched: `RoomAdmission` is still asked after the key is proved and before the room exists. In `tests/xr_room_admission.rs` an impostor now writes another key over the signer's, and the case of a DID spelled in capitals is gone, since none is sent.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `xr_room_admission` (14) passes.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The review of ADR-2264 changed which reason a refused sign-in is given in `presence_handler.rs`. Who is admitted, and when `RoomAdmission` is asked, is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; On the merge, with no GPU visible: the server crate's library tests gave 2,324 passed, 0 failed, 52 ignored and `xr_room_admission` 14 passed.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`presence_handler.rs` changes one comment. Admission is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

4 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- A non-private room admits only a key with a stored role (any role), unless PRESENCE_ADMIT_ANY_KEY is on (`src/services/room_admission.rs:230`, `src/handlers/presence_handler.rs`)
- RBAC_DEFAULT_ROLE and POWER_USER_PUBKEYS do not count as a role for a room (`src/services/role_store.rs:480-503`)
- With the any-key setting off, no role store, an error or no answer in 5 s admits nobody to a non-private room (`src/services/room_admission.rs:230`, `src/handlers/presence_handler.rs:49`)
- Members are re-checked each second, unless a look is still pending, and put out when the role has gone (`src/handlers/presence_handler.rs:44`, `desk_seat.rs`)
- An error puts a member out only after five failed looks in a row (`src/handlers/presence_handler.rs:47`)
- PRESENCE_ADMIT_ANY_KEY of 1 or true (any case, trimmed) opens non-private rooms; other values do not (`src/services/room_admission.rs:121`)
- PRESENCE_ADMIT_ANY_KEY never opens a private room (`src/services/room_admission.rs:262`)
- A private room admits only keys on its list; a role does not get anyone in (`src/services/room_admission.rs:212`)
