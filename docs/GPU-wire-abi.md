---
title: GPU & Wire ABI
doc_id: VC-GPU-ABI
version: 0.1.15
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.1.15 (2026-12-28): `layout_mode` has eight discriminants and no kernel reads it; recorded as an open item (external review of 2026-12-28). No ABI change."
  - "0.1.14 (2026-12-25): ADR-2272 — the factors of the repulsion by domain that stood in the force kernels are stored settings and travel in the new `__device__` global `g_force_settings`; `class_charge` is read by no kernel (its parameters stay for the frozen arities, `ForceExtras` drops the field). `SimParams` and the arities of `force_pass_kernel` (30) and `force_pass_with_stability_kernel` (29) are unchanged; `repulsion_all_pairs_kernel`, which only this server launches, loses the parameter"
  - "0.1.13 (2026-12-24): each GPU kernel is compiled once. `visionclaw_unified.cu` and `semantic_forces.cu` are PTX only (the grid key sort moves to `thrust_sort.cu`); the connected-components PTX is no longer built; one PageRank iteration kernel and one bounding-box kernel (`compute_aabb_reduction_kernel` takes a degree-weight buffer, null for every node); `execute_physics_step` removed in favour of its only target. No change to `SimParams`, the wire or the arities `force_pass_kernel` 30 and `force_pass_with_stability_kernel` 29 (ADR-2238)"
  - "0.1.12 (2026-12-23): the outlier analysis (LOF) runs three staged kernels over every pair, not the grid; its row in the trust table names their oracle test, and nothing the server runs on demand reads the grid outside a step. Line citations refreshed on the merged tree. No ABI change"
  - "0.1.11 (2026-12-23): layout engine — both force kernels are launchers around one inlined body, `write_node_force`, so gravity and class repulsion no longer stop when the stability bypass ends; a third optional-input global, `g_force_extras`, carries the class buffers to `force_pass_with_stability_kernel`; new `repulsion_all_pairs_kernel`, chosen per step when the grid is small on every axis or the graph has few nodes, hands its sums to the force body through the same global; the temperature decay counts from the new global `g_anneal_start`, not from engine start. Kernel arities, `SimParams` (212 B) and the feature word are unchanged"
  - "0.1.10 (2026-11-10): ADR-2191 review round 1 — SSSP `delta` validated (HTTP 400; engine minimum 1/4096 of the largest edge weight) and the bucket loop bounded (64 buckets, then plain relaxation); invariant 9 widened to all node-indexed state on any graph change; a failed growth leaves the engine intact; stored `ssspEnabled: true` migrated once to false with the row archived"
  - "0.1.9 (2026-11-10): ADR-2191 (physics rework stage S1a) — every graph-sized device buffer is declared once in `buffers.rs` and replaced together on resize (eight were never resized before); SSSP distances are discarded on every graph change and reach the force kernels only when current and at least `num_nodes` long; SSSP delta-stepping corrected and output-verified against CPU Dijkstra; `relabel_communities_kernel` bounds its label; `ENABLE_SSSP_SPRING_ADJUST` is off by default (`ssspEnabled` defaults to false). Kernel arities, `SimParams` (212 B) and the feature word are unchanged"
  - "0.1.8 (2026-11-01): ADR-2169 amendment (spring mode while held) and the integration of the two physics branches — the hold overlay's rest-length buffer reaches the force kernels through the `__device__` global `g_edge_rest_snapshot` (null = overlay off), not a kernel parameter; the constraint index is ONE global struct `g_constraint_index` {offsets, ids} written in a single 16-byte copy (null offsets = no constraints, there is no unindexed walk); both force kernels share one `edge_spring_scale` device function; the unlaunched `blend_semantic_physics_forces` kernel is deleted. New `edge_rest_snapshot` device buffer (one float per CSR edge slot, sized to `allocated_edges`) and `snapshot_edge_rest_kernel`. Kernel arities (`force_pass_kernel` 30, `force_pass_with_stability_kernel` 29), `SimParams` (212 B), the feature word and its 7 bits are unchanged"
  - "0.1.7 (2026-11-01): ADR-2173 per-node constraint index — a `__device__` index global bound from the host; kernel arities and c_params unchanged"
  - "0.1.6 (2026-10-31): ADR-2030 runtime PTX identity (build-baked content tag verified at load, fail loud); ADR-2029 GPU-tick evidence that bit 4 alone gates the constraint loop and the physics-step authority sets it"
  - "0.1.5 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.1.4: 2026-09-05 ADR-2061 landed — the analytics kernel trust status is now a measured test result (crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs) rather than an assertion: PageRank, DBSCAN and Louvain TRUSTED; LOF recorded BROKEN at max |delta| 0.702 against a 1e-3 bar"
  - "0.1.3: 2026-09-05 remediation — ADR-2053 context delivery, ADR-2054 dead-code removal, ADR-2055 physics-v2 retirement, ADR-2056 single PTX rewrite, ADR-2059 inert flag removal, ADR-2060 citation corrections (ENABLE_CONSTRAINTS repointed to force_channels.rs derive_dispatch_feature_flags; 180-byte comment corrected in code); ADR-2061 proposed for the analytics validation gap"
  - 0.1.1: correct path-3 actor call-site citation (force_compute_actor.rs 1557 → 2057); fix stale 180-byte comment line ref (:7 → :5)
  - 0.1.2: analytics kernel trust status corrected — Louvain/PageRank carry in-source fixes (D1/D8 markers), broken-list was stale-good; outputs still await reference validation
sources:
  - src/models/simulation_params.rs
  - src/models/force_channels.rs
  - crates/visionclaw-domain/src/models/simulation_params.rs
  - crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu
  - crates/visionclaw-gpu/tests/kernel_names.rs
  - crates/visionclaw-gpu/build.rs
  - crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs
  - crates/visionclaw-gpu/src/cuda_sources/gpu_clustering_kernels.cu
  - crates/visionclaw-analytics-oracle/src/lib.rs
  - src/utils/unified_gpu_compute/execution.rs
  - src/utils/unified_gpu_compute/constraint_index.rs
  - src/utils/unified_gpu_compute/memory.rs
  - src/utils/unified_gpu_compute/buffers.rs
  - src/utils/unified_gpu_compute/sssp.rs
  - src/handlers/layout_handler.rs
  - src/actors/gpu/force_compute_actor.rs
date: 2026-08-31
---

# GPU & Wire ABI

The [2026-11-02 external-review reconciliation](reference/external-review-2026-11-02.md)
qualifies numerical oracle results as fixture conformance and distinguishes the
paired size guards from the additional field-layout checks. No GPU test or
deployed-service measurement was repeated for that source-only review.

Update 2026-11-05: hold ownership now holds at the orchestrator as well as the GPU registry (`NodeInteractionMessage.holder`), and the drag acceptance script requires sequence-ordered post-release observer samples; see [external-fixes-2026-11-03](reference/external-fixes-2026-11-03.md). No GPU test was repeated for this record.

## Purpose

Defines the binary contract between the Rust host and the CUDA layout engine: the
`SimParams` struct, its feature-flag word, the force-channel registry, the layout
params, and the three host→GPU conversion paths. Also states plainly the trust
status of every analytics kernel (fixed-in-source vs output-validated).

## Current state

### SimParams — the dual struct (212 bytes, statically asserted both sides)

The GPU sees one flat `#[repr(C)]` record. It is declared twice and both declarations
are size-locked to **212 bytes**:

- Rust: `src/models/simulation_params.rs:26-115` (`struct SimParams`), asserted at
  `src/models/simulation_params.rs:239` — `assert!(size_of::<SimParams>() == 212)`.
- CUDA: `crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:22` (`struct SimParams`),
  asserted at `:118` — `static_assert(sizeof(SimParams) == 212, "SimParams size mismatch with Rust")`.

The two `assert`s guard total size: ordinary field growth without updating the
assertion fails to compile. Same-size field reorder/type drift requires separate
layout comparison; see the dated closeout review below. The `force_channels.rs` module
header comment that said "180-byte" was corrected to 212 by ADR-2060; the binding
assertion (212) remains authoritative. Legacy ADR-031 ("48B") and ADR-061 are stale on
this too, and are marked retired below.

Layout discipline: every field added since the original prefix is appended at the
**tail** to preserve the `repr(C)` prefix that four shipping clients already speak
(see field comments at `simulation_params.rs:78-114`). The tail additions are the
FA2/LinLog block (`lin_log_mode`, `scaling_ratio`, `adaptive_speed`, `global_speed`),
the DAG block (`dag_bias_k`, `dag_level_distance`), and the ADR-141 constrained-layout
block (`layout_mode`, `plane_bias_k`, `plane_spacing`, `radial_center_{x,y,z}`,
`layer_bias_k`, `layer_spacing`). The CUDA struct mirrors this field-for-field
(`visionclaw_unified.cu:2-79+`). `bytemuck::Pod`/`Zeroable`, `cudarc::DeviceRepr`,
and `cust_core::DeviceCopy` are all derived/impl'd on the Rust side
(`simulation_params.rs:9-11, 118-119`) so the struct transfers to device memory by
raw copy — there is no serialisation layer, so byte layout *is* the contract.

### Feature flags (bitfield in `feature_flags: u32`)

Defined in `crates/visionclaw-domain/src/models/simulation_params.rs:113-119`:

| Bit | Flag | Gates |
|-----|------|-------|
| `1<<0` | `ENABLE_REPULSION` | pairwise repulsion / FA2 |
| `1<<1` | `ENABLE_SPRINGS` | edge springs |
| `1<<2` | `ENABLE_CENTERING` | centre gravity |
| `1<<3` | `ENABLE_TEMPORAL_COHERENCE` | (declared; not a live force channel) |
| `1<<4` | `ENABLE_CONSTRAINTS` | **keystone** — ontology constraint loop |
| `1<<5` | `ENABLE_STRESS_MAJORIZATION` | (CPU-side; not a GPU force term) |
| `1<<6` | `ENABLE_SSSP_SPRING_ADJUST` | SSSP-weighted rest lengths (Hooke mode only; off by default since ADR-2191) |

**ENABLE_CONSTRAINTS is the keystone.** Without bit 4 set, the constraint loop at
`write_node_force` in `visionclaw_unified.cu` never runs and the uploaded ontology `ConstraintData`
buffer has zero effect. It is **not** derived from user settings — it is rebuilt from
constraint *residency* on every physics step: `derive_dispatch_feature_flags`
(`src/models/force_channels.rs`) sets the bit whenever `num_constraints > 0`, and
`execution.rs` assigns that helper's result over `sim_params.feature_flags` before every
execute (citation repointed by ADR-2060; it formerly read `execution.rs:903-904`, which
is no longer where the rule lives). This is the ADR-098 fix that made ontology
constraints live (audit: constraints FIXED and live). The force-channel registry
treats `Constraints` as read-only for exactly this reason (see below).

### Force-channel registry (`src/models/force_channels.rs`)

A bounded enum mapping each live kernel force term to its backing scalar(s) and flag
bit. It is a **mapping layer over the flat struct**, not a new representation — it
changes no struct layout, no kernel, no wire (`force_channels.rs:14-22`). Ten channels
(`ForceChannel::ALL`, `:94-105`): Repulsion, Separation, Spring, Centering, Gravity,
ClusterCohesion, Constraints, DagRadialBias, Annealing, Boundary.

- Flag-gated channels (`feature_flag()`, `:127-140`): Repulsion, Spring, Centering,
  Constraints. The rest are gated purely by `strength > 0` — the same test the kernels
  apply (`state()`, `:147-154`).
- Backing scalars (`strength_of`, `:157-170`): e.g. Spring→`spring_k`,
  Separation→`separation_radius`, DagRadialBias→`dag_bias_k`,
  Constraints→`constraint_max_force_per_node` (a per-node ramp CAP, not an on/off strength).
- `Constraints` is the only read-only channel (`is_read_only`, `:210-212`): `apply()`
  is a no-op for it (`:191-193`) because its flag is residency-owned and rebuilt every
  step, and zeroing its ramp cap would silently change force semantics. This is
  enforced by test (`constraints_apply_is_a_noop`, `:380`).

### Per-node constraint index (device globals, ADR-2173)

Both force kernels iterate a node's own constraints instead of scanning all of them. The host
builds the CSR (`src/utils/unified_gpu_compute/constraint_index.rs`) on every constraint upload
and node-capacity change and binds it through the `__device__` global `g_constraint_index`, a
`{offsets, ids}` pair of device pointers written in one 16-byte copy (`memory.rs`,
`bind_constraint_index`), so the two are bound together or not at all. It is a global, not a kernel
parameter, so the kernel arities and `c_params` do not move. A null `offsets` means no
constraints and the loop runs zero times: the kernels have no other way to walk the constraints. A
failed upload or a PTX without the symbol is an error, and the constraint state is left as it was.

### One force body and `g_force_extras`

`force_pass_kernel` (a step inside the stability bypass) and `force_pass_with_stability_kernel` (any
other step) are launchers around one inlined device function, `write_node_force`; the second adds
only the global skip of a system at rest. Every force law is therefore written once, and a layout
cannot change its laws when the bypass ends. `both_kernels_*` in
`crates/visionclaw-gpu/tests/force_kernel_baseline` require bit-identical forces from the two.

`g_force_extras` is a `__device__` struct of device pointers for inputs the frozen signatures have
no parameter for; null means absent. The host mirror is `types.rs::ForceExtras`, and
`memory.rs::bind_force_extras` writes it only when an address changes.

| Field | Read by | Meaning |
|---|---|---|
| `class_id` | `force_pass_with_stability_kernel` | each node's domain (0 none, -1 never uploaded), which `force_pass_kernel` takes as a parameter |
| `repulsion_x`, `repulsion_y`, `repulsion_z` | both | each node's repulsion, already summed this step by `repulsion_all_pairs_kernel`; null = walk the grid |

**Repulsion path.** Each step sums the pair repulsion either through the 3x3x3 grid stencil or with
`repulsion_all_pairs_kernel`, whichever `types.rs::RepulsionPath::choose` measured as cheaper. Both
use the same cutoff and the same pair law (`add_pair_repulsion`), so they differ only in summation
order. An all-pairs step skips the grid build and sort, and a position or graph upload marks an
existing grid stale. A reader of the grid outside a step must call `ensure_spatial_grid` first. No
analysis needs to: local outlier factor compares every pair (see the trust table).

### Stored numbers beside `SimParams` (`g_force_settings`)

`SimParams` is frozen at 212 bytes, so stored settings that came later travel in the `__device__` struct
`ForceSettings` (ADR-2272): plain floats, in the order of
`visionclaw_domain::models::simulation_params::ForceSettings::fields()`, which a test compares with the
kernel source. `memory.rs::bind_force_settings` writes it before the first launch and on every change. The
struct has no values of its own in the kernel. A host that does not bind it (Codescape) gets the same forces
as before as long as it passes no class ids.

| Field | Meaning |
|---|---|
| `repulsion_same_domain`, `repulsion_cross_domain`, `repulsion_one_without_domain`, `repulsion_both_without_domain` | factor on the classic repulsion of a pair, by the domains of its nodes |

### Temperature anneal (`g_anneal_start`)

`integrate_pass_kernel` adds noise of size `temperature * (1 - cooling_rate)^(iteration -
g_anneal_start)`. The host moves the start (`memory.rs::sync_anneal_start`) to the current step when
`temperature` or `cooling_rate` changes, on a new CSR or a resize, and on a reheat.
`c_params.iteration` remains the lifetime step counter: constraint ramps and the noise sequence use it.

### Layout params — DAG-rank / radial

`layout_mode: u32` is the discriminant of `LayoutMode` uploaded in `SimParams`
(`0=ForceDirected … 5=Clustered`, `6=DagLeftRight`, `7=TypeClustering`;
`crates/visionclaw-domain/src/types/layout.rs:88-99`). No kernel reads it: see the open items. The radial/DAG term
springs each ranked node onto a shell of radius `rank * dag_level_distance` centred on
`radial_center_{x,y,z}` (default origin = legacy DAG behaviour); `dag_bias_k = 0`
disables it. Sugiyama Y-by-rank uses `layer_bias_k`/`layer_spacing`; stratified planes
use `plane_bias_k`/`plane_spacing` (all ADR-141 tail fields). The HTTP surface is
`POST /api/layout/radial` with `{mode: dagRank|typeTier|ego, focusNode, transitionMs}`
(`layout_handler.rs:135-189`), dispatched to the GPU actor via `SetRadialLayout`. The
`hierarchical` edge label maps to DAG-rank detection (commit 73540faa0;
`layout_handler.rs:10,217`).

### The three host→GPU conversion paths (must stay consistent)

All three build the same 212-byte struct. **The flag-derivation logic is no longer
duplicated** (ADR-2060): `derive_dispatch_feature_flags` in `src/models/force_channels.rs`
is the single helper, `execution.rs` calls it, and its result is written over
`sim_params.feature_flags` before every execute — so whatever word paths 1 and 2 build is
discarded and cannot reach the device. Paths 1 and 2 remain as struct converters; only
their flag words are dead.

1. `From<&SimulationParams> for SimParams` — `simulation_params.rs:236-317`. Derives
   repulsion/spring/centering/SSSP flags from positive scalars (`:239-250`).
2. `From<&PhysicsSettings> for SimParams` — `simulation_params.rs`. Delegates to path 1
   through `SimulationParams::from(&PhysicsSettings)`, so `ENABLE_SSSP_SPRING_ADJUST` follows
   the stored `ssspEnabled` (default off since ADR-2191; it no longer always sets the bit).
3. `execute_physics_step_with_bypass` in `src/utils/unified_gpu_compute/execution.rs` — calls
   `params.to_sim_params()` (path 1) for the struct, then calls
   `derive_dispatch_feature_flags` and **overwrites** `sim_params.feature_flags` with the
   returned word. This is where the residency-driven `ENABLE_CONSTRAINTS` bit and the
   runtime `sssp_spring_adjust_enabled` toggle enter. The live actor call site is `force_compute_actor.rs:2463`.

Because path 3 assigns the shared helper's word over whatever paths 1 and 2 produced,
the historical failure mode — a setting change reaching the GPU on one path and not
another, the "nothing moves when I change settings" bug — is now structurally impossible
for the flag word: there is exactly one derivation and it always wins. The ADR-2029 test
module `adr_2029_dispatch_authority` (`force_channels.rs`) asserts against the word that
is actually uploaded rather than against a converter's output.

### PTX ISA downgrade hack (`crates/visionclaw-gpu/build.rs`)

CUDA toolkit 13.x emits `.version 9.x` PTX; some host drivers only support 9.0. The
build post-processes every compiled `.ptx`: it finds `.version 9.` and rewrites it to
`.version 9.0` in place. There is no fallback: if `nvcc` cannot be run or cannot compile a kernel,
or writes an empty or missing PTX, the build stops and prints why, for the PTX modules as for the
three files the server links (`thrust_sort.cu`, `pagerank.cu`, `gpu_connected_components.cu`).
The server never compiles kernels itself. Without a usable PTX file it reports every place it
looked.

**Runtime identity (ADR-2030, 2026-10-31).** `build.rs` also emits `<MODULE>_PTX_TAG`, the
`ptx_policy::content_tag` of the bytes it left on disk after the rewrite. Before loading,
`ptx_loader::load_ptx_module_sync` reads the build-baked artefact (when the file exists) and
compares its tag (`verify_build_identity`); a mismatch returns an `Err` naming module, path
and both tags instead of falling through to another source. The tag detects staleness or
alteration, not forgery, and does not cover source-tree or runtime-nvcc PTX. No PTX is
embedded in the binary: every caller loads through `ptx_loader`. Neither runtime image ships the build
tree, so there the baked file is absent and the tag is not checked. What production loads
(`/app/src/utils/ptx`) is what `build.rs` compiled in the image's own build (ADR-2030), checked
there and by the loader for a 212-byte `c_params`. The tag check is effective only beside its own
`target/`.

### Analytics kernel trust status

**A kernel is trusted here only when a conformance test says so.** ADR-2061 landed
that suite: `crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs` drives each
compiled kernel over the fixtures in `crates/visionclaw-analytics-oracle` and asserts
against that crate's CPU reference at fixed tolerances. Results below were measured
2026-09-05 on an NVIDIA RTX A6000 (sm_86, driver 610.57.04, nvcc 12.9, PTX ISA 8.8).

| Kernel | Status | Test | Measured |
|---|---|---|---|
| **PageRank** | **TRUSTED** | `adr_2061_pagerank_matches_oracle` | max per-node \|Δ\| **3.4e-11** vs `pagerank(g, 0.85, 100)` (bar: 1e-4); top-decile ranking order matches on all five fixtures incl. `canonical_live_scale` (n=10,676) |
| **DBSCAN** | **TRUSTED** | `adr_2061_dbscan_matches_oracle` | labelling matches `dbscan` **exactly** up to cluster-id permutation, noise set included; the border point joins its core's cluster (the ADR-031 D7 contract) |
| **Louvain and Leiden** (`src/utils/communities.rs`, on the host since 2026-12-24) | **TRUSTED** | `utils::communities::tests::matches_the_oracle` and the other tests there; no GPU needed | `two_clique` → `two_clique_optimal_partition`; `triangle`/`star` → 1; `canonical_live_scale` → the **16** planted communities, Q no more than 0.05 below the reference; reported Q equals the oracle's. Leiden's communities are connected, and the same graph gives the same communities every time. The GPU kernel is gone: it moved all nodes at once and never settled on even graphs (ADR-2061, ADR-2238) |
| **LOF / anomaly** (`lof_knn_kernel`, `lof_density_kernel`, `lof_score_kernel`; what the server runs since 2026-12-23) | **oracle test in the ADR-2061 suite (2026-12-23)** | `adr_2061_staged_lof_matches_oracle` | commit `21ee03815` reports agreement with the CPU reference to **4e-7** on 601 points. Neighbours are exact over all pairs; `k` is at most 32, and 64 are stored per point, so more ties than that at the k-th distance are cut. Not re-run for this document. |
| **SSSP** (`relaxation_step_kernel` + the host loop in `sssp.rs`) | **output-checked, not yet in the ADR-2061 suite (2026-11-10)** | `lifecycle_gpu_tests::f1_sssp_matches_dijkstra` (ADR-2191), against a Dijkstra written in that test module, not the `visionclaw-analytics-oracle` crate | RTX 6000 Ada, sm_89: agreement (relative 1e-4) with an f64 Dijkstra on light, heavy (empty buckets) and three/four-component graphs at 64 and 1500 nodes, plain and delta-stepping, three repeats each. Before the fix delta-stepping returned infinity for every node at distance >= delta (974 of 1500 wrong). Negative weights are refused with an error. `delta` must be finite, positive and at least 1/4096 of the largest edge weight (HTTP 400 otherwise); at most 64 buckets, then plain relaxation (`sssp_delta_edge_cases_match_dijkstra`, `sssp_tiny_delta_terminates`) |
| **Landmark APSP** | not covered: no kernel | — | refused by `ShortestPathActor` under NFR-7; the old source is indexed in ADR-2238 |
| **Node embeddings** (legacy ADR-072) | not applicable | — | no embedding kernels exist in the tree; the "random noise" hash bag-of-characters path is gone as a GPU concern |
| **Ontology constraints** (legacy ADR-098) | not covered by this suite | — | fixed and live (keystone wiring above); the oracle crate carries no constraint reference to compare against |

The three in-source fix markers are now output-confirmed, not merely code-reviewed:
the Louvain "D1 fix" (that kernel has since been deleted), the PageRank "D8 fix"
(`pagerank.cu:263`), and DBSCAN's border handling (`gpu_clustering_kernels.cu:1201-1212`)
each hold up against an independent CPU implementation.

**2026-09-07 LOF correction** (`compute_lof_kernel`, since deleted for the staged kernels above; ADR-2238)**:** the old kernel used the query's k-distance;
that failure was reproduced before editing. The kernel now recomputes each
neighbour's k-distance using the same spatial grid and includes ties at the kth
distance. All four actual GPU oracle tests pass, with no ignored or skipped
cases. The launch ABI is unchanged. Evidence and exact commands are in
[the execution report](../../VisionFlow/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md).

The neighbour buffer remains bounded at 32 and search remains grid/radius scoped;
this fixture does not certify arbitrarily large tied neighbourhoods or performance
at production scale. Recomputing neighbourhoods trades additional work for a
race-free single launch. The three-pass version now exists and is what the server runs
(`detect_lof_outliers`, `src/utils/unified_gpu_compute/clustering.rs`); the limits in this
paragraph are those of the older kernel.

## Known divergences & open items

- **`layout_mode` is uploaded and read by no kernel** (read at `80f844877`,
  [external review of 2026-12-28](reference/external-review-2026-12-28.md)). The field is declared
  at `visionclaw_unified.cu:93` and named nowhere else in `crates/visionclaw-gpu/src/cuda_sources/`;
  the host says the same (`crates/visionclaw-domain/src/types/layout.rs:84-87`). A layout mode
  therefore changes the device's behaviour only through what the host derives from it: the
  numbers `resolve_mode_defaults` fills in for a stored zero
  (`crates/visionclaw-domain/src/models/simulation_params.rs:569-597`) and the per-node buffers
  it uploads, which were not traced mode by mode for this note. A kernel branch added later must
  take 6 with 1 and 7 with 0, as that comment says.
- **Stale in-code comment** — *Resolved — ADR-2060 (2026-09-05)*. The `force_channels.rs`
  module header said "180-byte"; corrected to **212**, the asserted size.
- **Legacy ADR wire sizes are stale** — *Resolved — ADR-2060 (2026-09-05)*. ADR-031 ("48B")
  and ADR-061 ("28B forever") predate the 212-byte struct and the 52-byte wire record. Code
  wins: `SimParams` is 212 bytes, the V3 wire record is 52. 28 survives only as the internal
  server-side `BinaryNodeData`, never on the wire. The stale "48 bytes/node" comment on
  `MessageType::BinaryPositions` was corrected in the same change (ADR-2057).
- **Duplicated flag derivation across three paths** — *Resolved — ADR-2060 (2026-09-05)*.
  The refactor this bullet asked for has landed: `derive_dispatch_feature_flags`
  (`src/models/force_channels.rs`) is the single shared helper and the sole dispatch
  authority. `execution.rs` calls it and assigns the result over `sim_params.feature_flags`
  before every execute, so the converter paths in `simulation_params.rs` are dead for
  dispatch and cannot diverge onto the device. The ADR-2029 test module
  `adr_2029_dispatch_authority` observes the word actually uploaded.
- **`ENABLE_TEMPORAL_COHERENCE` (bit 3) and `ENABLE_STRESS_MAJORIZATION` (bit 5)** are
  **reserved bits, not a divergence** (ADR-2060). They are declared but are not live GPU
  force channels — `derive_dispatch_feature_flags` never sets either, and stress
  layout itself was removed (ADR-2247). The bit positions are part of the
  frozen 212-byte ABI and are deliberately not reclaimed: doing so would be a wire-visible
  change for no benefit.
- **Analytics outputs are code-fixed but not output-validated** — *Partially resolved —
  ADR-2061 (2026-09-05)*. The conformance suite exists and ran:
  `crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs` asserts each kernel against
  `crates/visionclaw-analytics-oracle`. PageRank, DBSCAN and Louvain **pass** and are now
  output-verified (numbers in the trust table above). LOF's original 0.702 failure
  was reproduced and fixed on 2026-09-07; all four kernel tests pass without
  loosening the threshold. Production-scale latency and neighbourhoods exceeding
  the 32-entry tie buffer remain outside this fixture's acceptance scope.

- **Registry cannot toggle Constraints**: enablement is residency-owned. Any UI that
  exposes a "constraints on/off" switch through the force-channel registry is inert by
  design (`is_read_only`). **Working as intended** — ADR-2029; retained here as a caution
  to UI authors, not as a defect.
- **Frozen `physics-v2` layout engines** — *Resolved — ADR-2055 (2026-09-05)*. The
  five-engine `LayoutEngine` registry behind the `physics-v2` feature had stub `step()`
  bodies, was never in `default`, and was marked "must not be enabled in a shipped build",
  yet `layout_handler` advertised all six `LayoutMode` variants and silently coerced an
  unknown mode to `ForceDirected`. The stubs are removed and the handler now rejects an
  unknown mode instead of coercing it.

## Invariants (must not silently change)

1. `size_of::<SimParams>() == 212` on both sides; the two static assertions stay in
   lockstep. New fields append at the tail only.
2. `ENABLE_CONSTRAINTS` is set iff `num_constraints > 0` at physics-step time — never
   derived from user settings. The rule lives in `derive_dispatch_feature_flags`
   (`src/models/force_channels.rs`); `execution.rs` calls it and assigns the result
   (citation corrected by ADR-2060 — it previously pointed at `execution.rs:903-904`,
   which is no longer where the rule lives).
3. `derive_dispatch_feature_flags` is the single authority for the dispatched
   `feature_flags` word. It derives repulsion/spring/centering from the same
   `scalar > 0.0` rule and adds constraint residency and the runtime SSSP toggle; its
   result is written over `sim_params.feature_flags` before every execute, so any word
   built by a converter is discarded (ADR-2029, ADR-2060).
4. `Constraints` is the only read-only force channel; `apply()` never mutates its scalar
   or flag.
5. PTX is downgraded to `.version 9.0` before load; the fallback-PTX path exists for
   `nvcc`-less builds. A build-baked PTX artefact whose bytes no longer match the build's
   recorded tag must not load (ADR-2030).
6. Field order and `repr(C)` prefix are the wire contract for existing clients — do not
   reorder.
7. The force kernels' arities (`force_pass_kernel` 30, ADR-2143 I7; `force_pass_with_stability_kernel`
   29) and `c_params` (212 bytes) do not change for optional per-launch inputs: they travel in
   `__device__` globals bound with `get_global`: `g_constraint_index` (ADR-2173),
   `g_edge_rest_snapshot` (ADR-2169 item 8), `g_force_extras`, `g_force_settings` and `g_anneal_start`. A node's constraint list is ascending and holds each
   constraint once, so accumulation order, and the result, equals a walk over every constraint.
   `codescape_abi_tests` reads the built PTX and asserts the arities and `c_params[212]`.
8. Every device buffer whose length follows the node or edge count is declared once in
   `graph_sized_buffers!` (`src/utils/unified_gpu_compute/buffers.rs`); `new` and
   `resize_buffers` use the same allocator, and a growth replaces the whole set. Any other
   `DeviceBuffer` on the engine is listed in `FIXED_EXTENT` with the reason;
   `buffers::registry_tests` fails otherwise. Analytics paths check the buffers they index
   against the registered extent before launching (ADR-2191).
9. Results derived from a graph do not outlive it. Every CSR upload discards the SSSP
   distances; every graph change (any `resize_buffers` call, and any `initialize_graph` whose
   counts or CSR topology changed) also discards community labels, degree
   weights, the hold overlay's rest lengths and `SemanticGpu` until the actor re-uploads them
   (`invalidate_node_indexed_state`). The force kernels receive
   `d_sssp` only from `sssp_distances_for_force_pass` (current, available, at least
   `num_nodes` entries), otherwise null. The kernels carry no length for it, so this host
   check is the bound (ADR-2191).

## Change process

This is a living document. Any change to the `SimParams` layout, the feature-flag word,
the force-channel set, or a conversion path is an ABI change: update both struct
declarations, bump both size assertions if the size moves, update this doc's Current
State and Invariants, and bump `version`. Fixing a broken analytics kernel moves it out
of the Known-BROKEN list with a code citation. Cite legacy ADRs (e.g. legacy ADR-031,
ADR-098, ADR-141) as evidence only; live code is ground truth.

## Elastic hold-spring overlay — 2026-11-01 (ADR-2169 amendment)

While a node is held, and through the settle window, the force pass adds `spring_k * (dist - edge_rest_snapshot[i]) * edge_weight * spring_scale` per CSR edge entry on top of the stored attraction. This changes kernel parameters and a buffer, not `SimParams`:

- The rest lengths reach `force_pass_kernel` and `force_pass_with_stability_kernel` through the `__device__` global `g_edge_rest_snapshot` (`const float*`), not a parameter, so `force_pass_kernel` keeps its 30 parameters (ADR-2143 I7). Null is the overlay-off state, which is what every non-held step has; it is not a feature bit, so the 7-bit word and the ABI digest are untouched. The host writes the global only when the address changes (`bind_edge_rest`), and a resize unbinds it before the buffer is freed. Both kernels call the one `edge_spring_scale` device function for the stored attraction and the overlay term.
- `edge_rest_snapshot` is a `DeviceBuffer<f32>` of `allocated_edges` entries (`construction.rs`, re-allocated by `resize_buffers` in `memory.rs`; a CSR upload or resize invalidates it).
- `snapshot_edge_rest_kernel(pos_x, pos_y, pos_z, edge_row_offsets, edge_col_indices, edge_rest_snapshot, num_nodes)` writes each edge's current length, one thread per node, once per overlay activation (`hold_overlay.rs`).
- The integrator switch rides the existing `adaptive_speed` field: `execute_physics_step_with_bypass` sends 0 while the overlay is on, and the Verlet branch of `integrate_pass_kernel` clears `prev_force`.
- ADR-2169 item 9 changes no kernel signature and no byte of `SimParams`: the held-only gain multiplies `spring_k` and `max_force` on the host before upload, and the spring term (the non-null `g_edge_rest_snapshot`) is bound only while a node is held. The settle window runs the Verlet switch without springs, and every spring off-to-on transition re-takes the snapshot.

**Follow share (ADR-2169 item 11, proposed 2026-12-23).** `ForceExtras` gains two trailing fields, `hold_mask` (device pointer) and `hold_follow_share` (`float`), in the kernel, `types.rs` and the test harness. `hold_mask` is bound only while the hold springs run. In the pinned mask 0 is free, 1 an explicit pin and 2 (`HOLD_MASK_HELD`) a held node; the integrator still tests for non-zero. SimParams and the kernel parameters are unchanged.

## Layout and force closeout — 2026-09-04

ADR-2028/2029 now distinguish host layout parity, total-size guards and final dispatch authority. The extracted Rust/C++ declarations agree at all 53 offsets; a temporary dt/damping swap preserves size and passes the original assertion. No CUDA/device path ran. Require actual toolchain/module identity, drift-negative CI, coordinated consumer upgrades and actor-to-device constraint/SSSP transition receipts. See [estate simulation review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#simulation-layout-and-force-authority).

## PTX closeout — 2026-09-04

ADR-2030 is partial after six isolated build-phase cases distinguished missing/failed nvcc, nonempty/valid output and warning/actual version changes. Runtime loading separately selects and rewrites PTX; its structural substring check is not driver or required-symbol validation. Require selected-module hashes, host ABI agreement, native/stub identity and actual driver/kernel receipts. See [estate PTX review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#ptx-build-acceptance-and-loaded-artefact-identity). No full build or GPU execution ran in this pass.

## Remediation — 2026-09-05

One line per ADR from the Phase 2 remediation of the Phase 1 diagram findings (VC-10 … VC-18).

- **ADR-2053** — Direct point-to-point delivery is the authoritative mechanism for
  `SharedGPUContext`; the `GPUContextBus` is a supplementary broadcast. Delivery failures are
  no longer fire-and-forget: they are logged, recorded, and reported as `Degraded` health.
  Every GPU analytics actor has one residency (the supervisor's instance).
- **ADR-2054** — Deleted dead code: `StreamingPipeline`, `UpdateComponentEdges` and its
  handler, `VisualAnalyticsGPU`/`TSNode`/`TSEdge`, the `PushDirective`/`HeartbeatDirective`
  queueing, and the `#if 0` APSP kernel body. `ComputeAPSP` is retained as an explicit NFR-7
  refusal.
- **ADR-2055** — Retired the frozen `physics-v2` feature and the five-engine `LayoutEngine`
  registry (stub `step()` bodies, never shipped), plus `PhysicsGpuBuffers` and its acceptance
  tests. `set_layout_mode` now rejects an unknown mode instead of silently coercing it, and
  advertises only the five modes the live handler honours.
- **ADR-2056** — One span-parsed `.version` rewrite. The runtime PTX downgrade delegates to
  `ptx_policy::rewrite_ptx_version` instead of carrying its own substring implementation; it
  retains only the runtime driver-ISA probe, which the build-time constant cannot serve.
- **ADR-2059** — Removed the seven analytics feature flags that gated nothing; kept
  `ontology_validation` (a real gate) and `sssp_integration` (documented as display-only).
- **ADR-2060** — Corrected this document's citations and marked resolved divergence bullets
  as such. Bits 3 and 5 are re-described as reserved rather than as a divergence.
- **ADR-2061** *(accepted, partial)* — Per-kernel conformance tests against
  `crates/visionclaw-analytics-oracle` landed as
  `crates/visionclaw-gpu/tests/analytics_oracle_conformance.rs`, so the trust table above is a
  test result rather than an assertion: PageRank (max \|Δ\| 3.4e-11), DBSCAN (exact up to
  permutation) and Louvain (16/16 communities, Q deficit 0.0186) are TRUSTED, while LOF was
  recorded BROKEN at max \|Δ\| 0.702 against its 1e-3 bar (fixed and re-tested 2026-09-07) — root-caused to the
  query-vs-neighbour k-distance and tie-neighbourhood errors. The 2026-09-07 fix passes
  the unchanged 1e-3 bar at max delta 4.759e-7. All four governed fixtures now pass;
  the 32-neighbour/radius search limits and production latency qualification remain.

## Buffer lifecycle and SSSP — 2026-11-10 (ADR-2191, physics rework stage S1a)

- **What was wrong (reproduced on the GPU first).** Engines are built at 1000 x 1000 and resized on the first graph, but `resize_buffers` never reassigned `dist`, `current_frontier`, `next_frontier_flags`, `labels_current`, `labels_next`, `label_counts`, `label_mapping` or `rand_states`. SSSP panicked in cust's equal-length assert at every node count but 1000 and poisoned the shared engine mutex; label propagation wrote past `rand_states`; after SSSP at 1000 nodes and a growth, the force kernels read the retained distances out of bounds (compute-sanitizer memcheck). SSSP and the force pass share one engine (one `Arc<Mutex<UnifiedGPUCompute>>` for every actor), so SSSP distances do reach the force pass.
- **What holds now.** Invariants 8 and 9 above. `relaxation_step_kernel` records every improvement and queues only those below the bucket bound `B`; with `B = INFINITY` its behaviour is unchanged. `relabel_communities_kernel` maps a label `>= num_nodes` to -1. Neither signature changed; neither kernel is in the Codescape ABI.
- **SSSP spring adjustment default.** `ENABLE_SSSP_SPRING_ADJUST` is set only when `ssspEnabled` is stored true or the runtime toggle is on, and `ssspEnabled` now defaults to false (`SSSP_SPRING_ADJUST_DEFAULT`). SSSP uses the springs' stiffness `edge_weights` as path length until stage S3 separates them. In LinLog mode the bit has no effect on the force, because LinLog attraction has no rest length.
- **Evidence.** `scripts/gpu-physics-gate.sh` runs the lifecycle tests under memcheck (0 errors), the force-kernel harness (40 of 40, unchanged), the lib suite, the CI CPU crates, clippy, fmt and the ADR index check. Not covered: the actor message path end to end, a product build, a deployed server.
