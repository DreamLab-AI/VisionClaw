---
title: Immersive XR Controls, Spatial Volumes, Bare Hands & Six Places
description: Complete control reference for the Godot 4.8-beta2 OpenXR client — single and dual-node grabbing, both-grip box manipulation, bare-hand gestures, spatial volumes and portals, Hold-to-Talk voice, safety guards, and the Six Places HUD.
category: how-to
---

# Immersive XR Controls, Spatial Volumes, Bare Hands & Six Places

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw's immersive client (`xr-client/`, Godot 4.8-beta2 + `godot-rust` + OpenXR) runs on Meta Quest 3 and desktop OpenXR headsets (such as VIVE Pro). Both tracked controllers and **bare hands on Quest** ([ADR-2242](../../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md)) drive the exact same interaction path.

---

## Spatial volume & interaction state model

```mermaid
stateDiagram-v2
    [*] --> RingView: Connect (Knowledge -60 deg, Ontology +60 deg, Codescape 0 deg)
    RingView --> EnteredRoom: Enter volume (reduced-motion 0.12 s dim cut)
    EnteredRoom --> EnteredRoom: Switch via Portal (up to 8 live portals, 1 membrane call)
    EnteredRoom --> RingView: Leave room (dim cut)
    RingView --> MergedSplat: Show > Boxes > Scanned scene + Put ontology inside it
    MergedSplat --> RingView: Leave merged space

    state EnteredRoom {
        [*] --> Idle
        Idle --> SingleNodeHold: Trigger armed (0.3 s or 5 cm / 2 deg)
        SingleNodeHold --> DualNodeHold: Other hand Trigger on 2nd distinct node
        DualNodeHold --> SingleNodeHold: Release one Trigger (other stays held)
        SingleNodeHold --> Idle: Release Trigger (rejoins physics, never pins)
        Idle --> BothGripManip: Both Grips >= 0.7 (only when no node held)
        BothGripManip --> Idle: Release Grip < 0.5 (re-latched across transitions)
    }
```

---

## Tracked controller bindings

| Input | Action | Notes & safety guards |
|---|---|---|
| **Trigger (short click) on a node** | Select node and open its info / highlights | Fires on press; does not send a server drag |
| **Trigger (hold + move) on a node** | Grab and drag node in live GPU physics | Arms only after `0.3 s` or `max(5 cm, dist × tan 2°)` ([ADR-2263](../../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md)). Releasing sends `nodeDragEnd` and **never pins** |
| **Both Triggers on two distinct nodes** | **Dual-node grab** ([ADR-2172](../../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md)) | Each hand holds its own node simultaneously (matching the server's 2-hold cap) so you can pull or stretch a subgraph between hands. Mutually exclusive with both-grip volume manipulation |
| **Node wheel menu → Pin / Unpin** | Explicitly pin or unpin a node for everyone | Sends `nodePin` / `nodeUnpin` keyed by `metadataId`; confirms on server ack (`8 s` timeout) |
| **One Grip on a volume frame / corner** | Move or resize an individual box in Ring view | Disabled inside an entered room (`portal_room = true`) |
| **Both Grips (when no node is held)** | Translate, rotate, and uniformly scale the volume ring or entered room | Pivots about the visible boxes' centre (pulled toward the wearer in wide rooms). Bounds: `0.05–50×` in ring/merged space, `0.3–300 m` inside entered rooms |
| **Menu button (0.6 s hold)** | Summon or dismiss the world-anchored HUD panel | Single grabbable panel (`1.40 × 0.875 m`), no wrist menu; buttons fire on press ([ADR-2033](../../adr/ADR-2033-hud-buttons-fire-on-press.md)) |
| **Thumbsticks** | Smooth flight / snap turn / floor teleport (`stick_travel.gd`) | Scales with room size (`1.5–16.5 m/s` flight with peripheral comfort vignette `travel_tunnel.gd`); teleports stay inside entered room walls |
| **Right stick / trackpad click (hold)** | **Hold-to-Talk** private voice commands (`>= 0.3 s`, max `10 s`) | Off at startup; enable per session in **Settings › Voice & beat**. Moves only the wearer or proposes a signed task card ([ADR-2262](../../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md)) |

---

## Bare-hand gestures on Quest ([ADR-2242](../../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md))

When controllers are set down on Quest, `hand_input.gd` and Rust `HandGestures` read 26 `XRHandTracker` joints (ignoring controller-inferred joints) and drive the same virtual controller path after a `0.25 s` takeover grace period (picking up a controller takes back immediately):

| Bare-hand gesture | Equivalent action | Built-in guard |
|---|---|---|
| **Thumb + index pinch** | Trigger (click, select, single/dual-node drag) | Blocked while palm faces head |
| **Fist** | Grip (one-hand box move, both-hand ring/room manipulate) | Blocked while palm faces head |
| **Thumb + middle pinch** | Menu button (`0.08 s` debounce) | Requires raised hand (`<= 0.55 m` below eyes) |
| **Fingertip through HUD panel** | Direct touch click (`6 mm` press depth) | Blocked while palm faces head |
| **Open palm facing head (0.6 s)** | Summon HUD panel at `0.46×` scale and reach | Raised-hand gate; avoids Horizon OS system pinch |
| **Pinch held at floor (0.25 s)** | Floor teleport | Raised-hand gate |
| **Pinch pulled 12 cm sideways** | `30°` snap turn | Raised-hand gate |

---

## Spatial volumes, portals & configurable room size

- **Volume ring ([ADR-2158](../../adr/ADR-2158-xr-content-is-presented-in-spatial-volumes-emulated-until-the-runtime-provides-them.md)):** By default, `Knowledge` (`-60°`), `Ontology` (`+60°`), and `Codescape` (`0°`, read-only when connected via `XR_CODESCAPE_WS`) sit on a `1.6 m` ring at `1.3 m` height, with the Memory cloud at `180°` and an optional **Scanned scene** Gaussian splat volume (`Show › Boxes`).
- **Entering a volume & live portals ([ADR-2166](../../adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md)):** Entering a volume centres it around you as a bounded walkable room and turns the other visible volumes into live portals outside the room (rendered with 1 shared membrane draw call, up to 8 portals). Reduced motion (default ON) uses a crisp `0.12 s` dim-out / snap / dim-in cut; leaving or swapping always dims. Walk-through portal entry is opt-in (`0.25 s` dwell).
- **Room size in metres ([ADR-2271](../../adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md)):** Adjust **Room size** (`visualisation.headset.roomWidthM`, routed to the `visual` bucket as `headset.roomWidthM`; `6–66 m` in `6 m` steps, default **`60 m`** wide × `30 m` high) in desktop **Look › Headset** or XR settings. Flight speed (`1.5–16.5 m/s`), teleport hop reach, ray reach (`>= 30 m`), hold reach (`>= 6 m`), portal scale, and grip scale limits adapt automatically.
- **Merged walkable splat + ontology space ([ADR-2178](../../adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md)):** In **Show › Boxes**, turn on **Scanned scene** and **Put the ontology inside it** to enter a Gaussian splat scene at viewer scale with an interactive `1.2–3.0 m` Ontology guest cube floating on your sight line.
- **Cross-volume links ([ADR-2164](../../adr/ADR-2164-code-graph-entities-link-to-knowledge-and-ontology-nodes-resolved-at-runtime.md)):** Connects Codescape code entities to Knowledge/Ontology concepts in 1 draw call (up to 512 instances, toggleable via `xr.cross_volume_links`).

---

## Gesture & shared-graph safety guards ([ADR-2263](../../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md))

VisionClaw guards against accidental mutations from tracking glitches or stray clicks:

- **Tracking gate:** Untracked controllers or hands cannot press, grip, or point.
- **Click vs drag:** Quick clicks select; server `nodeDragStart` only fires after the `0.3 s` / `5 cm` / `2°` arming gate.
- **Automatic hold release:** Any active grab ends cleanly on Fit, Reset Layout, room transition, box ease, population hide, fold change, headset removal, app pause, or `> 0.15 s` tracking loss.
- **First-holder-wins:** Trying to grab a node another colleague holds is refused immediately (ignoring your own desk session).
- **Two-press confirmation (`second_press.gd`):** Shared destructive or room-visible actions (**Reset Layout**, **Approve / Deny** decisions, **Agent Demo**, and **Arrange round node** when others may be present) require a second press `600 ms` to `6.0 s` **after** the armed prompt has been visible for 3 frames. Decisions also require `800 ms` card settle time with the panel facing you within `45°`.

---

## Six Places HUD ([ADR-2270](../../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md))

VisionClaw's world-anchored HUD mirrors the desktop client's seven-section information architecture ([ADR-2189](../../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md)) into **six top-level places**, with a two-level rail (every page fits without scrolling, `<= 532 px` tall). Each rail hint names the matching desktop section.

| XR Place | Sub-pages | Desktop equivalent | Key controls |
|---|---|---|---|
| **Show** | `In view` · `Boxes` · `Colours` · `Labels & size` · `Legend` | Layers, Encode, Look | Population toggles, spatial boxes & splat merge, Domain/Community/Codescape colour + cluster hulls + quality filter + cycles, label budget, legend |
| **Find** | `By name` · `Memory` · `Query` | Explore | Search by name, Memory cloud explorer, XR interactive visual pattern query builder (`POST /api/graph/query/pattern`) |
| **Agents** | `Now` · `Options` | Agents & Governance | Live embodied agents, blocked-agent priority badges, governance decision cards (signed via NIP-46 remote signer), server-driven Agent Demo |
| **Room** | *(single page)* | System (Room) | Signed NIP-98 room status, list of colleagues (`at a desk` / `in a headset`), spawn-apart & presence state |
| **Layout** | `Arrange` · `Shape` · `Forces` | Layout | All 8 layout modes, Spread/Motion, **Rest when settled**, Fold L0–L3, Spheres/Planes/Radial rings, 8 semantic force groups (carries shared-scope banner) |
| **Settings** | `Comfort` · `Voice & beat` · `Server` · `Help` · `About` | System, Look | Reduced motion & comfort tunnel, Hold-to-Talk voice & beat sync, TLS TOFU cert pinning & server URLs, live control cheat-sheet, version & metrics |

**Persistent bars on every page:**
- **Top header:** Connection status + Reconnect, Room line, `"Edges N of M drawn"` badge (whenever the 20,000-edge ceiling trims ribbons), and Mic status (`Mic on` / `Sending` / `Muted`).
- **Bottom action bar:** Context hint · **Back** (up to 12 undoable jumps, Enters, and Fits) · **Fit view** · **Mute** (persists across sessions) · **Legend**.

---

## Hold-to-Talk voice commands ([ADR-2262](../../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md))

Enable per session in **Settings › Voice & beat › Voice** (always off at startup). Hold the right stick/trackpad click or the **Hold to talk** button (`0.3–10 s`):

- **Local navigation & view only:** `find / go to <name>`, `1..5`, `open document`, `clear selection`, `fit view`, `go back`, `show / hide`, place names, `mute`, `next box / switch to`, `help`. Voice navigation never mutates the shared graph.
- **Agent task proposals:** Saying `ask <agent> to …` opens a confirmation card (`hud_task.gd`) requiring explicit confirmation (`Send` or `"send it"`, signed via NIP-46 over encrypted transport; refused over unencrypted LAN).

---

## See also

- **Next guides:** [Quest 3 & Headset Setup](../xr-quest3-setup.md) · [Interaction, Pinning, Views & Collaboration](interaction-pinning-and-collaboration.md) · [Layouts, Forces, Layering & GPU DAG](layout-forces-and-gpu-dag.md)
- **Deep dives & specs:** [XR Architecture](../../explanation/xr-architecture.md) · [XR Client Spec](../../XR-client.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-53 XR Grab Lifetimes](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/53-xr-grab-lifetimes-and-input.md) · [VC-67 XR Controls & Queries](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/67-xr-controls-and-queries.md) · [VC-72 Bare Hands, Six Places & Shared Rooms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md)
