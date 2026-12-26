---
id: ADR-2021
title: Durable urn:visionclaw IDs are minted only through typed fail-closed constructors, with mint split from resolve
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/uri/mod.rs, crates/visionclaw-domain/src/uri.rs, src/services/github_sync_service.rs, src/adapters/oxigraph_graph_repository.rs]
owner: jjohare
review_trigger: any new persisted identifier namespace, or a decision to rewrite/retire the legacy urn:ngm:* scheme
repo: visionclaw
domain: IDENTIFIER-taxonomy
lineage: legacy ADR-105 (urn convergence + ngm cutover), ADR-100 (named-graph IRIs retained); distils the agentbox uris.js mint-only mandate
---

# ADR-2021 — Durable urn:visionclaw IDs are minted only through typed fail-closed constructors, with mint split from resolve

## Context

VisionClaw `main` carries a legacy `urn:ngm:*` scheme while the converged
`urn:visionclaw` grammar lands alongside it (no rip-out). Two forces collide:
new durable IDs must be converged-only and validated, yet pre-cutover IDs
already persisted (nodes, edges, named graphs) must keep resolving un-rewritten.
Ad-hoc `format!()` construction anywhere would let an unvalidated string become a
durable ID, bypassing the grammar. See `docs/IDENTIFIER-taxonomy.md` for the
governing living-doc grammar.

## Decision

Every durable `urn:visionclaw` identifier is minted through a typed constructor
in `src/uri/mod.rs` (`concept`, `kg`, `bead`, `execution`, `group_members`,
`room`, `avatar`, `did_nostr`); ad-hoc `format!()` minting is prohibited so
validation cannot be bypassed. The mint and resolve surfaces deliberately
diverge: `parse()` rejects the legacy `urn:ngm:*` namespace (`NotVisionclaw`) while other legacy mint sites still exist (see closeout below), while `parse_dual()` additionally accepts a
persisted `urn:ngm:*` opaquely as `ParsedUri::LegacyNgm` so pre-cutover IDs keep
resolving. `urn:ngm:graph:*` named graphs are recognised but never rewritten
(ADR-100). This forecloses minting a legacy ID and forecloses a resolve path
that silently drops legacy data.

## Consequences

- Strict validation lives in one module; every mint site inherits it.
- Two read primitives exist and must not be confused: mint/validate call
  `parse()`, resolve/lookup call `parse_dual()`. A resolver that mistakenly calls
  `parse()` would 404 legacy IDs — a latent trap until ngm is fully retired.
- The legacy namespace persists indefinitely until a separate migration ADR
  retires it; carrying both grammars is an ongoing maintenance cost.

## Verification

Re-checked at `e0f8cd896`: `src/uri/mod.rs:33-35` states the ad-hoc `format!()`
ban; `:184-268` are the typed mint fns (`kg()` at `:207-216` rejects a non-hex
owner via `is_pubkey_hex`); `parse()` at `:357-369` returns `NotVisionclaw` for
`urn:ngm:*`; `parse_dual()` at `:467-483` wraps it as `LegacyNgm`; the doc
comment `:464-466` records that `urn:ngm:graph:*` is not rewritten.

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identifier/identity/storage maintainers. Implementation is partial: ontology_mutation_service directly formats a converged execution activity identifier, and the graph repository still formats legacy node/edge identifiers. A strict parser cannot prohibit minting elsewhere. Existing legacy read compatibility and the no-rewrite named-graph policy remain; do not infer a migration authorisation from this finding.

**Acceptance condition:** Inventory durable mint, compatibility-write, lookup and display sites; use typed validation or record deliberate exceptions. Verify canonical bytes across signed identity and persistence boundaries, with challenge freshness/reuse/audience policy and separate role admission. Test old/new lookup, duplicate joins and rollback before retiring legacy data. Reopen on identifier grammar, proof verification, new persistence sites or migration decisions. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/federation-identifiers.md#mint-site-coverage-and-proof-of-identity) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/identifier-mint-sites.json). Prior paired-helper source hashes match; no new live proof or persistence test ran.

## Acceptance progress — 2026-09-05

**Implemented.** `src/uri/mod.rs`, `src/adapters/oxigraph_graph_repository.rs`,
`src/services/ontology_mutation_service.rs`. The mint-site inventory the
acceptance asked for was carried out, and both named sites are resolved — one by
routing through typed constructors, one by recording a deliberate exception with
its parser.

* *`ontology_mutation_service`* minted
  `format!("urn:visionclaw:execution:{kind}-{proposal_id}")`, which is not a
  `sha256-12-` content address and therefore does not satisfy the execution
  grammar `uri::parse` enforces — the record it wrote could never be parsed
  back. It now calls `uri::execution(...)` and `uri::did_nostr(agent_id)`; an
  invalid agent id skips the emission with a warning (provenance is fail-open by
  contract) rather than writing an unattributable record.
* *Graph repository legacy IRIs* are the recorded exception. ADR-105's
  no-rewrite policy forbids re-minting the on-disk identity, so rather than
  leave inline `format!`s free to drift, the scheme moves into `uri::ngm` —
  `node_iri`/`parse_node_iri`, `edge_iri`/`parse_edge_iri`, `is_edge_iri` and
  `edge_lookup` — beside its parser (at this date only the delete path,
  `edge_lookup`, was routed; the adapter's own mint was routed in the 2026-10-31 close-out), documented as minting legacy identifiers on
  purpose and closed to new use.

*A defect the inventory surfaced.* `remove_edge` built a **one**-segment
`urn:ngm:edge:<id>` while `edge_iri` writes the **three**-segment
`urn:ngm:edge:<source>:<target>:<id>`. No subject could ever match, so every
delete silently removed nothing. `uri::ngm::edge_lookup` distinguishes the two
forms a caller can hold — the full IRI a read returns in `Edge::id`, and the
bare id `Edge::new` leaves there — and `remove_edge` now issues an exact-subject
delete or a trailing-component filter accordingly.

**Tests.** `cargo test --lib --no-default-features uri::` — 31 passed, 0 failed
(6 new for this record): node and edge IRIs round-tripping across the `u32`
range and with a colon-bearing edge id; foreign input rejected, including the
one- and two-segment shapes; `edge_lookup` distinguishing the two forms; a
minted edge IRI ending with its bare id (the delete filter depends on it);
legacy identifiers resolving as legacy and never as converged URNs; and the
mutation service's new execution URN parsing where the old shape does not.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2021-2023-identifiers.txt`.

**Remains open.** Display and compatibility-write sites beyond the two named
were inventoried but not migrated (`decision_service`, `github_sync_service`,
`nostr_identity_verifier` each mint directly). Challenge freshness/reuse/audience
policy, old/new lookup and duplicate joins, and rollback before retiring legacy
data are untouched. No live proof or persistence test ran.

Re-verified 2026-10-31 at db37a3313: governed change since 8775359e3 is the graph adapter's private `node_iri`/`edge_iri` delegating to `uri::ngm` (same format strings; pinned by `node_and_edge_iris_are_byte_identical_to_the_legacy_literals`), plus `is_domain_iri` in `crates/visionclaw-domain/src/uri.rs` re-exported at `src/uri/mod.rs`. Persisted bytes unchanged; status stays `partial`. Re-run: `git diff 8775359e37a394d1558bb8b5317d37a92973288e..db37a331370b967dba0b8ce3ed6bedeb92e576c2 -- src/uri/mod.rs crates/visionclaw-domain/src/uri.rs src/adapters/oxigraph_graph_repository.rs`.

## Close-out 2026-10-31

**Closed: the `github_sync_service` mint sites.** The domain-root node's `owl_class_iri` was `format!("urn:ngm:domain:{}", slug)`. It now calls `uri::ngm::domain_iri`, a new typed constructor (with `parse_domain_iri` and `DOMAIN_PREFIX`) defined beside `class_iri` in `crates/visionclaw-domain/src/uri.rs` and re-exported from `src/uri/mod.rs`, mirroring the ADR-2095 shape. The two `urn:ngm:edge:` `format!`s were in the module's test fixtures; they now use the existing `uri::ngm::edge_iri`. No production edge minting remained in that file. The graph adapter was a separate matter: its private `node_iri` and `edge_iri` (`src/adapters/oxigraph_graph_repository.rs:87,96`), the production mint for every node and edge written to Oxigraph, still formatted by hand, contrary to the earlier 2026-09-05 wording; they now delegate to `uri::ngm::node_iri` and `uri::ngm::edge_iri` (same format strings, so the bytes are unchanged), pinned by `node_and_edge_iris_are_byte_identical_to_the_legacy_literals`. `uri::ngm::is_domain_iri` was added beside `is_class_iri` for symmetry. No `urn:ngm:*` literal is formatted by hand in `github_sync_service.rs` any more; the remaining occurrences are doc comments and fixture frontmatter text.

**Wire output is byte-identical.** `domain_iri_reproduces_the_pre_typed_literal` (domain crate) compares the constructor with the old `format!` for several slugs, including an empty and a colon-bearing one. `domain_root_and_edge_iris_are_byte_identical_to_the_legacy_literals` (service) pins `urn:ngm:domain:infrastructure` and `urn:ngm:edge:10:11:domain_10_11` and round-trips the edge through `parse_edge_iri`.

**Commands run:** `cargo test -p visionclaw-domain` → 302 passed, 0 failed, 1 ignored; `cargo test --lib -- domain_root_and_edge_iris github_sync_service:: uri::` → 64 passed, 0 failed; `cargo check --lib --no-default-features --features solid-pod-embed` clean. The lib tests were built with default features, since the `--no-default-features` test build does not compile (an ungated test in `physics_handler.rs` imports the gpu-gated `actix_physics_adapter`; unrelated to this change).

**Remains (status stays `partial`):** the graph adapter now routes through `uri::ngm`; `decision_service` and `nostr_identity_verifier` still mint directly; challenge freshness/audience policy, old/new lookup joins and rollback before any legacy retirement are untouched; no live or persistence proof ran. The `urn:ngm:*` scheme is not retired.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` removes the `get_bots_graph` method from `oxigraph_graph_repository.rs`, together with its port method. That method read the deleted in-memory bots store and had no handler caller (ADR-2142 amendment 2026-11-01). The graph storage this record decides is untouched. The decision holds unchanged.

## Amendment — 2026-11-07: a durable `urn:visionclaw` id minted outside `src/uri` (re-verified at `7bd25427e`)

Governed-path change since `15acb9219`: `src/services/github_sync_service.rs`. It adds the corpus-history step (`9fd0e85cc`, `ab1e636ff`), the commit-history temporal keys (`464792f08`, `4b4c09c30`, `1e5b739a0`) and the shared Whelk engine (`57ba04beb`, `f284c2953`, `4375470df`, `dffbeceba`). The file mints no new identifier. The only `urn:` literals in the diff are `urn:t:*` test fixtures, and the existing `urn:ngm:*` legacy minting is unchanged.

**Contradiction found, a code defect rather than a decision change.** The corpus-history step this file now calls does mint one. `services::corpus_history::corpus_sync_activity_urn` (`src/services/corpus_history.rs:113-118`, since `9fd0e85cc`) builds `urn:visionclaw:execution:corpus-sync-<YYYYMMDDTHHMMSSZ>` with `format!()` from `CORPUS_SYNC_ACTIVITY_PREFIX` (`:62`). It does not go through `uri::execution` (`src/uri/mod.rs:293`). That is the ad-hoc minting this Decision prohibits. The id also does not parse: `uri::parse` requires an execution tail to be a `sha256-12-<hex>` content address and returns `UriError::Malformed` otherwise (`src/uri/mod.rs:582-585`). Each id is written as the `prov:Activity` of every corpus sync into the append-only provenance graph (ADR-2016). There it cannot be removed, and a `parse`/`parse_dual` consumer cannot resolve it. The prefix is also matched by string (`STRSTARTS`, `corpus_history.rs:191`) to find this writer's own versions. A fix therefore has to keep the existing ids recognisable.

Reported to the lead. The product code is not changed here. **Decision unaffected.** It is the code that is out of compliance. Re-run: `git diff 15acb9219..7bd25427e -- src/services/github_sync_service.rs`; the defect is outside `verified_paths` and was found by following the new call into `corpus_history.rs`. Checked by reading the source; no test was run.

## Note — 2026-11-07: the corpus-sync activity id defect is fixed (`adf382ea4`)

The contradiction recorded in the amendment above is closed in code. `corpus_sync_activity_urn` (`src/services/corpus_history.rs:131`) now mints through `uri::execution("corpus-sync:<YYYYMMDDTHHMMSSZ>")`, so every new id parses as `ParsedUri::Execution`. Canonical ids are content addresses, so ownership is no longer read from the URN. Each corpus-sync activity carries `dl:writer "corpus-sync"` (`:75-78`, `:388`). The writer lookup matches that marker **or** the legacy `corpus-sync-` prefix (`LEGACY_CORPUS_SYNC_ACTIVITY_PREFIX`, `:70`; `STRSTARTS … || EXISTS`, `:210`), so the malformed ids already in the append-only graph stay owned. `uri::parse` is unchanged: no reader parses stored activity IRIs, so no legacy branch was added to the grammar. Tests in `services::corpus_history::tests`: `the_activity_urn_parses_as_a_canonical_execution_id` (red at `0e847fd5a`, green at `adf382ea4`), `legacy_corpus_sync_versions_are_still_owned_and_closed`, `legacy_and_canonical_versions_are_owned_together`, `a_canonical_activity_from_another_writer_is_not_owned`, `a_new_sync_marks_its_activity_as_the_corpus_writer`, `a_plan_whose_activity_cannot_be_built_writes_nothing`. **Decision unaffected**; `verified_paths` untouched, so `verified_commit` is not moved.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/services/github_sync_service.rs` (ADR-2192 sync switches). Domain-root and edge IRIs are still minted through `uri::ngm`, and the byte-identity test is unchanged and passes. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`github_sync_service.rs`: `forget_inference` (ADR-2192). It mints nothing. **Decision unaffected.**

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 01196ca74..b188b0397 -- src/services/github_sync_service.rs src/adapters/oxigraph_graph_repository.rs`. Minting is unchanged: `domain_root_node` still takes its IRI from `crate::uri::ngm::domain_iri` (the only addition there is a `public: true` metadata flag), and the graph adapter's edge IRIs still go through `edge_iri`; no `format!("urn:...)` mint was added outside `uri::ngm` (the only `urn:` literals in the added lines are test fixtures). The adapter now also writes `vc:provenance` and `vc:owlProperty` on edges and reloads weights exactly (ADR-2204 S1); those are predicates on an edge, not minted identifiers. Decision holds.

## Re-verification — 2026-11-25 (ADR-2219)

Governed-path change since `b188b0397`: `uri::content_address` and `uri::execution` moved from `src/uri/mod.rs` into `crates/visionclaw-domain/src/uri.rs` (so the CPU-only adapters crate mints the corpus-sync activity id with the same code); `src/uri/mod.rs` re-exports both, so there is still one definition and the mint output is byte-identical (`sha256-12-` over the same bytes, `urn:visionclaw:execution:<address>`). The adapters test `the_two_production_sync_instants_mint_the_recorded_activity_ids` pins two real activity ids (`…105eab4d0360`, `…bcfdadda87da`) and passes; the domain crate's tests pass. The root crate's own `uri` tests were not run (its test targets do not compile in the build container), only type-checked. **Decision unaffected.**

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 136db765e..7da4c1798` over the governed paths). `src/services/github_sync_service.rs`: the §V4 gate takes the page's `Rules` (`SyncScope::rules_for`, from the corpus vocabulary's version and the page path), and a corpus vocabulary that exists but will not load now stops the sync before anything is cleared or written (it used to record an error and continue). No other line of the file changed. No IRI is minted differently: `domain_root_node` still takes its IRI from `crate::uri::ngm::domain_iri` and no `format!("urn:...")` was added. Read the diff; not run.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff 7da4c1798..a33927b16 -- src/uri/mod.rs` (one commit, `fbb46da25`, federation ingest without Agentbox). The only change is the ADR-2061 federation kind artefact: `FEDERATION_KINDS_JSON` was `include_str!("../../agentbox/schema/federation-kinds.json")` and is now `include_str!("federation-kinds.json")` (`src/uri/mod.rs:636`), a version 1.1.0 snapshot tracked at `src/uri/federation-kinds.json`; doc comments and the two panic/assert messages are repointed, and the frozen-contract comment is at `:632-635`. Minting and resolve surfaces are untouched. Anchors at `a33927b16`: ad-hoc `format!()` ban in the module doc `:33-35`; typed constructors `did_nostr` `:200`, `concept` `:209`, `kg` `:222`, `bead` `:245`, `execution` (re-export of `visionclaw_domain::uri::execution`) `:274`, `group_members` `:277`, `room` `:287`, `avatar` `:292`; `parse()` `:502` returns `UriError::NotVisionclaw` for a non-`urn:visionclaw` input (`:513-514`), so `urn:ngm:*` is rejected; `parse_dual()` `:612` wraps that case as `ParsedUri::LegacyNgm` (`:615-621`) and still returns `NotVisionclaw` for anything else. `cross_from_agentbox` mints only through `did_nostr`, `execution`, `kg` and `bead_with_address` (`:817-834`); every `format!("{NS}:...")` in non-test code sits inside a typed constructor or `ParsedUri::to_string` (`:218-296`, `:479-488`). The other governed paths (`crates/visionclaw-domain/src/uri.rs`, `src/services/github_sync_service.rs`, `src/adapters/oxigraph_graph_repository.rs`) are unchanged in the range. The decision holds; `implementation_status` stays `partial` for the reasons already recorded (direct mints in `decision_service` and `nostr_identity_verifier` not re-examined here). Read from the diff and source only; no test was run. The line numbers in the Verification section (`:184-268`, `:357-369`, `:467-483`) are stale and superseded by the anchors above. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verification — 2026-12-22 (`bd1b49b28`)

Governed change since `94038d579`: the content-address grammar (`is_content_address`, `CONTENT_ADDR_HEX_LEN`) moved from `src/uri/mod.rs` to `crates/visionclaw-domain/src/uri.rs`, beside the hash, and the server re-exports it. The function accepts the same strings, no constructor changed, and no IRI is minted differently. The server's `uri::` tests (43) and the domain crate's (8) pass. The decision holds; `implementation_status` stays `partial`.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/services/github_sync_service.rs`: an incremental sync now removes the node, edges and ontology class of a page that is held back or gone, reads every page again when the publication rule or vocabulary version changes (without clearing the store), and records a page as synced only if it was read and stored. No identifier is minted or resolved differently. **The decision holds.**

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/services/github_sync_service.rs` (`6cca64519`): `SyncScope::rules_for` passes the vocabulary itself to `Rules::for_path` instead of its version number, and two comments changed. The corpus vocabulary is version 3, so every page keeps its reading; a vocabulary below 3 now stops the sync, as one that will not load already did. No URN is minted or parsed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `bd1b49b28..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/services/github_sync_service.rs`: a page now held back or gone is withdrawn from the stores, a changed publication rule re-reads every page, and the rule takes the vocabulary itself. Both branches' changes were read together after the merge.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/services/github_sync_service.rs`: example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/github_sync_service.rs`: the sync statistics also list the pages stored (`processed_pages`), so the older reload routes can keep their reply shapes. Otherwise no identifier is minted or parsed differently. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/services/github_sync_service.rs`: `processed_pages` now names only published pages, and only once their batch is stored. No identifier is minted or parsed differently. The decision holds. Checked by reading the diff.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

`is_empty` in the graph repository and the sync changes mint and parse no identifier.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A first ordinary sync adds the corpus classes the store lacks and clears nothing (ADR-2017). No identifier is minted or parsed differently.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`40ec52979`, second review)

An ordinary sync adds the corpus classes the store was never given, each recorded, and removes nothing (ADR-2252). No identifier is minted or parsed differently.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

When a page leaves the corpus, its class now goes together with the record that it was given, so the class returns with the page (ADR-2252). No identifier is minted or parsed differently.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b76369f1b`, no flush after a sync)

The store is no longer flushed after a sync, because it could then refuse to open (ADR-2252, point 8). What a sync reads, writes and clears is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/services/github_sync_service.rs`: after a sync that read its source completely, outdated copies are deleted from the markdown mirror (ADR-2040). What the sync writes to the stores is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1f53ebeae`, pages that share a node are reported)

Each sync now names different pages of the corpus that share one node id. No id, node or relation changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6a51536c7`, merge of the mirror's rule with main)

The merge joins two sides that were each verified above. In `github_sync_service.rs` they are apart: main names pages that share a node before the loop over the files, this branch deletes old copies after a complete sync.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side since `2729afd71`.

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/services/github_sync_service.rs`: a page that an incomplete listing leaves out stays, syncs over one database take turns, and the markdown mirror takes the texts a sync read (ADR-2040). No identifier is minted or parsed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/services/github_sync_service.rs` also puts the aliases of a page on its node, and the recorded publication rule has a new name, so the next sync reads every page once. Which pages are public is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`0a2e6d2ec`, one file per node)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`0223abd74`, links in every text a reader gets)

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/services/github_sync_service.rs` records the names of the pages it does not publish, and reads every page once for that (ADR-2040). Which pages are public, and what is stored of them, is as before. The sync now marks that record as open before it writes the first page and as settled at the end; pages that cannot be read are counted in the log.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

The mint site this record names in `ontology_mutation_service.rs` is removed with the file (ADR-2267). `src/adapters/oxigraph_graph_repository.rs` loses unused port methods; `src/services/github_sync_service.rs` works out each admitted page's approval state, writes it on the node as `approval_state` and counts the published pages. Nothing is admitted, refused or hidden by it. No identifier is minted or parsed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. No identifier is minted or parsed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`github_sync_service.rs`: a sync reports each published page's approval state (ADR-2267), the roster is part of the publication rule, and a full sync that was stopped is done again. `oxigraph_graph_repository.rs` loses methods that only returned defaults. No identifier is minted or parsed differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`a05f10001`, Keep a page's written domain)

A page's written domain stands and a guess needs a whole word (ADR-2255). What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

`github_sync_service.rs` changed in when it reads every page and in what its answer says. How identifiers are made is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0304c371c`, a refill that was stopped goes on)

`github_sync_service.rs`: a sync that fills an emptied store notes it first and goes on after a stop or an error. How identifiers are made is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 5 clauses hold, 2 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

34 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Two writers of stored ids use `format!` (`ontology_derived_handler.rs:307`, `oxigraph_ontology_repository.rs:3128`), and the ids do not have the form `uri::parse` accepts. (VC-IDS-BY-HAND)
- Legacy ids are still put together by hand in the ontology repository, the enrichment handler and the vault crate. (VC-IDS-BY-HAND)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Pre-cutover ids keep resolving through that resolve surface

**Holds**

- Typed, validating constructors exist in src/uri/mod.rs (concept, kg, bead, execution, group_members, room, avatar, did_nostr) (`src/uri/mod.rs`, `crates/visionclaw-domain/src/uri.rs:48`)
- parse() rejects urn:ngm:* as NotVisionclaw (`src/uri/mod.rs:476-488`)
- parse_dual() accepts a persisted urn:ngm:* opaquely as LegacyNgm (`src/uri/mod.rs:586-603`)
- urn:ngm:graph:* names are recognised but never rewritten (by search)
- 2026-11-07 fix: the corpus sync activity id is minted by the constructor (`crates/visionclaw-adapters/src/corpus_history.rs:116-121`)

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

`is_canonical_did` moved to `src/uri/mod.rs` unchanged, from a deleted voice module. It asks `parse`, so what counts as a `did:nostr` is still decided in one place.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/uri/mod.rs` gains `is_canonical_did`, which asks `parse` whether a text is `did:nostr:` with a whole key, and a test. The constructors, `parse` and `parse_dual` did not change. The two differences recorded on 2026-12-26 (ids put together by hand) are neither mended nor added to in this file. The other clauses hold as recorded.
