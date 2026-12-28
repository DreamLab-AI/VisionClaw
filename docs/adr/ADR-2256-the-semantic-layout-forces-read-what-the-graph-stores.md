---
id: ADR-2256
title: The semantic layout forces read what the graph stores
date: 2026-12-25
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: e4fea534341deddcae0c27215e74ed4422d32920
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
   `knowledge/` would have the child beside or above a parent. A cycle is opened by node id, so the order
   in which pages were read decides nothing.
   Equivalent classes give no level. The radial layout keeps its own ranks, by the shortest way.
   The most general classes are on top and the levels are centred about height 0. Nothing is squeezed:
   when the levels are taller than the world bounds, and those act, the log says so, and the panel names
   the rule.
   A public page counts only public parents, and the public levels alone say which one lies at height 0, so
   that neither a height nor the route tells of a hidden page. A public class with a hidden parent may
   therefore stand beside or above it, also for the owner, who sees both. A public class whose only
   subclasses are hidden has no level, and no force of the levels acts on it; the hidden ones keep theirs. The
   owner pays for that: such a class does not stand above its subclasses in their own view either. A level changes when a parent's
   page is published or withdrawn: that, a new maturity and a changed relation reach the running layout;
   209 of the 13,838 links to a parent lead to a class without a page.
   The kernel gets the nodes grouped by level and looks at each node's own level only.
2. `stub`, `draft` and `emerging` are the first stage, `established` and `mature` the second,
   `deprecated` the third. The kernel keeps its three stages, and the numbers act as they are stored.
3. A stored "DAG Layering: on" from before this change is turned off once, at the first start: nobody has
   chosen a layout that the switch did not make. The row as it was goes to `settings_archive`, the log says
   so, and who switches it on afterwards keeps it on (`turn_off_once`, which ADR-2191 used first).
4. `GET /api/semantic-forces/hierarchy-levels` derives the levels from the part of the graph its caller sees,
   for everybody in one way and without the GPU. `nodeLevels` is keyed by node id for all; who saw every page
   used to get a list by position. The message `GetHierarchyLevels` through three actors is gone.

## Consequences
- An update leaves a layout with "DAG Layering" as it was. A server with "Maturity Layering" on gets a new
  layout: the force had an effect before and now reaches more pages. It is off by default.
- **The level alone decides the height (26 December 2026).** The pull used to be added to the other forces. On
  the live graph the upper levels lay close together and out of order: the classes with the most links are the
  general ones, and the links drew them towards the rest. A made-up graph of that size showed the same as soon as
  its links pulled, and formed every level without them. `sf_scatter_add_forces`, the last step before the
  integration, now sets the vertical force of a node that has a level to the pull of that level; sideways the
  other forces act. So `levelAttraction` says how quickly a node goes there and no longer how it fares against the
  links; at 0 the levels leave the height alone. A node without a level is free, as before.
- **The default pull is 1.0**, the end of the slider, instead of 0.03, which had been chosen as a weak force among others.
  Measured at the live size with the default motion, a spacing of 100 and the masses the server gives (up to 5 for the
  nodes with the most links, which are the general classes), distance of the furthest node from its level:

  | Pull | 2,000 steps | 3,000 | 4,000 |
  |---|---|---|---|
  | 0.5 | 426 | 127 | 31 |
  | 1.0 | 367 | 47 | 3 |
  | 2.0 | 296 | 8 | 0 |

  At 1.0 the median node is there after 2,000 steps. From far away `maxForce` sets the pace, not the pull, which is why
  2.0 gains little; and within the ranges of the panel a pull of up to 1.0 does not
  overshoot while adaptive speed is on. Without it, at the longest time step (0.1), the lightest nodes do: a node 100 away overshoots by about 13 to 27 at a
  damping of 0.9 and by 43 to 52 at 0.95, then settles (calculated, not measured). At the default time step of 0.016 none does up to a
  damping of 0.95; above that they overshoot there too, and at 1.0 they never settle. A lower global speed takes longer in
  proportion: at 0.4 the furthest node is still 114 away after 6,000 steps. **With physics off** the first layout of a new graph ends after 2,400 steps,
  before the last general classes have arrived; switching physics on for a while completes it.
  A stored 0.03 stays as it is, and with it a node takes tens of thousands of steps. The panel changes it.
- While a node is far from its level, its pull takes most of what `maxForce` allows, so the forces to the sides act on it
  more weakly until it is near.
- A dragged node stays where it is held and goes back to its level when let go. Neighbours that have a level follow the
  hand to the sides only. Ontology constraints also act to the sides only; what they ask for in height still counts where
  the engine decides whether it may rest.
- To switch the levels on: Control Center, "Levels", or `PUT /api/settings/physics` with
  `{"semantic":{"dag":{"enabled":true}}}`. Switching it off ends the pull; the graph then settles anew from
  where it is, and not into the places it had. Who wants those back keeps a copy of the saved layout.
- The hierarchy in `knowledge/` has 19 levels. At the default spacing of 100 it reaches 900 up and down: that
  fits bounds of 1,600, and not of 400, where a spacing of 35 does.
- "Levels" (planes, `semantic.dag.verticalSpacing`), "Floors" (`layerBiasK`) and "Spheres" (shells, `dagLevelDistance`) are
  shapes for one hierarchy. With Levels on, Floors do nothing to a node that has a level, and Spheres act sideways only.
- An import of settings saved earlier, and a physics profile, bring their own "on" with them.
- "Cross-Domain Links" has a like fault: it counts links called `bridges-to`, stored as `bridge`. It is on by
  default, so correcting it would move every layout. That is left for a decision of its own.
- "Physicality Clustering" and "Role Clustering" still have nothing to work on: no page property in the
  vocabulary gives either. Their settings stay as they are.

## Amendment (2026-12-28): the laws of the links, and one set of links for both layouts

- A typed link pulls with `strength · (1 − rest / distance)`: nothing at its rest length, a push below it, and beyond it
  a pull that levels off at the stored strength (for a cross-domain link, at that strength times its boost). The code called this Hooke's law, which it never was. The levelling-off
  is kept as the law: the stored strengths, and every layout made with them, rest on it, and one long link cannot
  drag a page across the graph.
- A repelling link (kind 3) pushes apart inside its rest length. It used to pull together. No stored link has this
  kind today, because disjointness is an axiom and not a link of the graph, so this changes no layout yet.
- The rest length of a weighted link stays between its stored minimum and maximum. **This changes today's layouts:**
  a subclass link weighs 1.6, which took its rest length to -72 with the default settings. It is 30 now, and at a
  distance of 100 the link pulls with 1.26 instead of 3.10. Class trees come to rest wider.
- The heights and the radial shells of the class hierarchy go by the same links (`SemanticForcesEngine::hierarchy`). They still count
  differently on purpose: a height is the longest way down, a shell the shortest. A public class counts public parents
  only, for its shell too, and for everybody, the owner included. One whose only subclasses are not public has no shell. A cycle that
  nothing outside it leads to counts as a root in both, at its first page by name. It used to be the lowest number, which
  could change when the graph was loaded again, and could be a page that only hangs below the cycle.

## Verification
Without a card: `levels_come_from_the_subclass_links_a_sync_writes`,
`a_class_lies_below_all_its_parents`, `a_public_class_does_not_count_a_hidden_parent`,
`a_hidden_subclass_gives_its_public_parent_no_level`, `no_height_tells_of_a_hidden_page`,
`hidden_classes_change_nothing_in_any_small_graph` (5,000 graphs), `the_levels_do_not_depend_on_the_order_of_the_graph`,
`what_the_semantic_layouts_read_makes_another_graph`,
`levels_that_do_not_fit_the_world_are_told`, `every_maturity_of_the_vocabulary_has_a_stage`, `a_dag_layering_that_did_nothing_is_turned_off_once`,
`open_migrates_an_existing_database_before_settings_load` and
`a_hidden_node_reads_in_hierarchy_levels_exactly_as_an_absent_one`, and `tests/hierarchy_levels_route.rs`
through the route itself. On a card:
`stored_subclass_links_and_maturities_reach_the_forces` (`unified_gpu_compute/semantic.rs`), from the graph
to the force; without a card it says that it was skipped. It passed on the HP's RTX 6000 Ada on 25 December
2026. The goldens
`semantic_dag` and `semantic_production` in `crates/visionclaw-gpu/tests/force_kernel_baseline` are of the
present kernel, recorded anew on that card. The first agrees with its reference on
the processor; the second has none for
the clusters, and its heights are checked against the rule. The first lost its vertical part; the second changed from the
sum to the pull alone.
`every_level_lies_at_its_height_while_the_links_pull` runs the whole step at the live size, with the most linked
classes on top, and measures every node; `semantic_production` checks the height on every fixture with all
semantic forces on.
`semantic_force_magnitudes_against_the_live_force_field` prints the time of each force.
`a_step_with_and_without_the_hierarchy_levels` measures a whole step at the live graph size, with levels as
large as those of `knowledge/`: 6.45 ms without the levels, and with them 7.3 ms at first and 12.1 ms once the levels have begun to form (that card,
26 December 2026, pull 1.0).
