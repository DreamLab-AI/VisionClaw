---
id: ADR-2007
title: GPUManagerActor is a coordinator over four subsystem supervisors on a context bus
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d1fc671fd1aecefbed5b110c0397f83950ad1d1c
verified_paths: [src/actors/gpu/gpu_manager_actor.rs, src/actors/gpu/mod.rs, src/actors/gpu/context_bus.rs, docs/GPU-wire-abi.md]
owner: jjohare
review_trigger: a new GPU subsystem that does not fit the four-supervisor split, or a change to SharedGPUContext distribution
repo: visionclaw
domain: BASELINE-architecture
lineage: "No dedicated legacy ADR; distils the in-code 'Phase 7: God Actor Decomposition' refactor, promoted into the BASELINE actor-topology map."
---

# ADR-2007 — GPUManagerActor is a coordinator over four subsystem supervisors on a context bus

## Context

The GPU subsystem was a single God Actor: one failure took down force
computation, analytics and graph analytics together, and every actor held a
central GPU handle. Failures did not isolate and restart policy was uniform.
Lineage: the in-code "Phase 7: God Actor Decomposition" refactor, promoted here
into the BASELINE actor-topology map (no separate legacy ADR number).

## Decision

`GPUManagerActor` is a lightweight coordinator that spawns four subsystem
supervisors — **Resource, Physics, Analytics, GraphAnalytics** — each isolating
its own failures with exponential-backoff restart and reporting health
independently. `SharedGPUContext` is distributed by ResourceSupervisor through direct messages
to registered supervisors, with additional GPUContextBus publication. Shared
context ownership and recovery still couple subsystem behaviour.

## Consequences

- Restart policies are organised per supervisor. Isolation from shared-context
  failure requires runtime evidence; it is not guaranteed by topology alone.
- The analytics kernels the AnalyticsSupervisor carries are code-fixed but not
  all output-validated — legacy ADR-031's "known-broken" list is stale in the
  good direction (Louvain D1 fix, PageRank D8 fix; Landmark-APSP remains
  compile-quarantined). Per-kernel evidence: `docs/GPU-wire-abi.md`
  §"Analytics kernel trust status". Residual work is output validation
  (benchmarks), not disablement; the topology is sound independent of any
  kernel's output quality.
- One more indirection layer (bus + supervisors) to trace for a GPU call versus
  the old single actor.

## Verification

`src/actors/gpu/gpu_manager_actor.rs` spawns `ResourceSupervisor`,
`PhysicsSupervisor`, `AnalyticsSupervisor` and `GraphAnalyticsSupervisor`.
`src/actors/gpu/mod.rs` documents the "Phase 7: God Actor Decomposition"
topology and the `SharedGPUContext via GPUContextBus broadcast` distribution.
`src/actors/gpu/context_bus.rs` defines `GPUContextBus` with `publish(...)` over
`Arc<SharedGPUContext>`. Verified at `e0f8cd896`.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with GPU/actor/operations maintainers. Implementation is partial against broadcast-only context distribution and guaranteed isolation; historical live activation is retained. The manager creates four supervisors and registers their addresses with ResourceSupervisor. That supervisor sends context directly, then publishes to the bus. Several send results are discarded before pending graph data is cleared. Physics restarts its sibling group around shared state; address replacement alone does not prove termination or clean device recovery.

**Acceptance condition:** Bind context/graph generations to acknowledged child readiness; reconcile failed sends and late/restarted subscribers. Inject child/supervisor/mailbox/device failures and verify termination, current-state recovery, bounded backoff and the declared isolation boundary. Reopen on context ownership, restart policy or new subsystems. See [supervision review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#gpu-supervision-and-context-delivery) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/crate-supervision-snapshot.json). No actor crash or GPU recovery was exercised.

## Source closeout verification — 2026-09-07

The governed ABI document now reports the corrected LOF fixture. Coordinator/supervisor source is unchanged by this commit; the existing coordinator ownership decision is unaffected by the analytics numerical fix.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Amendment — 2026-10-19

Re-verified at `b4a175412`. The topology holds: `GPUManagerActor::spawn_supervisors` still starts the Physics, Analytics, GraphAnalytics and Resource supervisors (`src/actors/gpu/gpu_manager_actor.rs:88-123`) and registers the three subsystem supervisors with `ResourceSupervisor` through `SetSubsystemSupervisors` (`:105`). `ResourceSupervisor` sends `SetSharedGPUContext` directly and checks the send results (`resource_supervisor.rs:143-230`), then publishes on the bus as a supplementary broadcast (`:235-240`, `context_bus.rs:92-104`); every supervisor carries a restart policy with backoff (`resource_supervisor.rs:265-276`, `physics_supervisor.rs:57`, `:345`). `implementation_status: partial` stands for the reasons the closeout records: nothing has exercised crash or device recovery.

**Drift, now recorded.** Since `ebb9cd174` the physics subsystem lost a child and the doc maps still listed it: `SemanticForcesActor` was removed (ADR-2140), so `PhysicsSupervisor` now supervises `ForceComputeActor`, `StressMajorizationActor`, `ConstraintActor` and `OntologyConstraintActor` only (`physics_supervisor.rs:154-185`; `gpu/mod.rs` no longer registers the module). `GPUManagerActor` consequently dropped the `UpdateAdvancedParams`, `GetSemanticConfig` and `Configure{DAG,TypeClustering,Collision}` forwarders and gained `SetRelationshipTable` (`gpu_manager_actor.rs:995-1013`), and `GetHierarchyLevels` now answers with `actors::messages::HierarchyLevels`. The supervisor count (four) and the split are unchanged. Governing doc updated in the same change: `docs/BASELINE-architecture.md` ("GPU tree": child list, line anchors `:57`/`:146`/`app_state.rs:943`, and the context-delivery sentence, which claimed bus-only delivery and contradicted both this record and the code). Not fixed here: the ASCII diagram in `gpu/mod.rs:6-17` omits the removed actor correctly but its "Receives SharedGPUContext via GPUContextBus broadcast" line (`:32`) still overstates the bus; it should say "by direct message, with supplementary bus publication".

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `GPU-wire-abi.md` gains the elastic hold-spring overlay section and its item 9 note. The GPU supervisors, their messages and the coordinator are unchanged. Re-stamped from `37d1226b1` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- docs/GPU-wire-abi.md` → `1 file changed, 12 insertions(+), 1 deletion(-)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

Re-read against `docs/GPU-wire-abi.md` at this commit: the four supervisors are still spawned in `gpu_manager_actor.rs` (`ResourceSupervisor`, `PhysicsSupervisor`, `AnalyticsSupervisor`, `GraphAnalyticsSupervisor`), `GPUContextBus::publish` is still at `context_bus.rs:92`, and no file under `src/actors/gpu/` that this record cites changed. The doc gained the constraint-index section, the hold-overlay section and invariant 7; its "Analytics kernel trust status" section, which this record cites, is unchanged. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/actors/gpu/gpu_manager_actor.rs src/actors/gpu/mod.rs src/actors/gpu/context_bus.rs docs/GPU-wire-abi.md` → `1 file changed, 32 insertions(+), 1 deletion(-)`.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `gpu_manager_actor.rs` loses its `SetNodeSSSP` forward (the `node_sssp` map is removed). The coordinator/supervisor shape is unchanged. Not re-stamped: `docs/GPU-wire-abi.md` changed before this branch. **Decision unaffected.**

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Holds as far as the source can show.** 6 clauses hold, 0 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Not shown**

- Each supervisor isolates its own failures

**Holds**

- GPUManagerActor is a lightweight coordinator that spawns four supervisors: Resource, Physics, Analytics, GraphAnalytics (`src/actors/gpu/gpu_manager_actor.rs`, `src/app_state.rs:831`)
- ResourceSupervisor distributes SharedGPUContext by direct messages to registered supervisors, with additional GPUContextBus publication (`src/actors/gpu/gpu_resource_actor.rs:494`, `gpu_manager_actor.rs:577-603`)
- Each supervisor restarts with exponential backoff (`physics_supervisor.rs:331-346`, `analytics_supervisor.rs:261-276`)
- Each supervisor reports health independently (`physics_supervisor.rs:527`, `analytics_supervisor.rs:368`)
- Shared context ownership and recovery still couple subsystem behaviour (`resource_supervisor.rs`)
- Restart policies are organised per supervisor (`physics_supervisor.rs:139`, `analytics_supervisor.rs:104`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** `src/actors/gpu/gpu_manager_actor.rs` lost two delegations whose messages nobody sent (`ApplyOntologyConstraints`, `UploadConstraintsToGPU`). It still spawns the same four supervisors and registers them for the shared context: read again, those clauses hold.
- **`977f325bd`, one route for shortest paths.** `src/actors/gpu/gpu_manager_actor.rs` lost one delegation, `ComputeShortestPaths`, which nothing sent to it. It still spawns the same four supervisors and hands on the shared context. Those clauses were read again and hold.
- **`d244bb982`, one writer for the constraints on the card.** The physics supervisor now runs `ForceComputeActor` and `OntologyConstraintActor`; `ConstraintActor` is gone, because the only message that reached it was one it refused. The coordinator, its four supervisors, the restart of all physics actors together and the hand-over of the context are unchanged. The physics health counts the actors that exist; it said five and ran three.
- **`d40acfde3`.** `src/actors/gpu/mod.rs` loses the module `domain_charge`, and `docs/GPU-wire-abi.md` describes the new global `g_force_settings`. The manager, its four supervisors and the hand-over of the shared context did not change. That each supervisor isolates its own failures still cannot be judged from the source. The other clauses hold.
- **`ef9e23e50`, a GPU build stops when nvcc fails.** Of the cited files only `docs/GPU-wire-abi.md` changed: it now says that a GPU build stops when `nvcc` cannot compile a linked file. No actor changed. What the lines above say still stands.
- **`7e3f4b48e`, no fallback kernels (read on 2026-12-28).** `docs/GPU-wire-abi.md` alone changed among the cited files: a GPU build no longer falls back to pre-compiled PTX, the production image loads what its own build compiled, and the compute mask is gone from the list of graph-sized results. No clause about the coordinator or its four supervisors rests on those lines. What was read earlier stands.
- **`d1fc671fd`, notes from an external review (read on 2026-12-28).** `docs/GPU-wire-abi.md` alone changed among the cited files (0.1.14 to 0.1.15): the sentence on `layout_mode` lists eight discriminants, and an open item says that no kernel reads the field. No clause about the coordinator or its four supervisors rests on those lines. Only that diff was read, not every clause again.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-09-05, `b0bc275f6`.** The +74 lines are ADR-2053: `GPUManagerActor` gained a `Handler<SetNodeSSSP>` that forwards to `GraphAnalyticsSupervisor`, plus a `forward_to_graph_analytics!` macro routing the `/api/analytics/*` pathfinding messages to the supervised children. The reason matters for this ADR's central claim: `src/app_state.rs` had been starting a **second, standalone** `ShortestPathActor`/`ConnectedComponentsActor` pair outside the supervisor tree, and because `ResourceSupervisor` distributes `SharedGPUContext` only to registered subsystem supervisors, that pair never received a context and always took the GPU-absent branch — every analytics pathfinding route addressed a GPU-blind actor. Removing it means the coordinator is now genuinely the sole entry point to the GPU subsystem, which is what this record asserts. That bypass existed at the previous `verified_commit`; it does not now. **Status stays `partial`:** failure isolation is still argued from topology, not demonstrated by a runtime fault-injection run, and no GPU executed in this pass.
- **2026-09-06, `2cf222406`.** Governed paths changed in the Wave 3 landing commit: docs/GPU-wire-abi.md: the kernel trust table became a measured per-kernel table (ADR-2061: PageRank, DBSCAN, Louvain trusted; LOF broken, cause localised); gpu_manager_actor.rs untouched. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.
- **2026-11-10, `83b405941`.** One fact from that change bears on this record: every supervisor hands its actors the same `Arc<SharedGPUContext>`, so SSSP and the force pass share one engine (established by reading the context distribution; not executed through the actors).
- **2026-12-23, `6581f3852`.** `StressMajorizationActor` was removed (ADR-2247), so `PhysicsSupervisor` now supervises `ForceComputeActor`, `ConstraintActor` and `OntologyConstraintActor`. The coordinator and its four supervisors are unchanged.

**Earlier wording.** This entry replaced 37 sections on 2026-12-26; 13 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2007-gpu-coordinator-supervisors.md`; a pointer elsewhere in this record to a re-verification means that text.
