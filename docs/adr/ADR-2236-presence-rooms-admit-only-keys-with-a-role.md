---
id: ADR-2236
title: Presence rooms admit only keys with a role
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 22ae8dbfa712c1a99a805bedf0529d6ee6f2bbd7
verified_paths: [src/services/room_admission.rs, src/handlers/presence_handler.rs, crates/visionclaw-xr-presence/src/ports/mod.rs, tests/xr_room_admission.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the NIP-29 source of membership in ADR-2157 being built; a change to what a role means or to who may be given one
repo: visionclaw
domain: IDENTITY-authority-chain
depends_on: [ADR-2157]
amends: [ADR-2157]
relates: [ADR-2237]
evidence_class: source+test
acceptance_boundary: Library tests and tests over a real presence socket with real signatures and an in-memory role store. It does not establish a run against a live server, a live role store or a headset.
---

# ADR-2236 — Presence rooms admit only keys with a role

> **Proposed 2026-12-23.** Written by an engineer. The owner asked for the multi-user system to be improved and has not chosen this rule in their own words. It narrows decision 7 of ADR-2157, which they confirmed on 2026-10-30. Accepting it is the owner's act.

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
