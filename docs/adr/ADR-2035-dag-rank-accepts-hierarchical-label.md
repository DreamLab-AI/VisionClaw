---
id: ADR-2035
title: DAG-rank detection ranks subClassOf provenance, not the collapsed 'hierarchical' label
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/actors/gpu/force_compute_actor.rs, crates/visionclaw-domain/src/models/edge.rs, src/services/github_sync_service.rs, src/services/inferred_edge_materialiser.rs, src/services/semantic_type_registry.rs]
owner: jjohare
review_trigger: a producer that writes a 'hierarchical' subclass edge without rdfs:subClassOf in owl_property_iri (it would silently stop ranking), a store path that drops vc:owlProperty, or a new producer of explicit subclass_of labels
repo: visionclaw
domain: XR-client
lineage: distils legacy ADR-141 (constrained-layout engine) and ADR-138 (GPU force-channel registry); label-accept landed 73540faa0, stale doc-comment corrected eac01130; amended 2026-10-02 to rank on provenance (N-14)
---

# ADR-2035 — DAG-rank detection ranks subClassOf provenance, not the collapsed 'hierarchical' label

> **Current state, 2026-12-21.** Two statements below are superseded: the test conflict in Consequences is resolved (see the later notes), and domain spokes are written as `domain_member`, not `hierarchical` (`src/services/github_sync_service.rs`, `domain_membership_edge`).

> **Amended 2026-10-02.** The Decision below is the current one. The original
> 2026-08-31 decision (accept the bare `hierarchical` label) is kept under
> *Superseded decision* for the record; see *Amendment — 2026-10-02* for why it
> was wrong and what replaced it.

## Context

`compute_dag_ranks` ranks nodes only along edges that
`is_directed_hierarchy_relation` accepts. This deployment's ingest collapses subclass
provenance to a generic `"hierarchical"` label rather than emitting explicit
`subclass_of`. With that label rejected, no edge qualifies, every node stays unranked,
and Radial: DAG plus the Hierarchy toggle are silently inert. The same collapsed label
also feeds the fold endpoint (fold.rs).

## Decision

The DAG ranker layers an edge only when the edge **asserts class subsumption**,
`source rdfs:subClassOf target` (`Edge::asserts_subsumption`,
`crates/visionclaw-domain/src/models/edge.rs`). That holds for the explicit
`is_subclass_of` / `subclass_of` / `SUBCLASS_OF` labels, and for a
`hierarchical` / `HIERARCHICAL` edge **only** when its `owl_property_iri` is
`rdfs:subClassOf`. The `hierarchical` label on its own is a force category,
never a relation.

Domain-root spokes from `materialise_domain_roots` carry their own label,
`domain_member` (`DOMAIN_MEMBER_EDGE_TYPE`), with the spring configuration they
had before. Reasoner-materialised subclass edges carry `rdfs:subClassOf`
provenance like asserted ones.

### Superseded decision (2026-08-31)

`is_directed_hierarchy_relation` accepted `"hierarchical"` / `"HIERARCHICAL"`
alongside the explicit subclass strings, on the premise that ingest never reused
the label for anything but subclass. The risk it accepted: if domain-membership
edges ever reused `"hierarchical"`, ranks would be fabricated from non-subclass
structure.

## Consequences

- Radial: DAG and the Hierarchy toggle rank correctly on the deployed graph.
- The accept is coupled to ingest behaviour; a change to how ingest labels edges can
  silently over- or under-rank.
- The current function doc-comment agrees with acceptance. The existing predicate
  test still rejects the collapsed label; see the closeout extension for this
  unresolved test/producer-contract conflict.
- Governing-doc Invariant 7. See `docs/XR-client.md`.

## Verification

Re-verified at `eac01130`: `src/actors/gpu/force_compute_actor.rs:586` the `matches!`
set includes `"hierarchical" | "HIERARCHICAL"`; the doc-comment at `:576–579` —
previously stale, asserting the label was EXCLUDED — was corrected in this change to
state it IS accepted, so code and comment now agree.

## Closeout extension — 2026-09-04

CP-01/02/06/08. Owner remains jjohare with ingest/layout/XR maintainers. Complete/live is retained for the scoped label-accept implementation. The source comment now agrees with acceptance, but the existing predicate test still expects hierarchical to be rejected. The unchanged extracted predicate/test fails on that label. This reveals a contract/test conflict, not evidence that current deployed ingest has the wrong edges.

**Acceptance condition:** Ratify the collapsed label's producer semantics with subclass and domain-membership fixtures, reconcile the stale test, and verify orientation, mixed cyclic/disconnected inputs, rank upload and displayed layout. Reopen on ingest labels, edge provenance, ranking or folding changes. See [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#xr-control-coverage-and-hierarchy-semantics) and [extracted test receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/xr-decision-probe.json). No full actor suite or GPU layout ran.

## Acceptance progress — 2026-09-05

**The stale test is reconciled.** The conflict was in the test, not the predicate:
`directed_hierarchy_relation_accepts_only_class_subsumption` asserted that
`hierarchical` must be rejected, contradicting both the implementation and this
ADR's accepted decision. The test is renamed
`directed_hierarchy_accepts_subsumption_and_the_collapsed_label` and now asserts
the ratified contract — explicit subclass labels **and** the collapsed
`hierarchical`/`HIERARCHICAL` label are accepted; symmetric relations
(`equivalent_class`, `same_as`), the separate property hierarchy
(`sub_property_of`) and membership-flavoured labels (`member_of`, `belongs_to`)
are not.

The reason the collapsed label is accepted is recorded in the test itself: it is
what this deployment's ingest writes for a subclass edge, matching the fold
endpoint, and without it DAG ranks stay unranked and the Radial: DAG / Hierarchy
layouts go silently inert. Rejecting the label its own ingest emits would restore
the very failure the accept was introduced to fix.

**The cost is recorded, not hidden.** Ratifying the collapsed label means a
producer reusing it for domain membership contributes edges ranked as if they were
subsumption. New fixtures make that explicit rather than leaving it as a caveat in
prose:

- `a_subclass_fixture_ranks_by_depth_from_its_root` — Entity → Animal → {Dog, Cat}
  under explicit subclass provenance; siblings share a layer.
- `a_domain_membership_fixture_ranks_identically_under_the_collapsed_label` —
  repo → dir → {file, file} under `hierarchical`, asserted to produce a rank vector
  **identical** to the subclass fixture. The predicate cannot separate them,
  because the label carries no provenance to separate them by. Distinguishing the
  two requires a producer-side label change; no consumer predicate can recover it.
- `mixed_subclass_and_membership_edges_share_one_rank_space` — when both producers
  write the collapsed label into one graph the ranker sees a single hierarchy, and
  shortest-depth multi-source BFS means a membership shortcut lifts a
  deeply-subsumed class up a layer.
- `nodes_outside_any_hierarchy_edge_stay_unranked` — rank `-1.0` is the opt-out
  from the radial bias; an empty hierarchy seeds nothing.
- `a_wholly_cyclic_hierarchy_is_seeded_deterministically` — a pure cycle has no
  natural root, so the lowest participating index is seeded. Rank is a layout
  projection, not a proof that the input is a DAG.

**Tests run.** `cargo test --lib --no-default-features dag_rank_tests` — 14 pass
(9 pre-existing, 5 new/renamed). The previously-failing extracted predicate case
now passes against the unchanged implementation.

**Governed paths changed.** `src/actors/gpu/force_compute_actor.rs` (test module
only; `is_directed_hierarchy_relation` and `compute_dag_ranks` are unmodified).

**Open.** The producer-side provenance question stands: a predicate match still
cannot establish that every collapsed edge represents subclass. Ratifying the
label is a decision about what this ingest emits, not evidence about it — actual
ingest fixtures from the live producer, rank-buffer upload and displayed layout
were not exercised, and no GPU layout ran. Complete/live is retained for the
scoped label-accept implementation.

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed change since `eac011303`:** `src/actors/gpu/force_compute_actor.rs`,
carried in the `346fff7af` actor trim and the `da2f5cac7` GPU consolidation. The
predicate itself was not part of either refactor.

**The accept still stands.** `is_directed_hierarchy_relation` is at
`src/actors/gpu/force_compute_actor.rs:581`, and its `matches!` arm at `:587`
still reads
`"is_subclass_of" | "subclass_of" | "SUBCLASS_OF" | "hierarchical" | "HIERARCHICAL"`
(cited `:586` — the line moved by one). The doc-comment at `:576-580` still
states the generic label **IS** accepted, so code and comment continue to agree,
and the rationale comment naming this deployment's ingest is at `:582`. The
predicate's only consumer is unchanged at `:1247`.

**The test/producer-contract conflict recorded in Consequences is resolved.** The
Consequences bullet says "the existing predicate test still rejects the collapsed
label; see the closeout extension for this unresolved test/producer-contract
conflict." At HEAD that test no longer exists under its old name: it is
`directed_hierarchy_accepts_subsumption_and_the_collapsed_label` at `:4563`, and
it asserts the ratified contract rather than contradicting it. The bullet is now
historical; the conflict is closed, not merely re-described.

**Still open:** ratifying producer semantics with subclass *and*
domain-membership fixtures, and verifying rank upload and displayed layout, still
need ingest fixtures and a GPU layout run. Neither ran here. The risk the
Decision knowingly accepts — domain-membership edges reusing `"hierarchical"`
would fabricate ranks — is unchanged and remains the `review_trigger`.

**Commands run:** `git diff --stat eac011303..HEAD --
src/actors/gpu/force_compute_actor.rs`; `grep -n
'hierarchical|HIERARCHICAL|is_directed_hierarchy_relation'
src/actors/gpu/force_compute_actor.rs`; `cargo test --lib --no-default-features
hierarchy` → **8 passed, 0 failed** (1259 filtered out).

## Re-verification — 2026-10-02 at 7b6330608: review trigger fired (open drift, owner action)

**Governed change since `b0bc275f6`:** `src/actors/gpu/force_compute_actor.rs:1175` now takes domain class IDs from `vault_core::domains::domain_class_id` (`805219679`, ADR-2118). The predicate is untouched. `is_directed_hierarchy_relation` is still at `:581`, its `matches!` arm at `:587` still includes `"hierarchical" | "HIERARCHICAL"`, and its only consumer is at `:1240` (cited `:1247`).

**The Decision's premise no longer holds at this revision.** The Decision accepts the collapsed label "because its ingest does not do so", meaning ingest does not reuse `"hierarchical"` for domain membership. The code now does exactly that:

- `src/services/github_sync_service.rs:919-927`: `materialise_domain_roots` writes an `Edge { source: root_id, target: member_id, edge_type: Some("hierarchical") }` from each domain root to every member node. Domains come from `DOMAIN_ROOTS`, now eight.
- Until `7b6330608` this was dormant. `load_nodes_in_graph` returned `group: None` for every node, so `materialise_domain_roots` found no members and wrote no edges. The old `tests/corpus_local_sync.rs` assertion said so: "no domain roots are materialised". `7b6330608` round-trips `vc:group` (`src/adapters/oxigraph_graph_repository.rs:239`) and falls back to `source_domain` (`:1462`). Every node with a recognised domain therefore now gets a domain-membership edge under the collapsed label. The updated tests assert that the roots exist.
- `force_compute_actor.rs:1240-1247` reads every accepted edge as `source` = child, `target` = parent. A domain edge is root → member, so the ranker sees each **domain root as the child of all its members**. Orientation is inverted, not just mixed in. This goes beyond the shortcut risk that `mixed_subclass_and_membership_edges_share_one_rank_space` documents.

This is the `review_trigger` ("reintroduces domain-membership edges under that same label"). No ingest fixture or GPU layout ran here, so the effect on displayed Radial: DAG / Hierarchy layouts is inferred from source, not observed.

**Not resolved here, and the Decision is not edited.** The owner must choose one of two remedies. One is a producer-side label for domain-membership edges, such as `domain_member`, that the predicate rejects; that keeps this Decision valid. The other is a successor ADR that accepts membership ranks and fixes their orientation. `verified_commit` records the revision this finding was verified at. It does not certify that the Decision holds there.

## Amendment — 2026-10-02: rank on provenance; membership gets its own label (N-14)

**What was seen.** The running stack (pre-fix binary, compiled 16:38-16:52Z)
logged `Uploaded DAG ranks — 16196 hierarchy edges` at 16:57:39Z, fifteen
seconds after the sync wrote `6400 domain root edges for 8 domains`: 9796
subclass edges plus exactly the 6400 membership edges. A census of
`GET /api/graph/data` shows the two populations cleanly: 9796 `hierarchical`
edges with `owl_property_iri = rdfs:subClassOf`, 6400 `hierarchical` edges with
no provenance, all of them domain spokes. Re-running `compute_dag_ranks`' BFS on
that graph puts **every one of the eight domain roots at rank 1, the child of
its own members**, with 36 to 533 members per domain ranked above it, and pulls
1373 nodes that have no subclass edge into the rank space through membership
alone (8398 ranked against 7025). Evidence:
`.claude/evidence/adr-2035/2026-10-02T1701Z-rank-analysis.txt`; the Radial: DAG
view at that moment is `.claude/evidence/adr-2035/2026-10-02T1701Z-radial-dag-prefix.png`
(at 9473 nodes the roots cannot be singled out by eye, so the rank analysis is
the decisive record, not the screenshot).

**The premise was false, and so was the claim it rested on.** The 2026-09-05
tests asserted that "no consumer predicate can recover" subclass from the
collapsed label. The ingest has always written the folded predicate into
`owl_property_iri` (`relation_edges`), Oxigraph round-trips it as
`vc:owlProperty`, and `tests/corpus_local_sync.rs` already asserted it survives
the store. The label is lossy; the edge is not. Worse than the membership case,
`predicate_to_edge_type` also folds `owl:equivalentClass`, `owl:sameAs`
(symmetric: no parent at all), `rdfs:subPropertyOf` (a property hierarchy) and
instance-of into `hierarchical`, so the bare-label accept was ranking those too
whenever they appeared.

**Options weighed.**

- *(a) A distinct `domain_member` label alone.* Right about what the edge means,
  and it also takes membership out of the fold ladder (which groups every
  `hierarchical` component, so domain spokes were fusing whole domains into one
  fold group) and out of the gold hierarchy colour. Insufficient on its own: it
  leaves the ranker reading a force category as a relation, so equivalence and
  sub-property edges still fabricate layers.
- *(b) Orient membership child→parent under `hierarchical`.* Rejected. It makes
  the ranker's output look right while keeping the lie: membership would still
  be indistinguishable from subsumption to the fold ladder, the palette and any
  later reader, and the root would become a rank-0 parent of every member,
  flattening each domain's real subclass depth under one synthetic node.
- *(c) Make the ranker decide on provenance.* Correct for every folded predicate
  at once and needs no ingest relabelling; it is the rule the data already
  supports.

**Chosen: (c) plus (a).** The ranker answers "is this subsumption?" from
`owl_property_iri`; membership stops borrowing a label that means something
else. On the live census the change keeps all 9796 subclass edges and all 7025
subclass-ranked nodes, and drops only the 6400 spokes.

**Consumers checked.** `force_compute_actor` DAG ranker (changed);
`fold.rs::is_subclass_relation` (unchanged: it deliberately folds the whole
`hierarchical` class, and now no longer sees membership);
`SemanticForcesActor::calculate_hierarchy_levels` keys on registry id 2, which
is `hierarchy`, not `hierarchical`, so it never saw these edges and is unaffected
(noted, not changed); `layout::engines::hierarchical_layout` takes untyped edges
and is unaffected; Oxigraph persistence writes `vc:relationshipType` and
`vc:owlProperty` verbatim and the assert-graph rebuild reads the predicate, not
the label; the client palette gains `domain_member` (taupe) instead of falling
to grey; `SemanticEdgeType::from_relation_type("domain_member")` maps to
`Structural`.

**Tests.** Red first, against the pre-fix predicate:
`a_domain_root_never_ranks_below_its_own_members` failed at the inversion
assertion and `folded_non_subsumption_predicates_do_not_rank` failed. Green
after: `dag_rank_tests` 17 pass, including those two,
`asserted_and_inferred_subclass_edges_rank_child_below_parent`,
`only_subsumption_provenance_ranks` (replaces
`directed_hierarchy_accepts_subsumption_and_the_collapsed_label`),
`membership_edges_neither_rank_nor_shortcut_a_subclass_chain` (replaces
`a_domain_membership_fixture_ranks_identically_under_the_collapsed_label` and
`mixed_subclass_and_membership_edges_share_one_rank_space`) and
`shortest_depth_wins_when_two_subclass_paths_reach_a_node`.
`tests/corpus_local_sync.rs` now asserts, through a real sync and store round
trip, that the live subclass edge `asserts_subsumption()` and every domain-root
edge is `domain_member` and does not. Commands:
`cargo test --lib -- dag_rank_tests inferred_edge_materialiser semantic_type_registry github_sync_service fold`
(69 pass), `cargo test --test corpus_local_sync` (5 pass, 1 ignored),
`cargo test -p visionclaw-domain` (pass); client `tsc --noEmit` clean.

**Not yet seen on screen after the fix.** The dev image compiles mounted source
at start, so the fix is live after the next `up dev`. Stale `hierarchical`
spokes already in the store are rejected by the ranker regardless, having no
provenance. Whether the next sync overwrites them in place under the new label
was not verified here; the post-`up dev` check is a census of
`GET /api/graph/data` showing `domain_member` spokes and no provenance-free
`hierarchical` edges, plus a `Uploaded DAG ranks` log line back at 9796 edges.

## Follow-up — 2026-10-02: one domain root per domain, reconciled every sync (`8a501fbbc`)

The amendment above relabelled new spokes, but after the next `up dev` the
live store (`GET /api/graph/data`, 17:46Z boot) still held 6,400
`hierarchical` spokes beside 6,408 `domain_member` ones. The ranker was
already correct: "Uploaded DAG ranks — 9796 hierarchy edges". The cause
was a level below the label. Domain roots took their id from
`Node::default()`, a process-local counter, so every server process minted
a new set of eight roots: stored ids 937–944 in the earlier process, 1–8 in
this one. The old roots and their spokes stayed in the store. Each new root
also counted the old root as a member, because a root's `group` is its own
slug, and that is the extra 8 in 6,408. Keying the spoke upsert on
(root, member) could not fix this, since the root changes between processes.

What is now true (`src/services/github_sync_service.rs`):

- **Stable identity.** `domain_root_node_id(slug)` derives the root id with
  `NodeIdHasher::derive_id` over `domain-root-<slug>`, the scheme page ids
  use. Each domain has one root id in every process.
- **Reconcile, not append.** `materialise_domain_roots` applies a pure
  `plan_domain_roots(&graph)`, which:
  - purges every stored root that is not a populated domain's derived root,
    together with every edge on it;
  - removes spokes on a live root that are labelled `hierarchical`,
    duplicated, or point at a node that is no longer a member;
  - rewrites a root only when it differs (an Oxigraph insert appends
    triples, so a rewrite is a remove then an add);
  - adds only the spokes that are missing.

  Roots are never members. Spokes with real provenance are left alone.
  Removal is by IRI, and a spoke that shared its IRI with a removed copy is
  written again. On a reconciled store the plan is a no-op, so a second
  sync writes nothing.
- **Purging the live store.** The startup sync runs every boot and reaches
  this stage (`app_state.rs` `sync_graphs()`), then reloads GraphStateActor
  from Oxigraph. One restart onto this source therefore leaves eight roots
  and one `domain_member` spoke per member. No forced re-sync is needed.

Tests:

- Integration, real Oxigraph (`tests/corpus_local_sync.rs`):
  - `re_syncing_leaves_one_root_and_one_membership_spoke_per_member` (one
    full sync, then two incremental ones);
  - `a_sync_replaces_a_legacy_root_and_its_hierarchical_spokes` (seeds a
    root at counter id 937 with `hierarchical` spokes, then runs the
    incremental sync every boot runs).

  Both failed before the fix ("the root sits at the id its slug derives":
  left 5 / 15, right 1627687582) and pass after it.
- Unit (`domain_root_plan_tests`): eight cases on the pure plan, including
  the two-roots-two-labels store state of 2 Oct and the shared-IRI case.

## Re-verification — 2026-10-02 at c0906ed6e201dd09b3e9baab642c0b0b67adca88

`c0906ed6e` adds the `chain_payment` edge label for sidechain payments between agents. The ranker is unchanged: `dag_rank_tests` now also asserts that `chain_payment` is not layered, so the ranker still layers subClassOf provenance only, and `hierarchical` and `domain_member` are not reused for payments. The registry entry is appended last, so existing type ids are stable. The decision holds unchanged.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-domain/src/models/edge.rs`: `SemanticEdgeType`'s hand-written `Default` becomes `#[derive(Default)]` on the same variant; `src/actors/gpu/force_compute_actor.rs`: `initialize_graph` is passed borrowed slices; utilisation uses `clamp(0, 100)`; doc paragraph breaks; `src/services/github_sync_service.rs`: `div_ceil`, `BoxFuture` for the fetch future, a `matches!` filter, a useless `.into()` removed; `src/services/semantic_type_registry.rs`: a redundant closure removed; a test uses `is_empty()`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/actors/gpu/force_compute_actor.rs`: deletes the never-read `last_step_start` and two actor-address fields that were always `None`.
- `src/services/github_sync_service.rs`: deletes two uncalled private filter methods.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`force_compute_actor.rs` changes only the broadcast limiter. `BroadcastConfig::default()` replaces an inline 10 fps literal, `mark_broadcast()` replaces `reset_broadcast_timer()`, `ConfigureBroadcastOptimization` validates through `broadcast_optimizer.configure(..)`, and a test-only `headless()` constructor is added. The DAG ranker's subsumption filter is untouched (`.filter(|edge| edge.asserts_subsumption())` at `:582`), and so are its tests (`:4619-4657`). **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 at d38d430e6
`force_compute_actor.rs` gains a handler that accepts a re-sent graph after restart. The DAG-rank / hierarchical-label handling is untouched. Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 moves the display-only projection out of `force_compute_actor.rs` into `display_projection.rs`. `hierarchy_pairs`, the DAG ranker and `Edge::asserts_subsumption` are untouched. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at 67ba41c98
Merge of feat/tri-separation (ground-plane triangle layout, ADR-2135) with main's restart re-wiring (d38d430e6). Both sides' notes above apply unchanged; the merge combines independent hunks. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`force_compute_actor.rs` changes only the display-projection call sites and a change-detection comparison for the retired separation field. DAG rank code is untouched. Decision holds. Citations at 31bc3d3a1: `src/actors/gpu/force_compute_actor.rs:2046`, `:2987` (projection call sites), `:2713` (`physics_unchanged`, separation comparison removed); DAG rank path `:2474` unchanged.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/actors/gpu/force_compute_actor.rs` changes only the `UpdateGPUGraphData` (`:3279`) and `UploadConstraintsToGPU` (`:3513`) handlers, which now send H4 acks (`:3309`, `:3542`). DAG-rank detection and `compute_dag_ranks` (`:464`) are untouched. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

Governed changes since `bb76e75bd`: `src/actors/gpu/force_compute_actor.rs` (broadcast optimiser and backpressure removed per ADR-2139/ADR-2141; pin handling now round-trips through the display projection; semantic-forces engine added) and `src/services/github_sync_service.rs` (listing filtered to vault pages; `parse_page` takes base paths). The amended decision of 2026-10-02 is intact; **holds.** Fresh anchors: ranker input `hierarchy_pairs` filters on `edge.asserts_subsumption()` `src/actors/gpu/force_compute_actor.rs:419-433`, `compute_dag_ranks` `:438`; `Edge::asserts_subsumption` `crates/visionclaw-domain/src/models/edge.rs:239-247` (explicit subclass labels, or `hierarchical` only with `owl_property_iri == rdfs:subClassOf`); `DOMAIN_MEMBER_EDGE_TYPE = "domain_member"` `edge.rs:12`; `domain_membership_edge` `src/services/github_sync_service.rs:2376-2386` (label `domain_member`, no provenance); `materialise_domain_roots` `:872`. Regression tests present in `dag_rank_tests` (`force_compute_actor.rs:4438`): `a_domain_root_never_ranks_below_its_own_members` `:4473`, `folded_non_subsumption_predicates_do_not_rank` `:4502`, `only_subsumption_provenance_ranks` `:4581`, `membership_edges_neither_rank_nor_shortcut_a_subclass_chain` `:4661`. `inferred_edge_materialiser.rs` and `semantic_type_registry.rs` are unchanged.

Re-verified 2026-10-30 at c75004696: `src/services/github_sync_service.rs` only gains the opt-in Jev ingest suggestion; `materialise_domain_roots` (now `:874`) and the `domain_member` spoke (`domain_membership_edge` `:2396`) are unchanged. The decision holds.

## Re-verified 2026-10-31 at 8775359e3

`github_sync_service.rs` changed only in how the domain-root `owl_class_iri` and test-fixture edge IRIs are minted (ADR-2021, byte-identical output); rank provenance is untouched. Decision holds; no re-run of this record's own tests.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** ADR-2140 item 1 removes the `SetLayoutMode` handler, the mode override in `UpdateSimulationParams` and `fill_mode_defaults` from this file. The DAG ranker this record governs (`hierarchy_pairs` and its consumer) is untouched and the `"hierarchical"` label is still not what is ranked. **Decision holds**; the `:581`/`:587` citations have moved, so cite by function name. Re-run: `git diff --stat 75b72416b 93302275e -- src/actors/gpu/force_compute_actor.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-10-31 (`ff849f2ba`)

Re-stamped at the merge of `phys/integrate` and `viz/edge-tracking` (`ff849f2ba`). The governed-path delta since `f1fa1862c` is the ADR-sprint work recorded in ADR-2169, 2172, 2173, 2174 and the 2026-11-01 consolidation commits. The delta was read from the diff, not re-run against this record's acceptance tests. Re-run: `git diff f1fa1862c..ff849f2ba -- $(verified_paths)`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `ff849f2ba`:
- `src/actors/gpu/force_compute_actor.rs` (`7c58d3e6e`, `ab05ee9d6`, `405edcfe1`): `GetCurrentPositions` (`:3246`) skips a GPU slot with no node id (`slot_node_id`, `:3226`) instead of labelling it with its own index, and averages KE over mapped slots only (review L2); the refusing `Handler<RunCommunityDetection>` stub is deleted (community detection is `ClusteringActor`'s). No force, kernel parameter, rank or constraint code moved. The DAG ranker still filters on `edge.asserts_subsumption()` (`force_compute_actor.rs:438`), and `compute_dag_ranks` is `:451`.
- `src/services/github_sync_service.rs` (corpus history, commit-history stamping, shared Whelk engine; see ADR-2017's 2026-11-07 note). The domain-root spokes are untouched: `materialise_domain_roots` `:907` and `domain_membership_edge` `:2540`, still labelled `domain_member`. The only matching diff line is an `AxiomType::SubClassOf` in the corpus-history projection, not an edge label.

**Decision unaffected.** Re-run: `git diff ff849f2ba..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/services/github_sync_service.rs`, where `plan_domain_roots` takes the `materialiseDomainRoots` switch (off purges the roots), and `src/actors/gpu/force_compute_actor.rs`, where the constraint sync clears the device on an emptied cache. Domain spokes are still `domain_member`, not `hierarchical`, and no rank code moved. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`force_compute_actor.rs` keeps the ontology and user constraint sources apart and uploads their union. `github_sync_service.rs` adds `forget_inference`. Domain spokes and rank code are unchanged. **Decision unaffected.**

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths). The ranker decision holds: `hierarchy_pairs` (`force_compute_actor.rs:450`) still filters on `Edge::asserts_subsumption` (`edge.rs:289`, body untouched), so only asserted `rdfs:subClassOf` provenance is layered. **Two things the record names are gone.** (1) `predicate_to_edge_type` (the folding the Context describes at the "Worse than the membership case" paragraph) was deleted by ADR-2204 S2; the same folds now live in `crates/visionclaw-domain/data/relations.yaml` (`kind: hierarchy`, predicates `rdfs:subClassOf`, `owl:equivalentClass`, `owl:sameAs`, `rdfs:subPropertyOf`, `vc:instanceOf`, `vc:sameAs`), so `hierarchical` is still a lossy label and the argument for ranking on provenance rather than label stands. (2) `materialise_domain_roots` is now at `github_sync_service.rs:963` (cited `:919-927`), and its spoke weight comes from `RelationSchema::producer_weight(Producer::DomainSpoke)` instead of a literal; the edge keeps `edge_type` `"hierarchical"` and gains `provenance: Derived`. `Edge` gains an optional `provenance` (`asserted`/`inferred`/`derived`); `semantic_type_registry.rs` keeps its 46 entries and only has a comment and a test changed. Not run: `dag_rank_tests`.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff b188b0397..7da4c1798` over the governed paths). `src/services/github_sync_service.rs`: the §V4 gate takes the page's `Rules` (`SyncScope::rules_for`, from the corpus vocabulary's version and the page path), and a corpus vocabulary that exists but will not load now stops the sync before anything is cleared or written (it used to record an error and continue). No other line of the file changed. `materialise_domain_roots` and `domain_membership_edge` are untouched, and rank provenance is as before. Read the diff; not run.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/services/github_sync_service.rs`: an incremental sync now removes the node, edges and ontology class of a page that is held back or gone, reads every page again when the publication rule or vocabulary version changes (without clearing the store), and records a page as synced only if it was read and stored. Edge provenance and rank detection are untouched. **The decision holds.**

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/services/github_sync_service.rs` (`6cca64519`): `SyncScope::rules_for` passes the vocabulary itself to `Rules::for_path` instead of its version number, and two comments changed. The corpus vocabulary is version 3, so every page keeps its reading; a vocabulary below 3 now stops the sync, as one that will not load already did. Provenance ranking of `subClassOf` edges is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `9f92ab6b5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/services/github_sync_service.rs`: a page now held back or gone is withdrawn from the stores, a changed publication rule re-reads every page, and the rule takes the vocabulary itself. Both branches' changes were read together after the merge.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/services/github_sync_service.rs`: example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/github_sync_service.rs`: the sync statistics also list the pages stored (`processed_pages`), so the older reload routes can keep their reply shapes. Otherwise no edge or label is written differently. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/services/github_sync_service.rs`: `processed_pages` now names only published pages, and only once their batch is stored. No edge or label is written differently. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/actors/gpu/force_compute_actor.rs`: the freeze switch, the single `wake`, and what a graph change resets. How a hierarchical edge is recognised and ranked is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (node holds while physics is off)

`force_compute_actor.rs` changes in one comment only. No behaviour changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

`force_compute_actor.rs` loses the memory manager and the APSP module load. DAG ranking is untouched.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

`force_compute_actor.rs` changes only how the pinned mask is built. DAG ranking is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

`force_compute_actor.rs`: an initial layout when physics is stored off (ADR-2241). How a hierarchical edge is recognised and ranked is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (review of the initial layout)

`force_compute_actor.rs` changes in tests only since `ba2996527`. DAG ranking is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. DAG ranking is untouched by all three.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Node positions are saved and restored by page identity (ADR-2252). The sync still accepts the `hierarchical` label and the engine ranks the graph as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). The `hierarchical` label is accepted and ranked as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `semantic_type_registry.rs` changed in its module comment only. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). The `hierarchical` label is accepted and ranked as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

When a page leaves the corpus, its class now goes together with the record that it was given, so the class returns with the page (ADR-2252). The `hierarchical` label is accepted and ranked as before.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

## Re-verified 2026-12-24 (`b76369f1b`, no flush after a sync)

The store is no longer flushed after a sync, because it could then refuse to open (ADR-2252, point 8). What a sync reads, writes and clears is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`59841d38d`, the review's findings of #117 taken in)

Main and the fixes from the review of pins that follow their page are in: a pin that ends frees its index, holds end with physics off too. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/services/github_sync_service.rs`: after a sync that read its source completely, outdated copies are deleted from the markdown mirror (ADR-2040). What the sync writes to the stores is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1f53ebeae`, pages that share a node are reported)

Each sync now names different pages of the corpus that share one node id. No id, node or relation changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6a51536c7`, merge of the mirror's rule with main)

The merge joins two sides that were each verified above. In `github_sync_service.rs` they are apart: main names pages that share a node before the loop over the files, this branch deletes old copies after a complete sync.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side since `2729afd71`.

## Re-verified 2026-12-24 (`da760e474`, GPU tests that did not run do not count)

A GPU test that cannot run says so and fails instead of passing.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/services/github_sync_service.rs`: a page that an incomplete listing leaves out stays, syncs over one database take turns, and the markdown mirror takes the texts a sync read (ADR-2040). Edges and their labels are made as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/services/github_sync_service.rs` also puts the aliases of a page on its node, and the recorded publication rule has a new name, so the next sync reads every page once. Which pages are public is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`0a2e6d2ec`, one file per node)

The cited code holds.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/services/github_sync_service.rs` records the names of the pages it does not publish, and reads every page once for that (ADR-2040). Which pages are public, and what is stored of them, is as before. The sync now marks that record as open before it writes the first page and as settled at the end; pages that cannot be read are counted in the log.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/github_sync_service.rs` works out each admitted page's approval state, writes it on the node as `approval_state` and counts the published pages. Nothing is admitted, refused or hidden by it. Ranks and labels are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/services/github_sync_service.rs` this branch adds the approval states, and the roster as a part of the publication rule, so that a changed roster has every page read again without a cleared graph. Edges and their labels are made as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`github_sync_service.rs`: a sync reports each published page's approval state (ADR-2267), the roster is part of the publication rule, and a full sync that was stopped is done again. Ranks and labels are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

## Re-verified 2026-12-25 (`a05f10001`, Keep a page's written domain)

A page's written domain stands and a guess needs a whole word (ADR-2255). What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5c1bbf186`, Whatever wakes a layout gives a stopped one a new attempt)

A layout that ran away or whose engine kept failing stays stopped until something is changed. Two ways to
change something did not reach it: a write of the damping alone, and parameters that reached the
orchestrator before the card. Now every wake lets it start again from its last good positions, and new
positions (a reset, an upload, another graph) are kept. The card's actor is told when the orchestrator
gives up, so there is one count, and with physics switched off the status says paused. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`18d6610f7`, A layout that ran away gets its good positions back before it steps again)

When the card was busy at the moment of recovery, the halt was cleared and the layout went on from the bad
positions. The recovery now stays due until it is done.
A changed setting starts the count of failed steps and of bad frames again; a moved pin does not, or frequent
wakes would keep the breaker from tripping. The desktop says "Standing still" where nobody paused anything.
A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b00545810`, A start without a driver does no harm, and every changed setting gives a stopped layout its full attempts)

Where the CUDA toolkit is installed without a driver, its stub library cannot put an error into words, and
formatting one panicked: the layout actor was restarted for ever and engineMissing stayed false. The first call
now prints its error by name.
From the review: a poisoned lock is not a busy one, so a recovery cannot be put off for ever; the orchestrator
and the GPU actor share one answer to "does this setting change the layout"; a changed repulsion mode or edge
weighting starts the count of bad frames again; a step between the arrival of new positions and their upload
does not put the old ones over them.
Not run on a card yet: the two card tests of a layout that ran away.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`cde58896a`, Eighth bundle: reviewed parts together)

engine-breaks 030047862 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

`github_sync_service.rs` changed in when it reads every page and in what its answer says. How the hierarchy is read is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0304c371c`, a refill that was stopped goes on)

`github_sync_service.rs`: a sync that fills an emptied store notes it first and goes on after a stop or an error. How the hierarchy is read is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`dafad6819`, DAG and maturity layering read what the graph stores)

DAG Layering took its levels from links of type hierarchy, which no sync writes, so it moved nothing on a
real graph. It now uses the ranks the radial layout has, from the subclass links. Maturity Layering knew
three of the vocabulary's words; established, draft, stub and deprecated had no stage. Both forces are off
by default. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b741917a7`, No height tells of a hidden page, and the order of the graph decides no level)

From the review. The level at height 0 comes from the public levels only. Cycles are opened by a walk in the
order of the node ids, which no hidden page changes. Publishing or withdrawing a page, a new maturity and a
changed relation of a link give the running layout the graph again. The warning about levels that do not fit
comes only when the bounds act. The measurement runs off, on, on, off.
GET /api/semantic-forces/hierarchy-levels derives the levels for every caller from one snapshot of what they
see; GetHierarchyLevels through three actors is gone (ADR-2238 says where to read it).
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8b8ea8053`, The two references of the hierarchy force, recorded anew)

semantic_dag agrees with its reference on the processor. semantic_production has none: its change equals that
of semantic_dag node by node. Both approved by an independent reader by checksum.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 10 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

66 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- The DAG ranker layers an edge only when it asserts class subsumption (source rdfs:subClassOf target), source = child, target = parent (`src/actors/gpu/force_compute_actor.rs:897-914`)
- Explicit labels is_subclass_of / subclass_of / SUBCLASS_OF count (`crates/visionclaw-domain/src/models/edge.rs:289-292`)
- hierarchical / HIERARCHICAL counts only when owl_property_iri is rdfs:subClassOf; the label alone never does (`crates/visionclaw-domain/src/models/edge.rs:293-297`, `src/services/github_sync_service.rs:3047-3056`)
- Domain-root spokes carry their own label, domain_member (`src/services/github_sync_service.rs:4036-4047`, `edge.rs:12`)
- domain_member keeps the spring configuration the spokes had before (`src/services/semantic_type_registry.rs:391-412`, `crates/visionclaw-domain/data/relations.yaml:275-277`)
- Reasoner-materialised subclass edges carry rdfs:subClassOf provenance (`src/services/inferred_edge_materialiser.rs:71-78`)
- Follow-up 2026-10-02: one stable root id per domain, derived from the slug (`src/services/github_sync_service.rs:3841-3844`)
- Follow-up 2026-10-02: every sync reconciles roots and spokes (stale roots and their edges purged, hierarchical/duplicate/non-member spokes removed, roots rewritten only when different, only missing … (`src/services/github_sync_service.rs:3917-4029`, `src/app_state.rs:623`)
- ADR-2192 note: with materialiseDomainRoots off, the roots are purged (`src/services/github_sync_service.rs:3946-3948`, `src/settings/models.rs:113`)
- Later notes (dafad6819, e867a419e, 25-26 Dec): DAG Layering takes its levels from the same subclass links, longest way down, a public page counting public parents only (`src/gpu/semantic_forces.rs:266-300`, `force_compute_actor.rs:916-966`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors/gpu/force_compute_actor.rs` changed: the end of the first layout saves it, and one unused handler is gone. The ranking of the subclass links (`compute_dag_ranks`) was read and is untouched. The clauses that rest on it hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`force_compute_actor.rs` changed in one error text. The ranker and the edges it takes are untouched. The clauses hold.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`force_compute_actor.rs` uploads domains without charges and compares the new numbers. The rank detection is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/actors/gpu/force_compute_actor.rs` uploads each node's domain without a charge and compares the four new factors when settings change. `compute_dag_ranks` and the test for a subclass link did not change. The clauses hold.
