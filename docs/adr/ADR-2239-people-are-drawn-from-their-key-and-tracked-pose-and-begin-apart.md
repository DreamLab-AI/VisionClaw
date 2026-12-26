---
id: ADR-2239
title: People are drawn from their key and their tracked pose, and begin apart
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [xr-client/scripts/person_look.gd, xr-client/scripts/start_spot.gd, xr-client/scripts/avatar.gd, xr-client/scenes/Avatar.tscn, xr-client/rust/src/presence.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session with two headsets; a change to the domain palette or agent colours; body tracking or colocation
repo: visionclaw
domain: XR-client
depends_on: [ADR-2237]
relates: [ADR-2107, ADR-2109]
evidence_class: source+test
acceptance_boundary: Headless scene tests, simulated colour blindness and software-rendered images. It does not establish how this looks or feels in a headset, frame times on a GPU, or two real headsets joining over a network.
---

# ADR-2239 — People are drawn from their key and their tracked pose, and begin apart

> **Proposed 2026-12-23.** Written by an engineer. The owner asked for better avatars in general terms and has not ruled on these choices.

## Context
- Another person was a light-blue ball, the shape and nearly the colour of a graph node. Nothing showed which way they faced or who they were but the name.
- Only the head and hands are tracked.
- Everybody began at the room's origin (ADR-2237), inside each other.

## Decision
1. **Shape.** A head with a visor in front, and below it a neck and chest without arms or legs. The body is placed by the head alone: under it, upright, turned the way it faces. No movement is drawn that was not tracked.
2. **Hands** point along the controller's aim. The thumb is on the inner side; the left cuff is pale, the right one dark.
3. **Look.** SHA-256 of the lower-case key picks one of eight colours and one of eight markings (none to three bands, with or without a pale crown), so it is the same on every headset. Two people can get the same look; it is never changed to avoid that, and the name is what identifies.
4. **Labels.** The badge keeps its words, in one line of small print, and goes beyond 2.6 m unless it warns that nobody checked the key. Names are kept to one line, so that one cannot cover the badge, and cut at 24 characters. All labels go at 5 m with the rest of the level of detail, as before.
5. **Starting spots.** A newcomer sends no pose until it has settled. It waits for a pose from everybody on the `joined` list, one second and a fifth more for each of them at most and four in all, and takes the first spot clear of them by 0.9 m, leaving one free for each who said nothing. It stays where it is if that is clear.
6. The spot is taken once for a room, by moving the `XROrigin3D` in the dark, and never after the user has moved it or while they hold something. Nothing on the wire changes.

## Consequences
- A person costs 956 triangles in 4 draws (was 312 in 3), and up to 4 more draws for labels, as before. For eight people that is 5 152 triangles and at most 8 draws more.
- With 64 looks, eight people include a pair alike about one time in three.
- The body turns with every glance, which the person's real shoulders may not do.
- A newcomer is unseen for as long as it waits.
- Somebody who loses the connection and comes back is not moved, even if another has taken their place meanwhile.
- If people wait on silent members and have heard from different ones, two can still choose the same spot.

## Verification
`xr-client/tests/unit/test_person_look.gd`, `test_start_spot.gd` (eight scenes that join at once), `test_avatar_budget.gd` and `test_did_badge.gd`. Run at the verified commit.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`presence.rs`: a failed dial now reports its reason (a new inbox item and the `connection_failed` signal). How people are drawn and placed is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`presence.rs`: a new inbox item, signal and call for what people point at. How people are drawn and where they begin is untouched, and the desktop now gives a key the same colour, held by a fixture both clients' tests read.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`avatar.gd` takes invisible and reordering characters out of the name on a plate, and calls a name that draws nothing no name. The look, the badge and the starting places are untouched; the name still identifies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (876 passed, 3 pending, of 879). No headset was used.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

`presence.rs` signs in with an event. The look and the starting place of a person still come from the key, which is the one that signs.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the headset's Rust tests (808 passed, 3 ignored) and the GUT suite headless (934 passed, 3 pending, of 937) pass.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

`presence.rs`: only a time limit in one test.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the headset's Rust tests (828 passed, 3 ignored) and the GUT suite headless (979 passed, 3 pending, of 982) pass.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

In `Avatar.tscn` the name and the badge joined the group that `text_batch.gd` draws in one call: same place, font and colours. `presence.rs` reads the room frame through the shared codec. Colour, marking and starting spots are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

The meshes are made once for everybody, and the shader mixes in the colour and mark of the person's key. Shapes, colours, marks, the fade and the ring on the floor are as they were: a picture before and after differs only by thin edges.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`person_look.gd`: both hands come from one mesh, whose thumb the shader puts on the right side, and somebody with five others nearer has a simpler shape with the same outline, colours, bands, crown and visor (ADR-2268, decision 14). Colour and marking still come from the key alone.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`person_look.gd`: head and body are one mesh, whose body the shader hangs from the neck and turns. Shapes, colours, bands, cuffs and the ring are as they were, compared with main side by side.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 14 clauses hold, 2 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

9 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A newcomer in a clear place is moved all the same if somebody in the room has not said where they are. (VC-RECORDS-WORDING)
- If another change of view takes too long, the move is made without the dark. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- A person is a head with a visor in front, a neck and a chest, without arms or legs (`xr-client/scripts/person_look.gd`)
- The body is placed by the head alone: under it, upright, turned the way it faces (`xr-client/scripts/avatar.gd:274-289`)
- No untracked movement is drawn, except a hand flagged tracked with an all-zero pose, put at a guessed offset (`avatar.gd:260-270`, `xr-client/rust/src/presence.rs`)
- Hands point along the controller's aim; the left cuff is pale and the right one dark (`xr-client/scenes/GraphScene.tscn:111`, `person_look.gd:91-93`)
- SHA-256 of the lower-case key picks one of eight colours and one of eight markings; clashes are not changed (`person_look.gd`, `test_person_look.gd`)
- The badge goes beyond 2.6 m, back at 2.4 m, unless it warns that nobody checked the key (`avatar.gd:121`)
- Names are one line, cut at 24 characters; all labels go at 5 m (`avatar.gd:147-171`, `xr-client/rust/src/lod.rs:13`)
- A newcomer sends no pose until it has settled (`xr-client/scripts/graph_scene.gd:6167`)
- It waits for a pose from everybody listed, 1 s plus 0.2 s for each at most, and 4 s in all (`xr-client/scripts/start_spot.gd`, `graph_scene.gd:1507-1509`)
- It takes the first spot clear by 0.9 m, leaving one free for each silent member (`start_spot.gd:86-96`, `test_start_spot.gd`)
- The spot is taken once for a room, by moving XROrigin3D (`start_spot.gd`, `graph_scene.gd`)
- The rig is never moved after the user has moved it or while they hold something (`graph_scene.gd`)
- Nothing on the wire changes for the starting spot (`start_spot.gd`, `xr-client/rust/src/presence.rs`)
- A settled person who loses the connection and returns is not moved (`start_spot.gd`)
