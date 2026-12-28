---
id: ADR-2244
title: A loaded graph is grouped into communities once, without anyone asking
date: 2026-12-23
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 9 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- A community run chosen through `/api/analytics/community/detect` is not remembered, so the next load replaces its groups (`clustering_actor.rs:684`, `:775`). (VC-COMMUNITY-RUN-FORGOTTEN) *(Settled at `1e686a662`; see "Read since".)*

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** The point under **Differs** is settled: a community run chosen by either route is remembered and repeated at the next load (VC-COMMUNITY-RUN-FORGOTTEN). What is kept is now the run's own parameters, so label propagation, which only the community route offers, is repeated too. A run below the quality gate is not kept, by either route. The other clauses that rest on this file were read again: the choice is in memory only, K-means and DBSCAN are not repeated, and a result below the gate changes nothing. They hold.
- **`977f325bd`, one route for shortest paths.** `src/actors/graph_service_supervisor.rs` lost a forwarded message that has nothing to do with the grouping. `clustering_actor.rs` gained the test that was missing: a run asked for by either route is remembered when it found clear groups, and an automatic one is not. It fails when the route from the browser forgets. The clauses hold.
- **`f10325026`, after the review.** `graph_service_supervisor.rs` changed by one forwarding handler for holds; the run at load and what is remembered of a chosen run are other code. The clauses hold.
- **`7e3f4b48e`, outlier and component parameters, DBSCAN, test cards (2026-12-28).** `graph_service_supervisor.rs` changes what the opt-in outlier and component passes ask for, not whether they run; `community.rs` changes DBSCAN only, `clustering_actor.rs` only its test fixture, and `lifecycle_gpu_tests.rs` drops the compute mask. The one run at load, its retries, its switch and the remembered choice did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `a034ffa42`.** The first eight seconds of a graph whose physics is off may now be spent in its initial layout (ADR-2241). The grouping run and the steps take the same engine lock in turn, and grouping reads links, not positions. `lifecycle_gpu_tests.rs` gains the teardown test beside this record's own.

**Earlier wording.** This entry replaced 27 sections on 2026-12-26; 19 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md`; a pointer elsewhere in this record to a re-verification means that text.
