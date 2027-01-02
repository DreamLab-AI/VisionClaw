---
id: ADR-2239
title: People are drawn from their key and their tracked pose, and begin apart
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d3fa0034586fd02688df1d19a8b8b02cd779142f
verified_paths: [xr-client/scripts/person_look.gd, xr-client/materials/person_common.gdshaderinc, xr-client/scripts/start_spot.gd, xr-client/scripts/avatar.gd, xr-client/scenes/Avatar.tscn, xr-client/rust/src/presence.rs]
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
5. **Starting spots.** A newcomer sends no pose until it has settled. It waits for a pose from everybody on the `joined` list, one second and a fifth more for each of them at most and four in all, and takes the first spot clear of them by 0.9 m, leaving one free for each who said nothing. It stays where it is if that is clear and everybody has said where they are.
6. The spot is taken once for a room, by moving the `XROrigin3D` in the dark (without the dark if another change of view holds it too long), and never after the user has moved it or while they hold something. Nothing on the wire changes.

**2026-12-30, `b9f6800c3`.** The helmet, jacket and gloves follow the same head and controller transforms. The visor, ear covers and collar distinguish the front from the sides. The distant mesh keeps the neck joined to the helmet. The two levels with both hands cost 956 and 336 triangles. The mark and colour still come from the same key bytes.

## Consequences
- A person costs 956 triangles in 4 draws (was 312 in 3), and up to 4 more draws for labels, as before. For eight people that is 5 152 triangles and at most 8 draws more.
- With 64 looks, eight people include a pair alike about one time in three.
- The body turns with every glance, which the person's real shoulders may not do.
- A newcomer is unseen for as long as it waits.
- Somebody who loses the connection and comes back is not moved, even if another has taken their place meanwhile.
- If people wait on silent members and have heard from different ones, two can still choose the same spot.

## Verification
`xr-client/tests/unit/test_person_look.gd`, `test_start_spot.gd` (eight scenes that join at once), `test_avatar_budget.gd` and `test_did_badge.gd`. Run at the verified commit.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 14 clauses hold, 2 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- A newcomer in a clear place is moved all the same if somebody in the room has not said where they are. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- If another change of view takes too long, the move is made without the dark. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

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

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, one of the eight colours (read 2026-12-28).** `person_look.gd` moves the fifth colour to `#b4759c`, clear of the idle agents' slate; the choice of colour and marking from the key is as it was. `presence.rs` changes a comment. The clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `presence.rs` gains the question that a user shows the room. Nothing of how a person is drawn or where they begin. The clauses hold.
- **`b9f6800c3`, the shader of the head, body and hands (read 2027-01-02).** `person_common.gdshaderinc` is now in `verified_paths`. It hangs the body upright under the head, puts a left hand's thumb on its inner side, paints the bands and the crown from the marking, and makes the left cuff pale and the right one dark. Decisions 1 to 3 hold in it.
- **`d3fa00345`, a comment in the shader (read 2027-01-02).** Only a comment in `person_common.gdshaderinc` changes: the zip runs the whole front and is missing only where a band is pale. Nothing is drawn differently.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `ec0f1129d`.** `presence.rs`: a new inbox item, signal and call for what people point at. How people are drawn and where they begin is untouched, and the desktop now gives a key the same colour, held by a fixture both clients' tests read.
- **2026-12-24, `f584eb300`.** `person_look.gd`: both hands come from one mesh, whose thumb the shader puts on the right side, and somebody with five others nearer has a simpler shape with the same outline, colours, bands, crown and visor (ADR-2268, decision 14). Colour and marking still come from the key alone.

**Earlier wording.** This entry replaced 10 sections on 2026-12-26; 9 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2239-people-are-drawn-from-their-key-and-tracked-pose-and-begin-apart.md`; a pointer elsewhere in this record to a re-verification means that text.
