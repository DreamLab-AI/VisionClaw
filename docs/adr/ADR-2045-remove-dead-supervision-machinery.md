---
id: ADR-2045
title: Remove the dead ActorLifecycleManager supervision machinery
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/actors/mod.rs, src/actors/graph_service_supervisor.rs, tests/orchestration_improvements_test.rs]
owner: jjohare
review_trigger: a new supervision requirement that GraphServiceSupervisor cannot express
repo: visionclaw
domain: BASELINE-architecture
---

# ADR-2045 — Remove the dead ActorLifecycleManager supervision machinery

## Context

Diagrams VC-02.4/2.5/2.6/2.7 flag two complete supervision mechanisms alongside the live
`GraphServiceSupervisor` (`src/actors/graph_service_supervisor.rs`), neither of which runs.
(A) generic `SupervisorActor` (`src/actors/supervisor.rs`): `SupervisorActor::new` called only
from its own `#[cfg(test)]` module; `InitiateGracefulShutdown` never sent in `src/`; its
`SupervisionStrategy::Escalate` arm (`:344-349`) only `warn!`s and returns — it has no parent
field, so escalation cannot happen by construction. (B) `ActorLifecycleManager`
(`src/actors/lifecycle.rs:17-207`) plus `initialize_actor_system`/`shutdown_actor_system` (`:280`,
`:285`), re-exported at `src/actors/mod.rs:102-103`, never called anywhere: a complete parallel
`PhysicsOrchestratorActor`/`SemanticProcessorActor` pair with its own `SupervisionStrategy` and
health monitor. Verification found a third fact the diagrams did not record: the live
`GraphServiceSupervisor` imports `ActorFailed` and the `SupervisorActor` type itself from
`src/actors/supervisor.rs` (`:44`, `:442`, `:805`, `:1427`) for its own (also-unwired) escalation
plumbing, which this task's "do not touch `graph_service_supervisor.rs`" restriction blocks from
being cut.

## Decision

Both mechanisms are dead and the decision is to remove both in full. `src/actors/lifecycle.rs` is
executed now: the file, its `pub mod lifecycle;` declaration and its `pub use lifecycle::{...}`
re-export block in `src/actors/mod.rs` are deleted outright (no stub, no shim), replaced with an
ADR-2045 comment in the house style (`src/handlers/mod.rs:44-53`). `src/actors/supervisor.rs`
is **not** deleted in this change: `graph_service_supervisor.rs` — explicitly out of this task's
scope — has a real, non-test compile-time dependency on `SupervisorActor` (as the type of its
`parent_supervisor` field and `SetParentSupervisor::parent`) and on `ActorFailed` (constructed and
sent at `:805` when `parent_supervisor` is `Some`). Per the verify-before-delete rule ("if any grep
shows a real caller outside a `#[cfg(test)]` block or outside the file itself, STOP and report it
instead of deleting"), this is exactly that case, so `supervisor.rs` is left in place pending a
follow-up that touches `graph_service_supervisor.rs` (owned by vc-core, not this task) to drop the
coupling. Note for that follow-up: `parent_supervisor` is set only by `SetParentSupervisor`, which
is never sent anywhere in `src/` either — the coupling is itself provably dead at runtime, just not
at compile time, so the eventual fix is to delete `parent_supervisor`, `SetParentSupervisor`, and
the `Escalate` branch that uses them from `graph_service_supervisor.rs`, at which point
`src/actors/supervisor.rs` becomes deletable outright.

## Consequences

- `ActorLifecycleManager`, `initialize_actor_system`, `shutdown_actor_system`, the `ACTOR_SYSTEM`
  static, and `lifecycle.rs`'s own `SupervisionStrategy`/`SupervisionDecision` pair no longer exist;
  any future actor-boot code must use `GraphServiceSupervisor`, the one real supervision path.
- ~~`src/actors/supervisor.rs` … remains in the tree … recorded as outstanding work.~~
  ~~Follow-on work: remove `parent_supervisor`/`SetParentSupervisor`/the dead `Escalate`
  branch from `graph_service_supervisor.rs`, then delete `src/actors/supervisor.rs` entirely
  and its `src/actors/mod.rs:88-90` re-export, closing this ADR's implementation to
  `complete`.~~ **Superseded 2026-09-05 — the follow-on work landed.** `346fff7af` deleted
  `src/actors/supervisor.rs` (`git diff --name-status` reports `D`), the `src/actors/mod.rs`
  re-export is gone (the block at `:107-116` now records the removal instead), and
  `graph_service_supervisor.rs` carries neither `parent_supervisor` nor `SetParentSupervisor`
  — its `Escalate` arm (`:795-806`, variant at `:294`) now states plainly that it is the top
  of the tree and logs-and-stops. `implementation_status` moves to `complete` on that basis.
- `crates/visionclaw-actors/src/supervisor.rs` is now the **only** home of `SupervisorActor`
  (`grep -rn "pub struct SupervisorActor" src/ crates/` → one hit, `:124`), and the crate is
  **not** unused: `src/actors/messages/{graph,ontology,agent,analytics,client}_messages.rs`
  each re-export from `visionclaw_actors::messages::*`, and
  `tests/orchestration_improvements_test.rs:278-280` was repointed to
  `visionclaw_actors::supervisor::{InitiateGracefulShutdown, RegisterActor,
  SupervisionStrategy, SupervisorActor}` when the root copy went. The earlier description of
  it as an "apparently-unused workspace crate" holding a "byte-identical duplicate" was wrong
  at the time and is doubly wrong now — it is the surviving canonical copy.

## Verification

Greps run on the uncommitted working tree at `verified_commit` above; must be re-run at the landing
commit.

```
$ grep -rn "SupervisorActor" src/ crates/ --include=*.rs
```
Hits in `src/`: `src/actors/mod.rs:89` (re-export), `src/actors/supervisor.rs` (definition, impls,
and 2 `SupervisorActor::new(...)` calls both inside `#[cfg(test)] mod tests` at `:500`, `:524`),
`src/actors/graph_service_supervisor.rs:44,442` (import and field-type use — the live-code
dependency that blocks deletion), `src/services/speech_voice_integration.rs:54,117` (a `warn!` log
string only, not a type/value use). `crates/visionclaw-actors/src/supervisor.rs` carries the same
shape (definition + 6 `::new()` calls, all inside `#[cfg(test)]`) — a separate, out-of-scope crate.

```
$ grep -rn "InitiateGracefulShutdown" src/ crates/ --include=*.rs
```
`src/actors/supervisor.rs:119` (definition), `:219,222` (its own `impl Handler`) — no sender
anywhere in `src/`. `crates/visionclaw-actors/src/supervisor.rs` mirrors this plus one send at
`:653`, inside `#[cfg(test)]`.

```
$ grep -rn "ActorLifecycleManager\|initialize_actor_system\|shutdown_actor_system" src/ crates/ --include=*.rs
```
Before deletion: all 7 hits confined to `src/actors/lifecycle.rs` itself and its re-export at
`src/actors/mod.rs:102-103`. No hits under `crates/`. After deletion: 0 hits anywhere.

```
$ grep -rn "actors::lifecycle\|use crate::actors::lifecycle" src/ crates/ --include=*.rs
```
0 hits before and after — nothing imported `lifecycle` by path; all consumption was via the
`src/actors/mod.rs` re-export, which is now removed.

```
$ grep -rn "ACTOR_SYSTEM|Phase5SupervisionStrategy" src/ crates/ --include=*.rs   # (orphan check)
```
Before deletion: confined to `lifecycle.rs` (definition/use) and `mod.rs:104` (re-export alias).
After deletion: 0 hits.

Orphan check for `SupervisionStrategy` (declared in both `supervisor.rs` and the now-deleted
`lifecycle.rs`): `grep -rn "SupervisionStrategy" src/ crates/ --include=*.rs` shows the
`supervisor.rs` copy is used only within `supervisor.rs` itself and its `mod.rs:89` re-export —
distinct from `graph_service_supervisor.rs`'s own unrelated `GraphSupervisionStrategy` enum
(`:288`) — so it was kept as part of the still-live `supervisor.rs` file, not removed standalone.

```
$ cargo check -p visionclaw-server --lib
```
Before this change: 0 errors, 17 warnings (the task brief's stated 4-error
`owl_extractor_service.rs` baseline had already been fixed by its owning lead before this
verification ran). After deleting `lifecycle.rs` and its `mod.rs` re-export: 0 errors, 17 warnings
— identical warning set, `Finished` dev profile both times. No new error or warning introduced.

Working-tree caveat: verification ran on the uncommitted working tree above `verified_commit` and
must be re-run at the landing commit.

```
$ node scripts/adr-index-gen.js docs/adr --check
```
Exits 0 (see repo CI log for this change).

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

The greps the Verification block above deferred to "the landing commit" have now
been run at that commit, and the outstanding work the Consequences recorded is
discharged — so this record moves from `partial` to `complete` and gains
`verified_paths`.

- **`src/actors/supervisor.rs` is gone.** `ls` → *No such file or directory*;
  `git diff --name-status b00c28a0d..HEAD -- src/actors` reports `D` for it and
  for `src/actors/lifecycle.rs`, deleted by `346fff7af`.
- **The re-export is gone.** `grep -n "pub mod supervisor\|pub use supervisor"
  src/actors/mod.rs` → no hit (the only `supervisor` match is the commented-out
  `// pub mod supervisor_voice;` at `:44`). The former `:88-90` re-export is
  replaced by the explanatory block at `:100-116`.
- **The last non-test coupling is gone.** `grep -n
  "parent_supervisor\|SetParentSupervisor\|Escalate"
  src/actors/graph_service_supervisor.rs` returns only the `Escalate` variant
  (`:294`), its handler (`:795-806`) and the comment at `:797-802` recording that
  `SetParentSupervisor` was never sent, so `parent_supervisor` was permanently
  `None`. No field, no message, no live escalation path.
- **`SupervisorActor` has exactly one definition.**
  `grep -rn "pub struct SupervisorActor" src/ crates/` →
  `crates/visionclaw-actors/src/supervisor.rs:124`. The type survived the
  deletion in the crate that owns the actor layer, which is the intended
  direction of travel under ADR-2005, not an orphan.
- **The test that used it was repointed, not deleted.**
  `tests/orchestration_improvements_test.rs:278-280` imports
  `visionclaw_actors::supervisor::{InitiateGracefulShutdown, RegisterActor,
  SupervisionStrategy, SupervisorActor}`, with the reason at `:276`. Landed in
  `b0bc275f6`.
- **The whole workspace builds, tests included.**
  `cargo check --workspace --all-targets` → **exit 0** (5m32s, warnings only).
  This is the check that matters for a deletion ADR: `cargo check -p
  visionclaw-server` alone does not compile test targets, so it cannot see a
  test that still references a deleted type.

## Re-verification — 2026-10-02 at c0906ed6e201dd09b3e9baab642c0b0b67adca88

`c0906ed6e` adds one forwarding handler to `graph_service_supervisor.rs` (`UpdateChainPayments` to `GraphStateActor`, the same shape as `UpdateBotsGraph`). It does not touch `parent_supervisor`, `SetParentSupervisor` or the `Escalate` branch, so the coupling this record leaves for follow-up is unchanged. The decision holds unchanged.

## Re-verification — 2026-10-07 (089f196d6)

`tests/orchestration_improvements_test.rs` was only updated for renamed broadcast-result fields (`congested_clients`, `closed_clients`). No supervision machinery returned. The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-actors/src/supervisor.rs`: a needless borrow and an unused test import removed; `src/actors/graph_service_supervisor.rs`: `UpdateSimulationParams` is boxed in the two message enums and unboxed when forwarded; auto-trigger scheduling passes the fn pointer directly; `src/actors/mod.rs`: `PhysicsState`'s field-wise `Default` becomes `#[derive(Default)]`; `tests/orchestration_improvements_test.rs`: `vec!` to array; `(0 + poll)` to `poll`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `crates/visionclaw-actors/src/supervisor.rs`: deletes the uncalled `should_restart` and the never-read `ActorState.session_id` / `RestartAttempt.supervisor_name` fields.
- `src/actors/graph_service_supervisor.rs`: deletes the uncalled `buffer_message` and the never-read `message_buffer_size`.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 at d38d430e6
`graph_service_supervisor.rs` gains live subscription wiring (`wire_force_compute_subscribers`, `SetGpuComputeAddress` to the client coordinator), exercised by a restart integration test. It reintroduces none of the removed lifecycle or parent-supervisor machinery; `src/actors/supervisor.rs` and `SetParentSupervisor` remain deleted (the follow-up this record anticipated is already done). Decision holds.

## Re-checked at b4a175412 (2026-10-19)

Governed diff `d38d430e6..b4a175412` adds only unrelated lines (`src/actors/mod.rs`: `agent_demo_director`/`position_stream` modules and a narrowed `physics_orchestrator_actor` re-export; `graph_service_supervisor.rs`: non-supervision edits; `tests/orchestration_improvements_test.rs`: one struct field). **Holds.** Source-read at HEAD: `src/actors/supervisor.rs` and `src/actors/lifecycle.rs` are absent; `ActorLifecycleManager`, `initialize_actor_system`, `shutdown_actor_system`, `ACTOR_SYSTEM`, `parent_supervisor` and `SetParentSupervisor` appear in `src/` and `crates/` only in removal comments (`src/actors/mod.rs:86-116`, `graph_service_supervisor.rs:846`); `SupervisorActor` has one definition, `crates/visionclaw-actors/src/supervisor.rs:122`; the `Escalate` variant is `graph_service_supervisor.rs:294` and its log-and-stop arm `:843-859`; the repointed test imports `visionclaw_actors::supervisor::{..}` at `tests/orchestration_improvements_test.rs:282-284`. Residual (not an ADR breach, outside its `src/`/`crates/` scope): `tests/actors/integration_tests.rs:9,346` still imports the deleted `visionclaw_server::actors::lifecycle`; `tests/actors/` has no root test target, so Cargo never compiles it, but it is a dead reference and should be deleted with its sibling `tests/actors/` copies.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` re-targets the `UpdateBotsGraph` and `GetBotsGraphData` forwarding in `graph_service_supervisor.rs`. It used to go to `GraphStateActor` and now goes to `AgentBeamActor` (the real-agent feed, ADR-2142 amendment). It also adds `SetAgentBeamAddr` and a mod export. It does not touch `parent_supervisor`, `SetParentSupervisor` or the `Escalate` branch, so the coupling this record leaves for follow-up is unchanged. The decision holds unchanged.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/actors/mod.rs` drops the `protected_settings_actor` module (dead: started, never addressed in production). No supervision machinery returns. **Decision unaffected.**

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff b5200feb4..b188b0397 -- src/actors/graph_service_supervisor.rs src/actors/mod.rs`. `mod.rs` gains `pub mod graph_readiness;`; the supervisor gains a `readiness` field, `with_readiness` and hands the gate to `GraphStateActor` at start. No removed supervision machinery returns (the `Escalate` branch and the deleted re-exports are not touched), and the follow-up this record records for the supervisor is neither advanced nor undone. Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `b188b0397`: `src/actors/mod.rs` loses the `event_coordination` module and re-export (CD-F1); `tests/orchestration_improvements_test.rs` loses the `event_bus_panic_isolation_tests` module (the EventBus it tested was deleted). The test's `supervisor_drain_tests` module is untouched but moved up by 93 lines, so the `:276-280` anchors above are now about `:183-190`. No supervision machinery returned. Re-run: `git diff b188b0397..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-21 (`54c63b4d7`)

Governed change in `7a5624582..54c63b4d7` (branch `fix/golden-thread-2026-12-20`, one state machine for an elevation case after an independent review; ADR-2233 note of the same date):

- `src/actors/mod.rs`: one module added (`case_application`); no supervision machinery is reintroduced.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `54c63b4d7..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `graph_service_supervisor.rs`: its one broadcast is declared for everyone, as before.

No supervision code came back. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `ed35652a5..fc5075037`:

- `src/actors/mod.rs`: comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Amendment — 2026-12-23 (the supervisor reports a lost child, and restarts nothing)

This record calls `GraphServiceSupervisor` the real supervision path. It could not detect a dead child: a 15 s timer
marked every child healthy whose address was stored, whether or not the actor was running. Nothing sent `RestartActor`,
`RestartAllActors`, `SupervisorMessage` or `GetSupervisorStatus`, and nothing filled the message buffer that a restart
would replay. A restart would also have been wrong as written: other parts of the server hold the graph state actor's
address, and a new client coordinator would have had no clients.

- The self-heartbeat is replaced by `Addr::connected()` on each child every 30 s. A loss is logged once and added to
  `AppState::degraded_reason`, so `/readyz` answers 503 and names the actor. **Operators:** an orchestrator that restarts
  on failed readiness will now restart the server after an actor dies; before, it kept serving without that actor.
- The restart, backoff, escalation, buffering and routing code, including the `Escalate` branch described above, is
  deleted as unreachable.
- `GraphServiceSupervisor::new` takes `AppState`'s `ClientCoordinatorActor`. It no longer starts one of its own to be
  replaced by `SetClientCoordinatorAddr`, which is deleted.

Automatic restart, if wanted, needs a design that republishes addresses, as `PhysicsSupervisor` does for
`ForceComputeActor`. Tests: `graph_service_supervisor::child_health_tests`.

The last copy of the generic `SupervisorActor`, in `crates/visionclaw-actors/src/supervisor.rs`, is deleted too. Only its
own tests and one drain test in `tests/orchestration_improvements_test.rs` used it.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth` are those of the amendment above. `crates/visionclaw-actors/src/supervisor.rs` is deleted, so it leaves `verified_paths`. **The decision holds:** `GraphServiceSupervisor` is the only supervisor outside the GPU tree.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `src/actors/graph_service_supervisor.rs`: `UpdateGraphData` and `AddNodesFromMetadata` tell clients of a change after it is applied, not before.
- `tests/orchestration_improvements_test.rs`: one new field in a `BroadcastResult` literal.

Supervision is untouched, and nothing brings `ActorLifecycleManager` back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/actors/graph_service_supervisor.rs`: it announces a graph change after the graph is replaced. `tests/orchestration_improvements_test.rs`: the field noted above. The supervisor still restarts nothing, and the removed machinery has not returned.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`0f46c4fe4`, a loaded graph is grouped once)

`graph_service_supervisor.rs` gains one scheduled community run per graph load, with at most five tries. No restart, backoff or supervision machinery returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`mod.rs` declares one new private module, `room_roster`. Nothing that was removed is back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`0c28f6cf4`, a silent source of agents)

`src/actors/mod.rs` no longer re-exports the status query of the Management API, which nobody sent. Nothing of the supervision machinery came back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`76a417af1`, The seventh bundle: agent figures and agent status)

The two merges leave what these records decide unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5425a9347`, an agent is ordered once)

A re-export and the error type in one test changed. No supervision came back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`b53b1db1d`, Restamp the decision records for the seventh bundle)

Steer says what it does.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

In `graph_service_supervisor.rs` one comment changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 6 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

19 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- src/actors/lifecycle.rs, its module declaration and re-exports are deleted, with an ADR-2045 comment in place (`src/actors/mod.rs:77-86`, `mod.rs:77-81`)
- GraphServiceSupervisor is the only supervisor outside the GPU tree, and future actor-boot code uses it (`src/actors/graph_service_supervisor.rs:316`, `main.rs`)
- Children are checked with Addr::connected() every 30 s in place of the self-heartbeat (`graph_service_supervisor.rs:314`)
- A loss is logged once and added to AppState::degraded_reason, so /readyz answers 503 and names the actor (`graph_service_supervisor.rs:552-557`, `app_state.rs:739-748`)
- Restart, backoff, escalation, buffering and routing code, including the Escalate branch, is deleted from this supervisor (`supervisor_messages.rs:86`)
- GraphServiceSupervisor::new takes AppState's ClientCoordinatorActor; SetClientCoordinatorAddr is deleted (`graph_service_supervisor.rs:370-373`, `app_state.rs:740-744`)

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors/graph_service_supervisor.rs` lost one forwarded message, `ComputeShortestPaths`. How children are checked, how a loss is reported and what the constructor takes are untouched. The clauses hold.

## After the review, 2026-12-26 at `f10325026`

`graph_service_supervisor.rs` gained one forwarding handler (`ReleaseHolder`, to the orchestrator, beside the one for `NodeInteractionMessage`). It does not restart, buffer or escalate anything, which is what this record removed. The clauses hold.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

`src/actors/mod.rs` gained one line, the module of the shared poll. Neither of the two mechanisms came back. The clauses hold.

## Re-verified 2026-12-25 (`103423c7e`, the sight of the elevation actor)

One module was added to the list. No supervision came back.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The actor module list has the elevation actor's view and otherwise main's; no supervisor came back.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/actors/mod.rs` declares one more module, `elevation_sight`, which holds no actor and no supervision. Nothing that was removed came back. The clauses hold.
