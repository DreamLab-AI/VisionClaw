---
title: Client Architecture
description: How the VisionClaw desktop browser client is engineered — React 19 + Three.js WebGPURenderer (WebGL2 fallback), overview-first rendering and LOD, the columnar node table and Explore crossfiltering, zero-copy SharedArrayBuffer V5 streaming, and multi-client RoomMarks.
---

# Client Architecture

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Explanation](README.md)

The VisionClaw desktop client (`client/src/`) is a React 19 + Three.js (React Three Fiber) single-page application spanning **953 TypeScript/TSX files** (**574 non-test**) organised into **15 feature modules** (`analytics`, `bots`, `command-palette`, `control-center`, `design-system`, `graph`, `help`, `onboarding`, `ontology`, `people-and-roles`, `room-presence`, `settings`, `solid`, `splats`, `visualisation`).

While the Rust backend owns CUDA layout physics, the desktop client owns **overview-first presentation**, **columnar visual encoding and crossfiltering**, **local navigation and path analysis**, and **shared-room presence overlays**. Immersive XR is a separate native Godot 4.8-beta2 + `godot-rust` binary sharing the same wire contracts — see [XR Architecture](xr-architecture.md).

---

## Architecture layers & data flow

```mermaid
flowchart TD
    subgraph T["Transport"]
        WS["WebSocket (/wss)<br/>V5 binary chunks, settingsUpdated,<br/>0x23 agent beams, roomJoin/RoomView"]
        REST["REST (UnifiedApiClient)<br/>Graph load, settings, layout, analytics, Solid"]
    end

    subgraph S["Workers & State"]
        DISP["Single-Flight Binary Dispatcher<br/>(newest-wins)"]
        GW["graph.worker.ts<br/>Decodes V5/V3 -> SharedArrayBuffer"]
        NTW["nodeTable.worker.ts<br/>25-column (+ degree) typed node table (ADR-2184)"]
        SAB[("SharedArrayBuffer<br/>Zero-copy positions & analytics")]
        MASK["highlightMask + ExploreStore<br/>Crossfilter clauses, CSV export, BFS hops/paths"]
        ZUST["Zustand Stores<br/>settings, graph, pins, room, analytics"]
    end

    subgraph R["Render (R3F + WebGPURenderer / WebGL2)"]
        RF["rendererFactory<br/>TSL materials -> WGSL or GLSL"]
        OV["OverviewLayer + NodePositionTexture<br/>4 px sprites -> <=4,096 close-zoom gems<br/>Density-scaled screen-space edges + notice"]
        EXTRA["Overlays & Volumes<br/>ClusterHulls, InstancedLabels (fixed budget),<br/>RoomMarks, PathLine, SplatScene, EmbeddingCloud"]
        POST["GemPostProcessing<br/>Selective Emphasis Bloom (BLOOM_LAYER)<br/>+ KeepView context recovery"]
    end

    WS --> DISP --> GW --> SAB
    WS --> ZUST
    REST --> ZUST
    ZUST --> NTW --> MASK
    SAB --> OV
    MASK --> OV
    MASK --> EXTRA
    RF --> OV
    OV --> POST
    EXTRA --> POST
```

Position updates never flow through React state or Zustand — the hot path runs `V5 frame → single-flight dispatcher → graph.worker.ts → SharedArrayBuffer → GPU NodePositionTexture / TSL transforms` with zero per-frame React reconciliation.

---

## One renderer, two backends & recovery

`rendererFactory.ts` initialises Three.js's **`WebGPURenderer`**, falling back automatically to its built-in **WebGL2 backend** (`getFallback` → `WebGLBackend`) when `navigator.gpu` is unavailable, adapter negotiation exceeds `5 s`, the user toggles **System › Performance › WebGPU Renderer** (`localStorage` key `visionclaw-force-webgl`), or WebGPU loses its device twice within a minute. All scene materials are written in **TSL**, compiling cleanly to WGSL or GLSL.

- **Software fallback awareness:** On software WebGL renderers (SwiftShader/llvmpipe), `GraphCanvas` skips the expensive PMREM `StudioEnvironment`.
- **Context-loss preservation (`KeepView` / `heldView.ts`):** Preserves camera position, orbit target, and selected node across graphics device loss and canvas remounts.
- **Explicit fault reporting (`renderFaults.ts`):** Material or shader failures appear on the canvas notice rather than failing silently.

---

## Overview-first rendering pipeline ([ADR-2179](../adr/ADR-2179-the-desktop-knowledge-view-is-overview-first.md)–[ADR-2186](../adr/ADR-2186-labels-are-a-priority-ranked-fixed-budget.md), [ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md), [ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md))

`GraphManager.tsx` delegates data subscriptions, edge buffers, interaction events, filtering, and encoding to focused hooks and mounts the overview-first scene layers:

1. **Overview sprites & close-zoom gem LOD (`OverviewLayer`, `OverviewNodes`, `gemLod.ts`):**
   - One GPU `NodePositionTexture` refreshes each frame at `useFrame(-0.4)`.
   - The largest population (`>= 1,000` nodes, or `knowledge_graph` on smaller graphs) renders as camera-facing CSS-pixel sprites (`spriteSizePx` default `4`, `[2, 24]`).
   - Within `gemLodDistance` (`90` world units), the nearest `GEM_BUDGET = 4,096` non-greyed nodes — plus all selected and hovered nodes at any distance — upgrade to faceted 3D `IcosahedronGeometry(0.5, 1)` gems (Knowledge and Ontology both use faceted icosahedra; Agents use markers/capsules). On WebGPU, `applyTslInstanceTransform` reads positions directly on the GPU rather than CPU `setMatrixAt`.
   - Greyed-out nodes remain sprites so they fade cleanly and sink to the back of the depth buffer.
2. **Own-colour node shine & selective emphasis bloom (`nodeGlow.ts`, `GemPostProcessing.tsx`):**
   - `applyOwnColourGlow` sets `emissiveNode = diffuseColor.rgb * emissiveIntensity` (`gemGlow: 0.375`, `gemPulse: 0.1`) so colour scales stay accurate without a fixed blue/violet wash ([ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md)).
   - `bloomScope` defaults to **`emphasis`**: only `BLOOM_LAYER` objects (emphasis halos, the 40 px focal ring, and selected-node glass tubes) pass through bloom.
3. **Density-scaled screen-space edges (`OverviewEdgeLines`, `edgeDensity.ts`, `GlassEdges`):**
   - GPU-extruded 1–3 px quads (`sqrt(weight)` scaling up to weight 4) fade linearly by on-screen length from `50 px` to `150 px` down to `0.25` opacity, with density-aware alpha capping on-screen edge coverage at `35%` (floor `0.05`, [ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md)).
   - Capacity (`auto` or `5k`–`80k`) keeps the heaviest edges first; any truncation renders a top-centre `OverviewEdgeNotice` (never silently capped, [ADR-2181](../adr/ADR-2181-overview-edges-are-screen-space-lines-with-no-silent-cap.md)).
   - Selected, hovered, and close-up edges render as 3D `GlassEdges` tubes; inferred ontology edges ride the overview line pipeline as dashed amber lines.
4. **Priority-ranked fixed label budget (`labelBudget.ts`, `InstancedLabels.tsx`):**
   - Refreshes at ~4 Hz and on camera stop, prioritising PageRank centrality (or degree fallback) into a screen-space `CollisionGrid` that avoids DOM `[data-scene-occluder]` panels and the focal ring.
   - Tiers: Selection (`100`, with metadata lines on selected/hovered) → Grounded community names → Far cluster labels → Overview (`40`) → Zoomed dynamic (`40`). Greyed nodes never receive labels.
5. **Community core hulls & outlines (`ClusterHulls.tsx`, `HullOutlines`):**
   - Wraps dense community cores (`GET /api/analytics/communities/labels`, >= 90% wire agreement) or explicit server clusters (`<= 32` hulls, `0.08` fill, `0.8` GPU silhouette outline) with optional bridge emphasis ([ADR-2206](../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md)).
6. **Three-body framing & Gaussian splats (`triLayout.ts`, `useCameraAutoFit.ts`, `SplatScene.tsx`):**
   - Default fit frames the Knowledge body inside the unoccluded viewport clear of panels/legend (falling back to Ontology if Knowledge `< 10%`, [ADR-2180](../adr/ADR-2180-the-default-fit-frames-the-knowledge-body.md), [ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md)).
   - Gaussian splat scenes render as a world-locked scene volume outside the graph root ([ADR-2170](../adr/ADR-2170-gaussian-splat-scenes-are-their-own-volume-on-both-clients.md)).

---

## Columnar node table, Explore layer & client paths

- **Columnar table (`tableSchema.ts`, [ADR-2184](../adr/ADR-2184-a-client-side-columnar-node-table-drives-visual-encoding.md)):** Stores 25 render-index-aligned typed schema columns (plus derived `degree: Uint32Array`) built from graph metadata and live V5 analytics (`cluster`, `community`, `centrality`, `anomaly`), driving 16 Colour-By columns (+ `scheme`), 6 Size-By columns (+ `none`), and the interactive `GraphLegend`.
- **Crossfiltering & highlight mask (`highlightMask.ts`, `exploreStore.ts`, [ADR-2183](../adr/ADR-2183-interactive-filters-grey-out-through-a-highlight-mask.md), [ADR-2185](../adr/ADR-2185-linked-timeline-histogram-and-search-widgets-write-the-highlight-mask.md)):** Search, Timeline (36 bins), Histogram (20 bins), Category bars, Legend clicks, and `nodeFilter` write named clauses into the per-node bitmask (`SELECTED`, `HOVERED`, `SEARCH_HIT`, `FILTERED_OUT`, `FOCUS_NEIGHBOUR`, `PATH`, `RECEDED`), greying non-matches by default (`hideFiltered` opt-in). Virtualised `ResultsTable` sorts across 5 columns and exports RFC 4180 CSV.
- **Local BFS hop distances & paths (`linkPaths.ts`, `PathControls.tsx`, [ADR-2240](../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md)):** Computes undirected hop counts and low-degree-preferring shortest paths locally with 3D `PathLine` rendering.

---

## Binary wire format & state management

- **V5 binary stream ([ADR-2018](../adr/ADR-2018-frozen-52-byte-v3-record-v5-envelope.md), [ADR-2139](../adr/ADR-2139-position-frames-are-full-snapshots-of-the-entitled-set.md), [ADR-2141](../adr/ADR-2141-positions-are-streamed-per-client-until-acknowledged.md)):** The server sends **V5 (`0x05`)** frames (`[0x05][u64 broadcast_seq LE][N × 52-byte V3 records]`) in per-client acknowledged chunks. **V4 delta encoding is retired**, and the TypeScript decoder fails closed on V2 and unknown versions ([ADR-2078](../adr/ADR-2078-ts-decoder-fails-closed-on-v2-and-unknown-versions.md)). Always coerce numeric `u32` node IDs with `String()` before map lookup.
- **Lazy Zustand settings & sync:** `settingsStore` hydrates essential paths at boot, loads other sections on demand via `ensureLoaded()`, debounces batched `PUT` writes (~500 ms), and consumes `settingsUpdated` broadcasts ([ADR-2080](../adr/ADR-2080-client-consumes-settingsupdated-broadcast.md)) — while routing colleague `nodeFilter` edits to the opt-in `sharedFilterOffer` toast.
- **Desktop vs XR surface boundary:** Additive relation expansion (`GET /relations` → `POST /expand` via `NodeContextMenu.tsx`), `NodeDetailPanel`, `RoomStrip`/`RoomMarks` ([ADR-2260](../adr/ADR-2260-people-at-a-desk-and-in-headsets-share-a-room.md)), and `TransientBeamsLayer` (`0x23`) live on desktop. The interactive **visual triple-pattern query builder** (`POST /api/graph/query/pattern`) and **Fold ladder** (`GET /api/graph/fold`) are **XR-only** today (`xr-client/scripts/query_builder.gd`, `graph_scene.gd`).

---

## See also

- [VisionClaw Visualisation System](../visualisation/README.md) · [Desktop Navigation Guide](../how-to/navigation-guide.md) · [Explore, Filtering & Sorting](../how-to/features/filtering-nodes.md) · [Visual Encoding, Colour & Clustering](../how-to/features/visual-encoding-colour-and-clustering.md)
- [Control Centre](control-center.md) · [Physics & GPU Engine](physics-gpu-engine.md) · [XR Architecture](xr-architecture.md) · [Binary Protocol](../reference/binary-protocol.md)
- **VisionFlow diagrams:** [VC-31 Client Graph Render Pipeline](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/31-client-graph-render-pipeline.md) · [VC-56 Client Explore Layer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md) · [VC-66 Graph Primitives & Effects](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/66-graph-primitives-and-effects.md) · [VC-70 Overview Adaptation, Hulls & Hops](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md)
