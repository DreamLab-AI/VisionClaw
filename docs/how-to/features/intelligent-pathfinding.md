---
title: Pathfinding & Hop Distance Guide
description: How to colour nodes by client-side hop distance, find shortest paths interactively on desktop, and call backend GPU SSSP and semantic pathfinding endpoints.
category: how-to
---

# Pathfinding & Hop Distance Guide

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw provides **interactive client-side hop distance and shortest-path tools** directly in the desktop UI ([ADR-2240](../../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md)), alongside **server-side GPU SSSP** and **semantic pathfinding REST APIs** for programmatic callers.

---

## Interactive desktop hop distances & shortest paths ([ADR-2240](../../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md))

Select any node on the desktop canvas and expand **Distance, paths and pins** inside the right-hand **Node** tab (`NodeDetailPanel`):

1. **Colour by distance from here:**
   - Runs an instant local undirected BFS over your viewer's loaded graph (ignoring edge weights and counting links across all graph nodes, including greyed nodes).
   - Paints the selected node cyan, reachable nodes along a viridis ramp (bright near, dark far), and unreachable nodes `#666666`.
   - Lists the hop-count breakdown in the panel.
2. **Find a path from here:**
   - Prompts you to pick a second node (on the 3D canvas or inside the **Explore** results table).
   - Computes the shortest undirected path, breaking ties in favour of lower-degree intermediate nodes (`log(degree)`) and named/asserted links rather than generic hub shortcuts.
   - Draws a glowing 3D `PathLine` between the two nodes and renders a clickable step-by-step path with relation labels and direction arrows.

Both controls are **strictly local** — nothing is sent to the server or changed for colleagues.

---

## Server-side GPU shortest-path API (`/api/analytics/pathfinding/*`)

For programmatic analysis on the CUDA GPU (`ShortestPathActor`):

- **`POST /api/analytics/pathfinding/sssp`** — GPU single-source shortest path (plain or delta-stepping, up to 64 delta buckets; rejects negative weights and verifies output against CPU Dijkstra per [ADR-2191](../../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md)).
- **`POST /api/analytics/pathfinding/path`** — Reconstructs a shortest path between two nodes.
- **`POST /api/analytics/pathfinding/connected-components`** — GPU label-propagation connected components.
- **`POST /api/analytics/pathfinding/apsp`** — Intentionally refused (fails closed under NFR-7; O(n²) APSP matrices are forbidden).

*(Note: `physics.ssspEnabled` — using SSSP distances to adjust Hooke spring rest lengths — defaults to `false` under [ADR-2191](../../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md).)*

---

## Backend semantic pathfinding API (`/api/pathfinding/*`)

The backend also mounts weighted semantic traversal endpoints (`src/handlers/semantic_pathfinding_handler.rs`) for API integrations. **The desktop client does not wire UI controls to these endpoints** — use the interactive client-side tools above for visual exploration.

- **`POST /api/pathfinding/semantic-path`** — Enhanced A* weighted by edge weights (`edgeWeightFactor`), query relevance (`semanticWeightFactor`), and node type compatibility (`typeWeightFactor`).
- **`POST /api/pathfinding/query-traversal`** — Explores up to `maxNodes` prioritising nodes relevant to `query`.
- **`POST /api/pathfinding/chunk-traversal`** — Explores a local neighbourhood around `startId` by type, structure, and attribute similarity.

---

## See also

- [Visual Encoding, Colour & Clustering](visual-encoding-colour-and-clustering.md) · [Explore, Filtering & Sorting](filtering-nodes.md)
- [Physics & GPU Engine](../../explanation/physics-gpu-engine.md) · [REST API Reference](../../reference/rest-api.md)
- [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-15 GPU Analytics](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/15-gpu-analytics.md) · [VC-70 Overview Adaptation, Hulls & Hops](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md)
