---
title: RenderStore and GPU Force-Channel Registry
description: Developer reference for the XR-client RenderStore (ADR-137 render offload + runtime quality dials) and the GPU force-channel registry with pinned-node mask (ADR-138)
category: reference
tags: [xr, render, gpu, physics, force-channels, pinned-nodes, adr-137, adr-138]
updated-date: 2026-08-31
---

# RenderStore and GPU Force-Channel Registry

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Reference](README.md)

This reference covers two subsystems across the XR client and CUDA physics engine:

- **RenderStore** — the GDScript→Rust render-offload and per-frame MultiMesh packing path ([ADR-2034](../adr/ADR-2034-renderstore-instance-math-stride-16.md), [ADR-137](../archive/adr/ADR-137-xr-render-offload-and-runtime-quality-dials.md)).
- **The GPU force-channel registry** and **three-state `HoldRegistry` / `pinned_mask`** ([ADR-2028](../adr/ADR-2028-simparams-212-byte-abi.md), [ADR-2029](../adr/ADR-2029-force-channel-flag-derivation.md), [ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)).

Every structural claim below cites `file:symbol` (line numbers are indicative and
drift with edits). Where a common assumption is wrong, it is flagged inline.

---

## 1. RenderStore (ADR-137)

### 1.1 Where it lives — and where it does *not*

**RenderStore is a pure-Rust struct in the native XR client, not a frontend
store.** It is defined at `xr-client/rust/src/render_store.rs:475`
(`struct RenderStore`) and has no Godot dependencies; it is exposed to the Godot
rig through `BinaryProtocolClient` in `xr-client/rust/src/binary_protocol.rs`.

There is **no** `RenderStore` symbol anywhere under `client/src` (the desktop
React/R3F web client). The desktop client's zustand stores — `settingsStore.ts`,
`websocketStore.ts`, `timelineStore.ts`, `transientBeamStore.ts`,
`workerErrorStore.ts`, etc. — are unrelated; none of them is a render/quality
store. If you are looking for the offload path, you are looking in the XR client
(`xr-client/rust/`).

The offload is specifically a **GDScript→Rust** move within the XR client, per
ADR-137 §1: the per-frame position hunt and MultiMesh instance packing that used
to run as GDScript hot loops (which collapsed past ~3k nodes) now run in Rust.
There is no separate server-side render-offload subsystem; the server only feeds
positions over the Protocol V5 wrapper (see §1.5).

### 1.2 What the store holds

`RenderStore` (`render_store.rs:475`) holds node/render state keyed by KG node id.
The load-bearing fields:

- **Topology + kinematics:** `id_index: HashMap<u32, usize>`, `ids: Vec<u32>`,
  `targets: Vec<[f32; 3]>`, `positions: Vec<[f32; 3]>` (targets are the received
  positions; `positions` are the eased/tweened render positions).
- **Visual tells:** `centrality: Vec<f32>` + `centrality_max: f32`,
  `color: Vec<[f32; 4]>`.
- **Draw subset:** `drawn: HashSet<u32>` — the node subset packed by the last
  `build_node_buffer`; the edge builder filters against it so edges to
  undrawn nodes are skipped. `render_ids` / `render_positions` cache the packed
  order.
- **Fold ladder (ADR-141 fold feature):** `fold_hidden: HashSet<u32>`,
  `fold_remap: HashMap<u32,u32>`, `fold_badge: HashMap<u32,u32>`; the raw plan
  (`raw_fold_hidden` / `raw_fold_members` / `raw_fold_reps: Vec<u32>`); and
  fold/unfold animation state (`folding: HashMap<u32,u32>`, `unfolding:
  HashSet<u32>`).
- **Query + styling:** `query_vars: HashMap<u32,u8>` (visual query builder
  variable bindings), `edge_styles: HashMap<(u32,u32),u8>`, `node_kind:
  HashMap<u32,u8>` with `type_hidden: [bool; 4]`, `degree: HashMap<u32,u32>`.
- **Agent swarm (ADR-140):** `agent_registry: HashMap<u32, AgentRec>`,
  `agent_actions_total: u64`.

Ingest is via `render_store.rs:1806` `upsert(...)` (positions, community,
anomaly, centrality).

### 1.3 The offload path — per-frame math

- `render_store.rs:1853` `hunt(&mut self, ease, grab_id, grab_pos)` and `render_store.rs:1863` `hunt_grabs(...)` — the per-frame position lerp toward `targets` with single and dual-hand optimistic grab tracking ([ADR-2172](../adr/ADR-2172-a-node-is-grabbed-with-either-hand-in-any-visionclaw-volume.md)).
- `render_store.rs:1964` `build_node_buffer(...)` and `render_store.rs:2436` `build_node_buffer_lod(...)` — stride-16 MultiMesh instance packing honouring caller-supplied LOD draw lists, highlight mask, and fold animations.
- Companion packers: `build_edge_buffer` (`:2121`), `build_edge_buffer_lod` (`:2469`), `build_beam_buffer` (`:2216`, agent work beams), `build_plane_node_buffer` (`:2255`), `build_plane_edge_buffer` (`:2288`, stratified/semantic planes).

### 1.4 Quality dials and LOD — where they actually are

**RenderStore does not hold quality-dial fields.** There is no `quality`,
`render_scale`, `msaa`, or `foveation` field on the struct. The "runtime quality
dials" of ADR-137 are realised elsewhere:

- **LOD is caller-supplied per frame.** The draw budget is the `ids` list passed
  into `build_node_buffer` / `build_beam_buffer`; the store honours it verbatim
  (plus the fold-animation promotion above).
- **Instance budgets live on the Godot side.** `graph_scene.gd::
  _recompute_instance_budgets` (`xr-client/scripts/graph_scene.gd`) derives
  node/edge draw budgets from the received topology, replacing the old
  hardcoded 640/3000 quality gates (ADR-137 §2).
- **Initial-load quality is a settings dial.** `initialNodeLimit` on
  `/api/settings/physics` replaces the compiled-in `DEFAULT_INITIAL_NODE_LIMIT`
  (ADR-137 §3). The WebSocket receive cap is raised to 256 MiB so a full-graph
  initial load is not truncated mid-frame.
- **Instance sizing dials** are the `scale_comp`, `size_lo`, `size_hi` scalars
  passed into `build_node_buffer` (`render_store.rs:1964`).

### 1.5 Protocol V5

The client decodes the V5 position wrapper `[0x05][u64 broadcast_seq][V3
records]` in `binary_protocol.rs`; the wrapper is documented in
[`binary-protocol.md`](binary-protocol.md). RenderStore consumes the decoded V3
records via `upsert`.

---

## 2. GPU force-channel registry (ADR-138)

### 2.1 What it is — a mapping/view layer, not an array-backed registry

The registry is a **bounded enum that maps named channels onto the existing flat
`SimParams` scalars** — the module doc in `src/models/force_channels.rs` calls it
the "Named force-channel registry (PHASE 3, mapping layer)". It does **not**
change the **212-byte** `repr(C)` `SimParams` layout ([ADR-2028](../adr/ADR-2028-simparams-212-byte-abi.md)), the CUDA kernels, or the
`/api/settings/physics` wire. Turning `SimParams` into an actual array of
`{enabled, strength}` channels is deferred; only the bodies of `state`/`apply` change when it lands.

### 2.2 Structure (`src/models/force_channels.rs`)

- `force_channels.rs:52` `pub enum ForceChannel` — 10 variants: `Repulsion,
  Separation, Spring, Centering, Gravity, ClusterCohesion, Constraints,
  DagRadialBias, Annealing, Boundary`.
- `force_channels.rs:83` `pub struct ForceChannelState { pub enabled: bool, pub
  strength: f32 }` — the per-channel view.
- `force_channels.rs:95` `pub const ALL: [ForceChannel; 10]` — the enumerable
  registry / stable order.
- `force_channels.rs:111` `pub const fn key(self) -> &'static str` — stable
  lowercase channel key (`"repulsion"`, `"clusterCohesion"`, …); channel identity.
- `force_channels.rs:129` `pub const fn feature_flag(self) -> Option<u32>` — maps
  flag-gated channels (`Repulsion`/`Spring`/`Centering`/`Constraints`) to their
  `FeatureFlags` bit; the rest are gated by `strength > 0`.
- `force_channels.rs:150` `pub fn state(self, p: &SimParams) -> ForceChannelState`
  — read the channel's on/off + strength out of the flat struct.
- `force_channels.rs:170` `fn strength_of(self, p: &SimParams) -> f32` — which
  scalar backs each channel (e.g. `Repulsion→repel_k`, `Spring→spring_k`,
  `Boundary→viewport_bounds`).
- `force_channels.rs:184` `pub fn apply(self, p: &mut SimParams, s:
  ForceChannelState)` — write-back mutator; zeroes the scalar when disabled and
  sets/clears the flag bit.
- `force_channels.rs:211` `pub const fn is_read_only(self)` — only `Constraints`
  is read-only (residency-driven; the registry cannot toggle it).
- `force_channels.rs:233` `pub fn snapshot(p: &SimParams) -> [(ForceChannel,
  ForceChannelState); 10]` — full-registry snapshot.

Forces are keyed by the enum variant / `key()` and mapped onto the flat
`SimParams` scalars — there is no array-of-channels struct yet.

---

## 3. Three-state pinned & held mask (`HoldRegistry`, ADR-2169)

Dragged holds and explicit pins keep a node at its host-supplied position while still exerting repulsion and spring forces on neighbours. Under [ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md), the mask distinguishes **three** states rather than two: `0` = free, `1` = explicit persistent pin (`nodePin` / `nodeUnpin`), and **`2` (`HOLD_MASK_HELD`)** = actively held during a drag.

### 3.1 GPU buffer and application

- **Buffer:** `src/utils/unified_gpu_compute/construction.rs:72` `pub pinned_mask: DeviceBuffer<i32>` — declared in the `graph_sized_buffers!` table (`buffers.rs`, [ADR-2191](../adr/ADR-2191-graph-sized-gpu-buffers-are-declared-once-and-sssp-spring-adjust-is-off-by-default.md)).
- **Upload:** `src/utils/unified_gpu_compute/memory.rs:182` `pub fn upload_pinned_mask(&mut self, flags: &[i32]) -> Result<()>`.
- **Kernel application:** `src/utils/unified_gpu_compute/execution.rs:1084` passes `pinned_mask` to `integrate_pass_kernel` (`crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:1169`), where any non-zero slot (`1` or `2`) copies `pos_in → pos_out`, zeroes velocity and `prev_force_*`, and skips integration. `g_force_extras.hold_mask` also exposes state `2` to `write_node_force` so elastic hold springs and `hold_follow_share` (`0.3`) apply to neighbours of held nodes.

### 3.2 Hold & pin lifecycle (`src/actors/gpu/hold_registry.rs`, `force_compute_actor.rs`)

- `src/actors/gpu/hold_registry.rs` (`HoldRegistry`) owns both transient **holds** (keyed by connection `holder: u64`, max 2 per client, first-holder-wins, 5 s GPU expiry backstop) and persistent **explicit pins** (keyed by page identity `metadataId` and remapped across topology reloads via `HoldRegistry::renumber`).
- `force_compute_actor.rs` (`:308`, `:1051-1058`, `:1191`) builds the `0`/`1`/`2` mask whenever `pinned_mask_dirty` is set and uploads it via `unified.upload_pinned_mask(&flags)`.
- On hold release, `HoldRegistry` drops state `2` back to `0` (or `1` if explicitly pinned) and registers the released node with `Homing` so the rest-when-settled judge waits for it to come home before pausing.

---

## 4. How the two subsystems relate

The force-channel registry adds a `DagRadialBias` channel and the pinned-node
mask on the **server GPU layout** side (ADR-138). Their output — positions plus a
pinned bitmask — is what the XR client's `RenderStore` receives over Protocol V5
and renders (ADR-137). ADR-139 (immersive interaction) and ADR-140 (agent-swarm
visualisation) both build on the `RenderStore` draw path; ADR-141 (constrained
layout) both consumes the force-channel mapping layer and pressures it toward the
deferred array-backed step 2.

## 5. Related ADRs

- [ADR-137](../archive/adr/ADR-137-xr-render-offload-and-runtime-quality-dials.md) — render offload, runtime quality dials, full-3D-default layout, Protocol V5.
- [ADR-138](../archive/adr/ADR-138-gpu-force-channel-registry.md) — force-channel registry (mapping layer now, array-backed later) and the pinned-node mask.
- [ADR-139](../archive/adr/ADR-139-immersive-interaction-adoption-programme.md), [ADR-140](../archive/adr/ADR-140-xr-agent-swarm-visualisation.md), [ADR-141](../archive/adr/ADR-141-constrained-layout-engine-programme.md) — the consumers.
- [`binary-protocol.md`](binary-protocol.md) — the V5 position wrapper.
