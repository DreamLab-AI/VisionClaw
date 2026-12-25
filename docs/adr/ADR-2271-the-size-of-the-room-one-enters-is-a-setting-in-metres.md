---
id: ADR-2271
title: The size of the room one enters is a setting in metres
date: 2026-12-25
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2166]
verified_commit: d63370f065aa99eef46ac8f3f0e4774bb25697fb
verified_paths: [crates/visionclaw-domain/src/types/headset_config.rs, crates/visionclaw-domain/src/config/xr.rs, src/settings/api/settings_routes.rs, client/src/features/control-center/registry/groups/headset.ts, client/src/features/control-center/registry/headsetFields.json, xr-client/data/headset_fields.json, xr-client/scripts/room_size.gd, xr-client/scripts/space_portals.gd]
owner: jjohare
review_trigger: the first headset session in a room at the default size (frame rate, the dim, half of the graph below the floor); a wish to teleport or fly faster in it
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

1. **One setting, in metres.** `headset.roomWidthM` in the `visual` settings document is the width of an entered room; the room is half as high, as before. It goes from 6 to 66 m in steps of 6 and is 60 m unless changed. The presence protocol carries poses up to 49.5 m from the origin along each axis. A room is entered facing any way, so its corners decide: at 66 m they are 46.7 m from where it was entered, at 72 m they would be past the limit, and somebody there would stand still for everybody else. Both grips can still pull a room further than that. A wearer who goes past the limit while others are there is told so in the view.
2. **One definition.** `headset_config::ROOM_WIDTH_M` in Rust holds range, step, default and words. Both panels load the JSON emitted from it, a test pins the copies, and the server refuses a write outside the range with 400. A stored value nobody can use counts as none.
3. **Whose it is.** The desktop (Look › Headset) sets the size for everybody, under the same rule as every shared setting. The headset (Show › In view) sets one's own, kept on that headset, because how large a space is comfortable differs between people, and the size of one's view moves nothing for anybody else. A wearer whose size equals the shared one has none of their own and follows it.
4. **A change shows at once.** Somebody inside a room gets the new size in the dark, as with Fit view. What the grips had done to it is dropped: the size asked for is the size seen. Fit view gives back the size set.
5. **What follows the room is worked out in one script**, `room_size.gd`, from the room's metres:
   - **Middle:** half the room's height above the floor, but never more than 1.5 m. A room pulled large by hand has its middle there too, so a large room has part of the graph below the floor, whose marks are see-through.
   - **Portals** are drawn at their own size round a 6 m room and larger round a wider one, so they are seen as large as ever.
   - **Rays** reach from corner to corner and never less than 30 m; a node in hand stays as far off as it was caught, where it used to leap to 6 m.
   - **Both grips** go from 0.3 m to 300 m of width in every room, as they did in the 6 m one. They work about a point that comes towards the wearer as the portals move away; about the middle of all boxes, a 60 m room made small would end some 11 m ahead.
   - A room wider than 6 m opens in the dark even with motion allowed, as the merged space does.
6. **What stays.** Nodes, links, names and levels of detail are measured in metres of the world and already come out the same. People are life-size. Teleport (6 m) and flight (1.5 m/s) stay as they are in a room pulled large by hand. The scanned scene keeps its 6 m as a room of its own, because at life size it is walked in the merged space (ADR-2178). The ring outside keeps its boxes: larger ones would run into each other.
7. **`xr.room_scale` stays readable and unused.** It was a factor and this is metres, so it is not given a new meaning. Removing it would break stored settings; it goes with the next change of that format.

## Consequences

- Everybody who has set nothing finds a 60 m room after this. Today's room is the setting's smallest value.
- The portals of a large room stand about 50 m away. They are entered by pointing or from the panel; walking into one takes a flight.
- A change of the shared size also takes away what a wearer's grips did to a room, unless that wearer has a size of their own.
- **Known limit:** two wearers whose rooms differ in size do not point at the same place: a pointing ray is sent as it lies in the room frame, and the graph behind it lies elsewhere for the other. A selection and a held node do land, because they are sent as nodes.
- A headset older than this ignores the setting and keeps its 6 m room. A server older than this stores the value unchecked, and the headset checks it.

## Verification

- `cargo test -p visionclaw-domain`, and 33 server tests of the settings routes (a size outside the range is refused and changes nothing). Client: 625 tests of the control centre, settings and store, registry test c8 among them, and `tsc` without a message.
- Headset: 684 Rust tests; GUT, headless, 1,215 tests, 1,212 passed, 3 pending for want of a GL renderer. `test_room_size.gd` (21) covers both ends, the default, whose size holds, the dark, Fit view, the grips' ends, and a 6 m room pulled to ten times against a 60 m one.
- 25 faults planted in the headset's scripts. All are caught; one, a size chosen while Back was still in the dark, only after a test was added for it.
- Draw calls / triangles, software GL, 1,500 nodes, 6,000 and 5,600 links in the volumes, five people and ten agents in the room, looking ahead, left, back and down:

| Room | Ahead | Left | Back | Down |
|---|---|---|---|---|
| 6 m | 30 / 84,162 | 24 / 26,338 | 24 / 26,256 | 30 / 83,433 |
| 6 m pulled to ten times by the grips | 22 / 77,988 | 21 / 20,422 | 21 / 17,514 | 24 / 78,876 |
| 60 m | 25 / 78,646 | 21 / 20,470 | 22 / 17,632 | 25 / 78,906 |
| 96 m | 25 / 78,616 | 21 / 20,440 | 22 / 17,542 | 25 / 78,906 |

  No view was over the frame budget, and a node's radius is 3 cm in all four. The large rooms show no names from where the wearer stands, because names end at 1.5 m; the room pulled by hand does the same.
- Outside a room nothing grew: `perf/shipping_scene.gd` drew 37 calls / 80,865 triangles in the overview and 37 / 85,770 with a crowd, complete and inside the budget.
- One difference from the picture made by hand: there the grips leave the wearer some 11 m off the middle, and here Enter puts them in it, as it always has, so more links pass close by.
- **Not tried:** a headset. Frame rate in the lenses, how the dark feels, half of the graph below the floor, portals of that size in stereo and pointing over 50 m are unproven.
