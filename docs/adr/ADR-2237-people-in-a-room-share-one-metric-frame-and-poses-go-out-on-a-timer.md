---
id: ADR-2237
title: People in a room share one metric frame, and their poses go out on a timer
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 6990f052c14f12f4d96bd59dbe00022bc95ac6f3
verified_paths: [src/actors/presence_actor.rs, src/handlers/presence_handler.rs, xr-client/rust/src/pose_pacer.rs, xr-client/rust/src/presence.rs, xr-client/scripts/avatar.gd, xr-client/scenes/Avatar.tscn, tests/xr_room_admission.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session with two headsets; shared volume arrangements or colocation; a change to Codescape's pose cap or to the validators' limits
repo: visionclaw
domain: XR-client
depends_on: [ADR-2236]
relates: [ADR-2020, ADR-2109, ADR-2157, ADR-2239]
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
- Everyone's tracking origin starts at the same place, so people would begin inside each other. ADR-2239 gives them starting spots.
- Since arrangements are not shared, a person pointing at a node points at the same place in the room for everyone, and at the same node only if their volumes have not been moved.

## Verification
Server: `presence_actor` tests, and in `tests/xr_room_admission.rs` `two_members_see_each_other_and_a_stranger_sees_neither`, `a_client_that_stalls_comes_back_to_the_newest_pose` and `one_key_takes_one_place_and_its_newest_session_has_it`. Headset: `pose_pacer` and `presence` tests in `xr-client/rust`, and in `xr-client/tests/unit/test_scene_load.gd` the tests from `test_the_scene_sends_its_head_where_another_draws_it` on. Run at the verified commit.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 19 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- Poses are in metres, Godot axes, in the frame of PeersRoot, which no script moves, turns or scales (`xr-client/scenes/GraphScene.tscn:140-142`, `scripts/graph_scene.gd`)
- The floor is at y = 0 (by search)
- Sticks and teleports move the person through the room frame, not the frame (`xr-client/scripts/graph_scene.gd:6805-6835`)
- How a person has arranged their volumes is not sent to others (`crates/visionclaw-xr-presence/src/wire.rs:24-62`)
- In one session a headset sends at most one pose in 50 ms (`xr-client/rust/src/pose_pacer.rs:27`, `presence.rs:607-613`)
- Only poses the server accepts with a margin are sent, if PRESENCE_HAND_REACH_M is not set below 1.4 m (`pose_pacer.rs:29-33`, `src/actors/presence_actor.rs`)
- The headset is silent during a movement too fast for a person, then sends where they are (`pose_pacer.rs:81-86`, `graph_scene.gd:6166-6168`)
- A hand that would be refused is left out and the head is still sent (`pose_pacer.rs:87-105`)
- A room sends poses on its own 30 Hz timer, not when a pose arrives (`src/actors/presence_actor.rs`)
- Each member gets the newest pose of every other who has sent one since, whether or not they moved (`presence_actor.rs`)
- Nobody is sent their own pose (`presence_actor.rs`)
- After each pose frame the server sends a WebSocket ping carrying its sequence (`src/handlers/presence_handler.rs:689-697`)
- A session with six unanswered pose frames is passed over until it answers, then gets the newest poses (`presence_actor.rs`, `presence_handler.rs:587-609`)
- Joins and leaves are queued for every session, even one that is behind (`presence_actor.rs`)
- Being behind on poses puts nobody out; a session silent to pings for over 30 s is still closed (`presence_handler.rs:574-579`)
- A verified headset join by a key already there in a headset replaces the older session, closed with 4410 (`presence_actor.rs`, `presence_handler.rs:58`)
- What a replaced headset session still sends is ignored (`presence_actor.rs`)
- A headset closed with 4410 does not rejoin until its user asks (`xr-client/scripts/graph_scene.gd:6469-6472`)
- The 0x43 byte layouts are unchanged by this decision (`crates/visionclaw-xr-presence/src/wire.rs:24-62`, `room_frame.rs:52-73`)

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, a comment on joining (read 2026-12-28).** `presence.rs` now says that a headset without a readable key has no room session; the change in the file is that comment. Pacing, what is sent and the handling of a 4410 close are unchanged. The clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `presence_actor.rs`: with each round of the list of people a room asks who may be told of an open question, only while there is one. Poses, their timer and the ping are untouched. `presence.rs` gains the question in what a headset says of its user; pacing and what a pose holds are unchanged. The clauses hold.
- **`6990f052c`, a question does not hold up a room (read on 2026-12-29).** `presence_actor.rs`: the look for who may be told of an open question no longer works on the thread that sends the poses (45 ms in one piece before, 0.4 ms now, as without a question; `a_question_does_not_hold_up_the_room` in `tests/candidate_routes.rs`, which was run). The 30 Hz timer, who gets which pose and the ping are untouched. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `ec0f1129d`.** Poses, their timer, the pings and the one session of a key in a headset are untouched. People at desks take places in the room but have no pose and are sent none; a key may be at a desk and in a headset at once (ADR-2260). `presence.rs` (headset): a new inbox item, signal and call for what people point at.
- **2026-12-24, `c0768af8e`.** The room frame has one encoder and decoder, `room_frame.rs`, used by the actor and by the headset. Who gets which pose, the timer and the ping are unchanged, and the frame is the same byte for byte: the golden file was recorded from the old writer, and an actor test holds the new one to it.

**Earlier wording.** This entry replaced 8 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2237-people-in-a-room-share-one-metric-frame-and-poses-go-out-on-a-timer.md`; a pointer elsewhere in this record to a re-verification means that text.
