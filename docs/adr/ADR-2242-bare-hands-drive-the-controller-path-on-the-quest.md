---
id: ADR-2242
title: Bare hands drive the controller path on the Quest
date: 2026-12-23
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: e6dc1d0c81f15b5ffc7351280aaca8d802973e60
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
2. **Gestures.** Index pinch: trigger. Fist: grip. Middle-finger pinch: Menu. Fingertip through a panel: press. Open palm held to the face: bring the panel within reach. Pinch at the floor: teleport on release. Pinch at nothing, pulled sideways: turn. Both hands do everything, so there is no handedness setting.
3. **Nothing by accident.** Every gesture must be seen open first and has hysteresis. No pinch begins with the palm to the face, which Meta reserves for the system. A lost hand is held for 0.15 s, then released, and must open again.
4. **Controllers win.** Held controllers take over at once, hands after 0.25 s, with an untracked frame between.
5. **Only on Android** are the hand extensions requested, so SteamVR sessions are unchanged.
6. **Standalone settings.** Address and names come from `user://headset.cfg` when there is no environment. The key is made on the device and stays there. Room admission and sign-in are unchanged.
7. **The build** uses Godot's own OpenXR export and a small manifest plugin, not the vendors plugin. It asks for internet, hand tracking and, on demand, the microphone.
8. **Quest defaults:** Compatibility renderer (Invariant 1), at most 90 Hz, foveation, low-cost visuals.

## Consequences
- A change to the controller path reaches hands without work, and so does a fault in it.
- The thresholds come from a model hand and Meta's guidance. They must be tuned on people.
- The middle-finger pinch is the least reliable gesture. The palm does not need it, but the node menu does.
- Hands get a teleport and a snap turn that controllers do not have.
- There is no passthrough. There is no way yet to type a server address in the headset, and the sockets have no TLS.
- Hands add 3 312 triangles and two draw calls.

## Verification
`rust/src/hand_gesture.rs` unit tests on synthetic joints; `xr-client/tests/unit/test_hand_input.gd` (the real GraphScene driven by synthetic `XRHandTracker`s), `test_headset_config.gd` and `test_xr_config.gd`. Images: `tests/visual/hands_capture.gd`. The arm64 library was built, and the export wrote its manifest and stopped at Gradle for want of the Android SDK. **Partial** because no APK exists and no headset has run any of this.
