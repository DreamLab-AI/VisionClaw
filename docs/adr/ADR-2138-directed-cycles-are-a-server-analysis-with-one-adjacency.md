---
id: ADR-2138
title: Directed cycles are one server analysis that every client consumes
date: 2026-10-13
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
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

## Re-verification — 2026-10-31

`src/settings/api/settings_routes.rs` changed for ADR-2140 (`25cac8851`): the body of the physics PUT became `apply_physics_patch`. Nothing in the cycle routes or the layout-mode quality-gate handling this record governs was touched.

Re-stamped to `b06d44613` (2026-10-31, ADR-2140 review follow-ups). Re-run: `git diff --stat 772039bd172027af034d64befacca1ebcf0bbc04 b06d44613 -- src/layout/scc.rs src/handlers/api_handler/analytics/cycles_handlers.rs src/settings/api/settings_routes.rs client/src/api/layoutApi.ts client/src/features/graph/hooks/useCyclicNodeIds.ts xr-client/rust/src/render_store.rs xr-client/scripts/hud.gd` → only `src/settings/api/settings_routes.rs | 123 +++++++++++++++++++++++++++---------` (93 insertions, 30 deletions), in `normalize_physics_keys`, `PhysicsPatchError`, the PUT body and `apply_physics_patch` (GPU `Err` now a 500). The cycle routes and the quality-gate handling are untouched.

Re-stamped to `e49db1836` (2026-10-31, ADR-2166, spatial volumes can be entered). Re-run: `git diff --stat b06d44613dfdaab26faf4877d5599ecae980253d e49db18363bd3822016e9dde1e9eafe73322a5b8 -- src/layout/scc.rs src/handlers/api_handler/analytics/cycles_handlers.rs src/settings/api/settings_routes.rs client/src/api/layoutApi.ts client/src/features/graph/hooks/useCyclicNodeIds.ts xr-client/rust/src/render_store.rs xr-client/scripts/hud.gd` gives only `xr-client/scripts/hud.gd | 15 +++`, the Session-row Enter/Leave button. No Cycles button, request or label changed, and the cycle routes and the Rust renderer are untouched. **Decision unaffected.**

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** ADR-2140 item 1 changes the layout-mode handling this record's decision 4 describes. The whitelist is now the shared `QUALITY_GATE_LAYOUT_MODES` (seven strings) for the legacy quality-gate field, `physics.layoutMode` accepts either vocabulary and refuses an unknown value, and `layoutApi.ts` posts the engine names verbatim (the quality-gate remap is deleted). Decision 4 still holds: `spectral` and `clustered` are accepted, plus the two new modes `dagLeftRight` and `typeClustering`; `LIVE_LAYOUT_MODES` still withholds `clustered`. The cycle routes and the SCC ranking are untouched. **Decision holds**; the `settings_routes.rs:413-414` and `layoutApi.ts:58/:76` citations have moved. Re-run: `git diff --stat 75b72416b 93302275e -- client/src/api/layoutApi.ts src/settings/api/settings_routes.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

Re-checked at `db3ab82fa`: `settings_routes.rs` also gained `reset_document` (a layout reset keeps the active mode) and `stored_physics`; neither touches the cycle routes or the layout-mode whitelist decision 4 describes. Re-run: `git diff --stat 93302275e db3ab82fa -- src/settings/api/settings_routes.rs`.

Re-stamped to `347f03407` (2026-10-31, ADR-2140 closes: the `/analytics/sssp/params` routes are deleted). The claim that moved is decision 2's route line, now `analytics/mod.rs:258`. The `:255` citation was already stale at `1b8335c4c` (the route was at `:261` there); this change moved it up to `:258` and the citation now matches. Re-run: `git show 1b8335c4c:src/handlers/api_handler/analytics/mod.rs | grep -n get_cycles` → `261`, and `grep -n 'cycles_handlers::get_cycles' src/handlers/api_handler/analytics/mod.rs` → `258`. Nothing else this record cites changed.

Re-stamped to `a71b2608dc905e970c69a5383eeb6880654aa4d6` (2026-11-01, ADR-2140 second review). `settings_routes.rs` gained `layout_mode_to_forward` (a quality-gate PUT forwards a `layoutMode` only when it differs from the stored echo), `reset_document_for`, and a `stored_physics()` that reads the stored `physics` row first. The whitelist decision 4 describes (`validate_quality_gate_settings`, `LIVE_LAYOUT_MODES`) and the cycle routes are untouched. **Decision holds.** Re-run: `git diff --stat 347f03407 a71b2608d -- src/settings/api/settings_routes.rs client/src/api/layoutApi.ts src/layout/scc.rs src/handlers/api_handler/analytics/cycles_handlers.rs` → only `settings_routes.rs | 197`; and `git diff 347f03407 a71b2608d -- src/settings/api/settings_routes.rs | grep -c 'LIVE_LAYOUT_MODES\|validate_quality_gate_settings'` → 1, an unchanged context line (a comment); no added or removed line names either (`... | grep -E '^[+-]' | grep -c 'LIVE_LAYOUT_MODES\|validate_quality_gate_settings'` → 0).

## Re-verification — 2026-10-31 (`ecd78b6cb`)

Re-verified 2026-11-01 at `ecd78b6cb`: the only change to the governed path is `xr-client/scripts/hud.gd`, where `KEY_EDGE_FLOW` (the Key page swatch mirroring the graph's flow-edge colour) moves from cyan to gold and its label gains "breathes slowly". It changes no HUD panel palette, no tab, and nothing this record decides. Evidence: `git diff 8e92c5d5c..ecd78b6cb -- xr-client/scripts/hud.gd` (2 lines).

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). Changes since `a71b2608d`: `render_store.rs` gains `hunt_grabs` (ADR-2172) and `hud.gd` has a two-line edge-key edit (colour and text). Neither touches the cycle analysis or its single adjacency. The decision holds.

Re-verified 2026-11-01 at `03ddc61e1` (viz/edge-tracking). `xr-client/rust/src/render_store.rs` gains seven edge/node coincidence tests, appended after the last test so no cited line moves, and `render_store_pack.rs` and `tests/node_lod.rs` re-transform the far-tier ribbons every frame instead of half per frame. Nothing this record decides changed. Evidence: `git diff 531df5ef7..838e06c13 -- xr-client/rust/src/render_store.rs xr-client/rust/src/render_store_pack.rs`; xr-client `cargo test` passes (486 library tests).

## Re-verification — 2026-11-01 (`0df96bc52`)

`render_store.rs` loses the dead `edge_frame` counter (field, `PackSlot` field, swap, increment; never read). The cycle analysis and layout-mode claims are untouched; `cargo test` (xr-client/rust): 610 passed, 0 failed.

## Re-verification — 2026-11-01 (`e99c16d31`)

`render_store.rs` changed in two ways that touch no cycle code: `position_of` goes through the fold-aware resolver (`drawn_position_of`), and the cross-volume link pack (`pack_links`) is re-exported. Cycle overlays read `position_of` only for nodes they draw, which are visible; for them the answer is unchanged. Evidence: `cargo test` 618 passed, 0 failed.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` adds agent state handling to `xr-client/rust/src/render_store.rs`. The record keeps a `done` flag, and `retired` removes the agent through the existing retire path. Both are fed by ADR-2142 state frames. Nothing this record decides is touched. The decision holds unchanged.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `render_store.rs` adds `is_drawn` (the edge pack's drawn test, now also asked by the plan, beam and link packs) and removes the beam's node-id fallback. No cycle-overlay code is touched. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

Re-verified again at `69b16867d`: A later commit adds `is_drawn_in_slot` (the link pack asks each end's own volume slot) beside `is_drawn`. No cycle-overlay code is touched. GUT on a fresh `.so`: 554 passed, 0 failed; `xr-client/rust` `cargo test`: 624 passed.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `69b16867d` are additive: `xr-client/scripts/hud.gd`: a credits line shown only when a splat scene sets one, and an Enter/Leave Splat Scene button hidden until one is loaded. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 69b16867d..5c94c3cbd -- <governed path>`.

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

- **Decision 2: the cycle report is caller-scoped.** `430df341d` (2026-11-06, "gate export, pathfinding and cycles") gives `get_cycles` an `OptionalAuth` caller. It now runs over `graph_access::caller_view(&g, &caller)`, not the whole graph (`src/handlers/api_handler/analytics/cycles_handlers.rs:63-66`). The route stays a public read, like `/api/graph/data`, which applies the same view (ADR-2176 note of 2026-11-06). A component that passes through a node hidden from the caller is not reported to that caller. The response shape and the default `asserts_subsumption` edge set are unchanged.
- **Decision 5: "a ninth Shapes tab".** ADR-2189 reorganised the HUD into seven sections over 13 pages. Shapes is now one page (`TAB_ORDER`, `xr-client/scripts/hud.gd:272`; `_build_shapes_page` `:994`). It still holds the Planes, Radial Shells and Cycles groups, with `cycles_toggle` and `cycles_refresh`. The tab count is out of date; the content holds.
- `src/settings/api/settings_routes.rs` (`0cf6e0848`, `30b1e8de2`, `f93b560dd`, `bd170e81a`): rendering settings and node-filter floors persist, graph-view patches merge, and retired settings are dropped. The layout-mode whitelist (Decision 4) and the cycle routes are untouched.
- The XR cycle overlay is unchanged: `RenderStore::set_cycle_overlay` and `clear_cycle_overlay` are at `render_store.rs:1323-1329`, previously cited at `:1273`, and the `#[func]`s at `binary_protocol.rs:2550-2557`.

**Decision holds, with D2 narrowed to the caller's view.** Re-run: `git diff 5c94c3cbd..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/settings/api/settings_routes.rs` validates `ontologyConstraintStrength` and `nodeFilter.maxNodes`, sends the constraint policy from the physics write path and layout reset, and drops the retired quality-gate ontology fields. Cycle analysis is untouched. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`settings_routes.rs`: the ontology-constraint policy is sent on every physics write, and the node-filter broadcast is the serialised stored document (`node_filter_broadcast`). Cycle analysis is untouched. **Decision unaffected.**

## Re-verification — 2026-11-10 (`eba81532a`)

Governed-path changes since `7bd25427e`: `render_store.rs` gains the headset quality toggle beside the received filter (`set_node_filter` `:2551`, `set_local_quality_filter` `:2560`; `d969c2142`) and a `cargo fmt` reflow (`05a057268`); `hud.gd` gains the build stamp in the Session header (`614f0b9b6`). The cycle overlay is untouched: `CYCLE_DIM` is `render_store.rs:713` and no cycle, adjacency or overlay line appears in the diff. **Decision unaffected.** Re-run: `git diff 7bd25427e..eba81532a -- <verified_paths>`. Checked by reading that diff; `scripts/xr-gate.sh` passed at `eba81532a` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-10 (`2a93efd1d`, merge of main into the XR slice-1 branch)

The merge combines main's ADR-2192 changes (the two sections above it) with the XR slice-1 changes (the section above this one). The merge resolved without a conflict in any governed source file, only in this record's own text, and neither change touches the other's lines. **Decision unaffected.** Re-run: `git diff 2a93efd1d^1 2a93efd1d -- <verified_paths>` and `git diff 2a93efd1d^2 2a93efd1d -- <verified_paths>`.

**Owner ruling (2026-11-16).** Accepted. The owner ratified this record in session on 16 November 2026; `decision_status` is `accepted`. Implementation and activation are unchanged by the ruling: activation stays `staged` until the run its review trigger names.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 2a93efd1d..b188b0397 -- src/settings/api/settings_routes.rs`). The cycle analysis, its one adjacency and the routes this record decides are untouched; the diff adds the ADR-2204 physics keys to the validator and key normaliser (`hierarchyAffinity` 0..=4, `hubDamping`, `weightMin`, `weightMax`, snake aliases). **One anchor is wrong:** item 4 cites the `spectral` and `clustered` whitelist at `settings_routes.rs:413-414`. Layout-mode validation no longer lists names there; it goes through `LayoutMode::parse` (`crates/visionclaw-domain/src/types/layout.rs:130-131` accepts both), with the accepted set named in the error text at `settings_routes.rs:1562`. `spectral` and `clustered` are still accepted, so the claim holds in a different form. Decision holds.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`xr-client/scripts/hud.gd` (and `scenes/HUD.tscn`) changed only in the intervention panel (`c908096d5`): an attribution notice label, a decide body carrying the outcome alone, and an outcome notice. Nothing this record governs is touched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `xr-client/scripts/hud.gd` changed only in the intervention panel: the notice now says decisions are signed by the human's own signer, the intent goes to `/api/broker/cases/{id}/signer-decisions` with the action and the human's own reasoning, and the HUD polls and shows the signer states. Nothing this record governs is touched. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `xr-client/scripts/hud.gd` (`f8c55fa0f`): a pairing-code request and notice only (ADR-2233 note of 2026-12-21); cycle analysis is untouched. Not run.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `settings_routes.rs`: its two broadcasts are declared for everyone, as before. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

The cycle analysis and the Shapes page are untouched. The decision holds.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `xr-client/scripts/hud.gd`: Approve and Deny need a second press within six seconds (ADR-2033); the two buttons change their text while waiting. No tab, colour, layout or render setting changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/rust/src/render_store.rs`: masked nearest-node query, drawn node scale, grey for community 0. The cycle overlay and its order below a query mark are untouched.
- `xr-client/scripts/hud.gd`: rail width, Key, Help and Pins text, and the case panel's growth. The Shapes page is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). The client still carries no cycle analysis of its own.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `5b27585e1`:

- `src/settings/api/settings_routes.rs`: saving the node filter also hands `includeLinkedPages` to the client coordinator. The cycle analysis and the layout-mode whitelist are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/settings/api/settings_routes.rs`: a physics reset keeps `enabled` and hands the settings actor the stored document, and saving the node filter passes on its linked-page scope. The cycle routes and the layout-mode whitelist are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`9b98f7f38`, one HTTP client)

`layoutApi.ts` sends its calls through `UnifiedApiClient` instead of `axios`. The endpoints, the request bodies and what the callers receive are the same, and the cycle analysis stays on the server.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed (2,365 tests).

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`render_store.rs` loses the percentile box, which nothing called. Cycle flags are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The one-client change (`9b98f7f38`) and the accessibility work met here. The merged client type-checks, builds and passes its 2,373 tests.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`render_store.rs`: `77358b7fc` removes functions and signals that nothing called. `hud.gd`: help text and hints for bare hands (ADR-2242). The cycle row and its request are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`hud.gd`: wording of the bare-hand Help rows only. The cycles control and its readout are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`hud.gd`: a Server… button and the server's name on the Connection page, a "See the room" switch on the Headset page, two Help rows for the thumbstick, and a way to put the connection panel over the pages. The cycle controls are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

`hud.gd` carries the bare-hand Help wording beside main's changes. The cycles control and its request are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite (806 passed on GitHub, on this commit). No headset was used.

## Re-verified 2026-12-24 (`c954fd445`, client fixes)

`layoutApi.ts` gained the test for modes the server places once. The cycle analysis calls are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2a3f96328`, the headset connection on main)

The headset's server panel and certificate checks (ADR-2246) meet main, where `layoutApi.ts` goes through the one HTTP client. The cycles control, its request and the server's analysis are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite (861 of 864 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`hud.gd`: the Room row of the Session page also names the people at desks. The Shapes tab is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`1cf321348`, merged with #101 and #103)

The client fixes meet main. The governed statements of this record are untouched by the merge; the client suite passes on the merged tree (2,689 tests).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`58f052b09`, merge of the shared room with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `GraphManager.tsx`, in separate places: main moved the layout request into a hook, this branch mounts the room marks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `82e88b6c4`.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`hud.gd`: the Headset page gains two voice buttons and a line of text, and the microphone badge serves two uses. `render_store.rs` gains a search by name. Neither touches the cycle overlay.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`render_store.rs`: the name search's test for what is on screen is now a method of its own. The cycle overlay is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`hud.gd`: Reset Layout and Unpin All take a second press (ADR-2263). The Shapes tab and the cycle overlay are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`hud.gd`: when a second press and a decision count. The Shapes tab and the cycle overlay are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`render_store.rs` changes agents and label search only; the cycle flags and their colours are untouched. `hud.gd` lost two variables that were written and never read.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on. The cycle controls are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. `render_store.rs`: a comment on community 0 and a test. The cycle overlay is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". `render_store.rs`: the agents' registry has one more state. The cycle overlay is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`hud.gd`: one more row in the Key. The cycle overlay is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc342282a`, new link weights detect communities again)

The engine detects communities again when the links' weights change (ADR-2061), and the merge of a settings patch repairs stored detector settings in one function. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7427bc7c9`, merge of the headset tidy-up with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `docs/PROTOCOL-registry.md`, in separate rows; both sides' text is kept.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `b40706b0b`.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`settings_routes.rs`: main's repair of stored detector settings, not the cycle analysis. `render_store.rs`: a blocked state and the wording of silence. The adjacency is untouched.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The controls of decision 5 have moved: Planes and Radial are under Layout › Shape, cycles under Show › Colours (`hud_layout_pages.gd`, `hud_show_pages.gd`). `render_store.rs` changes comments only. The analysis and its one adjacency are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`render_store.rs`: a fade under a title changes the entries of the pack plan in place, and an agent's state frame packs anew only when its look changes. Nothing about cycles or adjacency.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`render_store.rs`: one lookup of a node by its page. The analysis and its one adjacency are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`render_store.rs`: two fields of an agent's record and one lookup of a page. `hud.gd`: the clock of a notice. The adjacency is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`hud.gd`: the words of the hint on Fit view. Cycles are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`hud.gd`: one line that passes the state of the new Spoken replies switch to its page. Cycles are untouched.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`settings_routes.rs`: ranges come from one table and old visual keys are converted. `hud.gd` passes on whether the hierarchy's spheres act. The cycle switch is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`settings_routes.rs`: a physics write and a layout reset first archive a row that was never archived. The cycle route and the layout modes are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. Cycles are untouched.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

`settings_routes.rs` checks the headset's room size before it merges a patch into the `visual` document. `hud.gd` passes the words of the new Room size row to its page. The analysis and its row are untouched. The largest room is 66 m instead of 96, and only a test in `settings_routes.rs` changes for it.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 12 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

42 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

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

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`settings_routes.rs`: saving the constraint settings no longer sends them on. The list of layout modes and the cycles route are untouched. The clauses hold.

## Re-verified 2026-12-25 (`61caeab54`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`settings_routes.rs` accepts the Rust names of all table fields. The cycle analysis is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. Cycles are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`settings_routes.rs` now accepts the Rust name of every number in the physics table; the check of the layout modes is the same. `hud.gd` uses one shared script for the second press and adds the card of a spoken task and the list of results. The cycle analysis, its route and the pages that show it did not change. The clauses hold.
