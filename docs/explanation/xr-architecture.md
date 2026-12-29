---
title: XR Architecture (Godot 4.8-beta2 + godot-rust + OpenXR)
description: Architecture of VisionClaw's native immersive XR client — Godot 4.8-beta2 Compatibility renderer without bloom, Rust RenderStore offload, spatial volumes and portals, single and dual-node grabs, Quest bare-hand gestures, Six Places HUD, and shared metric room presence with desktop peers.
category: explanation
---

# XR Architecture (Godot 4.8-beta2 + godot-rust + OpenXR)

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Explanation](README.md)

VisionClaw's immersive client (`xr-client/`) is a native **Godot 4.8-beta2 + `godot-rust` (gdext) + OpenXR** application running on both **desktop-tethered OpenXR headsets** (such as HTC VIVE Pro via SteamVR or Monado) and **standalone Meta Quest 3** (side-loaded Android APK). The normative contract and full invariant list live in [XR Client Spec](../XR-client.md); for day-to-day setup and controls, see [Quest 3 & Desktop-VR Setup](../how-to/xr-quest3-setup.md) and [Immersive XR Controls](../how-to/features/immersive-controls.md).

---

## 1. Engine, renderer & performance invariants

- **Single engine & renderer ([ADR-2032](../adr/ADR-2032-godot-native-compatibility-renderer.md), [ADR-2165](../adr/ADR-2165-the-xr-client-targets-godot-4-8-beta.md)):** Both desktop PCVR and Quest 3 mobile target **Godot 4.8-beta2** on the forced **`gl_compatibility`** (OpenGL 3) renderer (`msaa_3d = 0`, `hdr_2d = false`, `physics_ticks_per_second = 90`).
- **Overview-first without bloom ([ADR-2188](../adr/ADR-2188-the-xr-client-adopts-the-overview-first-contract-without-bloom.md)):** `glow_enabled = false` in `GraphScene.tscn`. Emphasis uses colour lift, `1.35×` scale, and opaque impostor outlines — never post-process bloom.
  - **Nodes:** Single-triangle impostors floored to `3.0 px` (`NODE_MAX_FLOOR_M = 0.05 m`) upgrading smoothly to up to `80` near gems within `1.0 m`.
  - **Edges:** `1.5 px` ribbons length-faded across `50–150 px`, capped at `20,000` with a visible `"Edges N of M drawn"` badge, plus up to `96` near cylinders.
  - **Labels:** `8` overview + `4` pinned labels ranked in Rust (`title_pick.rs`), drawn in 1 draw call via SDF `TextBatch` (`HudSans-SemiBold.ttf`).
  - **Visual extras ([ADR-2167](../adr/ADR-2167-the-headsets-visual-extras-are-the-allocators-last-budgeted-layer.md)):** `eye_candy.gd` and `frame_budget.rs` hold a 5-tier bounded allowance (static sky, ribbon frames, 128/512 ambient motes) driven by measured GPU time; drops to tier 0 under load.
- **L3 core-group pinning (Linux workstation):** `_stay_near_the_cache` calls `BinaryProtocolClient.pin_thread_to_l3()` (`xr-client/rust/src/thread_cpu.rs`), pinning the main thread and spawned worker threads to one Linux L3 cache domain when it has `>= 4` usable CPUs — eliminating cross-CCD migration spikes on multi-CCD CPUs.
- **Defensive OpenXR boot ([ADR-2036](../adr/ADR-2036-defensive-openxr-boot.md)):** Hand-tracking and passthrough extensions are gated to Android in `project.godot`; desktop OpenXR boots cleanly without mobile-only extensions.

---

## 2. System topology & concurrent backends

```mermaid
flowchart TB
    subgraph XR["Headset Client (Godot 4.8-beta2 + xr-client/rust)"]
        BOOT["xr_boot.gd & GraphScene<br/>(GDScript rig, zero per-frame hot loops)"]
        VOL["SpatialVolumes, SpacePortals & RoomSize<br/>Knowledge (-60 deg) · Ontology (+60 deg)<br/>Codescape (0 deg) · Splat (180 deg) · Memory (180 deg)"]
        HUD["Six Places HUD (Show/Find/Agents/Room/Layout/Settings)<br/>+ HandInput (Quest bare hands) + SecondPress guards"]
        RS["Rust RenderStore & Packers<br/>Stride-16 MultiMesh, HighlightMask, LinkPacker,<br/>CrowdView, TextBatch, SplatSort"]
        NET["rustls Dialler (TLS + TOFU pinning)<br/>BackendConnection per source + PosePacer (<=20 Hz)"]
        BOOT --> VOL
        BOOT --> HUD
        BOOT --> RS
        RS --> NET
    end

    subgraph VC["VisionClaw Backend (Rust / Actix)"]
        WSS["/wss (V5 binary + drags/pins + 0x23 beams + RoomView)"]
        PRES["/ws/presence (NIP-98 room sign-in, 0x43 @ 30 Hz)"]
        API["/api/* (fold, layout, pattern query, NIP-46 signer)"]
        SPEECH["/ws/speech (Private Hold-to-Talk ASR/TTS)"]
        CRATE["crates/visionclaw-xr-presence"]
    end

    subgraph CS["Optional Codescape Backend"]
        CSWSS["/codescape/wss (Read-only V5 code graph)"]
    end

    DESK["Desktop Browser Peers (/wss RoomStrip)"]

    NET -- "WSS (TLS / TOFU)" --> WSS
    NET -- "WSS (NIP-98)" --> PRES
    NET -- "HTTPS" --> API
    NET -- "WSS (encrypted)" --> SPEECH
    NET -. "Optional XR_CODESCAPE_WS" .-> CSWSS
    DESK <--> WSS
    PRES -. "shared crate" .- CRATE
    NET -. "shared crate" .- CRATE
```

- **GDScript rigs, Rust owns the maths:** `xr-client/rust/` handles protocol decode, `rustls` TLS/TOFU (`secure.rs`, [ADR-2246](../adr/ADR-2246-the-headset-encrypts-every-connection-and-pins-a-self-signed-server.md)), NIP-98 signing, `RenderStore` position hunting (`hunt` / `hunt_grabs`) and stride-16 MultiMesh packing, `HighlightMask`, `HandGestures`, `PosePacer`, `LinkPacker`, `SplatSort`, and `FrameBudget`.
- **Concurrent backend connections ([ADR-2159](../adr/ADR-2159-the-xr-client-holds-one-backend-connection-per-content-source.md)):** Each source (`&"visionclaw"`, `&"codescape"`) owns an independent `BackendConnection` with its own `BinaryProtocolClient`, `BackendCaps`, stream generation, and reconnect backoff (`2–60 s`). Codescape is strictly capability-gated read-only (`BackendCaps.for_mode("codescape")` refuses drag, pin, layout, physics, fold, query, memory, and decisions).

---

## 3. Spatial volumes, portals, room size & Gaussian splats

- **SpatialVolume contract ([ADR-2158](../adr/ADR-2158-xr-content-is-presented-in-spatial-volumes-emulated-until-the-runtime-provides-them.md)):** `spatial_volume.gd` fits each graph cleanly inside its box (`fit_scale = min_i(bounds[i] / content_extent[i])`, snapping immediately on shrink so no node escapes the box). `volume_arrangement.gd` places `Knowledge` (`-60°`), `Ontology` (`+60°`), and `Codescape` (`0°`) on a `1.6 m` ring at `1.3 m` height; the Memory cloud sits at `180°` (`8,000` one-triangle sprites).
- **Enterable rooms & portals ([ADR-2166](../adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md), [ADR-2271](../adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md)):** Entering a volume turns it into a bounded room (`roomWidthM` `6–66 m`, step `6 m`, default **`60 × 30 × 60 m`**) centred on the floor, while other visible volumes become up to `8` live portals rendered in 1 membrane draw call (no RTT or second camera). `room_size.gd` scales flight speed (`1.5–16.5 m/s` with `travel_tunnel.gd` comfort vignette), teleport reach, ray reach (`>= 30 m`), hold reach (`>= 6 m`), and grip bounds (`0.3–300 m`).
- **Cross-volume links ([ADR-2164](../adr/ADR-2164-code-graph-entities-link-to-knowledge-and-ontology-nodes-resolved-at-runtime.md)):** `link_layer.gd` + Rust `LinkPacker` join `annotates`, `bridge`, and `dataspace` edges across volumes in 1 draw call (up to `512` instances).
- **Gaussian splat volume & merged walkable space ([ADR-2170](../adr/ADR-2170-gaussian-splat-scenes-are-their-own-volume-on-both-clients.md), [ADR-2178](../adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md)):** CPU radix-sorted quads (`[0, 25k, 50k, 100k]` tiers) live on a separate `splat_tris` budget outside the `100k` scene triangle cap. Toggling **Show › Boxes › Put the ontology inside it** mounts a `1.2–3.0 m` interactive Ontology guest cube inside an entered splat scene.

---

## 4. Interaction, bare hands, Six Places HUD & safety guards

- **Single & dual-node grabs vs both-grips manipulation ([ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md), [ADR-2172](../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md)):** Per-hand trigger grabs (`_grab_id[0..1]`) hold up to **two distinct nodes simultaneously** across any VisionClaw volume, streaming independent server holds (`HOLD_MASK_HELD`) and calling `RenderStore.hunt_grabs`. Releasing a trigger never pins — explicit Pin/Unpin lives in `node_menu.gd` keyed by `metadataId`. Squeezing **both grips** (mutually exclusive with node grabs) translates, rotates, and scales the boxes or entered room around the visible box centre.
- **Bare hands on Quest ([ADR-2242](../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md)):** `hand_input.gd` + Rust `HandGestures` read 26 `XRHandTracker` joints and feed virtual `XRControllerTracker`s (pinch = trigger, fist = grip, thumb+middle = menu, open palm = summon HUD, floor pinch = teleport, side pull = snap turn) rendered alongside aim rays in 1 draw call via `held_view.gd`.
- **Six Places HUD ([ADR-2189](../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md), [ADR-2270](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md)):** A single world-anchored `1280×800` SubViewport quad (`hud_ia.gd` reading desktop-generated `ia.json`) organised into **Show · Find · Agents · Room · Layout · Settings** (`<= 532 px` tall per page, buttons firing on press per [ADR-2033](../adr/ADR-2033-hud-buttons-fire-on-press.md)), with persistent **Back** (12 steps), **Fit view**, **Mute**, and **Legend** actions.
- **XR-exclusive tools:** The interactive **visual triple-pattern query builder** (`Find › Query`, `query_builder.gd` → `POST /api/graph/query/pattern`) and **Fold ladder** (`Layout › Arrange`, L0–L3 via `GET /api/graph/fold`) live in the XR client.
- **Gesture & two-press guards ([ADR-2263](../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md)):** Tracking gates, click-vs-drag arming (`0.3 s` / `5 cm` / `2°`), automatic release on transitions or `> 0.15 s` tracking loss, and `second_press.gd` (`600 ms–6 s` after 3 visible frames) prevent accidental shared mutations.
- **Hold-to-Talk & deferred LiveKit voice ([ADR-2262](../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md), [ADR-2160](../adr/ADR-2160-a-space-call-is-a-livekit-room-admitted-by-the-presence-handshake.md)):** Private Hold-to-Talk via `/ws/speech` navigates locally or opens encrypted NIP-46 task confirmation cards. Multi-user LiveKit spatial voice transport is **not built / deferred** (`webrtc_audio.rs` holds only in-memory routing stubs).

---

## 5. Multi-client presence, avatars, agents & NIP-46 signing

- **Signed room admission ([ADR-2236](../adr/ADR-2236-presence-rooms-admit-only-keys-with-a-role.md), [ADR-2264](../adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md)):** `/ws/presence` challenges the headset for a NIP-98 event naming the dialled URL, room URN, and nonce; roles are re-checked every second (`4403` not admitted, `4409` room full at 32, `4410` replaced).
- **Shared metric room & desktop+headset peers ([ADR-2237](../adr/ADR-2237-people-in-a-room-share-one-metric-frame-and-poses-go-out-on-a-timer.md), [ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md)):** `PeersRoot` stays fixed at world origin (metres, scale 1.0, floor `y = 0`). `pose_pacer.rs` sends `0x43` frames on a `50 ms` timer (`<= 20 Hz`, clamped to `18 m/s`, `49.5 m`, `1.4 m` hand reach); the server fans out coalesced `0x43` sibling frames at `30 Hz` with backpressure skipping slow sessions (`>= 6` unanswered pings). Desktop peers join the same room over `/wss`, and `room_marks.gd` draws translucent shells on nodes colleagues select or hold (filtered by `NodeSight`).
- **Avatars, starting apart & crowd batching ([ADR-2239](../adr/ADR-2239-people-are-drawn-from-their-key-and-tracked-pose-and-begin-apart.md), [ADR-2268](../adr/ADR-2268-bodies-are-drawn-a-part-at-a-time-and-badges-make-room.md)):** `StartSpot` spawns joiners `>= 0.9 m` clear; `CrowdView` batches all people and agents by part into shared MultiMeshes (full geometry for the nearest `5` people and `10` agents, staying under 50 draw calls / 100k tris for 64 agents + 20 people), while `BadgeRoom` prevents label overlap with `0.6 s` hysteresis.
- **Agent embodiment ([ADR-2109](../adr/ADR-2109-xr-agent-embodiment-single-pose-owner-and-demo-via-ingest.md), [ADR-2266](../adr/ADR-2266-an-agent-nothing-names-leaves-the-headset.md)):** `agent_choreography.gd` is the sole pose writer (`MATERIALISE → TRAVEL → ARRIVE → WORK → EDGE/REST`), drawing procedural role geometry (`agent_role.gd`) driven by `0x23` frames and removing unnamed agents after `60 s`. *(Legacy opcode `0x44` agent co-presence is superseded by [ADR-2142](../adr/ADR-2142-the-agents-demo-is-one-server-producer-both-clients-control.md) and unsent.)*
- **NIP-46 remote signing ([ADR-2233](../adr/ADR-2233-custodial-approvers-and-headset-signing-through-nip-46.md)):** The headset keeps only a device key and delegates kind-31403 governance approvals and voice-proposed tasks to the human's paired `bunker://` remote signer via the backend.

---

## See also

- [VisionClaw Visualisation System](../visualisation/README.md) · [Immersive XR Controls](../how-to/features/immersive-controls.md) · [Quest 3 & Desktop-VR Setup](../how-to/xr-quest3-setup.md) · [Interaction, Pinning, Views & Collaboration](../how-to/features/interaction-pinning-and-collaboration.md)
- [XR Client Spec (normative)](../XR-client.md) · [RenderStore & Force Channels](../reference/render-store-and-force-channels.md) · [Protocol Registry](../PROTOCOL-registry.md)
- **VisionFlow diagrams:** [VC-36 Godot XR Client](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/36-godot-xr-client.md) · [VC-46 Volume Fit & Link Budget](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/46-spatial-volume-fit-and-link-budget.md) · [VC-47 Portals](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/47-portal-entry-and-scaled-walkthrough.md) · [VC-51 XR Visual Budget](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/51-xr-visual-budget-and-engine-gates.md) · [VC-67 XR Controls & Queries](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/67-xr-controls-and-queries.md) · [VC-68 XR Render & Embodiment](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/68-xr-render-and-embodiment.md) · [VC-72 Bare Hands, Six Places & Shared Rooms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md)
