---
title: Physics Parameters Reference
description: Exhaustive reference for every VisionClaw force-directed layout parameter — type, range, default, and effect — plus the authoritative tuning table for large knowledge graphs.
---

# Physics Parameters Reference

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Reference](README.md)

This page documents every parameter that drives the GPU force-directed layout. The
authoritative source of truth is the Rust `PhysicsSettings` struct
(`crates/visionclaw-domain/src/types/physics_config.rs`), which the backend converts to
the GPU-aligned `SimParams` (`src/models/simulation_params.rs`, a 212-byte `#[repr(C)]`
mirror of the CUDA `SimParams`) before each compute pass. Defaults quoted here are the
canonical boot defaults from `PhysicsSettings::default()` — the values the simulation
starts with whenever the SQLite `physics` key is absent. The [Control Center](../explanation/control-center.md)'s
Motion & Forces group sliders edit the same fields through `PUT /api/settings/physics`.

Range, step and default of every number are defined once, in
`crates/visionclaw-domain/src/types/physics_fields.rs` (ADR-2272). The server's check walks that
table; [`physics-fields.json`](physics-fields.json) is emitted from it, and the desktop panel, its
defaults and the headset read copies of that file. The ranges below are what a slider offers; the
server also keeps accepting a stored value beyond them where the file's `accepts` has no end.

The empirical tuning guidance at the foot of this page is folded in from the parameter
analysis of a 2,242-node knowledge graph and is the recommended starting point for graphs
of similar size and sparsity.

---

## How a parameter reaches the GPU

```mermaid
flowchart TD
  Slider["Control Center slider<br/>(camelCase settings key)"]
  Store["React settings store (Zustand)"]
  Put["PUT /api/settings/physics<br/>(Actix-web handler)"]
  Phys["PhysicsSettings (Rust)<br/>canonical typed config"]
  Orch["PhysicsOrchestratorActor<br/>resets fast-settle, scales reheat"]
  Force["ForceComputeActor<br/>SimParams + per-node buffers"]
  Kernel["visionclaw_unified.cu<br/>CUDA force kernel (60 Hz)"]
  Proj["Host-side projection<br/>(separation / flatten)"]
  WS["WebSocket V5 acknowledged binary chunks"]

  Slider --> Store --> Put --> Phys --> Orch --> Force
  Force -->|"SimParams (212 B)"| Kernel
  Kernel -->|"GPU readback"| Proj
  Proj -->|"positions"| WS
```

The separated layout (ADR-2135) and `axis_compression_z` are the only layout shaping **not**
applied inside the kernel — they are a deterministic post-readback projection on the host
position buffer, re-applied every broadcast frame. The knowledge graph, ontology and memory
cloud are always apart at the fixed `visionclaw_tri_layout::SEPARATION` (190, derived from the
live graph radii); there is no separation setting since 2026-10-08, and a stored or sent
`graphSeparationX` is accepted and ignored. `adaptive_speed` and the other ForceAtlas2 fields
**are** kernel inputs forwarded via `SimParams`.

---

## Core forces

These are the dominant scale controls. `center_gravity_k` sets the equilibrium radius against
`repel_k`; `spring_k` pulls connected nodes to `rest_length`; `repel_k` keeps everything else
apart.

| UI label | Settings key | Type | Slider (Accepted) | Default | Effect |
|---|---|---|---|---|---|
| Spring Strength | `springK` | f32 | 0 – 100 (`0 – 500`) | **12** | Edge spring (Hooke) constant. Pulls connected nodes toward `restLength`. 8–20 suits 2K+ node graphs; rigid above ~40 |
| Node Spacing | `restLength` | f32 | 1 – 400 | **50** | Spring rest length — the target edge length. Small = dense, large = spread. Scale to graph size (see tuning table) |
| Repulsion | `repelK` | f32 | 0 – 500 | **120** | Coulomb-style node–node repulsion. Balanced against gravity; too high explodes the layout past the bounds |
| Max Repulsion Dist | `maxRepulsionDist` | f32 | 10 – 800 (`10 – 5000`) | **400** | Distance beyond which repulsion is ignored (maps to `SimParams.repulsion_cutoff`). Lower localises repulsion and preserves clusters |
| Repulsion Softening | `repulsionSofteningEpsilon` | f32 | 0 – 0.001 (`0 – 0.01`) | **0.0001** | Plummer-softening epsilon added to `r²` so coincident nodes do not produce infinite force |
| Cluster Tightness | `centerGravityK` | f32 | 0 – 1 | **0.2** | Linear pull toward the origin. Dominant scale control: reins in disconnected nodes the springs cannot reach. Enables the `ENABLE_CENTERING` flag when > 0 |
| Gravity | `gravity` | f32 | 0 – 0.01 (`0 – 5`) | **0.002** | Constant weak pull toward origin, applied on top of `centerGravityK`. Keeps disconnected components from drifting away |
| Separation Radius | `separationRadius` | f32 | 0 – 20 (`>= 0`) | **2.1155233** | Minimum enforced node–node separation (collision floor) |
| Cluster Strength | `clusterStrength` | f32 | 0 – 0.02 | **0** | Community-cohesion force. Opt-in: the Leiden/Louvain detector only runs in the force loop when this is above 0, so the default keeps a fresh graph open rather than collapsing each community to its centroid |

> **No separate `attractionK`**: edge attraction is `spring_k`. Earlier UI builds exposed a
> distinct "Attraction" slider; the kernel only reads `spring_k`, so prefer `springK` and treat
> any `attractionK` as a legacy alias.

---

## Repulsion by domain

With LinLog off, `repelK` is multiplied for each pair of nodes by one of four stored numbers, chosen by the
domains (`source_domain`) of the two (ADR-2272). A graph whose domains were not uploaded has no factor.

| UI label | Settings key | Type | Range (slider) | Default | Effect |
|---|---|---|---|---|---|
| Repulsion: Same Domain | `repulsionSameDomain` | f32 | 0 – 2 | **0.1** | Two nodes of one domain. Lower = each domain a tight cluster |
| Repulsion: Different Domains | `repulsionCrossDomain` | f32 | 0 – 30 | **3** | Two nodes of different domains. Higher = the domains move apart |
| Repulsion: One Without Domain | `repulsionOneWithoutDomain` | f32 | 0 – 10 | **0.72** | A node with a domain and one without |
| Repulsion: Both Without Domain | `repulsionBothWithoutDomain` | f32 | 0 – 15 | **1.44** | Two nodes without a domain |

---

## Integration, damping and annealing

| UI label | Settings key | Type | Slider (Accepted) | Default | Effect |
|---|---|---|---|---|---|
| Time Step | `dt` | f32 | 0.001 – 0.1 | **0.016** | Integration step per iteration (~60 Hz). Larger = faster but less stable |
| Damping | `damping` | f32 | 0.01 – 1 | **0.9** | Velocity damping. Lower = more energy/longer settle; higher = faster convergence, risk of premature freeze |
| Boundary Damping | `boundaryDamping` | f32 | 0 – 1 | **0.95** | Extra damping applied as nodes approach the world bounds, preventing wall bounce |
| Max Velocity | `maxVelocity` | f32 | 1 – 500 (`0.1 – 1000`) | **100** | Per-step speed cap. Lower = smoother settling, fewer overshoots |
| Max Force | `maxForce` | f32 | 1 – 2000 (`0.1 – 5000`) | **150** | Per-node force cap. Lower prevents explosion on high-degree hubs |
| Temperature | `temperature` | f32 | 0 – 1 | **0** | Simulated-annealing energy injected per step. 0 = no random jitter (deterministic) |
| Cooling Rate | `coolingRate` | f32 | 0 – 0.01 (`0 – 1`) | **0.001** | Annealing decay rate, counted from the last change of temperature, cooling rate or graph, or the last reheat. Faster cooling = quicker, more stable layout; slower = more exploration |
| Iterations | `iterations` | u32 | 0 – 2000 | **50** | Stored only: nothing reads it, and no panel shows it (ADR-2272) |
| Warmup Iterations | `warmupIterations` | u32 | 0 – 500 | **100** | Initial stabilisation steps before convergence is checked, so residual reheat energy does not trigger false early termination |

The runtime also holds a **stability-warmup window** in `ForceComputeActor` independent of
`warmupIterations`: `WAKE_STEPS = 600` frames (~10 s) after a graph upload or force change, and
`PARAMETER_WAKE_STEPS = 1800` frames (~30 s) after a full parameter or weighting change. For
edge-free graphs, `equilibriumCheckFrames` is multiplied by `50` (`1,500` frames) before
auto-pausing.

---

## ForceAtlas2 / LinLog

| UI label | Settings key | Type | Range | Default | Effect |
|---|---|---|---|---|---|
| LinLog Mode | `linLogMode` | bool | off / on | **on** | Switches edge attraction to logarithmic (`log(1+d)`) so dense communities contract and sparse links stay long — clearer community separation |
| Scaling Ratio | `scalingRatio` | f32 | 0.01 – 100 | **0.1** | ForceAtlas2 global scale multiplier applied to repulsion. Default lowered from 10.0 on 2026-11-19 (`c4c2f47e1`): at 10 the repulsion swamped the LinLog attraction and the layout carried no structure (kNN neighbour recall equal to random); the regression test `layout_balance_gpu_tests` pins the shipped default |
| Adaptive Speed | `adaptiveSpeed` | bool | off / on | **on** | Per-node swing/traction scales the global integration step: high-energy regions slow, converged regions speed up. Forwarded as `SimParams.adaptive_speed`; a change re-uploads params and reheats |
| Global Speed | `globalSpeed` | f32 | 0 – 5 | **1** | Base global step multiplier the adaptive controller scales from. Default raised from 0.4 on 2026-11-19 (`c4c2f47e1`); a held node still floors it at 2.0 (ADR-2169) |
| Repulsion Mode | `repulsionMode` | enum | `uniform` / `strength` | **uniform** | FA2 repulsion weighting (ADR-2204 D4). `uniform` repels every node alike; `strength` weights each node by `1 + Σ w` of its edges. Host-side only: written to its own device buffer by `upload_repulsion`, so a mode switch does not reset positions or velocities |
| Hierarchy Affinity | `hierarchyAffinity` | f32 | 0 – 4 | **0** | Ontology layout mode (ADR-2204 D5): extra pull of an asserted `subClassOf` edge, scaled by the parent's information content. 0 is off. Host-side only (shapes uploaded edge weights, not `SimParams`) |

---

## Per-population spring multipliers

The graph carries three node populations (Knowledge, Ontology, Agent). Each gets an
independent spring multiplier uploaded to the GPU as a per-node `spring_scale` buffer, so one
population can be stiffened or relaxed without touching the others. The effective spring for a
node is `spring_k × spring_k_<population>`.

| Settings key | Type | Default | Effect |
|---|---|---|---|
| `springKKnowledge` | f32 | **1** | Spring multiplier for Knowledge (page / linked-page) nodes |
| `springKOntology` | f32 | **1** | Spring multiplier for Ontology (OWL class) nodes |
| `springKAgent` | f32 | **1** | Spring multiplier for Agent / bot nodes |

---

## Position stream (ADR-2141)

Not simulation parameters: three settings control how the server delivers positions to each
client. They live in the physics settings object, so they ride `PUT/GET /api/settings/physics` and
`GET /api/settings/all`, are validated against `physics_bounds::STREAM_*`, persist with the other
physics settings and are pushed to the client coordinator on every physics PUT (and read by it at
start), so they apply without a restart. Control Center: System › Network.

| UI label | Settings key | Type | Slider (Accepted) | Default | Effect |
|---|---|---|---|---|---|
| Stream Chunk Size (nodes) | `streamChunkNodes` | u32 | 100 – 20000 | **2500** | Most nodes in one chunk (~52 bytes each; 2500 ≈ 130 KB). A new client's initial sync is every node, in chunks of this size |
| Stream Move Threshold | `streamMoveThreshold` | f32 | 0 – 1 (`0 – 100`) | **0.05** | A node is sent again once it is this far (layout units) from what the client last acknowledged. 0 sends any change. Measured per-node update interval p50/p95 and bandwidth per client: 0.25 → 318/1017 ms, 1.1 MB/s (visible stepping); 0.05 → 81/204 ms, 4.7 MB/s; 0.01 → 69/80 ms, 7 MB/s. Slow drift accumulates against the acknowledged position, so nothing is lost |
| Stream Ack Timeout (ms) | `streamAckTimeoutMs` | u32 | 20 – 5000 (`20 – 10000`) | **500** | How long a chunk may go unacknowledged before it is rebuilt and sent again. Each consecutive timeout doubles the wait, up to 8x; any acknowledgement resets it |

There is no broadcast rate: delivery follows each client's own acknowledgements and stops when every
client is current. See [websocket-protocol.md](./websocket-protocol.md).

---

## Three-body host-side projection

These controls are applied on the host position buffer after GPU readback, every broadcast
frame, leaving the integrator free of layout bias. Knowledge (`-60°`) and Ontology (`+60°`)
sit on vertices of the always-on equilateral `TriangleFrame::separated()` (`SEPARATION = 190`,
ADR-2135), the Memory cloud sits at `180°` client-side, and Agent nodes stay at the origin.

| UI label | Settings key | Type | Range (slider) | Default | Effect |
|---|---|---|---|---|---|
| Axis Compression (Z) | `axisCompressionZ` | f32 | 0.05 – 1 | **1** | Z scale of the layout: 1 = fully 3D, 0.05 = nearly flat. Agent nodes keep full depth |
| Dual-Disc Rim Clamp | `enableDualDiscLayout` | bool | off / on | **off** | Clamps Knowledge/Ontology discs at `DISC_RIM_RADIUS = 2600` when enabled |
| Flatten to Planes | `zDamping` | f32 | 0 – 0.1 | 0.0 | Legacy client-side Z squash (`0` = full 3D, `0.1` = flat). Superseded by `axisCompressionZ`; prefer the latter |
| Initial Node Limit | `initialNodeLimit` | u32 | 0 – 50000 | **0** | Optional initial node load cap (`0` = no limit) |

## Hierarchy, layering, clustering & relation weighting (`physics-fields.json`)

Additional stored fields in `physics-fields.json` drive GPU hierarchy/plane bias, community detection, and declarative relation weighting (ADR-2204):

| Settings key | Type | Default | Effect |
|---|---|---|---|
| `dagBiasK` / `dagLevelDistance` | f32 | **0** / **60** | Radial DAG shell strength and spacing (`dag_radial_bias`, resolved to `1.0` / `60` in `radial` mode when stored `<= 0`) |
| `layerBiasK` / `layerSpacing` | f32 | **0** / **60** | Sugiyama Y-floor strength and spacing (`sugiyama_layer_bias`, resolved to `1.0` / `60` in `hierarchical`/`dagLeftRight` mode when stored `<= 0`) |
| `planeBiasK` / `planeSpacing` | f32 | **0** / **60** | Stratified Z-plane strength and spacing (`stratified_plane_bias`) |
| `clusteringAlgorithm` / `clusteringResolution` / `clusteringIterations` / `clusterCount` | enum / f32 / u32 / u32 | **`leiden`** / **1.0** / **50** / **5** | Host community detector defaults (`leiden` or `louvain`) and K-Means cluster count |
| `weightingMode` / `hubDamping` / `weightMin` / `weightMax` | enum / f32 / f32 / f32 | **`legacy`** / **0** / **0.25** / **4.0** | Declarative relation weighting stage ([ADR-2204](../adr/ADR-2204-relations-have-one-declarative-schema-and-one-weighting-stage.md)) |
| `alignmentStrength` / `autoBalance` / `autoBalanceIntervalMs` | f32 / bool / u32 | **0** / **false** / **500** | Stored alignment and auto-balance controls |

---

## Bounds, grid and SSSP

| Settings key | Type | Default | Effect |
|---|---|---|---|
| `boundsSize` | f32 | **1600** | Soft world-cube half-extent (`SimParams.viewport_bounds` when `enableBounds` is on). Forces ramp up near the wall |
| `enableBounds` | bool | **on** | When off, `viewport_bounds` is fed to the kernel as 0 (unbounded) |
| `gridCellSize` | f32 | **50** | Spatial-hash cell size for the neighbour grid used by repulsion. Tune near `restLength` |
| `ssspEnabled` | bool | **off** | Whether the SSSP rest-length adjustment is on (`ENABLE_SSSP_SPRING_ADJUST`). Off by default since ADR-2191 (2026-11-10): SSSP reads spring stiffness as path length until the two are separate buffers; a stored `true` is honoured, and in LinLog mode the term has no effect. Stored in `physics.*` (ADR-2140); `POST /sssp/toggle` is a physics patch (`ssspEnabled`, optional `ssspAlpha`) through the one write path, `apply_physics_patch`, shared with `PUT /api/settings/physics`. Documents stored before the field existed load the default (off) |
| `layoutMode` | enum | **`forceDirected`** | The active layout mode (see "Layout mode (ADR-2140)"). Stored in `physics.*`; `POST /api/layout/mode` is a physics patch through `apply_physics_patch` |
| `ssspAlpha` | f32 | **1.5** | Weight of single-source-shortest-path graph distance in the SSSP-adjusted rest length (`ENABLE_SSSP_SPRING_ADJUST`). Makes spring rest length ontology-aware: topologically distant nodes rest farther apart |

---

## Constraint ramp

The constraint solver (separation, boundary, alignment, cluster, ontology) ramps its force in
over the first frames after a constraint set is applied, avoiding a snap.

| Settings key | Type | Default | Effect |
|---|---|---|---|
| `constraintRampFrames` | u32 | **60** | Frames over which constraint force ramps from 0 to full |
| `constraintMaxForcePerNode` | f32 | **50** | Per-node cap on constraint force, preventing a constraint from overpowering the base layout |
| `ontologyConstraintsEnabled` | bool | **true** | Apply the reasoner-derived ontology constraints (subClassOf attraction, disjointWith separation, sameAs colocation). Off removes them from the GPU; on re-applies the last sync's set without re-reasoning (ADR-2192). Not a `SimParams` field: sent to the constraint actor. Kept by a layout reset |
| `ontologyConstraintStrength` | f32 | **0.6** | Weight multiplier on those constraints, 0–1 (`physics_bounds::ONTOLOGY_CONSTRAINT_STRENGTH`). Applied live; each change re-uploads the set and restarts the ramp (ADR-2192) |

---

## Reheat dynamics

`reheat_factor` is a **runtime-derived** scalar, not a slider. When a parameter changes during a
settle, `ForceComputeActor` injects a velocity perturbation scaled by the reheat factor so the
layout re-explores rather than staying pinned in its current minimum.

- **Trigger**: any force-coefficient change (`repel_k` or `spring_k`) during settle, or a layout
  reset (which forces `reheat_factor = 1.0`).
- **Magnitude**: scaled by the log-ratio of the largest force change in either direction —
  `reheat = (1 + ln(ratio) × 2).clamp(1.0, 5.0)`. A 10× bump produces a strong reheat; a tiny
  nudge barely reheats.
- **Decay**: `reheat_factor *= 0.997` each step (~230-step half-life), cleared once it falls
  below `0.02`. The slow decay sustains exploration across the stability-warmup window instead of
  snapping back to the nearest local minimum.

---

## Switching physics off

`physics.enabled` off means "stop moving", not "never lay out" (ADR-2241, proposed).

- **Laid out:** no step runs, and every node keeps its place. A held node still follows the hand that
  holds it (ADR-2169 item 12; `HELD_NODES_MOVE_WHILE_FROZEN`, `src/actors/gpu/force_compute_actor.rs`).
- **Not laid out:** a graph with no saved layout has only a random seed. The engine runs one initial
  layout, then freezes and publishes the resting frame. The same happens when a graph replaces the
  frozen one and more than half of its nodes are new, and after a layout reset.
- **A restart** puts the graph back where it was, with physics on or off (`saved-layout.json` in
  `DATA_DIR`, ADR-2252).
- **Its end:** at rest, or after 2,400 steps (`INITIAL_LAYOUT_STEPS`), about 42 s on the live graph.
  Settings writes, holds and resume requests do not extend it.
- **The switch wins:** switching on carries on as normal running; switching off after that freezes at
  once, however far the layout has come.
- **Any other graph change** leaves the existing nodes where they are; new ones start beside their
  neighbours.

`GET /api/graph/settlement` tells the two apart: `physicsRunning` is true and `isSettled` false during
the initial layout, and the reverse once it is frozen. The stored value is `false` in both. A physics
reset keeps the switch as it was. Forces changed while it is off take effect at once in an initial
layout, otherwise when it is switched on again.

**Without a graphics engine** (no card, no free memory on it, kernels that do not load) the server
runs, but the layout stands still: there is no CPU fallback. Once an attempt has failed, `engineMissing`
is true and the desktop's status says "No graphics engine". The server tries again for ever, after 1 s,
2 s, 4 s and so on, at most a minute apart. The log has errors at the first failure only and
one line when an engine is there; each later attempt leaves a few lines at level info. A card that appears later may still need a restart of the server: that a running one
takes it up was not tested. An engine built this way serves the layout only, not the analytics.

**An engine that stops.** After five failed steps in a row, or when the layout runs away (coordinates that
are not finite, energy that explodes), the server stops stepping. `engineFailed` is then true and
`physicsRunning` false, and the desktop's status says "Layout stopped". A changed force, damping, a layout
reset or switching physics off and on tries again, from the last good positions where there are any. Any
changed setting the layout reads also starts the count of failures again; a moved pin does not. With physics switched off nothing
is due once the graph has been laid out, and the status is "Standing still", as before the first attempt
to start an engine. A graph that is new while physics is off is laid out once; if those steps fail, the
status is "Layout stopped" here too. The headset does not read `engineFailed` yet and says "paused" for a
stopped engine.

---

## Degree-weighted gravity and isolated nodes

On graph upload, `ForceComputeActor` derives two per-node buffers from the CSR adjacency to make
the layout reveal structure rather than form a uniform ball:

- **Degree weight** `= log(1 + degree)`, normalised so the median-degree node weighs ~1.0. Hubs
  are pulled toward the centre more strongly; isolated (degree-0) nodes receive ~0 centering and
  drift to a peripheral shell instead of polluting the core.
- **Class mass** `= clamp(0.5 + 2·weight, _, 5.0)`. High-degree hubs gain inertia (up to ~5×) so
  they resist sudden jumps and settle smoothly during layout transitions; isolated nodes get the
  0.5 floor.

---

## Semantic forces

Optional advanced layout forces computed in `semantic_forces.cu`. Since ADR-2140 they have **one
stored definition**: the `semantic` group of the central physics settings
(`physics.semantic`, defined in `crates/visionclaw-domain/src/types/semantic_config.rs`), validated
once by the central validator and applied to the GPU exactly as stored. The former
`SemanticForcesActor` and its `Configure{DAG,TypeClustering,Collision}` messages are gone; there is
no CPU fallback. Each force has its own `enabled` flag and there is no master multiplier: a force
that fails to set up (metadata, PTX, upload) is an error in the log and stays off. The group's
types reject unknown keys, so a misspelt or snake_case key in the PUT is a 400, never a quiet no-op.
The control list is emitted from the Rust field table to
[`semantic-forces-fields.json`](semantic-forces-fields.json); the web registry, client defaults
and XR HUD load that file.

Defaults were calibrated against the live force field (9.5k nodes, median |f| about 36, p95 about
50; the ignored test `semantic_force_magnitudes_against_the_live_force_field`): each enabled force
sits at or below the field's median at its p95. `dag.levelAttraction` is not measured against the field: the level
alone decides the height of its nodes, and the value is how quickly they go there (ADR-2256). The two forces that pull nodes onto horizontal
planes (`dag`, `maturityLayout`) ship **off**.

| Force (`physics.semantic.*`) | Enabled | Defaults |
|---|---|---|
| `dag` | **off** | `verticalSpacing` 100, `horizontalSpacing` 50, `levelAttraction` 1.0, `siblingRepulsion` 0.05 |
| `typeCluster` | on | `clusterAttraction` 0.4, `clusterRadius` 150, `interClusterRepulsion` 0.2 |
| `collision` | on | `minDistance` 5, `collisionStrength` 0.2, `nodeRadius` 10 |
| `attributeSpring` | on | `baseSpringK` 0.01, `weightMultiplier` 0.5, `restLengthMin` 30, `restLengthMax` 200 |
| `physicalityCluster` | on | `clusterAttraction` 0.5, `clusterRadius` 180, `interPhysicalityRepulsion` 0.25 |
| `roleCluster` | on | `clusterAttraction` 0.45, `clusterRadius` 160, `interRoleRepulsion` 0.2 |
| `maturityLayout` | **off** | `levelAttraction` 0.08, `stageSeparation` 100 (`verticalSpacing` 150 is stored and not read) |
| `crossDomain` | on | `baseStrength` 0.3, `linkCountMultiplier` 0.1, `maxStrengthBoost` 2.0, `restLength` 200 |

Validated ranges live beside each field in `semantic_config.rs` (`#[validate(range(...))]`); a
test pins every slider range to the validator's accepted range. The device struct layout is locked
by `static_assert`s in `semantic_forces.cu` (140-byte `SemanticConfig`, 4108-byte relationship
table), so a layout the compiler does not give fails the build.

## Layout mode (ADR-2140)

The layout mode is one stored field, `physics.layoutMode` (`LayoutMode`, serde name in camelCase),
and `POST /api/layout/mode` writes it through `apply_physics_patch`, the same path as
`PUT /api/settings/physics`. A document stored before the field existed loads as `forceDirected`;
at boot it takes the mode from the legacy `qualityGates.layoutMode` string instead, when one is
stored (`migrate_layout_mode`, `physics_restore.rs`). An unknown value is a 400 on write and a logged
default on load, never a panic. Every one of the seven legacy strings has a mode of its own:

| `qualityGates.layoutMode` | `physics.layoutMode` | GPU `layout_mode` | What the device runs |
|---|---|---|---|
| `force-directed` | `forceDirected` | 0 | the force-directed baseline, nothing mode-specific |
| `dag-topdown` | `hierarchical` | 1 | Sugiyama layer spring (`layerBiasK`, `layerSpacing`) |
| `dag-radial` | `radial` | 2 | `dag_radial_bias` shells (`dagBiasK`, `dagLevelDistance`) |
| `spectral` | `spectral` | 3 | CPU one-shot placement (Laplacian eigenvectors); the device keeps the baseline |
| *(none)* | `temporal` | 4 | CPU one-shot placement (Z = timestamp); the device keeps the baseline |
| `clustered` | `clustered` | 5 | the baseline plus the stored `clusterStrength` knob |
| `dag-leftright` | `dagLeftRight` | 6 | the same as `hierarchical`; there is no orientation code |
| `type-clustering` | `typeClustering` | 7 | the baseline with `clusterStrength` defaulted to 0.01 |

`spectral` and `temporal` are placed once by the layout handler (`compute_layout`); the stored field
records that mode, and no GPU term depends on it, so the store and the device cannot disagree.

**A stored 0 means "the active mode's default"** (owner ruling, 2026-10-31). It is resolved in one place,
`SimulationParams::resolve_mode_defaults`, called by `From<&PhysicsSettings>` (the `SimParams` conversion
goes through it), and is never written back to the store. Only a value of 0 or less is replaced; any
positive stored number is applied as stored.

| Mode | `<= 0` becomes |
|---|---|
| `radial` | `dagBiasK` 1.0, `dagLevelDistance` 60 |
| `hierarchical`, `dagLeftRight` | `layerBiasK` 1.0, `layerSpacing` 60 |
| `hierarchical`, `radial`, `dagLeftRight` | `centerGravityK` 0.1, `ssspAlpha` 0.5 |
| `typeClustering` | `clusterStrength` 0.01 |

Booleans are not covered by this rule and are never forced: `ssspEnabled` is applied as stored in every
mode, so a DAG layout with `ssspEnabled=false` does not run SSSP, and no mode clears a bias term it does not
own. The three numeric floors the old overlay applied (`max(0.1)`, `max(0.5)`, `max(0.01)`) are now these
stored-0 defaults, so a stored positive value below the old floor (for example `ssspAlpha` 0.3) is obeyed.
`GET /analytics/sssp/status` reports `enabled` and `alpha` from the same conversion, so it reports what the
device holds. The actor neither preserves a mode of its own nor fills defaults; `SetLayoutMode` is removed.

`POST /sssp/toggle` writes the store (closed 2026-10-31), and `/analytics/sssp/status` reads it. The
`GET/POST /analytics/sssp/params` pair, which answered from hard-coded values, was deleted (nothing called it).
Per-node derived values (degree-weighted gravity, class mass) are computed from the graph on upload, not
stored settings.

---

## Rest when settled

`autoPause.pauseOnEquilibrium` (on by default; "Rest when settled" in both panels, shared by everyone) stops the
steps of a settled layout until something changes it (ADR-2169 item 16).

| Stored key | Default | Meaning |
|---|---|---|
| `autoPause.pauseOnEquilibrium` | **true** | the switch |
| `autoPause.equilibriumEnergyThreshold` | **0.01** | mean kinetic energy below which a step counts as still |
| `autoPause.equilibriumVelocityThreshold` | **1.0** | no node may get away faster than this, by its distance over the steps below; trembling on the spot does not count |
| `autoPause.equilibriumCheckFrames` | **30** | still steps in a row before it rests; 50 times as many for a graph without links |

Steps are counted only while nothing is under way: no wake being worked in, no node held, no search for
communities, not in the 2 s after a release, and not before a node that was let go or unpinned is home: until it gets
away no faster than 99 of 100 others and slower than the limit above, over ten times `equilibriumCheckFrames`. A stored `equilibriumVelocityThreshold`
from before 29 December 2026 is set to 1.0 once, because nothing read it. A layout reset keeps the switch and resets the
numbers. Taking hold of a node, a changed force, mode, constraint, pin or community setting, a new graph, a reset and switching physics on all start it again. `autoPause.enabled` and
`resumeOnInteraction` are kept in stored documents and read by nothing.

`GET /api/graph/settlement` then says `physicsRunning` false, `isSettled` true and `switchedOff` false; with physics
switched off, `switchedOff` is true.

## FastSettle vs Continuous

Physics runs in one of two modes set by `SettleMode` in `SimulationParams`.

**FastSettle** (`SettleMode::FastSettle { max_settle_iterations, energy_threshold, damping_override }`)
- Fires GPU steps as fast as the GPU allows (no inter-step sleep).
- Stops when kinetic energy drops below `energy_threshold` **or** `max_settle_iterations` is
  reached — whichever first.
- Convergence is not checked during the warmup window, avoiding false early termination from
  residual reheat energy.
- A parameter change during FastSettle resets `fast_settle_iteration_count` and reheats,
  restarting the settle.

**Continuous** (`SettleMode::Continuous`)
- Fires at ~60 fps until the layout has settled ([Rest when settled](#rest-when-settled)), or for ever with that off.
- For live responsiveness over convergence (e.g. interactive graph edits).
- Parameter changes take effect on the next tick with no reheat.

---

## Authoritative tuning table

Derived from analysis of a 2,242-node, 4,531-edge knowledge graph (mean degree 3.8, 21% isolated
singletons, one giant component of 1,722 nodes, 5 mega-hubs with the largest at degree 149). The
canonical defaults above already incorporate the direction of this analysis — stronger springs,
lower repulsion, smaller rest length, higher damping. Use the tuning range when adapting to a
graph of different size or density.

| Parameter | Canonical default | Tuning range | Rationale |
|---|:---:|:---:|---|
| `restLength` | 50 | 30 – 40 | Scale to graph size: `restLength ≈ (V / N)^(1/3)` for a target display volume `V`. A 500-unit cube with 2,242 nodes gives ~37 |
| `repelK` | 120 | 120 – 500 | Enough to prevent overlap without exploding clusters; long-range repulsion past `maxRepulsionDist` hurts community structure |
| `springK` | 12 | 12 – 30 | Stronger springs pull communities together; too high (> 40) makes rigid rods that oscillate |
| `centerGravityK` | 0.2 | 0.2 – 0.3 | Moderate centering keeps the main component anchored without crushing it |
| `damping` | 0.9 | 0.9 – 0.92 | Higher damping prevents oscillation and premature freeze |
| `maxVelocity` | 100 | 50 – 100 | Lower = smoother settling |
| `maxForce` | 150 | 150 – 200 | Caps hub forces to prevent explosion |
| `maxRepulsionDist` | 400 | 150 – 400 | Lower localises repulsion (maps to `repulsion_cutoff`) |
| `temperature` | 0 | 0.0 – 0.5 | Small random energy can help escape symmetric minima |
| `coolingRate` | 0.001 | 0.001 – 0.005 | Faster cooling → more stable final layout |

**Why a uniform ball appears**: with one repulsion scale and one spring scale, fast-settle
converges to the nearest equilibrium — a featureless sphere where repulsion balances springs
uniformly. The degree-weighted gravity and isolated-node shell (above) counter this; for very
large graphs the gold-standard remedy is a multi-resolution (coarsen → layout → refine) pass
such as OpenOrd / ForceAtlas2 grid layout.

---

## Effective ranges

The slider maxima are conservative limits that prevent degenerate layouts:

- **`springK` > ~40**: springs become rigid rods; the layout oscillates instead of settling.
- **`repelK` > 3000**: nodes explode past the bounding box before the loop can compensate.
- **`axisCompressionZ` near its floor**: thins each graph into a disc facing the centre of the
  always-on triangle (ADR-2135); combine with dual-disc for rim-clamped discs.
- **`centerGravityK` too high vs `repelK`**: the graph collapses to a point; keep the ratio modest.

---

## See also

- [VisionClaw Visualisation System](../visualisation/README.md) · [Layouts, Forces, Layering & GPU DAG](../how-to/features/layout-forces-and-gpu-dag.md)
- [Physics / GPU Engine](../explanation/physics-gpu-engine.md) — architecture of the simulation pipeline and CUDA kernels
- [RenderStore & Force Channels](render-store-and-force-channels.md) — `ForceChannel` enum and three-state `HoldRegistry` mask
- [REST API — `PUT /api/settings/physics`](rest-api.md) — request schema and auth
- [Performance Benchmarks](performance-benchmarks.md) — measured figures and benchmark harnesses
- **VisionFlow diagrams:** [VC-11 Physics Step](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/11-physics-step-and-force-channels.md) · [VC-12 SimParams ABI](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/12-simparams-abi-and-ptx.md) · [VC-54 Layout Mode & Settle](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/54-layout-mode-step-cadence-and-settle.md) · [VC-71 Rest Limit, Persistence & DAG](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/71-layout-rest-limit-persistence-and-dag.md)
</content>
</invoke>
