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
1. A class's level is the longest way down to it through links that assert `rdfs:subClassOf`, so it lies
   below all its parents (`SemanticForcesEngine::levels`). By the shortest way 3,387 of the links in
   `knowledge/` would have the child beside or above a parent. A cycle is opened at one of its members.
   Equivalent classes give no level. The radial layout keeps its own ranks, by the shortest way.
   The most general classes are on top and the levels are centred about height 0. Nothing is squeezed:
   when the levels are taller than the world bounds the log says so, and the panel names the rule.
   A public page counts only public parents, in the height as in the answer of the route, so that neither
   tells of a hidden page. A level therefore changes when a parent's page is published or withdrawn;
   209 of the 13,838 links to a parent lead to a class without a page.
   The kernel gets the nodes grouped by level and looks at each node's own level only.
2. `stub`, `draft` and `emerging` are the first stage, `established` and `mature` the second,
   `deprecated` the third. The kernel keeps its three stages, and the numbers act as they are stored.
3. A stored "DAG Layering: on" from before this change is turned off once, at the first start: nobody has
   chosen a layout that the switch did not make. The row as it was goes to `settings_archive`, the log says
   so, and who switches it on afterwards keeps it on (`turn_off_once`, which ADR-2191 used first).
4. For a caller from whom pages are hidden `GET /api/semantic-forces/hierarchy-levels` derives the levels
   from what they see.

## Consequences
- An update leaves a layout with "DAG Layering" as it was. A server with "Maturity Layering" on gets a new
  layout: the force had an effect before and now reaches more pages. It is off by default.
- To see the levels: Control Center, "DAG Layering", or `PUT /api/settings/physics` with
  `{"semantic":{"dag":{"enabled":true}}}`. Switching it off ends the pull; the graph then settles anew from
  where it is, and not into the places it had. Who wants those back keeps a copy of the saved layout.
- The hierarchy in `knowledge/` has 19 levels. At the default spacing of 100 it reaches 900 up and down: that
  fits bounds of 1,600, and not of 400, where a spacing of 35 does.
- "DAG Layering" (planes, `semantic.dag.verticalSpacing`) and the radial layout (shells,
  `dagLevelDistance`) are two shapes for one hierarchy. With both on they pull against each other.
- An import of settings saved earlier, and a physics profile, bring their own "on" with them.
- "Cross-Domain Links" has a like fault: it counts links called `bridges-to`, stored as `bridge`. It is on by
  default, so correcting it would move every layout. That is left for a decision of its own.
- "Physicality Clustering" and "Role Clustering" still have nothing to work on: no page property in the
  vocabulary gives either. Their settings stay as they are.

## Verification
Without a card: `levels_come_from_the_subclass_links_a_sync_writes`,
`a_class_lies_below_all_its_parents`, `a_public_class_does_not_count_a_hidden_parent`,
`levels_that_do_not_fit_the_world_are_told`, `every_maturity_of_the_vocabulary_has_a_stage`, `a_dag_layering_that_did_nothing_is_turned_off_once`,
`open_migrates_an_existing_database_before_settings_load` and
`a_hidden_node_reads_in_hierarchy_levels_exactly_as_an_absent_one`. On a card:
`stored_subclass_links_and_maturities_reach_the_forces` (`unified_gpu_compute/semantic.rs`), from the graph
to the force; without a card it says that it was skipped. It has not run on one yet. The goldens
`semantic_dag` and `semantic_production` in `crates/visionclaw-gpu/tests/force_kernel_baseline` are of the
former kernel and have to be recorded anew on a card, after the reference on the processor agrees.
`semantic_force_magnitudes_against_the_live_force_field` prints the time of each force.
`a_step_with_and_without_the_hierarchy_levels` measures a whole step at the live graph size, with levels as
large as those of `knowledge/`; it has not run yet either.
