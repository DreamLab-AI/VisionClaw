---
id: ADR-2054
title: Delete the dead GPU, analytics and WebSocket code paths
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [src/gpu/mod.rs, src/actors/gpu/connected_components_actor.rs, src/handlers/socket_flow_handler/mod.rs, src/handlers/socket_flow_handler/actor_messages.rs, src/handlers/socket_flow_handler/types.rs, tests/gpu_safety_tests.rs]
owner: jjohare
review_trigger: Any reintroduction of a message type, module or kernel with no caller at merge time
repo: visionclaw
---

# ADR-2054 — Delete the dead GPU, analytics and WebSocket code paths

## Context

The Phase 1 diagram sweep verified reachability for every actor, message and module in the
GPU and wire domain, and found several that could not execute. Dead code in this subsystem is
worse than clutter: it appears in the supervision diagrams, it is cited by governing docs, and
it makes a reader believe a capability exists. Each item below was confirmed unreachable by
grep before deletion, not merely assumed.

- `StreamingPipeline` (`src/gpu/streaming_pipeline.rs`): exported from `gpu/mod.rs`, never
  instantiated anywhere (VC-13).
- `UpdateComponentEdges`: zero senders tree-wide — only the type definition, its re-export and
  the handler existed. It was the sole writer of `ConnectedComponentsActor::cached_edges`, so
  the CPU fallback that reads that field could only ever return all-singleton components
  (VC-15.8).
- `VisualAnalyticsGPU`, `VisualAnalyticsEngine`, `TSNode`, `TSEdge`: re-exported from
  `gpu/mod.rs`, no caller of `new()` anywhere in `src` (VC-15.12).
- `PushDirective` / `HeartbeatDirective` queueing (ADR-031 item 4): directives were queued into
  `pending_directives`, but `send_pong` / `get_pending_directives` were never called on the live
  ping/pong path — dead on arrival (VC-13.5).
- The `approximate_apsp_kernel` body in `gpu_landmark_apsp.cu`: `#if 0`-guarded and explicitly
  labelled "quarantined (NFR-7)" (VC-15.6).
- `UnifiedGPUCompute::apsp_module`: declared, built from PTX at construction and stored, with
  **zero read sites** — no kernel was ever resolved from it. Found while removing the kernel
  above, not by the Phase 1 sweep.

## Decision

Dead code is deleted, not stubbed, not feature-gated, not left with a "future use" comment.
Deletion sites carry a one-line `REMOVED (ADR-2054):` comment recording what was there
and why it went, so the next reader does not rediscover the same absence as a gap. The
`apsp_module` field has no such comment; this record and ADR-2238 are its breadcrumb.

Two things are deliberately **kept**, and the distinction is the substance of this decision:

The `ComputeAPSP` handler is retained even though its kernel is gone. It returns an explicit
NFR-7 refusal naming the O(n²) memory reason. An endpoint that refuses clearly is not dead
code — deleting it would turn a documented, intelligible error into a 404 and lose the
explanation.

The `ComputeConnectedComponents` handlers on `GPUManagerActor` and
`GraphAnalyticsSupervisor` are retained. Phase 1 assessed them as unreachable, and in the
tree as found they were — but ADR-2053 makes them the live entry point for its
`/pathfinding/*` route. Their `ComputeShortestPaths` twins were retained for the same reason,
never got a sender (the path routes send `ComputeSSP`), and were deleted at `977f325bd`
(ADR-2238).

## Consequences

`ConnectedComponentsActor`'s CPU fallback no longer has a `cached_edges` source. That is
correct rather than a regression: with `UpdateComponentEdges` having no senders, the fallback
was already guaranteed to produce all-singleton components, so it was returning a confidently
wrong answer. ADR-2053's wiring of the GPU path is what makes connected components work.

Removing `StreamingPipeline` narrows `gpu/mod.rs`'s public surface. Nothing consumed it, so no
consumer breaks; if a streaming pipeline is wanted later it should be designed against the
current broadcast path (which, per BROADCAST-001, is a full-snapshot rate-limiter and
visibility cull, not a delta stream) rather than resurrected from this code.

The APSP `.ptx` artefacts are **retained**: the same module also carries
`select_landmarks_kernel` and `stress_majorization_barneshut_kernel`, so it is not an artefact
for the removed kernel alone.

Removing the `apsp_module` load deletes a startup PTX parse and, more importantly, an error
path that logged "GPU DEGRADED: GPU APSP is DISABLED for this process" — alarming operators
about the loss of a capability NFR-7 forbids permanently and that no code could have used. The
`apsp_ptx` parameter is retained in the constructor signature and explicitly ignored, so
callers keep their shape and a future APSP revival has an obvious seam.

## Verification

`grep -rn "REMOVED (ADR-2054)" src/ crates/` — six deletion sites, each with a recorded reason:
`connected_components_actor.rs:276` (`Handler<UpdateComponentEdges>`),
`socket_flow_handler/mod.rs:14` and `actor_messages.rs:230` (`PushDirective` + handler),
`socket_flow_handler/types.rs:219` (`queue_directive`) and `:603`
(`get_pending_directives` + the `pending_directives` field),
`gpu/mod.rs:34` (`TSNode`, `TSEdge`, `VisualAnalyticsGPU`, `VisualAnalyticsEngine`).

`ls src/gpu/streaming_pipeline.rs` — absent.
`grep -rn "UpdateComponentEdges" src/ --include=*.rs` — only the removal comments remain.
`grep -rn "#if 0" crates/visionclaw-gpu/src/cuda_sources/gpu_landmark_apsp.cu` — the guarded
kernel body is gone; only the explanatory header comment remains.

Each item was re-grepped for senders/callers immediately before deletion rather than trusting
the Phase 1 assessment — which is how the `ComputeShortestPaths` reversal above was caught.

`cargo check -p visionclaw-server` — **exit 0, zero errors**, with every Phase 2 change in the
tree. (An earlier run in this phase was blocked by concurrent breakage in three files owned by
other leads; those were fixed by their owners and the check was re-run clean.)

Verification ran on the uncommitted working tree above the recorded SHA; `verified_paths` is
empty for that reason.

## Verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**The `complete` status above was premature, and the reason is instructive.**
The Verification block's greps were scoped to `src/` and `crates/`, and its build
evidence was `cargo check -p visionclaw-server` — which compiles the library and
binary but **not** the test targets. The deletions therefore left three root-crate
test targets uncompilable, and nothing in this record's own verification could
have detected it.

Concretely, at the recorded `b00c28a0d` and still at `bed6b617d`,
`tests/gpu_safety_tests.rs` opened with
`use visionclaw_server::gpu::streaming_pipeline::{…}` (`:9`) and imported
`TSEdge, TSNode, … VisualAnalyticsGPU` (`:13`) — every one of them deleted by this
ADR — and exercised `TSNode::new()` at `:525`, `:538`, `:543`, `:548`. A dead type
has no callers *in `src/`* precisely because its remaining callers are tests; the
grep that proves the deletion is safe is the same grep that hides the breakage.

**Now closed at `b0bc275f6`** (*fix(tests): make the sprint build with
--all-targets; cargo fmt the workspace*), which trimmed
`tests/gpu_safety_tests.rs` by 199 lines: the import block and the
`TSNode`/`TSEdge` cases were removed with `REMOVED (ADR-2054)` markers matching
the convention used in `src/` (`:9-10`, `:337-339`, `:410-411`), and
`test_render_data_validation` was reparented into a module renamed to match what
it actually exercises (`RenderData`, `:347`). The marker set is now consistent
across both trees:
`grep -rn "REMOVED (ADR-2054)" src/ crates/ tests/` → the six original `src/`
sites plus a seventh in `src/utils/unified_gpu_compute/construction.rs` (the APSP
module load) and three in `tests/gpu_safety_tests.rs`.

**The build evidence for this record is now `cargo check --workspace
--all-targets` → exit 0** (5m32s at this commit, warnings only). That command,
not `cargo check -p <crate>`, is the standing requirement for any ADR whose
implementation is a deletion: the `review_trigger` above ("any reintroduction of
a message type, module or kernel with no caller at merge time") is only
answerable if test targets are compiled too.

`verified_paths` is populated for the first time — the record was
`verified_paths: []` because the original verification ran on an uncommitted
tree. It now names the deletion sites and, deliberately,
`tests/gpu_safety_tests.rs`, so that a future change re-coupling a test to a
deleted type re-stales this record instead of passing silently.

`implementation_status` stays `complete`: the deletions themselves were correct
and are unchanged — what was incomplete was the *verification*, which is what
this section repairs.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 7bd25427e..b188b0397 -- src/handlers/socket_flow_handler/types.rs`). The diff adds 39 lines at `:196`, the boot-readiness wait in the initial-graph sync (`graph_loading` / `graph_load_failed` frames), and removes nothing. Nothing ADR-2054 deleted has come back: `queue_directive`, `get_pending_directives` and the `pending_directives` field appear in `types.rs` only inside the two `REMOVED (ADR-2054)` markers (grep). **Anchor correction:** the Verification section cites those markers at `types.rs:219` and `:603`; they are now at `:158` and `:352` (earlier removals in the file moved them before this change, which sits below `:196` and shifts only what follows it). The `mod.rs`, `actor_messages.rs`, `connected_components_actor.rs` and `gpu/mod.rs` sites were not re-located in this pass. Decision holds.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 7 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- One deletion, `apsp_module`, has no breadcrumb. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- The path routes send `ComputeSSP`; nothing sends `ComputeShortestPaths` to the two GPU handlers this record keeps. (VC-RECORDS-WORDING) *(Settled at `977f325bd`; see "Read since".)* **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- StreamingPipeline, UpdateComponentEdges and cached_edges, VisualAnalyticsGPU/Engine, TSNode/TSEdge are deleted (`src/gpu/streaming_pipeline.rs`, `src/gpu/mod.rs:27`)
- PushDirective and directive queueing are deleted (`src/utils/websocket_heartbeat.rs:17`, `tests/orchestration_improvements_test.rs`)
- approximate_apsp_kernel and UnifiedGPUCompute::apsp_module are deleted (`gpu_landmark_apsp.cu`)
- Dead code is deleted, not stubbed, gated or left with a future-use comment (`src/actors/gpu/connected_components_actor.rs:213-226`)
- The ComputeAPSP handler is retained and returns an explicit NFR-7 refusal naming the O(n^2) reason (`src/actors/gpu/shortest_path_actor.rs:284-301`)
- ComputeShortestPaths and ComputeConnectedComponents handlers are retained on GPUManagerActor and GraphAnalyticsSupervisor (`src/actors/gpu/gpu_manager_actor.rs:759`, `src/actors/gpu/graph_analytics_supervisor.rs:514`)
- ADR-2053 makes ComputeConnectedComponents the live entry for the /pathfinding routes (`pathfinding.rs:413`, `gpu_routes.rs`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`977f325bd`, one route for shortest paths.** The second point under **Differs** is settled: the two handlers of `ComputeShortestPaths` that this record kept had no sender and are gone, with the route that used the same message elsewhere (ADR-2238). `ComputeConnectedComponents` stays, as the live entry of its route.
- **`7e3f4b48e`, components sweeps, release on disconnect, one test (2026-12-28).** `connected_components_actor.rs` reports the sweeps the kernel ran, the socket handler releases held nodes through its new engine queue, and `tests/gpu_safety_tests.rs` drops a test that only simulated a fallback compile. Nothing this record deleted came back and both retained handlers it names for components are unaffected. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** The `HeartbeatDirective` enum and `WebSocketHeartbeat::get_pending_directives` default remain in `utils/websocket_heartbeat.rs:17,40` as inert trait surface, which this record did not claim to delete.
- **2026-12-23, `1eb37f599`.** More dead GPU code goes the same way: `src/gpu/mod.rs` drops `memory_manager` and `conversion_utils`. The `ComputeAPSP` handler still refuses under NFR-7. The breadcrumb for new deletions is ADR-2238, with the commit to mine, instead of a `REMOVED` comment at each site. **The decision holds**, with ADR-2238 as the place to look.

**Earlier wording.** This entry replaced 23 sections on 2026-12-26; 10 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2054-remove-dead-gpu-and-analytics-code.md`; a pointer elsewhere in this record to a re-verification means that text.
