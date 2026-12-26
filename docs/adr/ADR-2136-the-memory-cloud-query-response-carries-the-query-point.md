---
id: ADR-2136
title: The memory-cloud query response carries the query's point in the snapshot's cloud
date: 2026-10-08
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [crates/visionclaw-memory-cloud/src/pca.rs, crates/visionclaw-memory-cloud/src/snapshot.rs, crates/visionclaw-memory-cloud/src/wire.rs, src/services/memory_cloud_service.rs, xr-client/rust/src/memory_query.rs, xr-client/rust/src/memory_route.rs, xr-client/scripts/onscreen_keyboard.gd, xr-client/scripts/memory_search.gd]
owner: jjohare
review_trigger: the snapshot projection changing from PCA; a second consumer drawing from query.position; the headset gaining its own HNSW or the vectors blob
repo: visionclaw
domain: PROTOCOL-registry
---

# ADR-2136 — The memory-cloud query response carries the query's point in the snapshot's cloud

## Context
The headset never fetches the vectors blob or runs HNSW (ADR-2133), and the snapshot's PCA
basis was not on the wire, so it could not place a query in the cloud. Its memory search drew a
rank-order line through the sampled sidecar hits with no query point, and offered only presets
because it had no text entry. The operator's verdict from the headset was "no proper search
yet". The server already holds the basis (`project_to_3d` computed it) but threw it away after
building the snapshot.

## Decision
- **The basis is kept.** `Projection` records the column means and `Projection::projector()`
  returns a `Projector {mean, axes, scale}`. `BuiltSnapshot::projector` holds it (`None` for an
  empty sample). `Projector::project` uses the arithmetic `project_to_3d` used, in the same
  order, so a sampled row's vector maps onto that row's position bit for bit.
- **The wire gains one optional field.** `POST /api/memory-cloud/query` responds with
  `query.position: [x, y, z] | null` in the snapshot's cloud coordinates: the embedded query
  projected with that snapshot's basis and scale. It is `null` for an empty snapshot or a
  dimension mismatch, and never an error. Requests are unchanged. The field is additive: older
  clients ignore it, and the headset reads its absence as "no point".
- **The headset route starts at the point.** With a position, `memory_query::sidecar_route`
  builds query point → sampled hits in rank order (`RouteFrame::origin`). One sampled hit is
  enough. The root ring marks the query point and the answer ring the top hit
  (`RouteSamples::answer`). The caption says "route: query point → sidecar top-k (not a search
  path)". Without a position the old rank-order line, top hit last, is drawn. It is never
  presented as a search traversal.
- **Typed queries.** The Query page's Memory Search mode gains a press-fire on-screen keyboard
  (`onscreen_keyboard.gd`: digits, QWERTY, `' - . ?`, Space, Delete, Search, Cancel; 120
  characters). It opens in place of the lists inside the 532 px host. A typed query is
  searched globally and becomes a recent preset. Presets stay as shortcuts. No speech service
  is added (Invariant 10).
- **Desktop.** The desktop type carries the field; the explorer's own HNSW route is unchanged.

## Consequences
- The PROTOCOL-registry `/api/memory-cloud/query` row and the shared fixtures change with the
  wire type (`wire.json`, `memory_query_response.json`, `wireContract.ts`). A renamed or
  dropped field fails the round-trip tests on both sides.
- The point is a PCA projection, so a query near no sampled row can land in empty space. The
  route still runs to the real hits, which is the honest picture.
- Each query costs one 384 × 3 projection on the server, which is negligible.

## Verification
At the commit stamped in `verified_commit`:
- `cargo test -p visionclaw-memory-cloud`: `projecting_a_sampled_rows_vector_lands_on_its_position`
  (every row of a 120-row, 16-d sample, bit for bit), the `Projector` doc test, and the wire
  key and round-trip tests with `position`. Server lib:
  `query_position_of_a_sampled_rows_vector_is_its_snapshot_position`.
- xr-client: the `memory_query` and `memory_route` origin, answer-knot, gate and caption
  tests, and `tests/memory_query_parity.rs` reading `query.position` from the shared fixture.
- Client vitest: the `wire.test.ts` key lists (112 files, 1,264 tests). GUT on HP (218/218):
  `test_onscreen_keyboard.gd`, plus the keyboard, typed-query and scene-routing cases in
  `test_memory_search.gd`. `test_hud_batching` holds the keyboard to glyphs in the HUD font.
- HP benchmark `route_source=query` with a query point: 34 draw calls, 94,566 triangles, p99
  2.78 ms, every gate passes.
- Citations at 31bc3d3a1: `crates/visionclaw-memory-cloud/src/pca.rs:193` (`Projector`),
  `snapshot.rs:41`, `:286`; `wire.rs:121`; `src/services/memory_cloud_service.rs:637`, `:806`;
  `xr-client/scripts/hud.gd:714`.

## Re-verification — 2026-10-08 at 131f06632 (Scope key, deferred-walk fix)

Amendment from the live check: a typed query searched globally answered "0 of 50 in the sample" (the global top-50 lands in the thinly sampled reference corpus), so it drew no route; the `patterns` preset drew 14 hops from the query point. Typed queries are therefore scoped: the keyboard's Scope key cycles all of memory and the snapshot's eight most-sampled namespaces, starting in `project-state` when present (`xr-client/scripts/memory_search.gd:142` `scopes`, `:31` `DEFAULT_SCOPE`; `hud.gd:783`). Search sends `memory_typed:<scope>|<text>`. Test: `test_memory_search.gd:282`. The wire is unchanged. GUT on HP: 222/222. Follow-up at 0f8ea5af8: the scopes list puts the estate namespaces (`ESTATE_SCOPES`, `memory_search.gd:35`: project-state, patterns, coordination) first when present, because live the most-sampled eight left out `patterns`.

## Amendment — 2026-10-08: every hit is placed (`hit.position`)
A global typed query drew nothing live: its top-50 were all outside the 6,000-row sample, and
only sampled hits had a point. The server already holds the basis, so it now places every hit
the same way it places the query.

- **Wire.** Each `MemoryCloudHit` gains optional `position: [x, y, z] | null`
  (`crates/visionclaw-memory-cloud/src/wire.rs:110`): the hit's own embedding in the snapshot's
  cloud coordinates. It is on its row when sampled, where it would sit when not, and `null` when
  it can't be placed. Additive; older clients ignore it.
- **Server.** Both search queries also select `embedding::text`
  (`src/services/memory_cloud_service.rs:79`, mapped at `:621`). `BuiltSnapshot::project_literal`
  (`snapshot.rs:201`) parses and L2-normalises exactly as the snapshot build does, then projects
  with the snapshot's `Projector`. A sampled row's literal lands on its snapshot position bit for
  bit (`snapshot.rs:301` test, extended to hit literals).
- **Headset.** The route runs query point → every placed hit in rank order
  (`RouteFrame::hit_points`, `memory_route.rs:291`; built in `memory_query.rs:261`), so a query
  with no sampled hit still draws. A hit outside the sample has no sprite of its own. It gets a
  ghost mark instead: a dimmer, smaller, cool hollow ring (`ROUTE_GHOST`, `memory_route.rs:45`).
  On the HUD list it shows ☐; ● means sampled, — means unplaceable. Pressing it sends the guide
  cue to its point. The caption reads "query point → sidecar top-k (k drawn, n in sample; not a
  search path)" and the Memory-row line "Route: query point → sidecar top-k (k drawn, n in
  sample)". Without hit positions the sampled-row route is kept. The Scope key stays: a scoped
  query still has more of its hits in the sample. Marks stay ≤ k ≤ 50 (`MAX_SIDECAR` 64), so
  FrameBudget is unchanged.
- **Desktop** (amended 2026-10-08 at 4faff1eb6). Same geometry and wording as the headset:
  in the space view a thin gold line runs from the query point through every placed hit in rank
  order, a hit outside the sample is a dimmer, smaller, cool hollow ring, and the query point is
  a white dot (`TrajectoryLayer.tsx:717`). The placement and caption mirror
  `memory_query::caption` and `memory_route::agreement_line` (`sidecarRoute.ts:64`). The panel
  labels a ghost "outside the sample · drawn" (`MemoryExplorerPanel.tsx:347`), and clicking one
  flies to its point (`cameraFocus.ts:139`). The explorer's own HNSW tube over the sample is
  unchanged and still the thick route.

Verification at 8e5ab0dc2: `cargo test -p visionclaw-memory-cloud` passes 47 tests and 19 doc tests,
both fixtures round-trip, and the hit-literal case is in `snapshot.rs:301`. Server lib passes
1,568 and clippy `-D warnings` is clean. The xr-client workspace passes 551 (`memory_route.rs:1885`,
`memory_query.rs:719`), and clippy and fmt are clean. Client vitest passes 1,264 and tsc is clean.
On HP, GUT runs 222/222 and the guard reports 31/31; the glyph guard rejected `○`, so the list
uses `☐`. The HP benchmark query route, with half its 49 hits as ghosts, holds 34 draw calls,
94,566 triangles and p99 2.78 ms; every gate passes.

## Re-verification — 2026-10-08 at c54ab03cb (headset route line factor)

`xr-client/rust/src/memory_route.rs` changed: the headset tube, beads, comet
and guide dots draw at `XR_ROUTE_THICKNESS_SCALE` / `XR_ROUTE_GLOW_SCALE` 0.1
(`:72`, `:75`; `build_route_mesh` `:806`, `bead_buffer` `:1130`). The route
still runs query point → every placed hit in rank order and the caption is
unchanged, so this decision holds as written.

## Re-verification — 2026-10-08 at 43838bf00

The walk fix (470dd26ae) changed `xr-client/rust/src/memory_route.rs`. It adds a separate headset scale for the animated walk (XR_WALK_THICKNESS_SCALE 1.0, XR_WALK_GLOW_SCALE 0.5, a comet minimum of 0.5° at 15 m) while settled route lines keep XR_ROUTE_THICKNESS_SCALE and XR_ROUTE_GLOW_SCALE at 0.1, and makes the walk replay for every route source (relay, preset, typed). The geometry, the query point and the rank-order route are unchanged, so this decision holds.

## Re-checked at b4a175412 (2026-10-19)

**Holds.** Governed changes since 43838bf00: `src/services/memory_cloud_service.rs` gains the expiry predicate on every read query (ADR-2133 amendment 2026-10-19), which only removes expired rows from what the queries return; `memory_route.rs` adds the `RouteGate` reload guard. The projection, `query.position` and `hit.position` are unchanged. Anchors at HEAD (the earlier `:637`, `:806`, `:79` citations have moved with the expiry macro):
- **Basis kept:** `Projection::projector` (`crates/visionclaw-memory-cloud/src/pca.rs:170`), `Projector` (`:193`) and `Projector::project` (`:212`); `BuiltSnapshot::projector` (`snapshot.rs:41`), `project_literal` (`:201`), `projecting_a_sampled_rows_vector_lands_on_its_position` (`:301`).
- **Wire:** `MemoryCloudHit.position` (`wire.rs:110`) and `QueryEcho.position` (`:127`), both `Option<[f32; 3]>`.
- **Server:** the search queries select `embedding::text` (`memory_cloud_service.rs:98`, `:114`, `:133`); each hit is placed via `project_literal` (`:663-665`) and the query via `query_position` (`:685`, `:854`); test `:1032`.
- **Headset:** `sidecar_route` builds origin and `hit_points` (`xr-client/rust/src/memory_query.rs:261-306`), `RouteFrame.origin` and `hit_points` (`memory_route.rs:355-360`), `ROUTE_GHOST` (`:45`), `MAX_SIDECAR` 64 (`:152`); the keyboard caps a query at 120 characters (`onscreen_keyboard.gd:28`) and sends `memory_typed:<scope>|<text>` (`hud.gd:919`); scope handling at `memory_search.gd:31`, `:35`, `:143`.
Not re-run: no build was permitted.

Re-verified 2026-10-30 at c75004696: `crates/visionclaw-memory-cloud/src/wire.rs` gains the optional `SidecarResults.jev` note (`JevRerankNote`, absent from the JSON unless a rerank was accepted) and `memory_cloud_service.rs` gains `apply_jev`; `QueryEcho.position` and `MemoryCloudHit.position` are unchanged (`wire.rs:110`, `:127`). `xr-client/scripts/memory_search.gd` gains `set_http_base` for backend switches. The query point still travels with the response. Anchors at HEAD: `project_literal` use `memory_cloud_service.rs:685`, `query_position` `:912`; `memory_search.gd` `DEFAULT_SCOPE` `:31`, `scopes` `:152`; `hud.gd` `_build_memory_keyboard` `:836`, `set_memory_scopes` `:901`, `memory_typed:` `:930`. The statement 'the wire is unchanged' in the scope amendment is now true of the position fields only: `sidecar` may also carry `jev`. The decision holds.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `c75004696`: `bd170e81a` only (`cargo fmt --all`) in `crates/visionclaw-memory-cloud/src/wire.rs` and `src/services/memory_cloud_service.rs`. I re-ran `rustfmt --edition 2021` on each Rust file as of `bd170e81a^` and got byte-for-byte what `bd170e81a` committed, so no Rust token changed. Lines moved: `query_position` is now defined at `memory_cloud_service.rs:922` and called at `:714` (cited `:685`, `:854`), and `project_literal` is at `:693`. **Decision unaffected.** Re-run: `git diff c75004696..7bd25427e -- <verified_paths>`. Checked by reading that diff and re-running rustfmt; no test was re-run for this stamp.

## Note — 2026-12-21: `memory_flash` bypassed the read gate, and no longer does

**The defect.** Reading the memory cloud needs `PowerUser`, but `memory_flash` frames carry the memory key and namespace and went to every connected session, whatever its role. In a debug or `dev-auth` build that included sessions that had not signed in; a release build refuses those at the upgrade.

**The change.** Each broadcast now names its audience, and the coordinator sends it only to sessions whose access admits it. The access is computed on the server when the session authenticates, from the level the REST routes check; no field the client sends takes part. `memory_flash` goes to verified power users and administrators, and, like the REST route, not to the development token.

**The same fault in three more frames,** corrected with it: `enrichment_decision`, `broker:new_case` and `broker:case_decided` went to everyone although `/api/broker/*` needs `PowerUser`. They now go to sessions those routes accept.

**Two limits.**
- The access is taken when the session authenticates. A role that is withdrawn takes effect at the next authentication or reconnection, not in an open session.
- A session below power user no longer sees the embedding cloud pulse or an agent drift towards it.

**Tests:** `memory_keys_reach_only_sessions_that_may_read_the_memory_cloud` and `broker_events_reach_only_sessions_that_may_read_the_broker_inbox` failed before the change. Restricted frames are also no longer buffered for a disconnected session or written to the debug log.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`memory_route.rs` loses the unused `query_text` getter. The query point is decoded and drawn as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`xr-client/rust/src/memory_route.rs`: `77358b7fc` removes functions and signals that nothing called, here `query_text`. The query point and its parsing are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`memory_route.rs`: comments and one test name. No constant or code changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`memory_route.rs` lost `held_render_priority`, a door only a constant's test used. The query response and the route built from it are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`onscreen_keyboard.gd` changes one comment.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`memory_route.rs`: a route's rings are marked, so that they are drawn with its beads. What the response carries is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`memory_search.gd` signs its query for the text of its body. The request and the response keep their shape.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 18 clauses hold, 1 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

7 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- An embedder of another dimension fails the whole query, instead of leaving the position empty (`memory_cloud_service.rs:633`). (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- The snapshot keeps its PCA projector (mean, axes, scale), and None for an empty sample (`crates/visionclaw-memory-cloud/src/pca.rs:170`, `snapshot.rs:41`)
- A sampled row's vector projects onto that row's position bit for bit (`crates/visionclaw-memory-cloud/src/pca.rs:212`, `snapshot.rs:301`)
- The query response carries optional query.position in the snapshot's coordinates; the request is unchanged (`crates/visionclaw-memory-cloud/src/wire.rs:127`, `src/services/memory_cloud_service.rs:714`)
- query.position is null for an empty snapshot (`src/services/memory_cloud_service.rs:922`)
- Amended: each hit carries an optional position from its own embedding, null if it cannot be placed (`crates/visionclaw-memory-cloud/src/wire.rs:110`, `memory_cloud_service.rs:116`)
- Amended: with a query point the headset route runs from it through every placed hit in rank order (`xr-client/rust/src/memory_query.rs:261-306`, `memory_route.rs:1352`)
- Without a query point the headset draws the old rank-order line, top hit last, when two or more hits are sampled (`xr-client/rust/src/memory_query.rs:268-272`)
- The headset caption never presents a drawn sidecar route as a search path (`xr-client/rust/src/memory_query.rs`)
- Amended: a hit outside the sample gets a dimmer, smaller, cool ring; the list marks hits ●, ☐ or — (`xr-client/rust/src/memory_route.rs:45-47`, `memory_query.rs`)
- Amended: pressing a hit outside the sample sends the guide cue to its point (`xr-client/scripts/memory_search.gd:255-269`, `xr-client/rust/src/memory_route.rs`)
- A press-fire keyboard, 120 characters at most, replaces the lists while a query is typed (`xr-client/scripts/onscreen_keyboard.gd:28`, `hud_keyboard.gd`)
- Amended: a typed query uses the Scope key's choice, starting at project-state if sampled, else all memory (`xr-client/scripts/memory_search.gd:153-181`, `hud_find_pages.gd`)
- A typed query becomes a recent preset (`xr-client/scripts/memory_search.gd:328`, `xr-client/rust/src/memory_query.rs:415`)
- This decision adds no speech service; hold to talk came later (ADR-2262) and cannot run a memory search (`xr-client/rust/src/voice_command.rs:48`, `voice_control.gd:793-797`)
- Amended: the desktop space view draws a gold line through placed hits, ghost rings and a white query dot (`client/src/features/visualisation/memoryCloud/TrajectoryLayer.tsx:230-256`, `sidecarRoute.ts:64`)
- Amended: memory_flash goes only to verified power users and administrators, not to the development token (`src/handlers/memory_flash_handler.rs:77`, `crates/visionclaw-actors/src/messages/client_messages.rs`)
- Amended: enrichment and broker case frames go only to sessions the broker routes accept, development token included (`src/services/broker_events.rs:74`, `src/handlers/enrichment_proposals_handler.rs:1703`)
- Amended: the coordinator never logs broadcast text, though the flash handler debug-logs the memory key and namespace (`src/actors/client_coordinator_actor.rs:1782-1789`, `src/handlers/memory_flash_handler.rs`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

`memory_search.gd`: a 401 and a 403 have new words, and their reason stands in the notice. The request, its answer and the route drawn from it are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`memory_search.gd` has new words for a refused search, from `refusal.gd`, and shows them for longer. The request, the route and the reading of the answer are unchanged. The clauses hold, with the difference listed earlier.
