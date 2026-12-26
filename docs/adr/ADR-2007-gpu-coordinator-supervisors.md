---
id: ADR-2007
title: GPUManagerActor is a coordinator over four subsystem supervisors on a context bus
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: ef9e23e50d0fb86a6c6d6a8fdeeb9122676f09f6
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

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed changes since `eac011303`:** `src/actors/gpu/gpu_manager_actor.rs`
(+74) and `docs/GPU-wire-abi.md` (+148/-38). `src/actors/gpu/mod.rs` and
`src/actors/gpu/context_bus.rs` are **unchanged**.

**The four-supervisor topology is intact.** `src/actors/gpu/gpu_manager_actor.rs`
still spawns all four: `PhysicsSupervisor::new().start()` (`:91`),
`AnalyticsSupervisor::new().start()` (`:94`),
`GraphAnalyticsSupervisor::new().start()` (`:97`) and
`ResourceSupervisor::new().start()` (`:101`, spawned last and then configured
with the others' addresses via `SetSubsystemSupervisors`, imported at `:31`).
The coordinator holds the four `Addr<…>` at `:44-47`, and the module header
documents the split at `:8-11`. `src/actors/gpu/mod.rs:3` still carries the
"Phase 7: God Actor Decomposition" heading and `:33` the "Receives
SharedGPUContext via GPUContextBus broadcast" line. `context_bus.rs` still
defines `GPUContextBus` (`:66`) with `publish(&self, context:
Arc<SharedGPUContext>) -> usize` (`:92`) and `publish_with_device` (`:97`).

**The change strengthens this record rather than eroding it.** The +74 lines are
ADR-2053: `GPUManagerActor` gained a `Handler<SetNodeSSSP>` that forwards to
`GraphAnalyticsSupervisor`, plus a `forward_to_graph_analytics!` macro routing
the `/api/analytics/*` pathfinding messages to the supervised children. The
reason matters for this ADR's central claim: `src/app_state.rs` had been starting
a **second, standalone** `ShortestPathActor`/`ConnectedComponentsActor` pair
outside the supervisor tree, and because `ResourceSupervisor` distributes
`SharedGPUContext` only to registered subsystem supervisors, that pair never
received a context and always took the GPU-absent branch — every analytics
pathfinding route addressed a GPU-blind actor. Removing it means the coordinator
is now genuinely the sole entry point to the GPU subsystem, which is what this
record asserts. That bypass existed at the previous `verified_commit`; it does
not now.

**Consequences cross-reference still resolves.** `docs/GPU-wire-abi.md` grew, but
§"Analytics kernel trust status" is still present at `:158`, with Louvain FIXED
(`:164`), PageRank FIXED (`:166`), the outstanding output-validation caveat at
`:177` and the summary invariant at `:204`. The Consequences bullet's claim —
kernels code-fixed but not output-validated — is unchanged.

**Status stays `partial`:** failure isolation is still argued from topology, not
demonstrated by a runtime fault-injection run, and no GPU executed in this pass.

**Commands run:** `git diff --stat eac011303..HEAD -- <verified_paths>`;
`git diff` on `gpu_manager_actor.rs` (full patch read); `grep -n` over
`gpu_manager_actor.rs` for the four supervisor types, over `mod.rs` for
`Phase 7|GPUContextBus|SharedGPUContext`, over `context_bus.rs` for
`GPUContextBus|publish`, and over `docs/GPU-wire-abi.md` for the kernel-trust
section; `git diff` on `src/app_state.rs` for the removed standalone pair.

## Landing re-verification — 2026-09-06 (2cf222406)

Governed paths changed in the Wave 3 landing commit: docs/GPU-wire-abi.md: the kernel trust table became a measured per-kernel table (ADR-2061: PageRank, DBSCAN, Louvain trusted; LOF broken, cause localised); gpu_manager_actor.rs untouched. Decision unaffected; `verified_commit` moved to the landing commit. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.

## Landing re-verification — 2026-09-06 (c9734a524)

Governed paths changed in the doc-sync commit: docs/GPU-wire-abi.md — frontmatter `version`/`verified_commit` bump and changelog entry for the Remediation — 2026-09-05 section, plus narrative corrections; no code or citation this record depends on changed. `verified_commit` moved to the doc-sync commit.

## Source closeout verification — 2026-09-07

The governed ABI document now reports the corrected LOF fixture. Coordinator/supervisor source is unchanged by this commit; the existing coordinator ownership decision is unaffected by the analytics numerical fix.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/actors/gpu/context_bus.rs`: a `match` on `send` becomes `unwrap_or_default()` (0 when no receivers, as before); `src/actors/gpu/gpu_manager_actor.rs`: `Default` delegating to `new()` added. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`GPUManagerActor` still spawns the four supervisors (`gpu_manager_actor.rs:91-101`) and gains one forwarding handler, `Handler<SetPhysicsSettingsSource>` (`:716`), which hands the settings repository to the PhysicsSupervisor and logs at `error!` if the supervisors are unavailable. `gpu/mod.rs:52` registers `physics_restore`. Outside the governed paths, `physics_supervisor.rs` re-spawns through a `force_compute_factory` and calls `restore_saved_physics` after an AllForOne restart (`:212`, `:491`) and when the source first arrives (`:809`). The exponential backoff is unchanged (`:381-384`). Restart isolation therefore holds, and a restarted `ForceComputeActor` no longer runs on compiled-in defaults. Nit, not a breach: the new handler at `gpu_manager_actor.rs:716` sits under the doc comment written for `SetNodeSSSP`, and the one at `physics_supervisor.rs:803` sits under the `GetForceComputeActor` comment. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 at d38d430e6
`gpu_manager_actor.rs` forwards `SubscribeForceComputeReplaced` to the physics supervisor, which now notifies subscribers after every restart (graph re-sent, client acks re-targeted). Supervisor topology and backoff are unchanged. Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 registers one module, `display_projection`, in `src/actors/gpu/mod.rs`. No supervisor, coordinator or context-bus code changed. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at 67ba41c98
Merge of feat/tri-separation (ground-plane triangle layout, ADR-2135) with main's restart re-wiring (d38d430e6). Both sides' notes above apply unchanged; the merge combines independent hunks. Decision holds.

## Re-verification — 2026-10-07 at ebb9cd174
Doc-comment corrections only in `gpu_manager_actor.rs` and `physics_supervisor.rs`; supervisor topology and backoff unchanged. Decision holds.

## Amendment — 2026-10-19

Re-verified at `b4a175412`. The topology holds: `GPUManagerActor::spawn_supervisors` still starts the Physics, Analytics, GraphAnalytics and Resource supervisors (`src/actors/gpu/gpu_manager_actor.rs:88-123`) and registers the three subsystem supervisors with `ResourceSupervisor` through `SetSubsystemSupervisors` (`:105`). `ResourceSupervisor` sends `SetSharedGPUContext` directly and checks the send results (`resource_supervisor.rs:143-230`), then publishes on the bus as a supplementary broadcast (`:235-240`, `context_bus.rs:92-104`); every supervisor carries a restart policy with backoff (`resource_supervisor.rs:265-276`, `physics_supervisor.rs:57`, `:345`). `implementation_status: partial` stands for the reasons the closeout records: nothing has exercised crash or device recovery.

**Drift, now recorded.** Since `ebb9cd174` the physics subsystem lost a child and the doc maps still listed it: `SemanticForcesActor` was removed (ADR-2140), so `PhysicsSupervisor` now supervises `ForceComputeActor`, `StressMajorizationActor`, `ConstraintActor` and `OntologyConstraintActor` only (`physics_supervisor.rs:154-185`; `gpu/mod.rs` no longer registers the module). `GPUManagerActor` consequently dropped the `UpdateAdvancedParams`, `GetSemanticConfig` and `Configure{DAG,TypeClustering,Collision}` forwarders and gained `SetRelationshipTable` (`gpu_manager_actor.rs:995-1013`), and `GetHierarchyLevels` now answers with `actors::messages::HierarchyLevels`. The supervisor count (four) and the split are unchanged. Governing doc updated in the same change: `docs/BASELINE-architecture.md` ("GPU tree": child list, line anchors `:57`/`:146`/`app_state.rs:943`, and the context-delivery sentence, which claimed bus-only delivery and contradicted both this record and the code). Not fixed here: the ASCII diagram in `gpu/mod.rs:6-17` omits the removed actor correctly but its "Receives SharedGPUContext via GPUContextBus broadcast" line (`:32`) still overstates the bus; it should say "by direct message, with supplementary bus publication".

## Re-verification — 2026-10-31

`docs/GPU-wire-abi.md` (a governed path) gained additive text at 0.1.6 for the ADR-2029 GPU test and the ADR-2030
runtime PTX identity check. Nothing this decision rests on changed: the diff of that document was read and touches
only the PTX-loading paragraph, invariant 5 and the changelog. `verified_commit` bumped to the commit carrying that
edit. **Still holds.**

## Re-verification — 2026-10-31 (`2f8a74118`)

Governed-path delta since `f68ad414f`: `docs/GPU-wire-abi.md` wording only. The build-fallback sentence now says both a failure to launch `nvcc` and a non-zero exit reach the pre-compiled fallback (`ptx_policy::NvccOutcome::needs_fallback`), replacing stale `build.rs` line citations, and the ADR-2030 runtime-identity paragraph now states the check is inert in the runtime images. Nothing this record decides is changed; status axes unchanged. Re-run: `git diff f68ad414f..2f8a74118 -- docs/GPU-wire-abi.md`.

Re-verified at `d184e89fb` after ADR-2173 added a section and an invariant to `docs/GPU-wire-abi.md`: the four supervisors are still spawned in `gpu_manager_actor.rs`, `GPUContextBus` still defines `publish` in `context_bus.rs`, no file under `src/actors/gpu/` changed in that commit, and the doc's "Analytics kernel trust status" section this record cites is unchanged.

## Re-stamp — 2026-11-01 (ADR-2169 item 9, `phys/hold-springs`)

**Governed change:** `GPU-wire-abi.md` gains the elastic hold-spring overlay section and its item 9 note. The GPU supervisors, their messages and the coordinator are unchanged. Re-stamped from `37d1226b1` to `bfaf6e77c`. Re-run: `git diff --stat 531df5ef7 bfaf6e77c -- docs/GPU-wire-abi.md` → `1 file changed, 12 insertions(+), 1 deletion(-)`.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

Re-read against `docs/GPU-wire-abi.md` at this commit: the four supervisors are still spawned in `gpu_manager_actor.rs` (`ResourceSupervisor`, `PhysicsSupervisor`, `AnalyticsSupervisor`, `GraphAnalyticsSupervisor`), `GPUContextBus::publish` is still at `context_bus.rs:92`, and no file under `src/actors/gpu/` that this record cites changed. The doc gained the constraint-index section, the hold-overlay section and invariant 7; its "Analytics kernel trust status" section, which this record cites, is unchanged. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/actors/gpu/gpu_manager_actor.rs src/actors/gpu/mod.rs src/actors/gpu/context_bus.rs docs/GPU-wire-abi.md` → `1 file changed, 32 insertions(+), 1 deletion(-)`.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `gpu_manager_actor.rs` loses its `SetNodeSSSP` forward (the `node_sssp` map is removed). The coordinator/supervisor shape is unchanged. Not re-stamped: `docs/GPU-wire-abi.md` changed before this branch. **Decision unaffected.**

## Re-verification — 2026-11-10 (ADR-2191, `83b405941`)

**Decision unaffected.** Governed change: `docs/GPU-wire-abi.md` 0.1.9 (`3f6c5faeb`, `83b405941`) adds invariants 8 (one graph-sized buffer table) and 9 (SSSP results do not outlive their graph), an SSSP row in the kernel trust table, a buffer-lifecycle section, and corrects path 2 (it follows the stored `ssspEnabled`). The coordinator, supervisors and context bus this record governs are untouched; the per-kernel evidence cross-reference still resolves to "Analytics kernel trust status". One fact from that change bears on this record: every supervisor hands its actors the same `Arc<SharedGPUContext>`, so SSSP and the force pass share one engine (established by reading the context distribution; not executed through the actors). Checked by reading `git diff 809a859aa..83b405941 -- docs/GPU-wire-abi.md`; no test re-run for this stamp.

Re-stamped 2026-11-10 at `6b4caafdc`: the only change to the governed docs since the previous stamp is renumbering ADR-2190 to ADR-2191 (number collision with agentbox); checked with `git diff` of the governed paths, no content change, no test re-run.

Re-stamped 2026-11-10 at `fd7525907`: `docs/GPU-wire-abi.md` 0.1.10 widens invariant 9 and adds the SSSP `delta` policy to the trust-table row (ADR-2191 review round 1). This record's claims are unaffected; checked by reading the diff, no test re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/actors/gpu/gpu_manager_actor.rs` routes `SetOntologyConstraintPolicy` (which replaces `AdjustConstraintWeights`) to the physics supervisor exactly as before. The supervisor structure is unchanged. **Decision unaffected.** Checked by reading the diff.

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`gpu_manager_actor.rs` routes `SetOntologyConstraintPolicy` to the physics supervisor; this stamp is the merge of main (ADR-2191) with ADR-2192. The supervisor structure is unchanged. **Decision unaffected.**

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 01196ca74..b188b0397 -- src/actors/gpu/mod.rs` is one line, `pub mod edge_csr;` (`:48`), a pure CSR-builder module with no actor. The four supervisors, the context bus and the coordinator wiring this record describes are untouched, and the line anchors it cites (`:3`, `:8-11`) sit above the insertion. Decision holds.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `docs/GPU-wire-abi.md` no longer names embedded PTX copies, because there are none. The coordinator and its supervisors are unchanged. **The decision holds.**

## Re-verification — 2026-12-23 (`f6ab36f32`)

`docs/GPU-wire-abi.md`: the quoted comment on stress majorisation names `StressMajorizationActor` where it named the deleted `SemanticProcessorActor`. The coordinator and its supervisors are unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `docs/GPU-wire-abi.md` 0.1.11 and 0.1.12: one force body behind both kernels, the `g_force_extras` and `g_anneal_start` globals, the all-pairs repulsion path, and the staged outlier kernels. The coordinator and its supervisors are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

`docs/GPU-wire-abi.md` drops rows for deleted kernels. Supervisors and context sharing are unchanged; the shared context no longer carries a memory manager, which nothing allocated from.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`docs/GPU-wire-abi.md` gains a paragraph on the two new `ForceExtras` fields. Supervisors, context sharing and recovery are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

`StressMajorizationActor` was removed (ADR-2247), so `PhysicsSupervisor` now supervises `ForceComputeActor`, `ConstraintActor` and `OntologyConstraintActor`. The coordinator and its four supervisors are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

`mod.rs` gained the `saved_layout` module. The supervisors are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e7ffc80ad`, GPU wire ABI record)

Since the last stamp, `GPU-wire-abi.md` gained the changelog line, step name and source entry for the single-copy clean-up; nothing about the supervisors or their actors changed. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. No supervisor changed here.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`ca540a85d`, linear Louvain pass)

Community detection reads each link once and is otherwise unchanged (ADR-2061, amendment of 2026-12-24). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`35c228cfa`, community weights added up on the host)

The host adds up community weights between Louvain passes, in node order (ADR-2061). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b741917a7`, No height tells of a hidden page, and the order of the graph decides no level)

From the review. The level at height 0 comes from the public levels only. Cycles are opened by a walk in the
order of the node ids, which no hidden page changes. Publishing or withdrawing a page, a new maturity and a
changed relation of a link give the running layout the graph again. The warning about levels that do not fit
comes only when the bounds act. The measurement runs off, on, on, off.
GET /api/semantic-forces/hierarchy-levels derives the levels for every caller from one snapshot of what they
see; GetHierarchyLevels through three actors is gone (ADR-2238 says where to read it).
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 6 clauses hold, 0 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

12 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- Each supervisor isolates its own failures

**Holds**

- GPUManagerActor is a lightweight coordinator that spawns four supervisors: Resource, Physics, Analytics, GraphAnalytics (`src/actors/gpu/gpu_manager_actor.rs`, `src/app_state.rs:831`)
- ResourceSupervisor distributes SharedGPUContext by direct messages to registered supervisors, with additional GPUContextBus publication (`src/actors/gpu/gpu_resource_actor.rs:494`, `gpu_manager_actor.rs:577-603`)
- Each supervisor restarts with exponential backoff (`physics_supervisor.rs:331-346`, `analytics_supervisor.rs:261-276`)
- Each supervisor reports health independently (`physics_supervisor.rs:527`, `analytics_supervisor.rs:368`)
- Shared context ownership and recovery still couple subsystem behaviour (`resource_supervisor.rs`)
- Restart policies are organised per supervisor (`physics_supervisor.rs:139`, `analytics_supervisor.rs:104`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors/gpu/gpu_manager_actor.rs` lost two delegations whose messages nobody sent (`ApplyOntologyConstraints`, `UploadConstraintsToGPU`). It still spawns the same four supervisors and registers them for the shared context: read again, those clauses hold.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors/gpu/gpu_manager_actor.rs` lost one delegation, `ComputeShortestPaths`, which nothing sent to it. It still spawns the same four supervisors and hands on the shared context. Those clauses were read again and hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

The physics supervisor now runs `ForceComputeActor` and `OntologyConstraintActor`; `ConstraintActor` is gone, because the only message that reached it was one it refused. The coordinator, its four supervisors, the restart of all physics actors together and the hand-over of the context are unchanged. The physics health counts the actors that exist; it said five and ran three.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`mod.rs` loses one helper module (`domain_charge`), the governing document gains the global `g_force_settings`. The coordinators and their supervision are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/actors/gpu/mod.rs` loses the module `domain_charge`, and `docs/GPU-wire-abi.md` describes the new global `g_force_settings`. The manager, its four supervisors and the hand-over of the shared context did not change. That each supervisor isolates its own failures still cannot be judged from the source. The other clauses hold.

## Re-verified, 2026-12-26 at `ef9e23e50`

Of the cited files only `docs/GPU-wire-abi.md` changed: it now says that a GPU build stops when `nvcc` cannot compile a linked file. No actor changed. What the previous section says still stands.
