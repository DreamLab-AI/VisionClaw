---
id: ADR-2138
title: Directed cycles are one server analysis that every client consumes
date: 2026-10-13
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: b8a8bb8667bb569994451942dae20699e2bc1ba7
verified_paths: [src/layout/scc.rs, src/handlers/api_handler/analytics/cycles_handlers.rs, src/settings/api/settings_routes.rs, client/src/api/layoutApi.ts, client/src/features/graph/hooks/useCyclicNodeIds.ts, xr-client/rust/src/render_store.rs, xr-client/scripts/hud.gd, xr-client/scripts/hud_show_pages.gd]
owner: jjohare
review_trigger: "Activation (staged → live): the XR Shapes tab first run on a headset against a live graph. Review: before any cycle datum is added to the 52-byte position frame"
repo: visionclaw
---

# ADR-2138 — Directed cycles are one server analysis that every client consumes

## Context

Users had no way to see which nodes sit on a directed cycle (a subclass loop is a modelling error), and the desktop and XR layout-mode vocabularies had drifted: the server whitelist rejected `spectral` and `clustered`, which the engine enum and the XR cycle button already used. A desktop-only answer would run Tarjan in the browser, which cannot serve the XR client or agents. Separately, the CPU `hierarchical_layout` fallback ranked by BFS from in-degree-zero roots, so a rootless cycle fell onto a trailing "unreachable" layer. Production `Hierarchical` does not run that code: it is GPU-resident (ADR-141 P4), ranked by `compute_dag_ranks` (BFS shortest-depth over `Edge::asserts_subsumption` edges, terminating on cycles, pinned by its unit tests).

## Decision

1. `src/layout/scc.rs` is the only directed-cycle implementation: iterative Tarjan, condensation longest-path ranks, `directed_adjacency` and `cycle_report`. The CPU `hierarchical_layout` fallback ranks with it. The GPU `compute_dag_ranks` is **unchanged**: its shortest-depth semantics are deliberate and tested.
2. `GET /api/analytics/cycles[?edgeType=<type>|all]` returns `{nodeCount, edgeCount, edgeFilter, cyclicNodeIds, components}`. It reads the graph through `GetGraphData` and is a public read like `/api/graph/data`. Its default edge set is `Edge::asserts_subsumption`, the predicate the GPU DAG ranker already uses, because the collapsed `hierarchical` label also carries equivalence and `sameAs`, and mutual links and `co_citation` edges are symmetric: each would read as a two-node cycle. REST only: the 52-byte position frame and the analytics buffer are not touched.
3. Clients consume that endpoint and carry no analysis of their own. Desktop: colour scheme `cycles` via `useCyclicNodeIds`. XR: a dedicated `RenderStore` cycle overlay (`set_cycle_overlay` / `clear_cycle_overlay`, separate from the query-variable channel; a query mark outranks it).
4. The server layout-mode whitelist, `layoutApi.ts` and the registry accept the full engine vocabulary, adding `spectral` and `clustered`.
5. XR HUD gains a ninth **Shapes** tab (Planes, Radial Shells, Cycles). Layout keeps Hierarchy & View and Layout Mode at the default separation.

## Consequences

- One cycle analysis for the overlay and agents, over the same edges the GPU layout ranks. The corpus-level `SUBCLASS_CYCLE` check (`vault conflicts`, `ontology_conflict_gate`) stays separate because it reads the disk, not the live graph; the agentbox `ontology-curator` agent documents both.
- Layout and overlay share the edge predicate and the Tarjan code only where they meet (CPU fallback); the GPU ranker does not call `layout::scc`. Moving it onto longest-path ranks would change shell placement and is out of scope.
- The report is recomputed per request (O(V+E)); the desktop refetches when node or edge counts change, XR on toggle or Refresh. No caching until measured.
- Nine tabs in a 1280 px viewport is tighter than eight; unmeasured on a headset.
- Not done, by design: edge bundling, density cloud, colormaps, layout recipe/provenance (needs a wire entry), seeding the GPU warm start (touches the `SimParams` ABI).

## Verification

Not yet pinned to a commit, so the ledger reads `proposed` / `none` until the owner accepts it and the change lands with a `verified_commit`. Evidence at time of writing: `cargo test --lib -- settings layout analytics` 40 pass (includes scc, `hierarchical_layout` on cyclic and rootless-cycle input, and the `cycles_handlers` edge selector); `xr-client/rust` `cargo test --lib cycle_overlay` 1 pass; client `tsc --noEmit` clean and 58 vitest tests pass across `src/api` and `src/features/graph/hooks` (the wider graph, api and control-centre run was 355 before the last additions), including `getCycles` against the real `StandardResponse` envelope; agentbox `tests/config/agent-reconcile.test.sh` 45 pass. Not verified: the GDScript (no Godot binary or gdlint in the container or on HP's PATH), the endpoint against a live graph (the VisionClaw container was not running), the real edge mix (7548 `hierarchical` edges were reported on one deployment; how many carry subClassOf provenance is unmeasured), and the Shapes tab on a headset.

## Close-out 2026-10-30

`proposed / none / inactive → proposed / complete / staged`; acceptance proposed under close-out rule 3a. The change landed on main in
`4306c65e9` ("feat(layout): directed-cycle analysis on the server, SCC-ranked hierarchy, cycles colour scheme").
Verified at `772039bd172027af034d64befacca1ebcf0bbc04`.

**Each decision against the code.**
1. `src/layout/scc.rs` exists. The GPU `compute_dag_ranks` (`src/actors/gpu/force_compute_actor.rs:438`) is unchanged: `git show 4306c65e9 --stat` does not list that file, and the commit names the function only in this record's text.
2. `GET /api/analytics/cycles` is routed at `src/handlers/api_handler/analytics/mod.rs:258` and handled in
   `cycles_handlers.rs`. On the running server (provenance below) it answered
   `{"nodeCount":9688,"edgeCount":10958,"edgeFilter":"subsumption","cyclicNodeIds":[],"components":[]}`.
3. The desktop hook is `client/src/features/graph/hooks/useCyclicNodeIds.ts`, used by `GemNodes.tsx`. The XR overlay
   is `RenderStore::set_cycle_overlay` (`xr-client/rust/src/render_store.rs:1273`).
4. `spectral` and `clustered` are in the settings whitelist (`src/settings/api/settings_routes.rs:413-414`) and in
   `client/src/api/layoutApi.ts:58`, `:76`. The separate advertising list `LIVE_LAYOUT_MODES` in
   `src/handlers/layout_handler.rs:13-28` still withholds `clustered`, by a deliberate comment dating from `ac3e12dd1`
   (`Clustered` is indistinguishable from `ForceDirected` in the actor). That is the advertised menu, not the whitelist
   this decision names.
5. The Shapes tab carries the Planes, Radial Shells and Cycles groups (`xr-client/scripts/hud.gd:582`, `:711`).

Runtime provenance: `visionclaw_container` runs `/app/target/dev-runtime/visionclaw-server` (build stamp `features=gpu,ontology,dev-auth`, i.e. the dev profile with the dev-auth bypass compiled in); its wrapper log (`/app/logs/rust.log`) reads `[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, so the responses below come from this commit.

Activation is `staged`, not `live`. The server half answers, but the Shapes tab has not been run on a headset, and
this record's own trigger names that run.

**Lead review (2026-10-30).** `decision_status` is returned to `proposed`. This record reserves acceptance to the
owner, and the close-out does not take owner decisions on the owner's behalf. The implementation and verification
evidence above stands; ratification is a one-line owner action, listed in VisionFlow
`docs/registers/park-2026-10-30.md`.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** ADR-2140 item 1 changes the layout-mode handling this record's decision 4 describes. The whitelist is now the shared `QUALITY_GATE_LAYOUT_MODES` (seven strings) for the legacy quality-gate field, `physics.layoutMode` accepts either vocabulary and refuses an unknown value, and `layoutApi.ts` posts the engine names verbatim (the quality-gate remap is deleted). Decision 4 still holds: `spectral` and `clustered` are accepted, plus the two new modes `dagLeftRight` and `typeClustering`; `LIVE_LAYOUT_MODES` still withholds `clustered`. The cycle routes and the SCC ranking are untouched. **Decision holds**; the `settings_routes.rs:413-414` and `layoutApi.ts:58/:76` citations have moved. Re-run: `git diff --stat 75b72416b 93302275e -- client/src/api/layoutApi.ts src/settings/api/settings_routes.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

Re-checked at `db3ab82fa`: `settings_routes.rs` also gained `reset_document` (a layout reset keeps the active mode) and `stored_physics`; neither touches the cycle routes or the layout-mode whitelist decision 4 describes. Re-run: `git diff --stat 93302275e db3ab82fa -- src/settings/api/settings_routes.rs`.

Re-stamped to `347f03407` (2026-10-31, ADR-2140 closes: the `/analytics/sssp/params` routes are deleted). The claim that moved is decision 2's route line, now `analytics/mod.rs:258`. The `:255` citation was already stale at `1b8335c4c` (the route was at `:261` there); this change moved it up to `:258` and the citation now matches. Re-run: `git show 1b8335c4c:src/handlers/api_handler/analytics/mod.rs | grep -n get_cycles` → `261`, and `grep -n 'cycles_handlers::get_cycles' src/handlers/api_handler/analytics/mod.rs` → `258`. Nothing else this record cites changed.

Re-stamped to `a71b2608dc905e970c69a5383eeb6880654aa4d6` (2026-11-01, ADR-2140 second review). `settings_routes.rs` gained `layout_mode_to_forward` (a quality-gate PUT forwards a `layoutMode` only when it differs from the stored echo), `reset_document_for`, and a `stored_physics()` that reads the stored `physics` row first. The whitelist decision 4 describes (`validate_quality_gate_settings`, `LIVE_LAYOUT_MODES`) and the cycle routes are untouched. **Decision holds.** Re-run: `git diff --stat 347f03407 a71b2608d -- src/settings/api/settings_routes.rs client/src/api/layoutApi.ts src/layout/scc.rs src/handlers/api_handler/analytics/cycles_handlers.rs` → only `settings_routes.rs | 197`; and `git diff 347f03407 a71b2608d -- src/settings/api/settings_routes.rs | grep -c 'LIVE_LAYOUT_MODES\|validate_quality_gate_settings'` → 1, an unchanged context line (a comment); no added or removed line names either (`... | grep -E '^[+-]' | grep -c 'LIVE_LAYOUT_MODES\|validate_quality_gate_settings'` → 0).

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

- **Decision 2: the cycle report is caller-scoped.** `430df341d` (2026-11-06, "gate export, pathfinding and cycles") gives `get_cycles` an `OptionalAuth` caller. It now runs over `graph_access::caller_view(&g, &caller)`, not the whole graph (`src/handlers/api_handler/analytics/cycles_handlers.rs:63-66`). The route stays a public read, like `/api/graph/data`, which applies the same view (ADR-2176 note of 2026-11-06). A component that passes through a node hidden from the caller is not reported to that caller. The response shape and the default `asserts_subsumption` edge set are unchanged.
- **Decision 5: "a ninth Shapes tab".** ADR-2189 reorganised the HUD into seven sections over 13 pages. Shapes is now one page (`TAB_ORDER`, `xr-client/scripts/hud.gd:272`; `_build_shapes_page` `:994`). It still holds the Planes, Radial Shells and Cycles groups, with `cycles_toggle` and `cycles_refresh`. The tab count is out of date; the content holds.
- `src/settings/api/settings_routes.rs` (`0cf6e0848`, `30b1e8de2`, `f93b560dd`, `bd170e81a`): rendering settings and node-filter floors persist, graph-view patches merge, and retired settings are dropped. The layout-mode whitelist (Decision 4) and the cycle routes are untouched.
- The XR cycle overlay is unchanged: `RenderStore::set_cycle_overlay` and `clear_cycle_overlay` are at `render_store.rs:1323-1329`, previously cited at `:1273`, and the `#[func]`s at `binary_protocol.rs:2550-2557`.

**Decision holds, with D2 narrowed to the caller's view.** Re-run: `git diff 5c94c3cbd..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 2a93efd1d..b188b0397 -- src/settings/api/settings_routes.rs`). The cycle analysis, its one adjacency and the routes this record decides are untouched; the diff adds the ADR-2204 physics keys to the validator and key normaliser (`hierarchyAffinity` 0..=4, `hubDamping`, `weightMin`, `weightMax`, snake aliases). **One anchor is wrong:** item 4 cites the `spectral` and `clustered` whitelist at `settings_routes.rs:413-414`. Layout-mode validation no longer lists names there; it goes through `LayoutMode::parse` (`crates/visionclaw-domain/src/types/layout.rs:130-131` accepts both), with the accepted set named in the error text at `settings_routes.rs:1562`. `spectral` and `clustered` are still accepted, so the claim holds in a different form. Decision holds.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 12 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1a. src/layout/scc.rs is the only directed-cycle implementation: iterative Tarjan, condensation longest-path ranks, directed_adjacency, cycle_report (`src/layout/scc.rs:41`, `src/services/ontology_conflict_gate.rs:304`)
- 1b. The CPU hierarchical_layout fallback ranks with it (`src/layout/engines.rs:71`)
- 1c. The GPU compute_dag_ranks keeps its shortest-depth semantics and does not use scc (`src/actors/gpu/force_compute_actor.rs:916-966`)
- 2a. GET /api/analytics/cycles[?edgeType=<type>|all] returns {nodeCount, edgeCount, edgeFilter, cyclicNodeIds, components} (`src/handlers/api_handler/analytics/mod.rs:267`, `cycles_handlers.rs:33-45`)
- 2b. It reads the graph through GetGraphData and is a public read like /api/graph/data (`cycles_handlers.rs:65`, `src/middleware/rbac_gate.rs:193-199`)
- 2c (amended 2026-11-07). The report runs over the caller's view, not the whole graph (`cycles_handlers.rs:63-66`, `src/handlers/graph_access.rs:26-45`)
- 2d. The default edge set is Edge::asserts_subsumption (`cycles_handlers.rs:52`, `crates/visionclaw-domain/src/models/edge.rs:289-297`)
- 2e. REST only: the position frame and the analytics buffer carry no cycle datum (`src/utils/binary_protocol.rs`, `binary_protocol.rs`)
- 3a. Desktop: colour scheme `cycles` via useCyclicNodeIds, with no analysis of its own (`client/src/features/graph/hooks/useCyclicNodeIds.ts:26-32`, `analyticsApi.ts:352`)
- 3b. XR: a dedicated RenderStore cycle overlay, separate from the query-variable channel, with a query mark outranking it (`xr-client/rust/src/render_store.rs:526`, `graph_scene.gd:3332-3364`)
- 4. The server layout-mode validation, layoutApi.ts and the registry accept the full engine vocabulary, including spectral and clustered (`src/settings/api/settings_routes.rs:1401`, `src/handlers/layout_handler.rs:64`)
- 5 as amended. Planes and rings are under Layout > Shape, and cycles under Show > Colours (`xr-client/scripts/hud_layout_pages.gd:75-89`, `hud_show_pages.gd:136-143`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d244bb982`, one writer for the constraints on the card.** `settings_routes.rs`: saving the constraint settings no longer sends them on. The list of layout modes and the cycles route are untouched. The clauses hold.
- **`d40acfde3`.** `settings_routes.rs` now accepts the Rust name of every number in the physics table; the check of the layout modes is the same. `hud.gd` uses one shared script for the second press and adds the card of a spoken task and the list of results. The cycle analysis, its route and the pages that show it did not change. The clauses hold.
- **`7e3f4b48e`, one path for a physics write (read 2026-12-28).** `settings_routes.rs` commits physics through `physics_commit.rs`, one write at a time, and the layout mode goes the same way; the accepted modes still include `spectral` and `clustered`. `render_store.rs` changes only Codescape community hues, and the headset scripts change notices and control names. The cycle analysis, its route and the overlay are untouched. The clauses hold.
- **`ad200cbab`, a layout reset tells everything of the new physics before the nodes move (read 2026-12-28).** `settings_routes.rs` changed in `reset_layout` only. The accepted layout modes, the cycle analysis and its route are untouched. The clauses hold.
- **`e6a2afc06`, a rendering save and a quality-gate update wait for a physics write (read 2026-12-28).** `settings_routes.rs`: the rendering route and the hand-over of the quality gates to the engine changed. The accepted layout modes, the cycle analysis and its route are untouched. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `render_store.rs`: the box that orders a graph's layers comes from the positions the last pack wrote (`drawn_aabb`), a held node included. What is drawn, decoded and sent is the same. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `settings_routes.rs`: a layout reset leaves "Rest when settled" as it is; `hud.gd`: shows the state of the new switch. The clauses hold as before.
- **`22ba0b208`, page readers and a page under Find (read on 2026-12-29).** `render_store.rs` gains three readers, which say which nodes stand for a page and whether a node is itself drawn, and a counter that moves when names change. `hud.gd` gains the Questions page under Find, which is there only where the server offers it (ADR-2282, proposed). The cycle overlay, its analysis and route, and the pages that show it did not change. The clauses hold.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. In `hud.gd` main adds `set_rest_state`, which shows a switch on Layout › Arrange; ours builds a page under Find, configures it with the card and hides its tab where the server has none. Neither touches the cycle overlay or its page. Nothing new for the clauses.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-10, `2a93efd1d`.** **Owner ruling (2026-11-16).** Accepted. The owner ratified this record in session on 16 November 2026; `decision_status` is `accepted`. Implementation and activation are unchanged by the ruling: activation stays `staged` until the run its review trigger names.
- **2026-12-24, `d7320614c`.** The controls of decision 5 have moved: Planes and Radial are under Layout › Shape, cycles under Show › Colours (`hud_layout_pages.gd`, `hud_show_pages.gd`). `render_store.rs` changes comments only. The analysis and its one adjacency are untouched.

**Earlier wording.** This entry replaced 66 sections on 2026-12-26; 45 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2138-directed-cycles-are-a-server-analysis-with-one-adjacency.md`; a pointer elsewhere in this record to a re-verification means that text.
