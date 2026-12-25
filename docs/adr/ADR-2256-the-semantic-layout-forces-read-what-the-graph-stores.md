---
id: ADR-2256
title: The semantic layout forces read what the graph stores
date: 2026-12-25
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 22ff4355b0b634d3659f55f05853ea6d67b1acf8
verified_paths: []
owner: jjohare
review_trigger: Somebody gives pages a physicality or a role, or wants a stage of its own for a maturity.
repo: visionclaw
domain: GPU-wire-abi
evidence_class: source+test
acceptance_boundary: Shows what is derived from a graph for the kernels. How the layout looks with these forces on was not seen on a card.
---

# ADR-2256 — The semantic layout forces read what the graph stores

## Context
Several forces in the Control Center had nothing to work on. "DAG Layering" placed nodes by links of type
`hierarchy`, which no sync writes: a class link is stored as `hierarchical` with the relation it came from,
so every node was outside the hierarchy ("0 nodes in DAG"). "Maturity Layering" knew `emerging`, `mature` and
`declining`; the vocabulary's `established`, the most common, `draft`, `stub` and `deprecated` had no
stage. Of the 9,916 pages in `knowledge/` on 25 December, 9,796 name a parent class, and 6,412 have a
maturity the force did not know (4,304 `established`, 2,108 `draft`).

## Decision
1. Hierarchy levels are the ranks the radial layout already uses (`hierarchy_pairs`,
   `compute_dag_ranks`), read from links that assert `rdfs:subClassOf`. The second calculation is removed.
2. `stub`, `draft` and `emerging` are the first stage, `established` and `mature` the second,
   `deprecated` the third. The kernel keeps its three stages.

## Consequences
- With "DAG Layering" or "Maturity Layering" on, layouts change. Both are off by default; a server whose
  stored settings have one on gets a new layout with this change.
- "Cross-Domain Links" has a like fault: it counts links called `bridges-to`, stored as `bridge`. It is on by
  default, so correcting it would move every layout. That is left for a decision of its own.
- `GET /api/semantic-forces/hierarchy-levels` answers with levels for the first time on a real graph.
- "Physicality Clustering" and "Role Clustering" still have nothing to work on: no page property in the
  vocabulary gives either. Their settings stay as they are.

## Verification
`levels_come_from_the_subclass_links_a_sync_writes` and `every_maturity_of_the_vocabulary_has_a_stage` in `src/gpu/semantic_forces.rs`.
