---
id: ADR-2054
title: Delete the dead GPU, analytics and WebSocket code paths
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 977f325bdc3817c3881bae6a5da020f89a5fe8ac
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
Each deletion site carries a one-line `REMOVED (ADR-2054):` comment recording what was there
and why it went, so the next reader does not rediscover the same absence as a gap.

Two things are deliberately **kept**, and the distinction is the substance of this decision:

The `ComputeAPSP` handler is retained even though its kernel is gone. It returns an explicit
NFR-7 refusal naming the O(n²) memory reason. An endpoint that refuses clearly is not dead
code — deleting it would turn a documented, intelligible error into a 404 and lose the
explanation.

The `ComputeShortestPaths` and `ComputeConnectedComponents` handlers on `GPUManagerActor` and
`GraphAnalyticsSupervisor` are retained. Phase 1 assessed them as unreachable, and in the
tree as found they were — but ADR-2053 makes them the live entry point for the
`/pathfinding/*` routes once those are retargeted off the standalone actors. Deleting code
that is about to become load-bearing was caught during implementation and reversed.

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

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:** in `src/handlers/socket_flow_handler/`, `mod.rs` registers `session_relay`, and `types.rs` adds the relay throttles, a one-shot unauthenticated-relay flag and `serverTime` on the pong. In `actor_messages.rs`, `SetClientId` now forwards an upgrade-time pubkey to the coordinator. **Decision unaffected.** No code removed by ADR-2054 comes back, and every `REMOVED (ADR-2054):` marker is intact (grep). The new fields are read on the live relay path, with unit and probe-actor tests. Verified with `cargo check --lib --tests` and the 11 relay/coordinator tests.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/gpu/mod.rs`: the deprecated, unused `dynamic_buffer_manager` module deleted; `src/handlers/socket_flow_handler/actor_messages.rs`: the V3 encoder call passes `NodeClassIds::default()` for the five empty class sets; `src/handlers/socket_flow_handler/types.rs`: the never-called change-detection method, its two maps and deadband fields deleted; `get_client_id`'s identical branches merged; `tests/gpu_safety_tests.rs`: a never-read accumulator and index loops tidied. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/handlers/socket_flow_handler/mod.rs`: stops re-exporting the deleted `PreReadSocketSettings`.
- `src/handlers/socket_flow_handler/types.rs`: deletes `PreReadSocketSettings` and eight never-read rate/motion fields; `dev_bypass_ok` is now compiled only in dev/`dev-auth` builds, matching its only reader.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`socket_flow_handler/actor_messages.rs` gains `Handler<CloseClientSession>` (`:101`), the coordinator's stall-eviction close. `mod.rs` registers `heartbeat` and `transport` and records inbound liveness (`:35`). `types.rs` adds the `heartbeat` and `transport` fields and replaces the fixed 5 s ping (which counted its own ping as liveness) with a configured `Heartbeat` that closes after `heartbeatTimeout` of inbound silence. All of this is new live code, not resurrected dead code. Every `REMOVED (ADR-2054)` marker is still in place (`mod.rs:17`, `actor_messages.rs:262`, `types.rs:184`, `:482`). The per-socket `run_later` re-subscribe loop removed from `position_updates.rs` is deleted outright, not stubbed, as this record requires. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-checked at b4a175412 (2026-10-19)

Governed diff `6e89f6adb..b4a175412` touches `src/gpu/mod.rs`, `socket_flow_handler/{mod,actor_messages,types}.rs`; none re-adds a removed item. **Holds.** Source-read at HEAD: `src/gpu/streaming_pipeline.rs` absent; no `StreamingPipeline`, `UpdateComponentEdges` (outside comments), `VisualAnalyticsGPU`, `VisualAnalyticsEngine`, `TSNode`, `TSEdge`, `PushDirective`, `queue_directive`, `pending_directives` or `apsp_module` in `src/`, `crates/` or `tests/`; `send_pong` is never called (only the trait default and comments), the live path answers pings with `ctx.pong` (`socket_flow_handler/mod.rs:37-40`). `REMOVED (ADR-2054)` markers now at `connected_components_actor.rs:276`, `socket_flow_handler/mod.rs:16`, `actor_messages.rs:174`, `types.rs:139` and `:373`, `gpu/mod.rs:33`, `utils/unified_gpu_compute/construction.rs:321`, `tests/gpu_safety_tests.rs:9`, `:337`, `:410`. Retained by design and still present: `Handler<ComputeAPSP>` NFR-7 refusal (`shortest_path_actor.rs:348`), `ComputeShortestPaths`/`ComputeConnectedComponents` on `GPUManagerActor` (`gpu_manager_actor.rs:804`, `:827`) and `GraphAnalyticsSupervisor` (`:552`, `:611`), now the entry for `handlers/api_handler/analytics/pathfinding.rs:278`. `gpu_landmark_apsp.cu` keeps only the explanatory comment (`#if 0` at `:19` is prose). The `HeartbeatDirective` enum and `WebSocketHeartbeat::get_pending_directives` default remain in `utils/websocket_heartbeat.rs:17,40` as inert trait surface, which this record did not claim to delete. No build or test run for this note.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `aba13edc5`: `src/handlers/socket_flow_handler/types.rs` (`dc7fd3858`, `5d1d841a1`, `ab05ee9d6`, the visibility sweep). The `/wss` `initialGraphLoad` replaces its inline `is_visible` closure with the shared `visible_subgraph` scrub (`:505-509`), and the state-sync counts come from `graph_access::visible_counts` (`:210`). No removed item comes back. `grep -rn "REMOVED (ADR-2054)" src/ crates/` still finds every recorded site; the two in this file are now `types.rs:158` (`queue_directive`, cited `:219`) and `:313` (`get_pending_directives` and `pending_directives`, cited `:603`). No `queue_directive` or `pending_directives` definition exists. **Decision unaffected.** Re-run: `git diff aba13edc5..7bd25427e -- <verified_paths>`. Checked by reading that diff and the grep; no test was re-run for this stamp.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 7bd25427e..b188b0397 -- src/handlers/socket_flow_handler/types.rs`). The diff adds 39 lines at `:196`, the boot-readiness wait in the initial-graph sync (`graph_loading` / `graph_load_failed` frames), and removes nothing. Nothing ADR-2054 deleted has come back: `queue_directive`, `get_pending_directives` and the `pending_directives` field appear in `types.rs` only inside the two `REMOVED (ADR-2054)` markers (grep). **Anchor correction:** the Verification section cites those markers at `types.rs:219` and `:603`; they are now at `:158` and `:352` (earlier removals in the file moved them before this change, which sits below `:196` and shifts only what follows it). The `mod.rs`, `actor_messages.rs`, `connected_components_actor.rs` and `gpu/mod.rs` sites were not re-located in this pass. Decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- Socket handlers (`b4b9f7dbe`, register VCX-01): every `/wss` carrier (signed subprotocol, bearer token, dev-only `?token=`, the `authenticate` frame) now extracts a credential and calls one shared check, `ws_auth::verify`, which also resolves the caller's role from the role store as REST does. Drag frames need `WriteGraph`; pin and unpin need `WriteGraph` and the power-user flag, as `/api/physics/nodes/pin`. A Viewer can no longer drag or pin over the socket. The dev-only paths (`dev-session-token`, `VISIONCLAW_DEV_MODE`, `ALLOW_INSECURE_DEFAULTS`) are unchanged and still behind `cfg(any(debug_assertions, feature = "dev-auth"))`; the duplicate dev `?token=` read after the upgrade is removed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `91313d934..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. Socket handlers: a session now also carries what it may be sent of a restricted broadcast, computed from its server-side access level (ADR-2136). Authentication itself is unchanged.

Nothing this record deleted has come back. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/handlers/socket_flow_handler/types.rs` (`33aeaec2a`): two fields of the socket actor are added. Nothing this record removed returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/handlers/socket_flow_handler/types.rs`: the connection records whether its identity came from the development token, and whether the client was told that its drag is refused.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/handlers/socket_flow_handler/mod.rs` makes `ws_upgrade` public. Nothing deleted under this record returns. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`socket_flow_handler/types.rs` gains one field, where a sign-in by frame is recorded so that the socket ends with it. Nothing this record governs is touched. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/handlers/socket_flow_handler/mod.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/handlers/socket_flow_handler/types.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `src/handlers/socket_flow_handler/actor_messages.rs`: `SendToClientBinary` drops an empty frame, which the coordinator uses to see whether a session's mailbox drains. Nothing this record deleted has come back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

More dead GPU code goes the same way: `src/gpu/mod.rs` drops `memory_manager` and `conversion_utils`. The `ComputeAPSP` handler still refuses under NFR-7. The breadcrumb for new deletions is ADR-2238, with the commit to mine, instead of a `REMOVED` comment at each site.

**The decision holds**, with ADR-2238 as the place to look. Checked by reading the diff.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`mod.rs` declares `desk_seat`; `types.rs` gains one field for it and gives the seat up when the socket stops. Nothing that was removed is back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`46d704421`, Groups stay steady from run to run)

Decisions are plain functions now and drags are tested against the engine; no decision changed.

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a1e524607`, Steady decisions)

The settings file and tests; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

10 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- One deletion, `apsp_module`, has no breadcrumb. (VC-RECORDS-WORDING)
- The path routes send `ComputeSSP`; nothing sends `ComputeShortestPaths` to the two GPU handlers this record keeps. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- StreamingPipeline, UpdateComponentEdges and cached_edges, VisualAnalyticsGPU/Engine, TSNode/TSEdge are deleted (`src/gpu/streaming_pipeline.rs`, `src/gpu/mod.rs:27`)
- PushDirective and directive queueing are deleted (`src/utils/websocket_heartbeat.rs:17`, `tests/orchestration_improvements_test.rs`)
- approximate_apsp_kernel and UnifiedGPUCompute::apsp_module are deleted (`gpu_landmark_apsp.cu`)
- Dead code is deleted, not stubbed, gated or left with a future-use comment (`src/actors/gpu/connected_components_actor.rs:213-226`)
- The ComputeAPSP handler is retained and returns an explicit NFR-7 refusal naming the O(n^2) reason (`src/actors/gpu/shortest_path_actor.rs:284-301`)
- ComputeShortestPaths and ComputeConnectedComponents handlers are retained on GPUManagerActor and GraphAnalyticsSupervisor (`src/actors/gpu/gpu_manager_actor.rs:759`, `src/actors/gpu/graph_analytics_supervisor.rs:514`)
- ADR-2053 makes ComputeConnectedComponents the live entry for the /pathfinding routes (`pathfinding.rs:413`, `gpu_routes.rs`)

## One route for shortest paths, 2026-12-26 at `977f325bd`

The second point under **Differs** is settled: the two handlers of `ComputeShortestPaths` that this record kept had no sender and are gone, with the route that used the same message elsewhere (ADR-2238). `ComputeConnectedComponents` stays, as the live entry of its route.
