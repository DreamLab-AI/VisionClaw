---
id: ADR-2242
title: Bare hands drive the controller path on the Quest
date: 2026-12-23
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/rust/src/hand_gesture.rs, xr-client/scripts/hand_input.gd, xr-client/scripts/headset_config.gd, xr-client/addons/visionclaw_quest/quest_export.gd]
owner: jjohare
review_trigger: the owner accepts or rejects this record; the first session on a Quest 3; a change to the controller press thresholds; the first APK
repo: visionclaw
domain: XR-client
depends_on: [ADR-2165]
relates: [ADR-2033, ADR-2134, ADR-2236]
---

# ADR-2242 — Bare hands drive the controller path on the Quest

> **Proposed 2026-12-23.** Written by an engineer. The owner asked for as much as possible of the Quest interface with testing deferred, and has not ruled on these choices.

## Context
- The Quest 3 is the ship target, but nothing read hand joints, and the action map bound a pinch to the stick.
- The controller path has one press state and one owner per hand. A second path for hands would have to repeat all of it.
- The vision system loses hands, and takes other movements for pinches.
- An Android app has no environment, which is where the client looked for its server and key. The preset asked for permissions that no code used.

## Decision
1. **A hand is a controller.** Joints become a ray, trigger, grip and Menu button in pure Rust, written to a virtual tracker that the controller node listens to. No scene code asks whether a press came from a hand, except for haptics, the ray, touch size and travel.
2. **Gestures.** Index pinch: trigger. Fist: grip. Middle-finger pinch: Menu. Fingertip through a panel: press. Open palm held to the face: bring the panel within reach. Pinch at the floor, held for 0.25 s: teleport on release. Pinch at nothing, pulled sideways: turn. Both hands do everything, so there is no handedness setting.
3. **Nothing by accident.** Every gesture must be seen open first and has hysteresis. No pinch begins with the palm to the face, which Meta reserves for the system. A lost hand is held for 0.15 s, then released, and must open again. A hand more than 55 cm under the eyes is at rest: it does not teleport, turn, press Menu or summon (pinch and fist still work there). A pointing hand with its thumb on a curled finger is not a Menu pinch. A pinch near the panel, or with the menu open, moves nobody. Without the headset's focus, or while the app is paused, hands let go and are hidden.
4. **Controllers win.** Held controllers take over at once, hands after 0.25 s, with an untracked frame between.
5. **Only on Android** are the hand extensions requested, so SteamVR sessions are unchanged.
6. **Standalone settings.** Address and names come from `user://headset.cfg` when there is no environment. The key is made on the device and stays there. The server's admission rules are unchanged. An Android headset now always signs with its device key, so it never falls back to the dev bearer: until that key has a role, its writes are refused.
7. **The build** uses Godot's own OpenXR export and a small manifest plugin, not the vendors plugin. It asks for internet, hand tracking and, on demand, the microphone.
8. **Quest defaults:** Compatibility renderer (Invariant 1), at most 90 Hz, foveation, low-cost visuals. Godot's own documentation is not of one mind: the XR setup page recommends Mobile for a Quest 3, the Android deployment page advises Compatibility. Compatibility is chosen because it is the renderer every existing headset session and test has used. It gives up compute shaders, variable rate shading, debanding, depth of field, the RGB10A2 buffer and HDR output; nothing in the scene uses the first five, and banding in the sky and stacked glows is to be looked at on the device. MultiMesh custom data is 16-bit there.

## Consequences
- A change to the controller path reaches hands without work, and so does a fault in it.
- The thresholds come from a model hand and Meta's guidance. They must be tuned on people.
- The middle-finger pinch is the least reliable gesture. The palm does not need it, but the node menu does.
- Hands get a teleport and a snap turn that controllers do not have.
- There is no passthrough. There is no way yet to type a server address in the headset, and the sockets have no TLS.
- Hands add 3 312 triangles and two draw calls, against the allocator's 95 000 and 48.
- The export does not mark head tracking as required (Godot's own manifest entry), which a store submission would need. Side-loading does not.

## Verification
`rust/src/hand_gesture.rs` unit tests on synthetic joints; `xr-client/tests/unit/test_hand_input.gd` (the real GraphScene driven by synthetic `XRHandTracker`s), `test_headset_config.gd` and `test_xr_config.gd`. Images: `tests/visual/hands_capture.gd`. The arm64 library was built, and the export wrote its manifest and stopped at Gradle for want of the Android SDK. **Partial** because no APK exists and no headset has run any of this.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

The review of this record's first implementation: decisions 2 and 3 above now state the raised-hand, near-panel, edge and focus rules. The thresholds are still unmeasured on people.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`headset_config.gd`: what the wearer chooses on the connection panel comes first until the app closes, and a test run has its own file. The old keys are read as before. ADR-2246 (proposed) adds TLS, the address panel and passthrough, which this record left open, and gives thumbstick controllers the turn and teleport.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`hand_input.gd`: the palm hint draws over the panel (ADR-2263). Gestures and the virtual trackers are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`hand_input.gd`: the drawn joints and the palm hint come after the panels in draw order. Gestures and what counts as a bare hand are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`hand_input.gd`: both hands and both aim rays are drawn by one MultiMesh (`held_view.gd`). The cost given above, two draw calls for the hands, is now one for hands and rays together, 3 456 triangles. How a hand becomes a controller is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Note — 2026-12-24: the panel comes to 0.46 m (ADR-2270, proposed)

An open palm brings the panel at 0.46 of its size and distance, not 0.55: Meta puts what is touched at 42 to 46 cm and advises against 0.5 to 0.8 m. A fist takes it within 8 cm of its face, not 10. Not tried on a person.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`headset_config.gd`: under test the settings are kept in a folder of that run. The wearer's own are where they were.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`hand_input.gd`: the palm gauge is drawn in the app's font, with a small dot for a step still to come. The gesture and its time are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

In a room wider than 6 m a pinch at the floor teleports further (ADR-2271). The gestures and what guards them are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 19 clauses hold, 2 differ, 2 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

8 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Whether a grip takes the panel also depends on whether it is a hand (`graph_scene.gd:4352`), a fifth exception. (VC-RECORDS-WORDING)
- If a headset can neither read nor make its key, it falls back to the development sign-in, which release builds refuse. (VC-HEADSET-KEY-FALLBACK)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- The server refuses writes from a key without a role
- MultiMesh custom data is 16-bit on the headset

**Holds**

- Hand joints become ray, trigger, grip and Menu in Rust, written to a virtual tracker per hand (`xr-client/rust/src/hand_gesture.rs`, `xr-client/scripts/hand_input.gd`)
- Index pinch is trigger, fist is grip, middle pinch is Menu, a fingertip through a panel presses (`xr-client/rust/src/hand_gesture.rs`)
- An open palm held to the face brings the panel within reach (`hand_gesture.rs`, `hand_input.gd:278`)
- A pinch at the floor held 0.25 s teleports on release; a pinch at nothing pulled sideways turns (`hand_gesture.rs`, `graph_scene.gd:3987`)
- Both hands do everything and there is no handedness setting (`hand_input.gd`)
- Every gesture must be seen open first and has hysteresis; none begins as a pinch with the palm to the face (`hand_gesture.rs`)
- A lost hand is held 0.15 s, then released, and must open again (`hand_gesture.rs`)
- A hand over 55 cm under the eyes does not teleport, turn, press Menu or summon; pinch and fist still work (`hand_gesture.rs`)
- A pointing hand with its thumb on a curled finger is not a Menu pinch (`hand_gesture.rs`)
- A pinch near the panel or with the menu open moves nobody (`graph_scene.gd:4009-4016`)
- Without focus or while paused, hands let go and are hidden (`graph_scene.gd:2142-2150`)
- Held controllers take over at once; hands take over after 0.25 s, or at once if no controller was ever seen (`hand_gesture.rs`, `hand_input.gd:115-125`)
- The project settings request hand extensions only on Android (`tests/unit/test_xr_config.gd:76`)
- Address and names come from user://headset.cfg when neither the panel nor the environment sets them (`xr-client/scripts/headset_config.gd`)
- The key is made on the device and kept in a private file, unless XR_NOSTR_SECRET is set (`xr-client/rust/src/signer.rs:69-90`)
- The build uses Godot's OpenXR export and a small manifest plugin, not the vendors plugin (by search)
- It asks for internet and hand tracking, and for the microphone when it is needed (`voice_mic.gd:23`, `beat_pulse.gd:202`)
- Quest defaults are Compatibility renderer, at most 90 Hz, foveation and low-cost visuals (`headset_config.gd:20`, `graph_scene.gd:4085-4090`)
- The scene uses no compute, variable rate shading, debanding or depth of field (by search)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

A pinch at the floor reaches as far as the room, and never outside its walls (ADR-2271). A pinch at a level or raised ray turns as before; in a room of 60 m a ray within about 1 to 3 degrees below level now goes to the floor instead. The gestures and what guards them are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

In `hand_gesture.rs` the least downward angle for aiming a teleport shrinks as the reach grows, and `graph_scene.gd` keeps the landing within the walls of an entered room. The hold of 0.25 s, turning, and a resting hand that moves nobody are unchanged. The clauses hold; how it feels in a headset cannot be judged from source.
