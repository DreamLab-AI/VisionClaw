---
id: ADR-2206
title: Community hulls show cores, bridges and grounded labels
date: 2026-11-20
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: [src/services/community_labels.rs, src/handlers/api_handler/analytics/community_labels_handlers.rs, src/actors/gpu/clustering_actor.rs, client/src/features/graph/utils/communityLabels.ts, client/src/features/graph/components/ClusterHulls.tsx]
owner: jjohare
review_trigger: the nearest-community-distractor blind match (follow-up), any change to the core rule or its thresholds, XR adopting the endpoint, or a second consumer of `stableId`
repo: visionclaw
evidence_class:
acceptance_boundary:
---

# ADR-2206 — Community hulls show cores, bridges and grounded labels

Amends [ADR-031](../archive/adr/ADR-031-gpu-analytics-correctness-and-wiring.md) D6 (archive; rationale only). The living documents are [PROTOCOL-registry](../PROTOCOL-registry.md) (endpoint) and [XR-client](../XR-client.md) (hulls).

## Context

Measured offline on the live layout (21 Leiden communities with id > 0; id 0 = 507 unassigned nodes):
- All-member hulls are impure: median 2σ-ellipsoid intrusion 0.80 (other communities' nodes inside the hull). D6 therefore kept community hulls opt-in (`communityFallback`, off) and the community signal is colour only.
- The **core** (members whose 15 nearest layout neighbours are ≥50% the same community) is a median 22% of a community and cuts intrusion to 0.42 (c12 0.58 → 0.05). Five communities have a core ≤5: no hull, label only.
- 3,758 members lie outside their core (bridges); 1,322 nodes split their neighbours ≥30%/≤70% between two communities.
- Labels: c-TF-IDF terms matched hidden labels 24/24 in a blind test (deepseek judge, random distractors); the dominant-domain baseline matched 23/24, so the test is at ceiling. Deterministic labels are adopted; LLM naming is not (no measured gain). A nearest-community-distractor re-test is a follow-up.
- All nodes are currently `public`; the endpoint must nevertheless hold under ADR-050/ADR-2003 when they are not.

## Decision

1. **Label service** (`src/services/community_labels.rs`, pure). For the detection run the wire carries, per community: `size`, `core` members, c-TF-IDF `terms` (top 3; English plural stemming so "Agent · Agents" merge; unigrams + bigrams; score `(f/total)·ln(1 + mean_total/corpus_count)`; terms need ≥3 in the community and ≥5 overall; the displayed form is the most frequent surface form), `domainMix` (top 3 with shares; `crossDomain` when the top share <50%) and 3 `exemplars` ranked by asserted in-community degree, excluding domain roots, non-class nodes and non-asserted edges. Only ontology classes (`type = ontology_node` with a domain) supply terms, domains and exemplars.
2. **Core from positions, topology as fallback.** The handler reads the layout positions `GetGraphData` holds, the same source `GET /api/graph/data` serves (measured to track the wire within <0.2 units on the live layout) and applies the evidence rule by brute-force kNN (k=15, share ≥0.5). If any member lacks a finite position, all positions coincide, or the view exceeds 20,000 nodes, the same share rule runs over graph neighbours instead. `hasHull` = `coreSize > 5`.
3. **Per-caller computation.** The handler computes over `caller_view` (public or owned), so the IDF background, `size`, `coreSize`, `coreIds`, terms and exemplars are all the caller's view; a hidden node moves none of them. Results are cached 20 s per (generation, caller).
4. **Stability.** `StableRegistry` (updated by `ClusteringActor` after the modularity gate, from the post-gate `community_id` values, so a rejected partition is a new generation with no communities; the registry is read and written outside the analytics lock, so for an instant a request can pair the new ids with the previous generation, which the freshness guard absorbs) matches each new community to the previous run by Jaccard ≥0.5, best pair first, each side claimed once; unmatched communities get a fresh `stableId`. Wire `community_id` was the rank by size until 2026-12-24 and is the stable id since (see the amendment). The registry matches over the whole graph (ids only; no text), so identity does not depend on the caller.
5. **Endpoint** `GET /api/analytics/communities/labels` → `{generation, communities:[{communityId, stableId, size, coreSize, coreIds, label, terms, domainMix, crossDomain, exemplars, hasHull}]}`, recorded in PROTOCOL-registry 0.1.24. **Freshness guard:** the wire carries no run counter, so the client keeps an entry only when at least 90% of the `coreIds` and `exemplars` ids it holds still carry that entry's `communityId` locally (a chip with no sample ids needs a non-zero local count no larger than `size`), ignores a response whose `generation` is older than the one applied, and refetches when its partition signature changes (≥5 s apart; 60 s heartbeat; a slow response is never cancelled by a re-render). It does not compare `size` with its own count: `size` counts pages and domain roots the client may filter out. A stale entry draws nothing.
6. **Desktop client.** `ClusterHulls` draws community hulls around `coreIds` only, coloured by the shared group rule keyed on `stableId`, when no DBSCAN `cluster_id` exists (server `cluster_id` keeps precedence, unchanged from D6; the live wire carries `cluster_id = 0` on all 9,688 nodes because nothing schedules DBSCAN or K-means by default, so core hulls are what a default user sees. If a DBSCAN run does set `cluster_id`, its hulls draw instead and the names still show over them, in the community colours: a known, accepted overlap). The all-member `communityFallback` hull stays an opt-in legacy tier and is consulted only when no core hull is drawn. A name (`label` alone) sits at each core centroid; communities without a hull get the same at their members' centroid. The domain mix, marked cross-domain, is the tooltip of the community's legend row (the "Other" row lists it for each named community it holds); while the legend shows no communities, the leading domain and the marker are a smaller line under the name (the whole mix there crowds out other names). Settings `visualisation.clusterHulls.labelsEnabled` (default true) and `bridgesEnabled` (default false). Bridges = wire members of a hulled community outside its `coreIds`, highlighted through the existing emphasis writer (`emph:community-bridges`).

   *Amended 2026-12-23 (colour, names, hull drawing):*
   - **One colour rule** (`client/src/features/graph/state/groupColours.ts`). Nodes, hulls, names and the legend ask the same function. The twelve largest communities take a palette whose pairs differ by a CIEDE2000 of at least 12 in normal, protanopic and deuteranopic vision, at 3:1 or better on the backdrop; every other community is one neutral grey, the legend's "Other" row. The key is `stableId`, or the wire id until labels arrive. DBSCAN clusters use the same rule, and a hull stays grey while the nodes are coloured by the other grouping.
   - **Names are glyphs** in the ADR-2186 label pass, placed in its collision grid before node titles and nudged up or down when their spot is taken. The DOM labels are gone.
   - **Outline plus a light fill.** Each hull has a silhouette outline (one draw for all hulls, `HullOutlineMaterial.ts`) and a single-sided fill at 0.08. The earlier 0.25 double-sided fill was chosen because a fainter one could not be seen; the outline now does that job, so the two change together. A stored `opacity` still means the fill's opacity; 0 hides the outline too.
   - **Legend across runs.** The legend puts a name on a row only when the entry passes the freshness guard of D5. A community isolated from the legend is followed to its new wire id by member overlap (Jaccard ≥0.5, the D4 rule) and released when it has no match.
   - A hull whose members are all greyed out by a filter fades and loses its outline and name.
   - XR still colours by the wire id's hue, so desktop and headset colours differ until XR adopts this palette.

   Split nodes (the 1,322 two-community nodes) are not shipped: a follow-up with its own measurement.
7. **XR** renders none of this yet. Plan (in XR-client): fetch the same endpoint, take centroids from the 3,000-node subset, label from the existing label budget; deferred because `hulls.rs` is a separate Godot layer with its own draw-call budget.

## Consequences

- Hulls shrink to the dense parts of communities, labels explain them, colours stay with a community across re-runs. Five of 21 communities show a chip, not a volume.
- The endpoint costs an O(n²) kNN per (generation, caller) per 20 s on the blocking pool (≈10k nodes: well under a second); above 20k nodes it silently becomes topology-core.
- `generation` counts runs since process start and resets on restart; the size check, not the generation, is what protects a client.
- Labels use `label` and `definition` text of visible classes only; a caller who owns private nodes sees terms drawn from them, and only they do.
- Not done: stemming beyond plurals (so "render"/"rendering" stay apart), split-node list, XR, a nearest-community-distractor blind match.
- Client tests of the three hull rules are on the pure helpers (`communityLabels.ts`), not on the R3F component, which needs a canvas; the component wiring was type-checked and run only through the registry tests, not rendered.

## Expectations (EDD)

| ID | Behaviour | Counterexample that falsifies it | Evidence |
|---|---|---|---|
| E1 | c-TF-IDF over a hand-sized corpus merges "agent"/"agents" and names a community by its distinctive term, displayed as the commonest surface form. | A label listing both `agent` and `agents`, or a corpus-wide term outranking a distinctive one. | Rust unit tests |
| E2 | Domain mix sums over class members and flags `crossDomain` only when the top share is below 0.5. | A 3-of-7 community not flagged, or a 0.5 community flagged. | Rust unit test |
| E3 | Exemplars exclude domain roots, pages and non-asserted edges and rank by in-community asserted degree. | A root, page or inferred-edge-only node among them. | Rust unit test |
| E4 | Core follows positions when every member has one and the share rule otherwise; `hasHull` needs `coreSize > 5` (default). | A stray node inside another cluster counted as core; a hull for a small core. | Rust unit tests |
| E5 | Stable ids survive a renumbered run, a split keeps the identity only for the ≥0.5 part, and nothing is claimed twice. | Colour jump after a re-run; two communities sharing one `stableId`. | Rust unit tests |
| E6 | A node the caller cannot see changes no term, count, core id, exemplar or IDF weight. | A private member's unique term in an anonymous label, or `size` counting it. | Rust handler tests (anonymous, stranger, owner, filter off) |
| E7 | The client draws a hull only for `hasHull` communities with a non-empty core, a chip otherwise, nothing for an entry whose ids carry other communities locally (but still draws when a type filter hides some members), ignores an older `generation`, unwraps the `{success, data}` envelope, and a slow fetch survives re-renders. | A hull for a chip community; a label drawn on ids from another run; every entry stale under a type filter; no labels at all. | vitest on `communityLabels.ts` and `useCommunityLabels.ts` |
| E8 | On the live layout, core hulls keep the measured purity (core intrusion median ≈0.42 vs 0.80). | Median core intrusion above the all-member value. | **Not yet re-measured end to end**; offline analysis only (Context) |

## Verification

Worktree `feat/adr-2206-community-hulls`; `implementation_status: partial` and `activation_status: inactive` until E8 is measured live and a viewer has looked at the result.

**Red first (Rust).** With the module present and every function a stub returning an empty value, `cargo test -p visionclaw-server --lib community_labels` failed 11 of 11 on assertions (not compile errors); result line `test result: FAILED. 0 passed; 11 failed; 0 ignored; 0 measured; 2135 filtered out`. A second red pass on the client followed review: the response-envelope test failed before the unwrap fix (`fetchCommunityLabels` returned null for `{success, data}`), and the freshness tests failed on the changed `planCommunityLayers` signature; the hook test (`useCommunityLabels.test.tsx`) was written against the corrected hook, so the re-render-cancels-the-fetch defect was found by review and is covered by a green test, not shown red. The handler tests and the TypeScript helper tests were written together with their code and were not run red separately.

**Green.**
- `cargo test -p visionclaw-server --lib community_labels` → 15 passed (11 in `services::community_labels`, 4 in `analytics::community_labels_handlers`).
- `cargo test -p visionclaw-server --lib` (whole lib, `CARGO_TARGET_DIR` outside the tree) → 2122 passed, 0 failed, 28 ignored (GPU).
- `npx vitest run src/features/graph src/features/control-center` → 88 files, 676 tests passed (`communityLabels.test.ts` and `useCommunityLabels.test.tsx` are new; registry counts bumped for the two new settings).
- `npx tsc --noEmit -p client` → no errors.
- `node scripts/adr-index-gen.js docs/adr` fails with 36 validation errors, all stale `verified_commit` on pre-existing ADRs (none names ADR-2206; the count is the same with this change stashed), so the ADR README index was not regenerated.
- Not run: the live endpoint, the Godot client, a rendered desktop view, E8.

## Amendment — 2026-12-24: communities go on the wire under their stable id

`community_id` was a community's rank by size. When two communities changed places, a client that colours by the
number alone, as the headset does, swapped their colours. Now `StableRegistry::assign` matches a run first and
`community_id` is the matched id, so `communityId` and `stableId` are equal in answers over the whole graph's run.
The frame, the endpoint and 0 for "none" are as they were. After a restart the numbers begin at 1, largest first.

- **Matching looks only at communities with a page in common.** Every page without a link is a community of its own,
  and comparing 50,000 communities with 2,000 took 15 s before the colours were sent.
- **Numbers stay small.** The number of a community that is gone rests for ten runs, then the lowest free one goes
  to the next new community. With 12 communities, one of them replaced at each of 10,000 runs, no number is above 23.
- **Colours in the headset.** Its hue is `fract(number * 0.618)`. Up to 12 the hues of any two numbers are at least 0.056
  of the circle apart, up to 20 at least 0.034, up to 33 at least 0.021. So two large communities can look alike when many have come and
  gone; the desktop's palette by size does not have that limit.
- **Restricted views.** The numbers on a socket and on the labels endpoint are those of the whole graph's run for every
  caller, as before (D4). As ranks they had no gaps, so a gap told a caller that a community exists of which they see
  nothing, and every rank could move with a hidden change. Now numbers are missing for other reasons too, and one
  stays while its community does. That a visible node's grouping was found with hidden nodes in it remains, as D4 accepts.
  The detection route for such a caller numbers its own groups from their view alone.

## Note 2026-12-25: names of communities look like names of areas

A community's name (D6) was its colour with a fixed 40 % of white, which made nearly every name white and like a page's
title. It is now set in capitals, as maps set the names of areas, and its colour is lightened only up to a relative luminance of
0.45, 9.5:1 on the backdrop (`nameCss`). Capitals are wider, so where names crowd, some page titles and a few names of
small communities give way (`areaName`). The legend and the panels keep the name as the server writes it. A count under the
name was tried and dropped: it repeated the legend and crowded the page titles. In the same step the second line of any label
stands under the first by its own height, as callers reserve it; under a large name it used to land on its neighbours
(`textLayout.test.ts`).

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors/gpu/clustering_actor.rs` changed in what it remembers of a chosen run (ADR-2244). The stable numbers, the quality gate and the labels, on which this record rests, were read and are untouched. The decision is unaffected by this change.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors/gpu/clustering_actor.rs` gained a test and, in test builds only, an answer to give in place of a run on the card. The stable numbers, the quality gate and the labels are untouched. The clauses hold.
