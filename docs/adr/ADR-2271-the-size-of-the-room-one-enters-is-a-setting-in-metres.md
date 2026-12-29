---
id: ADR-2271
title: The size of the room one enters is a setting in metres
date: 2026-12-25
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2166]
verified_commit: d77d26b630e0cc6ebf998540bfe42b10d77c9a3b
verified_paths: [crates/visionclaw-domain/src/types/headset_config.rs, crates/visionclaw-domain/src/config/xr.rs, src/settings/api/settings_routes.rs, client/src/features/control-center/registry/groups/headset.ts, client/src/features/control-center/registry/headsetFields.json, xr-client/data/headset_fields.json, xr-client/scripts/room_size.gd, xr-client/scripts/space_portals.gd]
owner: jjohare
review_trigger: the first headset session in a room at the default size (frame rate, the dim, half of the graph below the floor); unease in fast flight
repo: visionclaw
domain: XR-client
relates: [ADR-2158, ADR-2166, ADR-2170, ADR-2178, ADR-2189, ADR-2263, ADR-2270]
evidence_class: source+test
acceptance_boundary: headless tests and software-GL pictures of layout, sizes, draw calls and triangles; nobody has stood in a room of this size in a headset, and the frame rate there is not measured
---

# ADR-2271 — The size of the room one enters is a setting in metres

## Context

- Enter gave a box a room of 6 × 3 × 6 m, a constant in `space_portals.gd`. The owner pulls the graph to about ten times its size with both grips every time.
- His standing rule: no scales or factors in the code. The stored setting's own range and default carry a size, and every panel shows that same setting.
- The server has long stored `xr.room_scale`, a factor that nothing reads.

## Decision

1. **One setting, in metres.** `headset.roomWidthM` in the `visual` settings document is the width of an entered room; the room is half as high, as before. It goes from 6 to 66 m in steps of 6 and is 60 m unless changed. The presence protocol carries poses up to 49.5 m from the origin along each axis. A room is entered facing any way, so its corners decide: at 66 m they are 46.7 m from where it was entered, at 72 m they would be past the limit, and somebody there would stand still for everybody else. Both grips can still pull a room further than that. A wearer who goes past the limit while others are there is told so in the view, and again when somebody else joins.
2. **One definition.** `headset_config::ROOM_WIDTH_M` in Rust holds range, step, default and words. Both panels load the JSON emitted from it, a test pins the copies, and the server refuses a write outside the range with 400. A stored value nobody can use counts as none.
3. **Whose it is.** The desktop (Look › Headset) sets the size for everybody, under the same rule as every shared setting. The headset (Show › In view) sets one's own, kept on that headset, because how large a space is comfortable differs between people, and the size of one's view moves nothing for anybody else. A wearer whose size equals the shared one has none of their own and follows it.
4. **A change shows at once.** Somebody inside a room gets the new size in the dark, as with Fit view. What the grips had done to it is dropped: the size asked for is the size seen. Fit view gives back the size set.
5. **What follows the room is worked out in one script**, `room_size.gd`, from the room's metres:
   - **Middle:** half the room's height above the floor, but never more than 1.5 m. A room pulled large by hand has its middle there too, so a large room has part of the graph below the floor, whose marks are see-through.
   - **Portals** are drawn at their own size round a 6 m room and larger round a wider one, so they are seen as large as ever.
   - **Rays** reach from corner to corner and never less than 30 m; a node in hand stays as far off as it was caught, where it used to leap to 6 m.
   - **Both grips** go from 0.3 m to 300 m of width in every room, as they did in the 6 m one. They work about a point that comes towards the wearer as the portals move away; about the middle of all boxes, a 60 m room made small would end some 11 m ahead.
   - A room wider than 6 m opens in the dark even with motion allowed, as the merged space does.
   - **Names** go by the angle they take: in a room ten times as wide as the 6 m one they are read ten times as far off (whole to 10 m, gone at 15) and written larger with the distance, so that a name at 10 m is as large to the eye as one at 1 m was. No name nearer than 1 m is larger than before, and as many are shown as before.
   - **Flight:** a full push crosses every room in 4 s, so 15 m/s in 60 m; a light push stays as slow as ever, for going about among the nodes. It never passes 16.5 m/s, because no pose faster than 18 m/s is sent to the others. The graph passes the eye as it did in the 6 m room, but the floor and people pass faster. So the edge of the view darkens by as much as the flight is faster than 1.5 m/s, and clears when it ends. Only a hand that is tracked flies: the stick of a lost one keeps its last value. A push into the corner of the stick is no faster than one straight ahead.
   - **A teleport** goes ten times as far too: across the room, from wall to wall. A ray flatter than 3 degrees below level is no aim, which ended it some 24 m off; that angle now shrinks as the reach grows, for the stick and a bare hand. In a 6 m room and outside it is as it was. A bare hand's pinch at a level or raised ray turns, as before. From inside the room nobody lands outside its walls; who has flown out, or made the room small by hand, goes about freely. The height never changes. It is made in the dark, as before.
   - **The veil** that dims a real room lies beyond the far corner.
   - All of this goes by the room as it stands, hands' scale included. A room pulled large by hand has it too.
6. **What stays.** Nodes, links and levels of detail are measured in metres of the world and already come out the same. People are life-size. Outside a room names, flight and teleports are as they were. The scanned scene keeps its 6 m as a room of its own, because at life size it is walked in the merged space (ADR-2178). The ring outside keeps its boxes: larger ones would run into each other.
7. **`xr.room_scale` stays readable and unused.** It was a factor and this is metres, so it is not given a new meaning. Removing it would break stored settings; it goes with the next change of that format.

## Consequences

- Everybody who has set nothing finds a 60 m room after this. Today's room is the setting's smallest value.
- The portals of a large room stand about 50 m away. They are entered by pointing, from the panel, or by flying into one.
- A change of the shared size also takes away what a wearer's grips did to a room, unless that wearer has a size of their own.
- **Known limit:** two wearers whose rooms differ in size do not point at the same place: a pointing ray is sent as it lies in the room frame, and the graph behind it lies elsewhere for the other. A selection and a held node do land, because they are sent as nodes.
- **Known limit:** at 50 m a tenth of a degree of the hand moves the landing by some 4 m. The ring shows where it will be.
- After a change of server the size of the old one holds until the new one answers. If its settings cannot be read, the default holds, until a later try succeeds. A read that fails after one that worked changes nothing.
- A headset older than this ignores the setting and keeps its 6 m room. A server older than this stores the value unchecked, and the headset checks it.

## Verification

- `cargo test -p visionclaw-domain`, and 33 server tests of the settings routes (a size outside the range is refused and changes nothing). Client: 625 tests of the control centre, settings and store, registry test c8 among them, and `tsc` without a message.
- Headset: 685 Rust tests; GUT, headless, 1,229 tests, 1,226 passed, 3 pending for want of a GL renderer. `test_room_size.gd` (32) covers both ends, the default, whose size holds, the dark, Fit view, the grips' ends, a 6 m room pulled to ten times against a 60 m one, names, flight, teleports and the veil.
- 43 faults planted in the headset's scripts. All are caught, five of them only after a test was added: a size chosen while Back was still in the dark, the grips' release on a new size, the size read again after a change of server, and the teleport's reach by hand and by stick.
- Draw calls / triangles, software GL, 1,500 nodes, 6,000 and 5,600 links in the volumes, five people and ten agents in the room, looking ahead, left, back and down:

| Room | Ahead | Left | Back | Down |
|---|---|---|---|---|
| 6 m | 30 / 84,162 | 24 / 26,338 | 24 / 26,256 | 30 / 83,433 |
| 6 m pulled to ten times by the grips | 26 / 78,739 | 21 / 21,899 | 21 / 17,861 | 27 / 80,436 |
| 60 m | 28 / 79,585 | 21 / 22,007 | 22 / 17,723 | 28 / 80,574 |
| 66 m | 28 / 79,615 | 21 / 22,037 | 22 / 17,693 | 28 / 80,604 |

  No view was over the frame budget, and a node's radius is 3 cm in all four. Before names went by the size of the room, 60 m took 25 / 78,646 ahead and showed none; now it shows 8, as the 6 m room does. The darkening in fast flight is one draw call more while it is seen.
- Outside a room nothing grew: `perf/shipping_scene.gd` drew 37 calls / 80,865 triangles in the overview and 37 / 85,770 with a crowd, complete and inside the budget.
- One difference from the picture made by hand: there the grips leave the wearer some 11 m off the middle, and here Enter puts them in it, as it always has, so more links pass close by.
- **Not tried:** a headset. Frame rate in the lenses, how the dark feels, half of the graph below the floor, portals of that size in stereo and pointing over 50 m are unproven.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 19 clauses hold, 1 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Choosing an agent ends at 30 m in every room; nodes follow the size of the room (`selection.rs:113`). (VC-AGENT-RAY-30M)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 6. Nodes, links and levels of detail come out the same in metres, and people are life-size

**Holds**

- 1. headset.roomWidthM in the visual document is the width of an entered room, half as high; 6 to 66 m in steps of 6, 60 by default (`crates/visionclaw-domain/src/types/headset_config.rs:29-38`, `xr-client/scripts/room_size.gd`)
- 1. The protocol carries poses to 49.5 m per axis; at 66 m the corners stay inside (`xr-client/rust/src/pose_pacer.rs:29`, `src/actors/presence_actor.rs:415`)
- 1. A wearer past the limit while others are there is told in the view, and again when somebody joins (`xr-client/scripts/graph_scene.gd:6182-6186`)
- 2. One Rust definition; both panels load JSON emitted from it; a test pins the copies (`headset_config.rs`, `groups/headset.ts`)
- 2. A write outside the range is refused with 400; an unusable stored value counts as none (`src/settings/api/settings_routes.rs:1438`, `room_size.gd`)
- 3. The desktop (Look > Headset) sets it for everybody under the same rule as every shared setting (`ia.json:1597`, `src/middleware/rbac_gate.rs:209-212`)
- 3. The headset (Show > In view) sets one's own, kept there; a size equal to the shared one is no own size (`xr-client/scripts/hud_show_pages.gd:67`, `graph_scene.gd:2519-2528`)
- 4. Somebody inside a room gets the new size in the dark; what the grips did is dropped; Fit view gives back the size set (`space_portals.gd:595-603`, `graph_scene.gd:2537-2544`)
- 5. Middle: half the height, never more than 1.5 m above the floor (`room_size.gd`, `space_portals.gd:197`)
- 5. Portals are drawn larger round a wider room, at their own size round 6 m (`room_size.gd`, `space_portals.gd`)
- 5. Both grips go from 0.3 m to 300 m of width in every room, about a point that comes towards the wearer (`room_size.gd`, `graph_scene.gd`)
- 5. A room wider than 6 m opens in the dark even with motion allowed (`space_portals.gd:643-644`)
- 5. Names: whole to 10 m and gone at 15 in a 60 m room, larger with distance, none larger nearer than 1 m, as many as before (`label_budget.gd:20-21`, `xr-client/rust/src/title_pick.rs`)
- 5. Flight: full push crosses every room in 4 s, a light push stays slow, never above 16.5 m/s, tracked hands only, a corner push is no faster (`room_size.gd`, `graph_scene.gd`)
- 5. The edge of the view darkens with flight faster than 1.5 m/s and clears when it ends (`xr-client/scripts/travel_tunnel.gd`, `graph_scene.gd:4113-4117`)
- 5. A teleport goes ten times as far in 60 m, and is made in the dark (`room_size.gd`, `graph_scene.gd:4103`)
- 5. The veil lies beyond the far corner, and all of this goes by the room as it stands with the hands' scale (`room_size.gd`, `graph_scene.gd:4121-4125`)
- 6. The scanned scene keeps its 6 m as a room of its own; the ring keeps its boxes; outside a room names, flight and teleports are as they were (`xr-client/scripts/splat_volume.gd:56`, `space_portals.gd`)
- 7. xr.room_scale stays readable and unused (`crates/visionclaw-domain/src/config/xr.rs:26-29`, `src/config/path_accessible_impls.rs:393`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d244bb982`, one writer for the constraints on the card.** `settings_routes.rs`: only the constraint settings changed. The size of the room is stored and checked as before. The clauses hold.
- **`d40acfde3`.** A teleport by stick or hand now lands within the walls of an entered room (`_landing` in `graph_scene.gd`), and the least angle for aiming shrinks with the reach in both `stick_travel.gd` and `hand_gesture.rs`. In `settings_routes.rs` only the names of physics fields are handled differently; the check of the room's size is untouched. The clauses hold, with the difference listed earlier; how well one can aim cannot be judged from source.
- **`7e3f4b48e`, physics writes, and one visual key that can be unset (2026-12-28).** `settings_routes.rs` changes how physics and quality-gate writes are committed and gains `DELETE /api/settings/visual/{key}`, which removes only a key of `rendering.agentColors`. The merge and range check of the visual document, and so the refusal of a room width outside its range, did not change. The clauses hold; the point under **Differs** stands.
- **`ad200cbab`, a layout reset tells everything of the new physics before the nodes move (read 2026-12-28).** `settings_routes.rs` changed in `reset_layout` only. The visual document and the check of the room's size are untouched. The clauses hold.
- **`e6a2afc06`, a rendering save and a quality-gate update wait for a physics write (read 2026-12-28).** `settings_routes.rs`: only the rendering route and the quality gates changed. The visual document and the check of the room's size are untouched. The clauses hold.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `settings_routes.rs`: a layout reset leaves "Rest when settled" as it is. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-25, `61caeab54`.** Decision 5's teleport reaches from wall to wall, and two known limits are gone, as written above. The setting, its range, its default and who sets it are untouched.

**Earlier wording.** This entry replaced 6 sections on 2026-12-26; 3 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md`; a pointer elsewhere in this record to a re-verification means that text.
