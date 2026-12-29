---
title: Visual Encoding, Colouring, Clustering & Community Hulls
description: How to colour and size nodes from the columnar node table, read own-colour shine and emphasis bloom, run and inspect community clustering and hulls, and compute client-side hop distances.
category: how-to
---

# Visual Encoding, Colouring, Clustering & Community Hulls

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw builds a client-side **columnar node table** from the loaded graph and live V5 analytics stream ([ADR-2184](../../adr/ADR-2184-a-client-side-columnar-node-table-drives-visual-encoding.md)). Changing colour schemes, sizing metrics, hop-distance gradients, or legend selections updates your own view instantaneously without touching the server or disrupting colleagues.

- **Desktop path:** Press `3` (**Encode**), `1` (**Layers › Cluster hulls**), or `2` (**Explore › Grouping**); click **Legend** in the bottom dock to open the interactive legend.
- **XR path:** Open **Show › Colours** and **Show › Legend**.

---

## Visual encoding pipeline

```mermaid
flowchart LR
    LOAD["Graph Load + Live V5 Analytics<br/>cluster, community, centrality, anomaly"] --> TAB["Columnar Node Table<br/>25 typed columns (+ degree: Float64 / Int32 / Dict)"]
    TAB --> COL["Colour Encoder<br/>8 schemes OR 16 Colour-By columns (+ scheme)<br/>+ anomaly red overlay + BFS hop ramp"]
    TAB --> SIZ["Size Encoder<br/>Default authority+degree OR 6 Size-By numeric columns (+ none)<br/>0.5x to 2.5x scale"]
    COL --> GLOW["Own-Colour Glow (ADR-2273)<br/>emissive = diffuse * gemGlow (0.375)<br/>No blue/violet tint distortion"]
    COL --> LEG["Interactive GraphLegend<br/>Categorical chips (click isolate, Shift multi)<br/>Sequential p2-p98 viridis ramp & relations"]
    SIZ --> LOD["Overview Sprites (4 px) -> Close-Zoom Gems (<=4,096)"]
    GLOW --> LOD
    LOD --> BLOOM["Selective Emphasis Bloom<br/>BLOOM_LAYER only (halos, focal ring, selected tubes)<br/>XR: no post-process bloom (ADR-2188)"]
```

---

## Colouring nodes

### Desktop colour schemes and `Colour By`

Open **Encode › Colour & size** (`3`). You can colour nodes either by a **Colour Scheme** (`visualisation.graphs.knowledge.nodes.colorScheme`, default `community`) or by picking any populated column in **Colour By** (`visualisation.graphView.explore.colorBy`, default `scheme`):

| Colour scheme | What it paints | Palette behaviour |
|---|---|---|
| **`community`** *(default)* | Server Leiden/Louvain community membership | Stable `groupColours` preserved across runs via Jaccard matching |
| **`domain`** | Author-declared corpus domain | Fixed domain swatch map (up to 24 domains; slate grey for unassigned) |
| **`cluster`** | Server DBSCAN or K-Means spatial cluster | Stable `groupColours` |
| **`type`** | Node population / ontology type | Categorical 12-colour Material-300 palette + `#B0BEC5` Other |
| **`centrality`** | Wire PageRank centrality | Trimmed viridis rank ramp (monotonic lightness) |
| **`sssp`** | Client-side hop distance from selected node | Cyan source → viridis ramp (near bright, far dark) → `#666666` unreachable |
| **`cycles`** | Directed cycle membership (Tarjan SCC, [ADR-2138](../../adr/ADR-2138-directed-cycles-are-a-server-analysis-with-one-adjacency.md)) | Highlights cyclic nodes against neutral background |
| **`base`** | Uniform population base colour | Clean canvas for inspecting edges, hulls, or anomalies |

Setting **Colour By** to any of the 16 non-text columns overrides the base scheme: `domain`, `source_domain`, `type`, `maturity` (ordered viridis), `ontology_type`, `owl_type`, `cluster`, `community`, `centrality`, `anomaly`, `quality_score`, `wikilink_count`, `file_size`, `change_count`, `last_modified`, or `last_commit`. Numeric and temporal columns use a trimmed `p2–p98` viridis ramp so single outliers do not flatten the rest of the graph.

Enabling **Encode › Analytic overlays › Show anomalies** (`qualityGates.showAnomalies`) paints LOF/Z-score anomaly nodes red on top of the active colour encoding.

### Own-colour shine and selective bloom

- **Nodes shine in their own colour ([ADR-2273](../../adr/ADR-2273-nodes-shine-in-their-own-colour.md)):** Close-zoom gems emit light tinted by their own instance colour (`emissive = diffuse * gemGlow`, default `0.375`, gentle `gemPulse` `0.1`) rather than a fixed blue/violet wash. Colour ramps remain accurate at every zoom level.
- **Selective emphasis bloom ([ADR-2182](../../adr/ADR-2182-overview-nodes-are-sized-sprites-and-gems-are-close-zoom-lod.md)):** On desktop, `bloomScope` defaults to **`emphasis`**, so only emphasis halos, the 40 px focal ring, and selected-node glass tubes enter the bloom pass (`BLOOM_LAYER`). Switch to `scene` for whole-scene bloom or `off` to disable post-processing (**Look › Emphasis glow**).
- **Immersive XR parity without bloom ([ADR-2188](../../adr/ADR-2188-the-xr-client-adopts-the-overview-first-contract-without-bloom.md)):** On headsets (`Show › Colours`), **Colour nodes by** cycles **Domain** (shared desktop palette), **Community** (`0` = neutral grey), and **Codescape** (`communityRgb`), plus **Highlight cycles**. Post-process bloom is permanently off; emphasis uses colour lift, `1.35×` scale, and crisp impostor outlines.

---

## Sizing nodes

In **Encode › Colour & size › Size By** (`visualisation.graphView.explore.sizeBy`, default `none`):

- **`none`** *(default)*: Sizes nodes from baseline authority + degree scaling (`knowledgeNodeSize` / `nodeSize`).
- **Numeric column (`centrality`, `anomaly`, `quality_score`, `wikilink_count`, `file_size`, `change_count`):** Scales base node size smoothly across `[0.5×, 2.5×]` and adds a min/max dot-pair key to the bottom-right **Legend**.

At overview distance, the largest population (`>= 1,000` nodes, or `knowledge_graph` on smaller graphs) renders as crisp camera-facing CSS-pixel sprites (`spriteSizePx` default `4`, clamped `[2, 24]`). Within `gemLodDistance` (default `90` world units), the nearest `4,096` non-greyed nodes (plus any selected or hovered node at any distance) upgrade smoothly to 3D faceted icosahedron gems.

---

## Clustering, auto-grouping & community hulls

### Automatic grouping on load ([ADR-2244](../../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md))

Eight seconds after a graph uploads to the GPU, the server automatically runs **Leiden** community detection (`resolution: 1.0`, `iterations: 50`, or repeats your last successful community run in memory) on the host CPU and streams `community_id` inline in every V5 node record. Operators can disable auto-grouping with `VISIONCLAW_AUTO_COMMUNITY_ENABLED=0` (or add a 60 s repeating pass with `=1`).

### Running grouping manually (`Explore › Grouping`)

Signed-in users can trigger a fresh server clustering run from **Explore (`2`) › Grouping › Run Grouping** (`POST /api/analytics/clustering/run`):

| Algorithm | Runs on | Tunable parameters | Best for |
|---|---|---|---|
| **Communities (Leiden)** *(default)* | Host CPU | `resolution` (default `1.0`) | Topological knowledge themes based on link structure |
| **K-Means** | CUDA GPU | `numClusters` (default `5`) | Partitioning 3D layout space into a fixed number of spatial groups |
| **DBSCAN** | CUDA GPU | `eps`, `minSamples` | Finding dense spatial islands and labelling sparse nodes as noise (`0`) |

*(GPU Label Propagation is also available on the analytics API, and Louvain is supported beside Leiden on the host.)*

### Community core hulls, outlines, bridges & grounded labels ([ADR-2206](../../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md))

Enabled by default in **Layers (`1`) › Cluster hulls** (and **Show › Colours › Cluster hulls** in XR: `Off` / `Clusters` / `Communities`):

- **Core hulls:** Rather than wrapping scattered outliers, desktop hulls wrap each community's dense **core** (`coreIds` from `GET /api/analytics/communities/labels`, freshness-checked to ≥ 90% agreement with live wire `community_id`), falling back to explicit server `cluster_id` runs when present. Up to `32` hulls render at `0.08` fill opacity with crisp GPU silhouette outlines (`0.8` outline opacity).
- **Grounded community labels (`labelsEnabled: true`):** Community names derived from member content terms are placed at core centroids inside the fixed label collision grid (before individual node titles) and shown in both the **Legend** (with domain-mix tooltips and run provenance such as `Leiden, res 1.0, Q ..., N groups`) and the **Explore** Category widget.
- **Highlight bridges (`bridgesEnabled: false`):** Highlights nodes that belong to a community on the wire yet sit outside its spatial core (`emph:community-bridges`), making it easy to spot cross-cutting concepts linking multiple domains.

---

## Client-side hop distances & shortest paths ([ADR-2240](../../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md))

Select any node on desktop and expand **Distance, paths and pins** inside the right-hand **Node** tab:

1. **Colour by distance from here:** Runs an instant undirected BFS over your viewer's loaded graph (ignoring edge weights and counting links across all graph nodes). Paints the selected node cyan, reachable nodes along the viridis ramp by hop count, and unreachable nodes `#666666`, while listing the hop-count breakdown in the panel.
2. **Find a path from here:** Click a second node (on the canvas or in the Explore results table) to compute the shortest undirected path, breaking ties in favour of lower-degree intermediate nodes (`log(degree)`) and named/asserted links. Renders a glowing 3D `PathLine` and a clickable step-by-step path with relation labels and direction arrows.

Both tools run entirely locally in your browser — nothing is sent to the server or changed for colleagues.

---

## See also

- **Next guides:** [Explore, Filtering & Sorting](filtering-nodes.md) · [Layouts, Forces, Layering & GPU DAG](layout-forces-and-gpu-dag.md) · [Interaction, Pinning, Views & Collaboration](interaction-pinning-and-collaboration.md)
- **Deep dives:** [Client Architecture](../../explanation/client-architecture.md) · [Control Centre](../../explanation/control-center.md) · [XR Architecture](../../explanation/xr-architecture.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-15 GPU Analytics](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/15-gpu-analytics.md) · [VC-56 Client Explore Layer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md) · [VC-66 Graph Primitives & Effects](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/66-graph-primitives-and-effects.md) · [VC-70 Overview Adaptation, Hulls & Hops](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md)
