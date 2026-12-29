---
title: Physics and GPU Engine
description: How VisionClaw computes force-directed, hierarchical, radial, and semantic DAG layouts on CUDA GPUs — the 56-kernel inventory, 212-byte SimParams ABI, HoldRegistry drag-hold/pin mask, Rest When Settled judge, and V5 acknowledged position streaming.
---

# Physics and GPU Engine

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Explanation](README.md) · Physics and GPU Engine

VisionClaw lays out the knowledge and ontology graphs in 3D space with a server-authoritative CUDA GPU simulation. Clients never run layout physics of their own: they receive display-projected positions over the V5 binary stream, tween smoothly to targets, and send drag-holds, pins, or shared setting patches back to the server.

For the user-facing controls and hierarchy shapes, see [Layouts, Forces, Layering & GPU DAG](../how-to/features/layout-forces-and-gpu-dag.md). For every tunable field and range, see [Physics Parameters](../reference/physics-parameters.md) and the normative [GPU Wire ABI](../GPU-wire-abi.md).

---

## Why the GPU (and no CPU physics fallback)

Node–node repulsion scales naively as O(n²) per step. VisionClaw accelerates force evaluation through massive CUDA thread parallelism, high GPU memory bandwidth, and an adaptive repulsion selector: small or compact graphs (`N < 2,000` or spatial grid `<= 6` cells per axis) run a fast direct `AllPairs` kernel (`repulsion_all_pairs_kernel`), while larger graphs hash into a spatial grid sorted by Thrust (`build_grid_kernel` → `thrust_sort_key_value` → `compute_cell_bounds_kernel`).

**CUDA GPU compute is mandatory for live physics.** `PhysicsOrchestratorActor::execute_cpu_physics_step` does not implement a CPU fallback. When no GPU is available, the server stays up with a still layout, reports `engineMissing: true` on `GET /api/graph/settlement`, and retries initialisation with exponential backoff (up to 60 s).

---

## CUDA kernel inventory

All CUDA code lives in `crates/visionclaw-gpu/src/cuda_sources/` (**56 `__global__` kernels across 6 `.cu` files, 3,845 LOC**):

| File | Kernels | LOC | Load path | Role | Owning actor(s) |
|---|---:|---:|---|---|---|
| `visionclaw_unified.cu` | 21 | 1,996 | PTX (`cust`) | Spatial grid, all-pairs repulsion, unified `write_node_force` (`force_pass_kernel` & `force_pass_with_stability_kernel`), edge rest snapshot, cluster cohesion, Verlet/FA2 integration, KE & stability checks, AABB reduction, degree-weighted gravity, LPA, SSSP | `ForceComputeActor`, `ClusteringActor`, `ShortestPathActor` |
| `semantic_forces.cu` | 15 | 768 | PTX (`cust`) | Semantic DAG (`apply_dag_force` + Y-overwrite in `sf_scatter_add_forces`), type/physicality/role/maturity clusters, collision, attribute & dynamic relationship springs | `ForceComputeActor` (`SemanticGpu` inline — `SemanticForcesActor` was deleted in ADR-2140) |
| `gpu_clustering_kernels.cu` | 12 | 520 | PTX (`cust`) | K-Means (4), 3-pass staged LOF (3), Z-score (1), DBSCAN (4) | `ClusteringActor`, `AnomalyDetectionActor` |
| `pagerank.cu` | 5 | 345 | Linked C FFI | PageRank init, iteration, convergence, dangling-mass sum/distribute | `PageRankActor` |
| `gpu_connected_components.cu` | 3 | 174 | Linked C FFI | Label-propagation connected components | `ConnectedComponentsActor` |
| `thrust_sort.cu` | 0 | 42 | Linked C FFI | Stable argsort of `int` spatial-grid cell keys (`thrust_sort_key_value`) | `ForceComputeActor` |
| **Total** | **56** | **3,845** | | | |

All kernels share one `UnifiedGPUCompute` context behind an `Arc<Mutex<…>>`, so analytics jobs run between physics steps rather than racing against them. Graph-sized device buffers are declared once via the `graph_sized_buffers!` macro ([ADR-2191](../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md)), resized together, and invalidated together (`invalidate_node_indexed_state`) on every topology change.

---

## The GPU actor tree

The GPU subsystem comprises 13 Actix actors under `GPUManagerActor`, driven from the service layer by `GraphServiceSupervisor` → `PhysicsOrchestratorActor`:

```mermaid
flowchart TB
    GSS["GraphServiceSupervisor"]
    PO["PhysicsOrchestratorActor<br/>(step pacing & rest auto-pause)"]
    GM["GPUManagerActor<br/>(GPU coordinator)"]

    GSS --> PO
    PO -->|"ComputeForces"| FCA

    GM --> RS["ResourceSupervisor (critical)"]
    GM --> PS["PhysicsSupervisor (AllForOne)"]
    GM --> AS["AnalyticsSupervisor"]
    GM --> GAS["GraphAnalyticsSupervisor"]

    RS --> GRA["GPUResourceActor"]

    subgraph PHYS["Physics subsystem"]
        FCA["ForceComputeActor<br/>(HoldRegistry, SemanticGpu, Travel/Homing)"]
        OCA["OntologyConstraintActor"]
    end
    PS --> FCA
    PS --> OCA

    subgraph ANA["Analytics subsystem"]
        CLA["ClusteringActor<br/>(Host Leiden/Louvain + GPU K-Means/DBSCAN/LPA)"]
        ADA["AnomalyDetectionActor"]
        PRA["PageRankActor"]
    end
    AS --> CLA
    AS --> ADA
    AS --> PRA

    subgraph GANA["Graph-analytics subsystem"]
        SPA["ShortestPathActor (SSSP; APSP fails closed)"]
        CCA["ConnectedComponentsActor"]
    end
    GAS --> SPA
    GAS --> CCA

    FCA -->|"UpdateNodePositions (triangle-projected)"| GSS
```

- **PhysicsSupervisor (`AllForOne`):** Restarts `ForceComputeActor` and `OntologyConstraintActor` together so constraint buffers stay consistent. (`SemanticForcesActor` was removed in [ADR-2140](../adr/ADR-2140-physics-forces-have-one-stored-definition-and-no-scale-factors.md); `SemanticGpu` now runs directly inside `UnifiedGPUCompute`.)
- **Analytics & GraphAnalytics supervisors:** Isolated and non-critical so an analytics failure cannot bring down the layout loop.

---

## Per-frame force pipeline

Each physics tick executes inside `spawn_blocking` so the GPU mutex never stalls Tokio workers:

```mermaid
flowchart TB
    A["ComputeForces<br/>(breaker, physics-off & initial-layout check)"] --> B["Upload 212 B SimParams + derive feature_flags<br/>(execution.rs is single flag authority)"]
    B --> C{"stability_threshold > 0?"}
    C -->|Yes| D["KE + stability check<br/>(vetoed if constraint force > 1% cap)<br/>Early exit if global skip flag set"]
    C -->|No| E["compute_aabb_reduction_kernel -> plan_grid"]
    D -->|continue| E
    E --> F{"N < 2000 or<br/>all grid axes <= 6?"}
    F -->|Yes| G["repulsion_all_pairs_kernel<br/>writes g_force_extras repulsion_out"]
    F -->|No| H["build_grid -> thrust_sort -> compute_cell_bounds"]
    G --> I["Optional snapshot_edge_rest_kernel<br/>(on hold-spring off->on)"]
    H --> I
    I --> J["write_node_force<br/>(force_pass_kernel or force_pass_with_stability_kernel)<br/>Repulsion + Springs + Hold Overlay + Centering + Gravity<br/>+ Indexed Constraints + Radial / Plane / Sugiyama Bias"]
    J --> K["Optional Community Cohesion<br/>(async Host Leiden/Louvain -> update_centroids + cluster_cohesion)"]
    K --> L["Degree-Weighted Gravity<br/>(log(1+deg) pull + isolated rim shell)"]
    L --> M["Optional Semantic Forces (semantic_forces.cu)<br/>(sf_scatter_add_forces overwrites fy when DAG active)"]
    M --> N["integrate_pass_kernel<br/>(pinned/held skip; FA2 adaptive or Verlet + annealing + bounds)"]
    N --> O["Swap, readback & divergence guard<br/>(5 bad frames trip breaker)"]
    O --> P["Triangle display projection (SEPARATION=190)<br/>-> V5 acknowledged chunk stream"]
    P --> Q["Update Travel & Homing rest judge<br/>+ periodic saved-layout.json snapshot"]
```

### Force laws, `SimParams` ABI & five `__device__` globals

- **212-byte `SimParams` ([ADR-2028](../adr/ADR-2028-simparams-212-byte-abi.md)):** Compile-time size-locked on both Rust and CUDA (`c_params`). `derive_dispatch_feature_flags` (`src/models/force_channels.rs`) is the sole authority for `feature_flags` ([ADR-2029](../adr/ADR-2029-force-channel-flag-derivation.md)); `ENABLE_CONSTRAINTS` is residency-owned (`num_constraints > 0`), and `ENABLE_SSSP_SPRING_ADJUST` defaults `false` ([ADR-2191](../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md)).
- **Ten named force channels (`ForceChannel::ALL`):** `Repulsion`, `Separation`, `Spring`, `Centering`, `Gravity`, `ClusterCohesion`, `Constraints` (read-only), `DagRadialBias`, `Annealing`, and `Boundary`.
- **Five `__device__` globals keeping kernel parameter counts frozen (30 / 29 args):**
  1. `g_constraint_index` — per-node CSR constraint index ([ADR-2173](../adr/ADR-2173-force-pass-reads-a-per-node-constraint-index.md)), evaluating `DISTANCE`, `POSITION`, `SEPARATION`, and `ALIGNMENT` with progressive ramp.
  2. `g_edge_rest_snapshot` — per-edge rest lengths captured once when a drag hold begins ([ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)).
  3. `g_force_extras` — `{class_id, repulsion_out_{x,y,z}, hold_mask, hold_follow_share}`.
  4. `g_force_settings` — four stored domain repulsion multipliers (`same=0.1`, `cross=3.0`, `one_without=0.72`, `both_without=1.44`, [ADR-2255](../adr/ADR-2255-a-page-has-the-domain-its-author-wrote-or-none.md), [ADR-2272](../adr/ADR-2272-one-value-per-setting.md)) applied in classic repulsion mode (`linLogMode: false`).
  5. `g_anneal_start` — iteration offset for exponential annealing temperature decay.
- **No per-node velocity skip:** `force_pass_with_stability_kernel` checks only the global `*should_skip_all_physics` flag before delegating to the shared `write_node_force` device function.
- **Semantic DAG vertical precedence ([ADR-2256](../adr/ADR-2256-the-semantic-layout-forces-read-what-the-graph-stores.md)):** When `physics.semantic.dag.enabled` and `levelAttraction > 0`, `sf_scatter_add_forces` overwrites `fy` for ranked nodes so subsumption strata are not pulled off-plane by competing Y forces.

---

## HoldRegistry, drag-holds vs explicit pins & Rest When Settled

- **Three-state `pinned_mask` (`0`, `1`, `2`):** `HoldRegistry` (`src/actors/gpu/hold_registry.rs`) separates transient drag holds (`2 = HOLD_MASK_HELD`, max 2 per client, first-holder-wins, 2 s socket / 5 s GPU expiry) from explicit persistent pins (`1`, keyed by `metadataId` across reloads). Both `1` and `2` skip integration in `integrate_pass_kernel` while still exerting forces on neighbours.
- **Elastic hold overlay ([ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)):** While any node is held, `StepOverrides` switches integration to Verlet (`adaptive_speed = 0`), raises `spring_k` and `max_force` by `20×` (`HOLD_SPRING_GAIN`), enables snapshotted rest lengths and `hold_follow_share = 0.3` (faded above 64 links), and bypasses stability checks. On release, the hold springs drop, a 2 s settle window and `0.05` impulse run, and the released node enters `Homing`.
- **Rest When Settled (`Travel` + `Homing`):** `autoPause.pauseOnEquilibrium` (default `true`) pauses stepping once net windowed displacement (`Travel`) falls to `<= 1.0` (`equilibriumVelocityThreshold`) for `30` frames (`1,500` for edge-free graphs), **provided** no node is held, no released node is still returning in `Homing`, no community search is active, and no wake window (`600` / `1,800` steps) is open.
- **Physics Off & persistence ([ADR-2241](../adr/ADR-2241-physics-off-means-stop-moving-not-never-lay-out.md), [ADR-2252](../adr/ADR-2252-the-layout-survives-a-restart.md)):** Turning `physics.enabled` off freezes a laid-out graph (held nodes still move while frozen), while a brand-new or reset graph runs one initial layout pass up to `2,400` steps before freezing. Unprojected physics positions persist atomically to `$DATA_DIR/saved-layout.json` every 30 s, on freeze, and on shutdown.

---

## Analytics riding the engine

| Algorithm | Execution | Wire field / endpoint | Notes |
|---|---|---|---|
| **Leiden & Louvain** | Host CPU (`src/utils/communities.rs`) | `community_id` (V3 inline) | Leiden default; auto-runs 8 s after graph load ([ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md)) |
| **K-Means & DBSCAN** | CUDA GPU (`gpu_clustering_kernels.cu`) | `cluster_id` (V3 inline) | DBSCAN oracle-verified; 50% VRAM cap guard |
| **Label Propagation (LPA)** | CUDA GPU (`visionclaw_unified.cu`) | `community_id` | Synchronous-only |
| **LOF / Z-Score Anomaly** | CUDA GPU (`gpu_clustering_kernels.cu`) | `anomaly_score` (V3 inline) | 3-pass exact staged all-pairs LOF |
| **PageRank** | CUDA GPU (`pagerank.cu`, C FFI) | `centrality` (V3 inline) | Oracle-verified (`max |Δ| 3.4e-11`) |
| **SSSP & Connected Components** | CUDA GPU (`visionclaw_unified.cu`, `gpu_connected_components.cu`) | `/api/analytics/pathfinding/*` | Delta-stepping SSSP verified vs Dijkstra; APSP fails closed (NFR-7) |
| **Directed Cycles** | Host CPU (`src/layout/scc.rs`) | `GET /api/analytics/cycles` | Shared iterative Tarjan SCC ([ADR-2138](../adr/ADR-2138-directed-cycles-are-a-server-analysis-with-one-adjacency.md)) |

---

## Display projection & V5 acknowledged position streaming

1. **Always-on separated triangle ([ADR-2135](../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md)):** After readback, `display_projection.rs` places Knowledge and Ontology on vertices of `TriangleFrame::separated()` (fixed `SEPARATION = 190` in `visionclaw-tri-layout`; `graphSeparationX` is ignored), applies optional `axisCompressionZ` and `enableDualDiscLayout`, and keeps Agents at centroid. Unprojected physics positions are immediately restored for the next tick, and client drags/pins pass through exact `unproject_point`.
2. **V5 acknowledged chunk streaming ([ADR-2139](../adr/ADR-2139-position-frames-are-full-snapshots-of-the-entitled-set.md), [ADR-2141](../adr/ADR-2141-positions-are-streamed-per-client-until-acknowledged.md)):** V4 delta encoding and the old 300-frame periodic broadcast are **retired**. The server emits **V5 (`0x05`)** frames (`[0x05][u64 broadcast_seq LE][N × 52-byte V3 records]`). `position_stream.rs` tracks each client's acknowledged `(pos, analytics, seq)`, batches up to `streamChunkNodes` (`2,500`) nodes displaced `> streamMoveThreshold` (`0.05`) with 25% fair-share for longest-waiting nodes, and waits for client ack (`0x34`) or timeout backoff (`streamAckTimeoutMs: 500 ms` up to `8×`).

---

## Build & PTX notes

`crates/visionclaw-gpu/build.rs` compiles the PTX kernels and rewrites `.version` to `9.0` through the single span-parsed rewriter ([ADR-2030](../adr/ADR-2030-ptx-isa-downgrade.md), [ADR-2056](../adr/ADR-2056-single-ptx-isa-rewrite-implementation.md)) so newer `nvcc` toolchains remain loadable on the deployed driver.

---

## See also

- [VisionClaw Visualisation System](../visualisation/README.md) · [Layouts, Forces, Layering & GPU DAG](../how-to/features/layout-forces-and-gpu-dag.md)
- [Physics Parameters Reference](../reference/physics-parameters.md) · [RenderStore & Force Channels](../reference/render-store-and-force-channels.md) · [GPU Wire ABI](../GPU-wire-abi.md) · [Binary Protocol](../reference/binary-protocol.md)
- **VisionFlow diagrams:** [VC-11 Physics Step](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/11-physics-step-and-force-channels.md) · [VC-12 SimParams & PTX](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/12-simparams-abi-and-ptx.md) · [VC-54 Layout Mode & Settle](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/54-layout-mode-step-cadence-and-settle.md) · [VC-59 Force Terms](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/59-force-terms-and-where-configured.md) · [VC-60 Buffer Lifecycle](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/60-gpu-buffer-lifecycle-and-kernel-harness.md) · [VC-71 Rest Limit, Persistence & DAG](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/71-layout-rest-limit-persistence-and-dag.md)
