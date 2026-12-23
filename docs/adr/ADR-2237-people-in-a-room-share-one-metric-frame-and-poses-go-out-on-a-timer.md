---
id: ADR-2237
title: People in a room share one metric frame, and their poses go out on a timer
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 631985936fab7dd43e4e3e7a5afa71f7ba22a533
verified_paths: [src/actors/presence_actor.rs, src/handlers/presence_handler.rs, xr-client/rust/src/pose_pacer.rs, xr-client/rust/src/presence.rs, xr-client/scripts/avatar.gd, xr-client/scenes/Avatar.tscn, tests/xr_room_admission.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session with two headsets; shared volume arrangements or colocation; a change to Codescape's pose cap or to the validators' limits
repo: visionclaw
domain: XR-client
depends_on: [ADR-2236]
relates: [ADR-2020, ADR-2109, ADR-2157]
evidence_class: source+test
acceptance_boundary: Unit tests, headless scene tests, software-rendered images and two clients on a real presence socket in one process. It does not establish anything in a headset, between two headsets, over a real network or against Codescape.
---

# ADR-2237 — People in a room share one metric frame, and their poses go out on a timer

> **Proposed 2026-12-23.** Written by an engineer; the owner has not ruled on it.

## Context
- The headset had the code to send its pose and nothing called it, so nobody saw anybody move.
- Other people were drawn under `GraphRoot`, whose scale fits the graph into the room, so they were centimetres high.
- The server sent a frame to everyone for every pose it took in: with n members, n(n-1) frames a tick. Its count of queued frames was never lowered, and a session whose mailbox was full was put out.
- A key whose connection had died was refused as a duplicate until the dead session timed out.
- The validators put out a member who sends ten bad poses in a second, and a teleport glide is faster than they allow. Codescape relays 20 poses a second.

## Decision
1. **One frame.** Poses are in metres, in Godot axes, floor at y = 0, in the frame of the scene's `PeersRoot`, which nothing moves, turns or scales. Sticks and teleports move a person through it. Volume arrangements are each person's own and are not shared.
2. **Sending.** A headset sends at most one pose in 50 ms, and only one the validators accept with a margin. It is silent during a movement too fast for a person, and then sends where the person is. A hand that would be refused is left out.
3. **Fan-out.** A room sends on its own 30 Hz timer, to each member the newest pose of every other member who has moved since that member was last sent one. Nobody is sent their own.
4. **Slow sessions.** After each pose frame the server sends a WebSocket ping naming it. A session with six unanswered is passed over until it answers, and then gets the newest poses. Joins and leaves are never dropped, and slowness puts nobody out.
5. **One key, one session, the newest.** A verified join by a key already in the room replaces the older session, which is closed with 4410. What the older one still sends is ignored. A headset closed with 4410 does not go back in unasked.
6. The `0x43` layouts do not change.

## Consequences
- A pose waits up to 33 ms on the server for the timer.
- A client whose answers take longer than 200 ms gets fewer than 30 frames a second, and is never sent old ones.
- Two headsets cannot share a key in one room: the second puts the first out.
- Everyone starts at the same origin, so two people who join and do not move stand in each other. Each sees the other faded, with a ring on the floor.
- Since arrangements are not shared, a person pointing at a node points at the same place in the room for everyone, and at the same node only if their volumes have not been moved.

## Verification
Server: `presence_actor` tests, and in `tests/xr_room_admission.rs` `two_members_see_each_other_and_a_stranger_sees_neither`, `a_client_that_stalls_comes_back_to_the_newest_pose` and `one_key_takes_one_place_and_its_newest_session_has_it`. Headset: `pose_pacer` and `presence` tests in `xr-client/rust`, and in `xr-client/tests/unit/test_scene_load.gd` the tests from `test_the_scene_sends_its_head_where_another_draws_it` on. Run at the verified commit.
