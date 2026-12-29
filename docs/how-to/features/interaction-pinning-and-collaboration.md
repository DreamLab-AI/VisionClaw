---
title: Node Interaction, Pinning, Multiple Views & Multi-Client Collaboration
description: How single and dual-node grabbing, drag-holds versus explicit pinning, multiple views over the same spatial data, saved views and shares, and desktop-plus-headset shared rooms work together.
category: how-to
---

# Node Interaction, Pinning, Multiple Views & Multi-Client Collaboration

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw separates **transient manipulation** from **permanent pinning**, and separates **shared spatial state** from **individual viewing choices**. Multiple people — some at desktop browsers, others in VR/XR headsets — can inspect the same live graph together in one shared room without fighting over cameras, filters, or colour scales.

---

## Single and dual-node interaction: drag-hold versus explicit pin

Under [ADR-2169](../../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md) and [ADR-2172](../../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md), dragging a node is a **hold**, not a pin. When you let go, the node rejoins the physics simulation and the rest judge waits for it to come home before pausing.

```mermaid
sequenceDiagram
    autonumber
    participant C1 as Client A (Desktop or XR Hand 1/2)
    participant C2 as Client B (Colleague)
    participant WS as /wss Socket Handler
    participant HR as HoldRegistry (ForceComputeActor)
    participant GPU as CUDA Physics (pinned_mask)

    C1->>WS: nodeDragStart (nodeId, metadataId)
    WS->>HR: HoldNodes (max 2 active holds per client)
    HR->>GPU: pinned_mask[node] = 2 (HOLD_MASK_HELD)<br/>Snapshot edge rest lengths + Verlet + 20x spring gain + 0.3 follow-share
    C1->>WS: nodeDragUpdate (throttled / heartbeat)
    WS->>HR: Move held node (unprojected to physics space)

    opt Client B tries to grab the same node
        C2->>WS: nodeDragStart (same nodeId)
        WS->>HR: HoldNodes -> Refused (first holder wins)
        HR-->>C2: layoutWriteRefused (requires: free_node)
    end

    C1->>WS: nodeDragEnd
    WS->>HR: ReleaseNodes -> remove hold (mask -> 0 unless explicitly pinned=1)
    HR->>GPU: 2 s settle window + 0.05 impulse + track node in Homing
    Note over HR,GPU: Explicit Pin (nodePin / nodeUnpin) sets mask=1<br/>keyed by metadataId and persists across holds and reloads
```

### Desktop interaction

- **Left-click a node:** Selects the node, smoothly flies the camera to frame the node and its ungreyed neighbours clear of open panels, dims non-neighbours (`HIGHLIGHT_RECEDED`), and opens the right-hand **Node** tab.
- **Double-click a node:** Opens the node's public page URL in a new browser tab (or toggles hierarchy expansion if it has children).
- **Left-drag a node (> 5 px movement):** Acquires a transient server hold (`nodeDragStart` → 100 ms throttled updates + keepalive heartbeat → `nodeDragEnd`). While held, neighbours follow elastically (`HOLD_SPRING_GAIN = 20`, `HOLD_FOLLOW_SHARE = 0.3`). Releasing returns the node to physics.
- **Right-click a node (or click *Expand relations* in the Node panel):** Opens `NodeContextMenu` with **Pin** / **Unpin** / **Unpin all** and predicate-count-first additive relation expansion (`GET /relations` → `POST /expand`, up to 25 relations merged without reload).

### Immersive XR single and dual-node interaction

- **Single-node grab (either hand):** Aim at a node in any VisionClaw volume (`Knowledge` or `Ontology`) and squeeze **Trigger**. A click selects immediately; dragging arms only after `0.3 s` or `5 cm` / `2°` of movement ([ADR-2263](../../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md)).
- **Dual-node grab (both hands simultaneously, [ADR-2172](../../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md)):** Squeeze **Trigger** with both hands on **two distinct nodes** at the same time (the same node cannot be held by both hands). Both nodes stream independent holds to the server (matching the server's 2-hold-per-client cap) and act as live `HOLD_MASK_HELD` anchors on the GPU so you can pull or stretch a subgraph between your hands. Releasing one trigger drops only that hand's node while the other hand stays attached.
- **Volume/room manipulation is strictly separate from dual-node grab:** Squeezing **both Grips** (when neither hand is holding a node) translates, rotates, and uniformly scales the volume ring or entered room about the box centre. Both-grip manipulation cannot fire while a node is held, and node grabs pause while both grips are engaged.
- **Explicit pinning in XR:** Open the **node wheel menu** and choose **Pin / Unpin for everyone** (`nodePin` / `nodeUnpin`, confirmed on server ack within 8 s). Releasing a trigger never pins.

### Pinning guarantees (both clients)

- **Page identity survival:** Pin frames carry `metadataId` so explicit pins survive graph reloads and node renumbering ([ADR-2169](../../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md) item 13).
- **First holder wins:** If another user already holds a node, your drag is refused (`layoutWriteRefused`, `requires: free_node`) and your hand/drag releases cleanly.
- **Safety backstops:** Holds automatically expire if a client disconnects, pauses, loses tracking for `> 0.15 s` in XR, runs Fit / Reset Layout, or misses the 2 s socket / 5 s GPU timeout.
- **Role gating:** Dragging requires **Editor** or higher; pinning requires **Editor + power-user** privileges.

---

## Multiple views on the same spatial data

VisionClaw lets one team — or one person moving between desk and headset — look at the same spatial knowledge graph through several complementary views at once:

1. **Shared coordinates, independent visual lenses:** Every connected browser and headset receives the same GPU physics positions, yet keeps its own camera, Fit scope (`Fit knowledge`, `Fit both graphs`, `Fit everything`, `Fit matches`), Explore crossfilters, Legend isolates, relation dimming, `Colour By` / `Size By` encoding, and local BFS hop-distance / path overlays.
2. **Synchronised multi-view desktop workspace:** On desktop, the 3D spatial canvas, the sortable **Results table**, the **Timeline**, **Histogram**, and **Category** bars in the Explore drawer, the **GraphLegend**, the **Ontology browser** (5 tabs: Browse, Reason, Forces, Query, Manage), and the **Memory Explorer** all read the same live graph and write/react to the same `highlightMask`.
3. **Three-body spatial layout ([ADR-2135](../../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md)):** Knowledge (`-60°`), Ontology (`+60°`), and the Memory Cloud (`180°`) sit on a fixed equilateral triangle (`SEPARATION = 190`) with Agents drifting at the centre `(0, 0, 0)`. Toggle any body on or off in **Layers (`1`)** without affecting other viewers.
4. **Multiple XR spatial volumes, portals & concurrent backends ([ADR-2158](../../adr/ADR-2158-xr-content-is-presented-in-spatial-volumes-emulated-until-the-runtime-provides-them.md), [ADR-2159](../../adr/ADR-2159-the-xr-client-holds-one-backend-connection-per-content-source.md), [ADR-2166](../../adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md)):**
   - The XR client can connect concurrently to VisionClaw (`Knowledge` + `Ontology` volumes) and **Codescape** (read-only code-graph volume), plus an optional **Scanned scene** Gaussian splat volume (`Show › Boxes`).
   - Enter any volume to turn it into a walkable room (`6–66 m` wide, default `60 m`, [ADR-2271](../../adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md)); the other volumes become live portals arranged outside the room (1 shared membrane draw call, up to 8 portals).
   - Cross-volume links (`annotates`, `bridge`, `dataspace`, [ADR-2164](../../adr/ADR-2164-code-graph-entities-link-to-knowledge-and-ontology-nodes-resolved-at-runtime.md)) connect code entities in Codescape directly to concepts in Knowledge/Ontology (1 draw call, up to 512 instances).
   - **Merged walkable space ([ADR-2178](../../adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md)):** In **Show › Boxes**, toggle **Put the ontology inside it** to place a `1.2–3.0 m` interactive Ontology guest cube inside an entered Gaussian splat scene.
5. **Gaussian splat scenes on desktop ([ADR-2170](../../adr/ADR-2170-gaussian-splat-scenes-are-their-own-volume-on-both-clients.md)):** Open the Command Palette (`Ctrl/Cmd+K`) and run `Open splat scene: <title>`, `Enter splat scene`, `Leave splat scene`, or `Close splat scene`. `SplatInfoPanel` (bottom-left) shows title, author, SPDX licence, splat count, and quick Enter/Leave/Close buttons.
6. **Saved views in Solid Pods & visibility-scoped graph shares:**
   - **Solid Pod saved views:** In the desktop **Ask** box, run `save view <name>`, `load view <name>`, or `list views` to store and recall JSON-LD views under `<preferences>graph-views/<name>.jsonld` (`SolidPodService`). Saving records filters, physics subset, cluster settings, and population visibility; loading restores physics and population visibility.
   - **Visibility-scoped exports & shares ([ADR-2269](../../adr/ADR-2269-a-share-shows-only-pages-its-maker-still-sees.md)):** Server exports and shares (`/api/graph-export/share`) are re-filtered dynamically (`as_of_today()`) on every read against what the share's maker can currently see, stripping deleted or newly private pages and their links without rewriting stored files. *(Server API today; desktop share-management UI is not yet built.)*

---

## Collaborating across desktop and immersive XR rooms

People at desks and people in headsets join the **same room** ([ADR-2260](../../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md)) under a single role-gated admission check ([ADR-2236](../../adr/ADR-2236-presence-rooms-admit-only-keys-with-a-role.md)).

```mermaid
sequenceDiagram
    autonumber
    participant DESK as Desktop Client (/wss)
    participant XR as Headset Client (/ws/presence + /wss)
    participant ADM as RoomAdmission (Role & 1 s Recheck)
    participant ROS as Room Roster & PresenceActor (30 Hz)

    XR->>ADM: Challenge -> NIP-98 event naming server u, room, nonce (ADR-2264)
    ADM-->>XR: Admitted (max 32 members, StartSpot picks clear spawn at least 0.9 m apart)
    DESK->>ADM: roomJoin over authenticated /wss
    ADM-->>DESK: Admitted as Desk seat

    loop Every 33 ms (30 Hz fan-out) / 200 ms roster cadence
        XR->>ROS: 0x43 Pose frame (head + hands on fixed metric PeersRoot, <=20 Hz pacer)
        XR->>ROS: Selected & held nodes (5 Hz)
        DESK->>ROS: roomState (selected, held)
        ROS-->>XR: 0x43 peer poses + RoomView::Participants (NodeSight filtered)
        ROS-->>DESK: RoomView::Participants + RoomView::Heads (headset positions in graph coords)
    end
    Note over DESK,ROS: NodeSight only names a peer's selected/held node<br/>when both the pointer and the receiver have visibility to it
```

### Joining and using a room on desktop

1. Sign in with Nostr (bottom-left or **System › Account & sync**).
2. Click the **Room** chip in the bottom-right corner (`RoomStrip`), optionally enter a display name and room ID (or accept the default room), and click **Join**.
3. **What you see on the canvas (`RoomMarks`):**
   - Coloured screen-sized rings and name badges around nodes colleagues are currently selecting or holding.
   - Small live **visors** and name labels at the graph-space head positions of colleagues wearing headsets.
   - Click any colleague in the **Room** list to fly your camera directly to their focused node or headset position.
4. **Colleague filter protection (`sharedFilterOffer`):** If a colleague updates shared `nodeFilter` settings, your view does **not** jump silently: a 30-second toast appears (*"A colleague changed the shared filter — Your view has not changed"*) with an optional **Apply** button.
5. **Memory Explorer beat & route relay ([ADR-2134](../../adr/ADR-2134-relay-the-memory-explorer-beat-clock-and-route-to-the-same-users-sessions.md)):** While exploring the Memory cloud on desktop, `beatClock` and `memoryRoute` frames relay automatically over `/wss` to your own authenticated headset sessions so both views stay in sync.

### Joining and using a room in immersive XR

- **Signed room entry ([ADR-2264](../../adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md)):** `/ws/presence` requires a NIP-98 signed response naming the exact server URL, room URN, and challenge nonce; rooms hold up to 32 members and re-check roles every second.
- **Shared metric frame ([ADR-2237](../../adr/ADR-2237-people-in-a-room-share-one-metric-frame-and-poses-go-out-on-a-timer.md)):** All peer avatars live under `PeersRoot` at world origin (metres, scale 1.0, floor `y = 0`). Moving or scaling your own graph boxes never moves your colleagues' bodies.
- **Avatars, starting apart & crowd batching ([ADR-2239](../../adr/ADR-2239-people-are-drawn-from-their-key-and-tracked-pose-and-begin-apart.md), [ADR-2268](../../adr/ADR-2268-bodies-are-drawn-a-part-at-a-time-and-badges-make-room.md)):** Each person's colour and visor marking derives deterministically from their pubkey. On join, `StartSpot` waits briefly and places you on a clear staggered spot (`>= 0.9 m` away) facing the ring. `CrowdView` batches avatars and agents by part (full geometry for the nearest 5 people and 10 agents), and `RoomMarks` highlights nodes held or selected by both desk and headset peers.
- **Voice note:** Multi-user LiveKit spatial voice calls are currently deferred ([ADR-2160](../../adr/ADR-2160-a-space-call-is-a-livekit-room-admitted-by-the-presence-handshake.md)); headset audio is private Hold-to-Talk navigation and task proposal ([ADR-2262](../../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md)).

---

## See also

- **Next guides:** [Immersive XR Controls](immersive-controls.md) · [Desktop Navigation Guide](../navigation-guide.md) · [Layouts, Forces, Layering & GPU DAG](layout-forces-and-gpu-dag.md)
- **Deep dives & specs:** [XR Architecture](../../explanation/xr-architecture.md) · [XR Client Spec](../../XR-client.md) · [Protocol Registry](../../PROTOCOL-registry.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-16 Interaction, Drag, Pin & Layout](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/16-interaction-drag-pin-layout.md) · [VC-17 XR Presence Crate](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/17-xr-presence-crate.md) · [VC-49 Room Admission](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/49-room-admission.md) · [VC-52 Drag Holds](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/52-drag-holds-and-observation-gates.md) · [VC-53 XR Grab Lifetimes](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/53-xr-grab-lifetimes-and-input.md) · [VC-72 Bare Hands, Six Places & Shared Rooms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md)
