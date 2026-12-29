---
title: VisionClaw Visualisation System
description: Unified exploration hub for VisionClaw's desktop and immersive XR visualisation stack — overview-first rendering, GPU physics and DAG layouts, forces, layering, clustering, colouring, filtering, sorting, single and dual-node interaction, pinning, multiple views, and multi-client collaboration.
---

# VisionClaw Visualisation System

> [VisionClaw Docs](../README.md) · Visualisation System · [VisionFlow Estate Visualisation View (`ET-18`)](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/estate-today/18-visionclaw-visualisation.md) · [Diagram Corpus (`VC-01`–`VC-72`)](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/README.md)

VisionClaw renders one live, server-simulated spatial knowledge graph across two native surfaces: a **desktop browser client** (React, Three.js `WebGPURenderer` with WebGL2 fallback) and an **immersive XR client** (Godot 4.8-beta2 + `godot-rust` + OpenXR). Both clients consume the same CUDA GPU physics layout over the frozen V5/V3 binary position stream, while letting each viewer inspect, colour, filter, sort, frame, and walk through the same spatial data independently.

This sub-page is the central map for exploring the visualisation system. Use the diagrams and matrices below to understand how the pieces connect, then jump into the task guides, conceptual explanations, technical references, governing ADRs, or citation-verified VisionFlow diagrams.

---

## System map

```mermaid
flowchart TB
    subgraph SERVER["Rust Backend & CUDA GPU Engine"]
        OXI["Oxigraph RDF Store<br/>knowledge, ontology, relations"]
        GPU["UnifiedGPUCompute<br/>56 CUDA kernels, 212 B SimParams<br/>LinLog/Hooke, GPU DAG, Semantic Forces"]
        ANA["Analytics & Clustering<br/>Host Leiden/Louvain, GPU DBSCAN/K-Means/LPA<br/>PageRank, SSSP, Tarjan Cycles"]
        HOLD["HoldRegistry & Rest Judge<br/>Transient holds (mask=2) vs Pins (mask=1)<br/>Travel + Homing rest limit"]
        PROJ["Display Projection<br/>Separated 3-body triangle (SEPARATION=190)<br/>Exact inverse unprojection"]
        ROOM["Presence & Room Roster<br/>/ws/presence (0x43 @ 30 Hz) + /wss Desk Seats<br/>Shared metric room frame & NodeSight filter"]
        OXI --> GPU
        OXI --> ANA
        ANA --> GPU
        HOLD --> GPU
        GPU --> PROJ
    end

    subgraph WIRE["Live Wire Contracts"]
        V5["/wss Binary V5 (0x05)<br/>52 B V3 records, per-client ack chunks"]
        PRES["/ws/presence Binary 0x43<br/>NIP-98 room sign-in, role-gated"]
        EV["/wss/agent-events 0x23<br/>Agent beams & embodiment"]
        REST["REST /api/*<br/>Graph load, layout, analytics, shares"]
    end

    subgraph DESKTOP["Desktop Browser Client (WebGPU / WebGL2)"]
        DOV["Overview-First Layer<br/>Sized sprites -> 4,096 close-zoom gems<br/>Density-scaled screen-space edges"]
        DEXP["Explore & Columnar Table<br/>25 typed columns (+ degree), crossfilter widgets<br/>Highlight mask grey-out, CSV export"]
        DHULL["Encoding, Hulls & Hops<br/>16 Colour-By (+ scheme), 6 Size-By (+ none)<br/>Community core hulls, client BFS hops/paths"]
        DCC["7-Section Control Centre & Dock<br/>RoomStrip, RoomMarks, Ask box, Solid views"]
    end

    subgraph XR["Immersive XR Client (Godot 4.8-beta2 + OpenXR)"]
        XVOL["Spatial Volumes & Portals<br/>Knowledge, Ontology, Codescape, Splat<br/>Enterable 6-66 m rooms & cross-volume links"]
        XOV["Overview-First (No Bloom)<br/>3 px impostors -> 80 near gems<br/>1.5 px ribbons, 1-call SDF labels"]
        XIN["Single & Dual-Node Interaction<br/>2-hand trigger grabs, both-grip box manip<br/>Bare-hand gestures, gesture & 2-press guards"]
        XHUD["Six Places HUD & CrowdView<br/>Show, Find, Agents, Room, Layout, Settings<br/>Part-batched avatars, NIP-46 remote signing"]
    end

    PROJ --> V5
    ROOM --> PRES
    ROOM --> V5
    V5 --> DESKTOP
    V5 --> XR
    PRES --> XR
    EV --> DESKTOP
    EV --> XR
    REST --> DESKTOP
    REST --> XR
```

---

## Feature exploration map

Choose a capability area to explore how it works for users, how it is engineered, and where its citation-verified architecture diagrams live in VisionFlow.

| Capability area | User guide (How-to) | Architecture (Explanation & Reference) | VisionFlow diagrams |
|---|---|---|---|
| **Navigation, camera & shortcuts** | [Desktop Navigation Guide](../how-to/navigation-guide.md) | [Client Architecture](../explanation/client-architecture.md) · [Control Centre](../explanation/control-center.md) | [VC-31](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/31-client-graph-render-pipeline.md) · [VC-37](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/37-browser-xr-and-desktop-input.md) · [VC-57](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/57-control-centre-ia-and-drawer.md) |
| **Layouts, forces, layering & GPU DAG** | [Layouts, Forces, Layering & GPU DAG](../how-to/features/layout-forces-and-gpu-dag.md) | [Physics & GPU Engine](../explanation/physics-gpu-engine.md) · [Physics Parameters](../reference/physics-parameters.md) · [GPU Wire ABI](../GPU-wire-abi.md) | [VC-11](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/11-physics-step-and-force-channels.md) · [VC-12](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/12-simparams-abi-and-ptx.md) · [VC-54](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/54-layout-mode-step-cadence-and-settle.md) · [VC-59](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/59-force-terms-and-where-configured.md) · [VC-71](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/71-layout-rest-limit-persistence-and-dag.md) |
| **Colouring, sizing, clustering & hulls** | [Visual Encoding, Colour & Clustering](../how-to/features/visual-encoding-colour-and-clustering.md) | [Client Architecture](../explanation/client-architecture.md) · [Render Store & Force Channels](../reference/render-store-and-force-channels.md) | [VC-15](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/15-gpu-analytics.md) · [VC-56](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md) · [VC-66](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/66-graph-primitives-and-effects.md) · [VC-70](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md) |
| **Filtering, sorting & crossfiltering** | [Explore, Filtering & Sorting](../how-to/features/filtering-nodes.md) | [Control Centre](../explanation/control-center.md) · [Client Architecture](../explanation/client-architecture.md) | [VC-56](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md) · [VC-61](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/61-reasoner-and-node-thinning-switches.md) · [VC-70](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md) |
| **Node interaction, pinning, views & collaboration** | [Interaction, Pinning, Views & Collaboration](../how-to/features/interaction-pinning-and-collaboration.md) | [Protocol Registry](../PROTOCOL-registry.md) · [XR Client Spec](../XR-client.md) | [VC-16](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/16-interaction-drag-pin-layout.md) · [VC-17](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/17-xr-presence-crate.md) · [VC-49](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/49-room-admission.md) · [VC-52](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/52-drag-holds-and-observation-gates.md) · [VC-53](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/53-xr-grab-lifetimes-and-input.md) · [VC-72](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md) |
| **Immersive XR controls, volumes & bare hands** | [Immersive XR Controls](../how-to/features/immersive-controls.md) · [Quest 3 & Headset Setup](../how-to/xr-quest3-setup.md) | [XR Architecture](../explanation/xr-architecture.md) · [XR Client Spec](../XR-client.md) | [VC-36](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/36-godot-xr-client.md) · [VC-40](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/40-xr-two-backends-capability-gating.md) · [VC-44](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/44-xr-concurrent-backend-connections.md) · [VC-46](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/46-spatial-volume-fit-and-link-budget.md) · [VC-47](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/47-portal-entry-and-scaled-walkthrough.md) · [VC-51](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/51-xr-visual-budget-and-engine-gates.md) · [VC-67](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/67-xr-controls-and-queries.md) · [VC-68](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/68-xr-render-and-embodiment.md) · [VC-72](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/72-xr-bare-hands-six-places-collaboration-and-splats.md) |
| **Search, paths, command palette & voice** | [Command Palette](../how-to/features/command-palette.md) · [Pathfinding](../how-to/features/intelligent-pathfinding.md) · [Natural Language Queries](../how-to/features/natural-language-queries.md) | [Control Centre](../explanation/control-center.md) · [XR Architecture](../explanation/xr-architecture.md) | [VC-34](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/34-client-features.md) · [VC-35](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/35-voice-end-to-end.md) · [VC-38](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/38-xr-memory-cloud-internals.md) · [VC-69](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/69-xr-audio-and-memory-effects.md) |

---

## Shared versus local scope

Every visualisation control belongs to one of three explicit scopes so you always know whether an action moves the shared graph for colleagues or adjusts only your own view.

```mermaid
flowchart LR
    subgraph SHARED["Shared Scope — Affects Everyone Connected"]
        S1["Layout Mode & Reset Layout"]
        S2["GPU Physics, Forces, Domain Repulsion & Semantic Forces"]
        S3["Hierarchy Shapes (Spheres, Floors, DAG Levels) & Ontology Constraints"]
        S4["Transient Node Holds (drag) & Explicit Node Pins (metadataId)"]
        S5["Server Grouping Runs (Leiden, K-Means, DBSCAN) & Rest When Settled"]
    end

    subgraph SERVER["Per-Account / Server-Saved View Scope"]
        A1["Look & Glow Dials, Label Budgets, Cluster Hull Toggles"]
        A2["Colleague Filter Updates -> Shown as Opt-In Toast (sharedFilterOffer)"]
        A3["Solid Pod Saved Views (save/load/list view)"]
        A4["Visibility-Scoped Graph Shares (ADR-2269 re-filtered on read)"]
    end

    subgraph LOCAL["Local Viewer Scope — Never Alters Others"]
        L1["Camera Position, Orbit/Flight, Fit Target & XR Volume/Room Transform"]
        L2["Explore Crossfilters, Legend Isolates & Relation-Type Dimming"]
        L3["Colour-By / Size-By Columnar Encoding & Client-Side BFS Hops / Paths"]
        L4["XR Hold-to-Talk Movement, Portal Entry, Fold L0-L3 & Pattern Query Marks"]
    end

    SHARED ---|"Explicit shared badge + two-press guards in XR"| SERVER
    SERVER ---|"View-only isolation"| LOCAL
```

---

## Desktop versus Immersive XR parity matrix

Desktop and XR are built for different ergonomics on the same wire contracts. Where a feature is exclusive to one surface, it is noted explicitly.

| Feature | Desktop Browser (`client/`) | Immersive XR (`xr-client/`, Godot 4.8-beta2) |
|---|---|---|
| **Renderer & budget** | `WebGPURenderer` (WebGL2 fallback); emphasis bloom default (`bloomScope: 'emphasis'`) | Forced `gl_compatibility` OpenGL 3; **no post-process bloom** ([ADR-2188](../adr/ADR-2188-the-xr-client-adopts-the-overview-first-contract-without-bloom.md)); ≤ 50 draw calls / 100k tris |
| **Overview-first nodes** | 4 px CSS sprites upgrading to up to 4,096 faceted gems within 90 units ([ADR-2182](../adr/ADR-2182-overview-nodes-are-sized-sprites-and-gems-are-close-zoom-lod.md)); own-colour glow ([ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md)) | 3 px floored impostors upgrading to up to 80 near gems within 1.0 m; raw sRGB instance colour with capped lift |
| **Overview-first edges** | 1–3 px screen-space quads, length-faded 50–150 px, density-scaled to 35% screen coverage ([ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md)), close-up glass tubes, explicit capacity notice | 1.5 px ribbons, length-faded 50–150 px, 20,000-edge ceiling with `"Edges N of M drawn"` badge, up to 96 near cylinders |
| **Labels** | Priority-ranked fixed budget (100 selection + 40 overview + 40 dynamic) with DOM-occluder collision avoidance ([ADR-2186](../adr/ADR-2186-labels-are-a-priority-ranked-fixed-budget.md)) | 8 overview + 4 pinned labels ranked in Rust, 1-draw-call SDF `TextBatch`, angular-space `BadgeRoom` collision avoidance |
| **Layout & GPU DAG** | All 8 modes (`forceDirected`, `hierarchical`, `radial`, `dagLeftRight`, `typeClustering`, `spectral`, `clustered`, `temporal`), 3 hierarchy shapes + conflict resolver, 7 semantic force groups (plus `Levels` in Hierarchy), `Rest When Settled` | All 8 modes (cycled via `physics_fields.json`), Spheres/Planes/Radial rings, 8 semantic force groups, `Rest When Settled`, Fold L0–L3 |
| **Filtering & sorting** | Highlight-mask grey-out ([ADR-2183](../adr/ADR-2183-interactive-filters-grey-out-through-a-highlight-mask.md)); Explore drawer (Search, sortable 5-column `ResultsTable` + CSV export, Timeline, Histogram, Category); interactive `GraphLegend` + relation dimming | Highlight-mask grey-out (Rust `HighlightMask`); quality filter (< 0.4), population toggles, search by name, interactive pattern query builder (`POST /api/graph/query/pattern`) |
| **Colouring & sizing** | 8 colour schemes + 16 Colour-By columns (+ `scheme`) + 6 Size-By columns (+ `none`) ([ADR-2184](../adr/ADR-2184-a-client-side-columnar-node-table-drives-visual-encoding.md)), client-side BFS hop-distance ramp ([ADR-2240](../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md)), directed cycles | Domain (desktop-parity palette), Community, Codescape `communityRgb`, directed cycle highlight, community/cluster hulls |
| **Clustering & hulls** | Auto-Leiden on load ([ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md)); manual Leiden / K-Means / DBSCAN; community core hulls, GPU silhouette outlines, bridge emphasis & grounded names ([ADR-2206](../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md)) | Auto-Leiden on load; Off / Clusters / Communities hull toggle (1-draw-call `ArrayMesh`, ≤ 32 hulls) |
| **Node interaction & pinning** | Single-node click (select + fly), drag-hold (elastic overlay + 100 ms heartbeat), right-click / Node panel explicit Pin & relation expansion | Single **and dual-node** trigger grabs (up to 2 distinct nodes at once, [ADR-2172](../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md)); explicit Pin in node wheel menu; mutually exclusive both-grips volume/room translate-rotate-scale; bare-hand gestures ([ADR-2242](../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md)); gesture & two-press guards ([ADR-2263](../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md)) |
| **Multiple views & volumes** | Three-body separated triangle, 4 Fit scopes, linked Explore/Legend/Memory/Ontology views, world-locked Gaussian splat volume, Solid Pod saved views (`save/load/list view`) | Ring of `SpatialVolume` boxes (`Knowledge`, `Ontology`, `Codescape`, optional `Scanned scene` splat), enterable 6–66 m rooms ([ADR-2271](../adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md)) with live portals ([ADR-2166](../adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md)), concurrent backend connections ([ADR-2159](../adr/ADR-2159-the-xr-client-holds-one-backend-connection-per-content-source.md)), cross-volume links ([ADR-2164](../adr/ADR-2164-code-graph-entities-link-to-knowledge-and-ontology-nodes-resolved-at-runtime.md)), merged walkable splat+ontology space ([ADR-2178](../adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md)) |
| **Collaboration & rooms** | `RoomStrip` join/leave over `/wss`; `RoomMarks` coloured rings on colleagues' selected/held nodes + live visors for headset peers + click-to-fly ([ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md)); `sharedFilterOffer` toast; Memory Explorer XR relay ([ADR-2134](../adr/ADR-2134-relay-the-memory-explorer-beat-clock-and-route-to-the-same-users-sessions.md)) | NIP-98 signed `/ws/presence` rooms ([ADR-2264](../adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md)) on fixed metric `PeersRoot` ([ADR-2237](../adr/ADR-2237-people-in-a-room-share-one-metric-frame-and-poses-go-out-on-a-timer.md)); part-batched `CrowdView` avatars starting apart ([ADR-2239](../adr/ADR-2239-people-are-drawn-from-their-key-and-tracked-pose-and-begin-apart.md), [ADR-2268](../adr/ADR-2268-bodies-are-drawn-a-part-at-a-time-and-badges-make-room.md)); `RoomMarks` shells for desk & headset peers; NIP-46 remote signing ([ADR-2233](../adr/ADR-2233-custodial-approvers-and-headset-signing-through-nip-46.md)) |
| **Menus, Ask & voice** | 7-section Control Centre (`1`–`7`), 5 dock dials, Command Palette (`Ctrl/Cmd+K`), `Ask` box (deterministic insight intents + Solid views + LLM settings) | **Six Places** world-anchored HUD (`Show · Find · Agents · Room · Layout · Settings`) mapped to the 7 desktop sections ([ADR-2270](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md)); private Hold-to-Talk navigation & task proposal cards ([ADR-2262](../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md)); LiveKit multi-user voice calls deferred |

---

## Key governing ADRs

Visual and interactive contracts documented across this sub-page are governed by the living ADR ledger:

- **Overview-first & visual encoding:** [ADR-2179](../adr/ADR-2179-the-desktop-knowledge-view-is-overview-first.md) · [ADR-2180](../adr/ADR-2180-the-default-fit-frames-the-knowledge-body.md) · [ADR-2181](../adr/ADR-2181-overview-edges-are-screen-space-lines-with-no-silent-cap.md) · [ADR-2182](../adr/ADR-2182-overview-nodes-are-sized-sprites-and-gems-are-close-zoom-lod.md) · [ADR-2183](../adr/ADR-2183-interactive-filters-grey-out-through-a-highlight-mask.md) · [ADR-2184](../adr/ADR-2184-a-client-side-columnar-node-table-drives-visual-encoding.md) · [ADR-2185](../adr/ADR-2185-linked-timeline-histogram-and-search-widgets-write-the-highlight-mask.md) · [ADR-2186](../adr/ADR-2186-labels-are-a-priority-ranked-fixed-budget.md) · [ADR-2188](../adr/ADR-2188-the-xr-client-adopts-the-overview-first-contract-without-bloom.md) · [ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md) · [ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md)
- **Layout, forces, GPU DAG & rest:** [ADR-2028](../adr/ADR-2028-simparams-212-byte-abi.md) · [ADR-2029](../adr/ADR-2029-force-channel-flag-derivation.md) · [ADR-2035](../adr/ADR-2035-dag-rank-accepts-hierarchical-label.md) · [ADR-2135](../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md) · [ADR-2138](../adr/ADR-2138-directed-cycles-are-a-server-analysis-with-one-adjacency.md) · [ADR-2140](../adr/ADR-2140-physics-forces-have-one-stored-definition-and-no-scale-factors.md) · [ADR-2141](../adr/ADR-2141-positions-are-streamed-per-client-until-acknowledged.md) · [ADR-2173](../adr/ADR-2173-force-pass-reads-a-per-node-constraint-index.md) · [ADR-2191](../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md) · [ADR-2192](../adr/ADR-2192-the-reasoner-the-sync-pipeline-and-node-thinning-are-stored-operator-switches.md) · [ADR-2204](../adr/ADR-2204-relations-have-one-declarative-schema-and-one-weighting-stage.md) · [ADR-2241](../adr/ADR-2241-physics-off-means-stop-moving-not-never-lay-out.md) · [ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md) · [ADR-2251](../adr/ADR-2251-a-client-without-the-stream-asks-for-the-layout-again.md) · [ADR-2252](../adr/ADR-2252-the-layout-survives-a-restart.md) · [ADR-2255](../adr/ADR-2255-a-page-has-the-domain-its-author-wrote-or-none.md) · [ADR-2256](../adr/ADR-2256-the-semantic-layout-forces-read-what-the-graph-stores.md) · [ADR-2272](../adr/ADR-2272-one-value-per-setting.md)
- **Clustering, hulls & client distances:** [ADR-2206](../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md) · [ADR-2240](../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md) · [ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md)
- **Interaction, volumes, bare hands & shared rooms:** [ADR-2158](../adr/ADR-2158-xr-content-is-presented-in-spatial-volumes-emulated-until-the-runtime-provides-them.md) · [ADR-2159](../adr/ADR-2159-the-xr-client-holds-one-backend-connection-per-content-source.md) · [ADR-2164](../adr/ADR-2164-code-graph-entities-link-to-knowledge-and-ontology-nodes-resolved-at-runtime.md) · [ADR-2166](../adr/ADR-2166-spatial-volumes-can-be-entered-the-others-become-portals.md) · [ADR-2167](../adr/ADR-2167-the-headsets-visual-extras-are-the-allocators-last-budgeted-layer.md) · [ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md) · [ADR-2170](../adr/ADR-2170-gaussian-splat-scenes-are-their-own-volume-on-both-clients.md) · [ADR-2172](../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md) · [ADR-2178](../adr/ADR-2178-a-staged-splat-scene-and-the-ontology-merge-into-one-walkable-space.md) · [ADR-2189](../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md) · [ADR-2236](../adr/ADR-2236-presence-rooms-admit-only-keys-with-a-role.md) · [ADR-2237](../adr/ADR-2237-people-in-a-room-share-one-metric-frame-and-poses-go-out-on-a-timer.md) · [ADR-2239](../adr/ADR-2239-people-are-drawn-from-their-key-and-tracked-pose-and-begin-apart.md) · [ADR-2242](../adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md) · [ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md) · [ADR-2262](../adr/ADR-2262-hold-to-talk-moves-the-wearer-and-nothing-else.md) · [ADR-2263](../adr/ADR-2263-a-headset-gesture-changes-the-shared-graph-only-when-meant.md) · [ADR-2264](../adr/ADR-2264-a-room-sign-in-names-its-server-and-room.md) · [ADR-2268](../adr/ADR-2268-bodies-are-drawn-a-part-at-a-time-and-badges-make-room.md) · [ADR-2269](../adr/ADR-2269-a-share-shows-only-pages-its-maker-still-sees.md) · [ADR-2270](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md) · [ADR-2271](../adr/ADR-2271-the-size-of-the-room-one-enters-is-a-setting-in-metres.md)

---

## See also

- [VisionClaw Documentation Hub](../README.md) · [Your First Graph](../tutorials/first-graph.md) · [What is VisionClaw?](../tutorials/what-is-visionclaw.md)
- [VisionClaw Diagrams Pointer](../diagrams/README.md)
- [VisionFlow Estate Reader's Map](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/readers-map.md) · [VisionFlow Estate Visualisation Overview (`ET-18`)](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/estate-today/18-visionclaw-visualisation.md) · [VisionFlow VisionClaw Diagram Guide](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/README.md)
