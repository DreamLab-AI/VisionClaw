---
id: ADR-2045
title: Remove the dead ActorLifecycleManager supervision machinery
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [src/actors/mod.rs, src/actors/graph_service_supervisor.rs, tests/orchestration_improvements_test.rs]
owner: jjohare
review_trigger: a new supervision requirement that GraphServiceSupervisor cannot express
repo: visionclaw
domain: BASELINE-architecture
---

# ADR-2045 — Remove the dead ActorLifecycleManager supervision machinery

## External review note, 2026-12-28

The [reconciliation](../reference/external-review-2026-12-28.md) confirms, from source at
`80f844877`, what the amendment of 2026-12-23 decided: a child that stops is reported, `/readyz`
answers 503 and nothing restarts it. That amendment tells operators that an orchestrator which
restarts on failed readiness will restart the server. The repository's own compose file does not
do so: the development service's healthcheck asks `/api/health`, which answers 200 whenever the
process is up (`docker-compose.unified.yml:243`, `src/handlers/api_handler/mod.rs:30-37`), and the
production service asks `/readyz` (`:335`) with nothing that restarts an unhealthy container.
The review's suggestion, to restart or re-wire the child, is not adopted; leaving the process on
a lost child so that the restart policy acts is the smaller alternative, and the choice is the
owner's. Recorded in [BASELINE-architecture](../BASELINE-architecture.md). Nothing was run for
this note.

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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 6 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- src/actors/lifecycle.rs, its module declaration and re-exports are deleted, with an ADR-2045 comment in place (`src/actors/mod.rs:77-86`, `mod.rs:77-81`)
- GraphServiceSupervisor is the only supervisor outside the GPU tree, and future actor-boot code uses it (`src/actors/graph_service_supervisor.rs:316`, `main.rs`)
- Children are checked with Addr::connected() every 30 s in place of the self-heartbeat (`graph_service_supervisor.rs:314`)
- A loss is logged once and added to AppState::degraded_reason, so /readyz answers 503 and names the actor (`graph_service_supervisor.rs:552-557`, `app_state.rs:739-748`)
- Restart, backoff, escalation, buffering and routing code, including the Escalate branch, is deleted from this supervisor (`supervisor_messages.rs:86`)
- GraphServiceSupervisor::new takes AppState's ClientCoordinatorActor; SetClientCoordinatorAddr is deleted (`graph_service_supervisor.rs:370-373`, `app_state.rs:740-744`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`977f325bd`, one route for shortest paths.** `src/actors/graph_service_supervisor.rs` lost one forwarded message, `ComputeShortestPaths`. How children are checked, how a loss is reported and what the constructor takes are untouched. The clauses hold.
- **`f10325026`, after the review.** `graph_service_supervisor.rs` gained one forwarding handler (`ReleaseHolder`, to the orchestrator, beside the one for `NodeInteractionMessage`). It does not restart, buffer or escalate anything, which is what this record removed. The clauses hold.
- **`3014b05ef`, one poll, and two points of the vault review.** `src/actors/mod.rs` gained one line, the module of the shared poll. Neither of the two mechanisms came back. The clauses hold.
- **`d40acfde3`.** `src/actors/mod.rs` declares one more module, `elevation_sight`, which holds no actor and no supervision. Nothing that was removed came back. The clauses hold.
- **`7e3f4b48e`, outlier parameters and dead messages (2026-12-28).** `graph_service_supervisor.rs` asks for the automatic outlier pass without a radius and leaves the components' iteration limit to the engine; `src/actors/mod.rs` drops the re-export of an unused message. Neither removed mechanism came back and no restart or buffering code was added. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `2a820b9ce`.** Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth` are those of the amendment above. `crates/visionclaw-actors/src/supervisor.rs` is deleted, so it leaves `verified_paths`. **The decision holds:** `GraphServiceSupervisor` is the only supervisor outside the GPU tree.

**Earlier wording.** This entry replaced 38 sections on 2026-12-26; 21 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2045-remove-dead-supervision-machinery.md`; a pointer elsewhere in this record to a re-verification means that text.
