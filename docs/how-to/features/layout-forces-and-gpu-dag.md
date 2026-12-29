---
title: Layouts, Forces, Layering & GPU DAG
description: How to choose layout modes, tune GPU physics and domain repulsion, shape hierarchy and DAG layers, resolve shape conflicts, and manage rest-when-settled behaviour across desktop and XR.
category: how-to
---

# Layouts, Forces, Layering & GPU DAG

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw lays out the knowledge and ontology graphs on the server's CUDA GPU and streams positions to every connected desktop browser and XR headset over the V5 binary stream. Because layout and force controls are **shared**, changing a layout mode, force parameter, or hierarchy shape moves the live simulation for everyone viewing the graph.

- **Desktop path:** Press `4` (or click the **Layout** icon in the bottom dock) to open the Layout section (`Mode`, `Forces`, `Shape`, `Hierarchy`, `Semantic forces`, `Simulation`).
- **XR path:** Open the **Layout** place in the HUD (`Arrange`, `Shape`, `Forces`). Every Layout page shows the shared-scope banner (`Changes the layout for everyone`).

---

## How a layout step runs and comes to rest

```mermaid
flowchart TD
    SET["Shared Layout & Force Settings<br/>physics-fields.json / semantic-forces-fields.json"] --> PATCH["POST /api/layout/mode or Settings PUT"]
    PATCH --> DEF["Resolve Stored-0 Mode Defaults<br/>SimulationParams::resolve_mode_defaults"]
    DEF --> STEP["GPU Force Pass (write_node_force)<br/>AllPairs (<2000 nodes or <=6 cells) or Spatial Grid"]
    STEP --> COM["Optional Community Cohesion<br/>Async Host Leiden/Louvain -> GPU centroids"]
    COM --> GRAV["Degree-Weighted Gravity<br/>Connected pull + isolated rim shell"]
    GRAV --> SEM["Optional Semantic Forces (semantic_forces.cu)<br/>DAG Y-overwrite, type/maturity clusters, dynamic springs"]
    SEM --> INT["Integrate Pass<br/>FA2 adaptive speed or Verlet + annealing + bounds<br/>Pinned (1) & Held (2) skip integration"]
    INT --> JUDGE{"Rest Judge (may_rest)<br/>Travel displacement <= rest limit (1.0)<br/>No holds, no Homing returning nodes, no warmup"}
    JUDGE -->|"still moving"| STEP
    JUDGE -->|"settled for check frames"| PAUSE["Auto-Pause Simulation & Save Layout<br/>saved-layout.json (ADR-2252)"]
    PAUSE -->|"drag, pin, force/mode edit, or graph change"| STEP
```

---

## Choosing a layout mode

Open **Layout › Mode** on desktop (or **Layout › Arrange** in XR). All modes share a single stored `physics.layoutMode` value ([ADR-2140](../../adr/ADR-2140-physics-forces-have-one-stored-definition-and-no-scale-factors.md)).

| Mode | Stored key | Available in | How it lays out the graph |
|---|---|---|---|
| **Force directed** *(default)* | `forceDirected` | Desktop, XR | Live GPU LinLog/ForceAtlas2 (or classic Hooke) spring-repulsion simulation |
| **Hierarchical** | `hierarchical` | Desktop, XR | Live GPU Sugiyama Y-by-rank floors (`layerBiasK: 1.0`, `layerSpacing: 60.0` when stored as `0`) |
| **Radial** | `radial` | Desktop, XR | Live GPU concentric shells (`dagBiasK: 1.0`, `dagLevelDistance: 60.0` when stored as `0`) |
| **Hierarchical (DAG)** | `dagLeftRight` | Desktop, XR | Uses the same GPU Sugiyama Y-rank defaults as `hierarchical` (a distinct left-to-right orientation is not yet implemented) |
| **Type clustering** | `typeClustering` | Desktop, XR | Live GPU simulation with default `clusterStrength: 0.01` when stored as `0` |
| **Spectral** | `spectral` | Desktop, XR | **Placed-once** CPU Laplacian eigenvector placement (80 power iterations, 3 eigenvectors); desktop smoothly interpolates over 800 ms |
| **Temporal** | `temporal` | Desktop, XR | **Placed-once** CPU layout placing creation index on Z and a degree-ordered golden-angle spiral in XY |
| **Clustered** | `clustered` | Desktop, XR | Live GPU baseline paired with stored `clusterStrength` (accepted and stored; omitted from `/api/layout/modes`) |

> [!TIP]
> **One value per setting ([ADR-2272](../../adr/ADR-2272-one-value-per-setting.md)):** Every slider's range, step, and mode-default hint comes from the Rust field tables (`physics-fields.json` and `semantic-forces-fields.json`). Sliders cover the comfortable operating range; type a number directly into any field to reach the wider server-accepted bounds.

### Radial sub-modes

When using concentric rings (`POST /api/layout/radial`, or **Layout › Shape › Radial rings** in XR), three radial assignments are supported:

- **`dagRank`:** Concentric shells by shortest-path DAG rank over `rdfs:subClassOf` subsumption edges, centred at `(0, 0, 0)`.
- **`typeTier`:** Three concentric tiers placing Agents at `0.0`, Knowledge at `1.0`, and Ontology at `2.0`.
- **`ego`:** BFS hop shells radiating from a chosen focus node's live position.

---

## Layering, hierarchy shapes & GPU DAG

VisionClaw exposes **three** hierarchy/layering mechanisms in **Layout › Hierarchy** (plus two auxiliary layering controls). Because all three pull nodes along hierarchy ranks, enabling more than one at once can cause competing forces.

| Shape / Layer control | Settings path | Axis & ranking basis | GPU kernel mechanism |
|---|---|---|---|
| **Spheres (Radial DAG shells)** | `physics.dagBiasK`, `physics.dagLevelDistance` (60) | Radial shell around `radial_center` by shortest-path `rdfs:subClassOf` rank | `dag_radial_bias` in `visionclaw_unified.cu` |
| **Floors (Sugiyama layers)** | `physics.layerBiasK`, `physics.layerSpacing` (60) | Vertical Y spring to `node_rank * layerSpacing` | `sugiyama_layer_bias` in `visionclaw_unified.cu` |
| **Levels (Semantic DAG)** | `physics.semantic.dag.*` (`enabled`, `verticalSpacing` 100, `horizontalSpacing` 50, `levelAttraction` 1.0, `siblingRepulsion` 0.05) | Longest-path `rdfs:subClassOf` depth (public parents only for public pages; cycles broken deterministically by node id) | `apply_dag_force` (horizontal sibling spacing) + `sf_scatter_add_forces` in `semantic_forces.cu`, which **overwrites** vertical `fy` when `levelAttraction > 0` |
| **Stratified Planes** | `physics.planeBiasK`, `physics.planeSpacing` (60) | Z-axis spring to `node_plane * planeSpacing` (`NaN` nodes float freely) | `stratified_plane_bias` in `visionclaw_unified.cu` |
| **XR Fold Ladder (L0–L3)** | XR **Layout › Arrange › Fold** | Local client-side visibility folding by hierarchy tier | XR-only (`xr-client/scripts/graph_scene.gd`) |

### Resolving hierarchy shape conflicts

If two or more of **Spheres**, **Floors**, and **Levels** are active at the same time on desktop, `HierarchyNotice` appears at the top of **Layout › Hierarchy** with one-click **Keep Spheres**, **Keep Floors**, or **Keep Levels** buttons that zero the competing shape cleanly.

> [!NOTE]
> **Why Semantic DAG Levels win on Y ([ADR-2256](../../adr/ADR-2256-the-semantic-layout-forces-read-what-the-graph-stores.md)):** When Semantic DAG is enabled with `levelAttraction > 0`, `sf_scatter_add_forces` explicitly replaces the Y force on ranked nodes rather than adding to it. This prevents Sugiyama floors or vertical ontology constraints from pulling classes out of their strict subsumption stratum.

### Inspecting directed cycles in the hierarchy

DAG rank detection reads `rdfs:subClassOf` provenance rather than collapsed edge labels ([ADR-2035](../../adr/ADR-2035-dag-rank-accepts-hierarchical-label.md)). To find cycles in the subsumption hierarchy (or any other edge type), query `GET /api/analytics/cycles` (default `edgeType=subsumption`, or `edgeType=all`) or enable the **Cycles** colour scheme in **Encode › Colour & size** (desktop) or **Show › Colours › Highlight cycles** (XR). Both clients consume the same server Tarjan SCC analysis ([ADR-2138](../../adr/ADR-2138-directed-cycles-are-a-server-analysis-with-one-adjacency.md)).

---

## Tuning forces, domain repulsion & semantic forces

### Core force model (`Layout › Forces`)

1. **LinLog / ForceAtlas2 vs classic Hooke (`physics.linLogMode`, default `true`):**
   - **LinLog on:** Logarithmic edge attraction (`log1p(dist)`) paired with degree-weighted FA2 repulsion (`scalingRatio`, default `0.1`). Naturally separates tightly connected communities without collapsing hubs.
   - **LinLog off:** Classic Hooke springs (`springK` 12.0, `restLength` 50.0) paired with inverse-square Coulomb repulsion (`repelK` 120.0, `maxRepulsionDist` 400.0) and **domain repulsion multipliers**.
2. **Domain repulsion multipliers ([ADR-2255](../../adr/ADR-2255-a-page-has-the-domain-its-author-wrote-or-none.md), [ADR-2272](../../adr/ADR-2272-one-value-per-setting.md)):**
   In classic repulsion mode (`linLogMode: false`), each page uses the domain its author declared (or class `0` for none). Four stored multipliers shape domain separation:
   - `repulsionSameDomain`: `0.1` (pulls same-domain pages together)
   - `repulsionCrossDomain`: `3.0` (pushes different domains apart)
   - `repulsionOneWithoutDomain`: `0.72`
   - `repulsionBothWithoutDomain`: `1.44`
3. **Adaptive speed vs Verlet damping (`physics.adaptiveSpeed`, default `true`):**
   - **Adaptive speed on:** Velocity scales inversely with node swing (`globalSpeed` 1.0). Moving the dock **Motion** dial adjusts `globalSpeed`.
   - **Adaptive speed off:** Verlet integration using `dt` (0.016) and `damping` (0.9). Moving the dock **Motion** dial adjusts `damping`.
4. **Degree-weighted gravity (`physics.centerGravityK`, default `0.2`):**
   Pulls connected nodes inward by `log(1 + degree)` while holding isolated degree-0 nodes on a gentle peripheral rim (`0.8 * boundsSize`).
5. **Relation weighting (`weightingMode`, `repulsionMode`, `hierarchyAffinity`, `hubDamping`):**
   Governed by the single declarative relation schema ([ADR-2204](../../adr/ADR-2204-relations-have-one-declarative-schema-and-one-weighting-stage.md)); switching `repulsionMode` between `uniform` and `strength` updates weights without resetting positions.
6. **SSSP spring adjustment (`physics.ssspEnabled`, default `false`):**
   Off by default ([ADR-2191](../../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md)); when enabled in Hooke mode, adjusts ideal edge rest lengths by shortest-path distance (`ssspAlpha: 1.5`). Inert in LinLog mode.

### Ontology constraints (`Layout › Forces › Communities & constraints`)

- `physics.ontologyConstraintsEnabled` (default `true`, preserved across Reset Layout) and `physics.ontologyConstraintStrength` (default `0.6`, [ADR-2192](../../adr/ADR-2192-the-reasoner-the-sync-pipeline-and-node-thinning-are-stored-operator-switches.md)) govern constraints derived from OWL reasoning.
- GPU force evaluation reads a per-node CSR constraint index (`g_constraint_index`, [ADR-2173](../../adr/ADR-2173-force-pass-reads-a-per-node-constraint-index.md)) rather than scanning every constraint for every node. Toggling ontology constraints off clears only reasoner constraints while keeping user constraints intact.

### Semantic forces (`Layout › Semantic forces` & `Layout › Hierarchy`)

Eight semantic force groups run directly inside `UnifiedGPUCompute` (`semantic_forces.cu`) using properties read from the stored graph ([ADR-2256](../../adr/ADR-2256-the-semantic-layout-forces-read-what-the-graph-stores.md)). On desktop, **Semantic DAG (`dag.*`)** is placed under **`Layout › Hierarchy`** as *Levels*, while the remaining seven groups live under **`Layout › Semantic forces`** (XR groups all eight under **Layout › Forces**):

| Force group | Desktop UI location | Default | Purpose |
|---|---|---|---|
| **Type clustering** (`typeCluster`) | `Layout › Semantic forces` | ON | Pulls nodes of the same ontology/page type toward their type centroid |
| **Collision** (`collision`) | `Layout › Semantic forces` | ON | Short-range repulsion keeping nodes separated (`minDistance: 5`, `nodeRadius: 10`) |
| **Weighted springs** (`attributeSpring`) | `Layout › Semantic forces` | ON | Soft springs for shared attributes (weights clamped `0..1`) |
| **Cross-domain links** (`crossDomain`) | `Layout › Semantic forces` | ON | Level-off dynamic relationship force (`strength * (1 - rest / dist)`) |
| **Semantic DAG** (`dag`) | `Layout › Hierarchy` (*Levels*) | OFF | Longest-path `rdfs:subClassOf` vertical levels + horizontal sibling repulsion |
| **Maturity layering** (`maturityLayout`) | `Layout › Semantic forces` | OFF | Separates nodes by maturity stage (`stageSeparation: 100`) |
| **Physicality / Role clustering** (`physicalityCluster`, `roleCluster`) | `Layout › Semantic forces` | ON | Configured in engine; corpus pages do not currently populate these two properties |

---

## Physics on/off, Rest When Settled & layout persistence

- **Rest When Settled (`autoPause.pauseOnEquilibrium`, default `true`):**
  Stepping pauses automatically once net node displacement (`Travel` tracker over a sliding window) drops below `equilibriumVelocityThreshold` (`1.0`) for `equilibriumCheckFrames` (`30` frames; `1,500` frames for edge-free graphs).
  - **Waiting for released nodes to come home:** When you release a dragged or unpinned node, the `Homing` tracker keeps stepping until the returning node slows to within the graph's rest limit ([ADR-2169](../../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)).
  - **Automatic wake:** Dragging a node, pinning/unpinning, changing forces (`600`-step wake window) or full layout parameters (`1,800`-step wake window), or loading new graph data resumes stepping automatically. Your `Rest When Settled` toggle survives a **Reset Layout**.
- **Physics Off still lays out a new graph ([ADR-2241](../../adr/ADR-2241-physics-off-means-stop-moving-not-never-lay-out.md)):**
  Switching **Physics** off stops continuous motion — it does not leave an unarranged graph in a random cloud. On a fresh graph (or after **Reset Layout**), the server runs one initial arrangement pass (up to `2,400` steps or `180` settled frames), publishes the frozen frame, and stops. Even while frozen, a held node still follows your hand while other nodes stay fixed.
- **Layout survives restarts ([ADR-2252](../../adr/ADR-2252-the-layout-survives-a-restart.md)):**
  Physics-space coordinates keyed by `metadata_id` are saved atomically to `$DATA_DIR/saved-layout.json` every 30 seconds (when any node moved `> 0.5`), on freeze, and on shutdown. Newly added pages start beside their already-placed neighbours. **Reset Layout** clears `saved-layout.json` and recomputes from scratch.
- **Streamless viewers still follow the layout ([ADR-2251](../../adr/ADR-2251-a-client-without-the-stream-asks-for-the-layout-again.md)):**
  Signed-out desktop viewers without a `/wss` stream poll `GET /api/graph/data?positions_only=true` at 5, 15, 40, and 100 s intervals, stopping early once the layout settles.
- **GPU requirement:** CUDA GPU compute is mandatory for live physics; there is no CPU physics fallback. If the GPU engine is absent, the Status flyout reports `engineMissing`.

---

## See also

- **Next guides:** [Visual Encoding, Colour & Clustering](visual-encoding-colour-and-clustering.md) · [Interaction, Pinning, Views & Collaboration](interaction-pinning-and-collaboration.md) · [Explore, Filtering & Sorting](filtering-nodes.md)
- **Deep dives & reference:** [Physics & GPU Engine](../../explanation/physics-gpu-engine.md) · [Physics Parameters Reference](../../reference/physics-parameters.md) · [Render Store & Force Channels](../../reference/render-store-and-force-channels.md) · [GPU Wire ABI](../../GPU-wire-abi.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-11 Physics Step & Force Channels](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/11-physics-step-and-force-channels.md) · [VC-54 Layout Mode, Cadence & Settle](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/54-layout-mode-step-cadence-and-settle.md) · [VC-59 Force Terms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/59-force-terms-and-where-configured.md) · [VC-71 Rest Limit, Persistence & DAG](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/71-layout-rest-limit-persistence-and-dag.md)
