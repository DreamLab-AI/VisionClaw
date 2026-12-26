---
id: ADR-2244
title: A loaded graph is grouped into communities once, without anyone asking
date: 2026-12-23
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: f1032502623923b655384f7221a1e837a63c88ce
verified_paths: [src/actors/graph_service_supervisor.rs, src/actors/gpu/clustering_actor.rs, src/utils/unified_gpu_compute/leiden.rs, src/utils/unified_gpu_compute/community.rs, src/utils/unified_gpu_compute/lifecycle_gpu_tests.rs]
relates: [ADR-2191, ADR-2206]
owner: jjohare
review_trigger: "The first live server carrying this change loads its graph; a community kernel changes; someone wants the repeating passes on by default."
repo: visionclaw
domain: GPU-wire-abi
evidence_class: source+test
acceptance_boundary: "Unit tests cover the switch, the retry rule and repeating the last choice. A GPU test on an RTX A6000 covers the kernels under memcheck with synthetic graphs. Not established: the run on a live server, or how the live graph's groups look on arrival."
---

# ADR-2244 — A loaded graph is grouped into communities once, without anyone asking

## Context
After a server start or a corpus sync, no node had a community until someone pressed Run Grouping, so
community colours, hulls and labels were empty on arrival. An automatic pass existed but was off by
default. Its note said the analytics kernels read out of bounds, with a node count that disagreed with
the edge buffers (16,014 against 10,676), and poisoned the CUDA context that physics shares. No record
said whether that was ever fixed.

## Decision
- **One run per load.** Eight seconds after the stored graph is loaded and handed to the GPU, the server
  runs community detection once. A newer load replaces a run that is still waiting.
- **The same grouping people get by asking.** It runs Leiden at resolution 1.0, or repeats the last
  community run somebody chose that produced a grouping. That choice is kept in memory, so a server
  restart returns to the default. K-means and DBSCAN are not repeated: they group by position, and a
  fresh layout has not settled.
- **Nothing is forced.** A result below the modularity gate changes nothing, as for a run by hand.
- **Bounded tries.** A run that fails because the GPU is not ready is tried again every 15 seconds, five
  tries in all. Finding no clear groups is an answer, not a failure, and is not repeated.
- **One switch.** `VISIONCLAW_AUTO_COMMUNITY_ENABLED=0` turns it off. The same variable set to `1` still
  adds the repeating pass every 60 seconds. PageRank, anomaly and connected components stay opt-in,
  because their kernels have not been checked at these sizes.

## Consequences
- Community colours, hulls and labels have something to show soon after a start or a sync.
- Everyone sees the result, as with a run by hand: grouping is held by the server, not by each viewer.
- The repeating pass, where switched on, now runs Leiden or the last choice instead of always Louvain, so
  it no longer replaces a chosen grouping every minute.
- The eight seconds assume the graph reaches the GPU in that time. A slower upload would be grouped as
  the previous graph, until the next load or a run by hand.

## Verification
- `community_runs_leave_physics_running_as_the_graph_changes_size` builds the engine at its production
  size, then loads graphs of 10,676, 16,014, 10,676 and 9,909 nodes (the last with 234,862 directed links,
  about the live graph's size). It runs Leiden and Louvain on each and steps physics after every run.
  `compute-sanitizer --tool memcheck`: 0 errors, as for all 13 lifecycle tests.
- `cargo test --lib`, stacked on the kernel clean-up: 2,309 passed. New: `a_loaded_graph_is_grouped_unless_switched_off`,
  `grouping_a_loaded_graph_is_retried_a_few_times_but_not_when_it_found_no_groups`,
  `an_automatic_run_repeats_the_last_chosen_community_run`.
- The scheduling between the actors was read, not tested.

## Accepted 2026-12-23

The owner accepted this decision. It has not yet run on a live server.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The first eight seconds of a graph whose physics is off may now be spent in its initial layout (ADR-2241). The grouping run and the steps take the same engine lock in turn, and grouping reads links, not positions. `lifecycle_gpu_tests.rs` gains the teardown test beside this record's own.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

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

## Re-verified 2026-12-24 (`4b0d4a351`, main taken in)

Main with the linear, repeatable community detection (#118) is in; it does not touch node numbers. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1ea005d09`, main taken in: a node keeps its number)

Main with numbers that stay across a reload (#120) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

## Re-verified 2026-12-24 (`eec9d8291`, main taken in: numbers that stay, one search on the host)

Main with #120 and #121 is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`31a4379bc`, main and #122 taken in)

Main with #120 and #121, and #122, are in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`46d704421`, Groups stay steady from run to run)

Decisions are plain functions now and drags are tested against the engine; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`48e882542`, Steady decisions)

The settings file and tests; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

In `graph_service_supervisor.rs` one comment changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 9 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

19 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A community run chosen through `/api/analytics/community/detect` is not remembered, so the next load replaces its groups (`clustering_actor.rs:684`, `:775`). (VC-COMMUNITY-RUN-FORGOTTEN)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- One run, eight seconds after the stored graph is loaded and handed to the GPU (`src/actors/graph_service_supervisor.rs:986`, `src/main.rs:652`)
- A newer load replaces a run that is still waiting (`graph_service_supervisor.rs:576-584`)
- The choice is kept in memory, so a restart returns to the default (`clustering_actor.rs:58`)
- K-means and DBSCAN are not repeated (`clustering_actor.rs:750-803`)
- A result below the modularity gate changes nothing (`clustering_actor.rs:1317-1326`)
- Failed runs are tried again every 15 s, five tries in all; 'no clear groups' is not repeated (`graph_service_supervisor.rs:51-52`)
- VISIONCLAW_AUTO_COMMUNITY_ENABLED=0 turns it off; =1 also adds the repeating pass every 60 s (`graph_service_supervisor.rs:56-65`)
- PageRank, anomaly and connected components stay opt-in (`graph_service_supervisor.rs:199-240`)
- Consequence: the repeating pass runs Leiden or the last choice, not always Louvain (by search)

## What the engine keeps, 2026-12-26 at `1e686a662`

The point under **Differs** is settled: a community run chosen by either route is remembered and repeated at the next load (VC-COMMUNITY-RUN-FORGOTTEN). What is kept is now the run's own parameters, so label propagation, which only the community route offers, is repeated too. A run below the quality gate is not kept, by either route. The other clauses that rest on this file were read again: the choice is in memory only, K-means and DBSCAN are not repeated, and a result below the gate changes nothing. They hold.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors/graph_service_supervisor.rs` lost a forwarded message that has nothing to do with the grouping. `clustering_actor.rs` gained the test that was missing: a run asked for by either route is remembered when it found clear groups, and an automatic one is not. It fails when the route from the browser forgets. The clauses hold.

## After the review, 2026-12-26 at `f10325026`

`graph_service_supervisor.rs` changed by one forwarding handler for holds; the run at load and what is remembered of a chosen run are other code. The clauses hold.
