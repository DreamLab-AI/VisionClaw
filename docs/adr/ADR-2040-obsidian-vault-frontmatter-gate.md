---
id: ADR-2040
title: "The authored corpus is an Obsidian vault; YAML frontmatter `public`/`owl-class` gate KG inclusion with bounded Logseq tolerance"
date: 2026-09-02
decision_status: superseded
implementation_status: partial
activation_status: staged
supersedes: [ADR-2014]
superseded_by: [ADR-2112]
verified_commit: 9182739f81a0bb5e94a3852dfa1c54b1fdd8ed6b
verified_paths: [crates/visionclaw-domain/src/vault/mod.rs, crates/visionclaw-domain/src/vault/link.rs, src/services/file_service.rs, src/services/github_sync_service.rs, src/services/parsers/knowledge_graph_parser.rs, src/services/github/content_enhanced.rs, src/services/decision_elevation.rs, docs/VAULT-corpus-format.md, src/services/markdown_mirror.rs]
owner: jjohare
review_trigger: "the first GitHub sync run after the corpus repo is converted in place, or 2026-12-01, whichever is earlier — at which point the Logseq `key:: value` tolerance is removed"
repo: visionclaw
domain: VAULT-corpus-format
lineage: "ADR-2014 (GitHub `public:: true` gate; `owl:class::` bypass), legacy ADR-050/051 (publish arbiter), PRD-LCR-01 in the corpus repo (JSON-LD canonical blocks)"
---

# ADR-2040 — The authored corpus is an Obsidian vault; frontmatter gates inclusion

> **Current state, 2026-12-21.** **No Agentbox consumer needs to move to a `[vault]` path authority.** Agentbox was retired on 19 December 2026. This record is superseded by ADR-2112; read that one.

## Context

The authored corpus (8,638 pages) is read by GitHub sync through Logseq
conventions: a `public:: true` property line, `owl:class::`, `source-domain::`,
`elevatedFrom:: [[..]]`, namespace files named `a___b.md`. Those conventions
are scattered across five Rust files and three agentbox scripts. The owner is
moving authoring from Logseq to Obsidian, whose native metadata is YAML
frontmatter and whose namespaces are folders. Obsidian renders `key:: value`
as plain text, so continuing to write Logseq properties would make every
new page invisible to the gate in the editor the owner actually uses.

## Decision

1. The authored corpus **is an Obsidian vault** as specified in
   [`docs/VAULT-corpus-format.md`](../VAULT-corpus-format.md) §V1–V5. That
   document is the governing authority for layout, frontmatter keys, body
   dialect, and the inclusion gate.
2. The KG inclusion gate is: frontmatter `public: true` **or** a non-empty
   frontmatter `owl-class`. Absence of both is private. This keeps ADR-2014's
   rule (formal data bypasses the publish gate; the gate anchors on parsed
   metadata, never on the path) and changes only the carrier.
3. **Bounded legacy tolerance.** Readers additionally accept the Logseq lines
   `public:: true`, `owl:class::`, `source-domain::`, `alias::`, `title::`,
   `elevatedFrom::` **only** when they occur in the leading property block
   (contiguous `key:: value` lines before the first blank line or heading).
   `public:: true` found anywhere else (the previous `is_public_file`
   behaviour, `file_service.rs:736`) no longer counts. Tolerance ends at the
   `review_trigger`.
4. A single parsing entry point — `visionclaw_domain::vault::PageMeta`
   (`parse(content) -> PageMeta { public, owl_class, source_domain, aliases,
   title, elevated_from, tags, extra }`) — replaces the six ad-hoc line
   scanners. Every reader listed in the governing doc's "Readers and writers"
   table calls it.
5. Page identity is the vault-relative path under `pages/` without `.md`,
   with `/` as the namespace separator; `___` and `%2F` decode to `/` on read.
6. Listing skips `/.obsidian/` and `/.trash/` in addition to the existing
   `/bak/`, `/logseq/`, `/.recycle/`, `/journals/`.
7. Writers (`OntologyMutationService`, `DecisionElevation`) emit frontmatter
   pages only.

## Consequences

- ADR-2014 is superseded (same rule, new carrier); its "re-checked server-side"
  property is preserved because the gate still runs in the sync path.
- A private page that previously leaked into the KG because `public:: true`
  appeared mid-body (e.g. inside a quoted example) is now correctly excluded.
  This is a deliberate narrowing.
- Node ids of non-namespace pages are unchanged. Namespace pages gain ids
  derived from `Ns/Title`, which matches how the corpus already links to them.
- The corpus repo must be converted with `vault-migrate` (ADR-2042) before the
  tolerance is removed; until then both formats ingest.
- agentbox consumers must move to the `[vault]` path authority (agentbox
  ADR-2028) in the same release.

## Verification

2026-09-02 on the `obsidian` branch: `cargo test -p visionclaw-domain` — 240
lib tests incl. 40 `vault` unit tests (frontmatter true/false/absent,
`public: "true"` string rejected, `owl-class` bypass, legacy leading-block
accepted, `public:: true` after a heading or inside a fence rejected,
`elevatedFrom` alias stripping, `___`/`%2F`/`pages/` identity decoding,
render/split round-trip and idempotence) + 5 fixture tests;
`cargo test --test vault_gate_test` — 9 over `tests/fixtures/vault/`;
`cargo test --lib services::` — 276; `cargo clippy -p visionclaw-domain
--all-targets` — 0 warnings in `vault`. Full suite 1109 passed, 1
pre-existing unrelated failure (`force_compute_actor::dag_rank_tests::
directed_hierarchy_relation_accepts_only_class_subsumption`, byte-identical to
`main`, self-contradictory assertion — tracked separately). Deliberate
findings: `DecisionElevation` drafts previously carried no `public` marker
and would have been dropped by any gate; `OntologyMutationService`'s
amendment path appended `- rel:: [[x]]` lines after the body (a §V5
violation) and now edits frontmatter. Shadow sync 2026-09-02 (EXP-V08): same binary, `main` vs converted branch →
13,351 nodes both, edges 156,153 vs 156,101, three title-driven label diffs.
The sync exposed that page identity had always been the bare basename (288
colliding basenames, 254 of them the intended main↔working twin join); the
identity is now the path relative to the matched base path, `title` echoes
of the identity are ignored, and wikilinks resolve by Obsidian's
shortest-path rule (`crates/visionclaw-domain/src/vault/link.rs`:
`VaultIndex`/`VaultContext`/`LinkResolution`; index built once from the full
listing before the SHA1 filter). Tests: 259 + 5 domain, 18 vault_gate,
276 services. `activation_status: staged` until the first GitHub sync runs
against the converted corpus.

## Closeout extension — 2026-09-04

CP-01/02/04/08. Owner remains jjohare with vault/knowledge/privacy maintainers. Implementation is partial against the complete typed/shared-reader contract. The shared parser and links pass 56 native tests, but owl-class accepts boolean/numeric scalars rendered as strings without IRI validation. Local fallback metadata scanning bypasses the inclusion check. Existing proposed/staged status remains; source implementation does not establish deployment adoption.

**Acceptance condition:** Define and enforce class-marker type/IRI policy and make public-false-plus-class semantics explicit. Exercise each ingest/fallback path with private, malformed, quoted and legacy metadata; distinguish metadata collection, KG inclusion, node visibility and public publication. Account for every reader/writer and record the actual converted generation before retiring legacy support. Reopen on metadata typing, fallback, class exception or migration activation changes. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/authored-vault-transition.md#inclusion-typing-and-local-fallback) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/vault-inclusion-snapshot.json). No actual corpus scan, sync, graph ingest or publication ran.

## Acceptance progress — 2026-09-05

**Implemented.** `crates/visionclaw-domain/src/vault/mod.rs`. The reproduced
defect — `owl-class` accepted boolean and numeric scalars rendered as strings,
with no IRI validation, so `owl-class: true` opened the inclusion gate on a
value that is not a class IRI at all — is closed by a two-part policy.

* *Type.* `yaml_class_marker` requires a genuine YAML **string**. A boolean or
  number is never a class IRI however it renders.
* *Grammar.* `is_class_marker` requires a CURIE (`prefix:local`, prefix starting
  with a letter and continuing with letters, digits, `_`, `-`, `.`) or an
  absolute IRI (`http://`, `https://`, `urn:<nid>:<nss>`), with no whitespace or
  control characters. A bare word with no colon is rejected, which is what turns
  away a *quoted* `"true"` that passes the type check.

A present-but-rejected value is retained in `PageMeta::owl_class_rejected` so an
author can see why the page was excluded, while `owl_class` stays `None` and the
gate stays shut. The legacy leading-property-block carrier applies the same
grammar (it has no YAML type to check). A rejected marker is not re-emitted by
`to_frontmatter_yaml`, so a rewritten page cannot smuggle it back.

The local-fallback bypass and the public-false-plus-class semantics are recorded
under ADR-2014; both live in this module.

**Tests.** `cargo test -p visionclaw-domain --lib vault` — 68 passed, 0 failed
(15 new): boolean and numeric markers rejected; quoted non-IRI markers rejected;
well-formed CURIEs and absolute IRIs accepted; the grammar exercised directly
over 7 good and 14 bad values (with surrounding whitespace trimmed, not
rejected); the legacy carrier applying the same policy; and a rejected marker
not surviving a render round trip.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2014-2040-vault-inclusion.txt`.

**Remains open.** Every reader/writer is not individually accounted for, and no
corpus scan or graph ingest ran, so deployment adoption is still not established
and legacy support cannot be retired on this evidence.

## Disposition — 2026-10-02

- **Suitability:** discordant
- **Priority:** withdrawn
- **Why:** Superseded by accepted ADR-2112, which already lists `supersedes: [ADR-2040]`, while this record still read `proposed` beside `superseded_by: [ADR-2112]`. ADR-2112 §"Supersession" closes this record's inclusion gate, its bounded Logseq tolerance and its v1.4.x closeout qualifications by replacement, not remediation. TODO-unified row N-1 records the corpus as canonical frontmatter.
- **Next:** None. `decision_status` set to `superseded`. The validator requires a `verified_commit` on a non-proposed record, so it is stamped `95e98ab12`, the commit at which the supersession was checked. `implementation_status` and `activation_status` are unchanged.

## Re-verification — 2026-10-02 at 8bdece469 (DAG rank provenance, ADR-2035)

**Governed change since `95e98ab12`:** `src/services/github_sync_service.rs` relabels domain-root spokes `domain_member` (ADR-2035). No vault parsing, inclusion gate or page-identity code changed. The record remains superseded by ADR-2112; `verified_commit` moved only to clear the staleness check.

## Re-verification — 2026-10-02 at 8a501fbbce44cbb3bee0084e9a9b30abe6f46e47

`8a501fbbc` changes only domain-root materialisation, which runs after
ingest over nodes already admitted. It does not touch frontmatter parsing or
the conformance gate this record governs. The decision holds unchanged.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/services/file_service.rs`: `io::Error::other`, `is_some_and`, an unused import removed; `src/services/github_sync_service.rs`: `div_ceil`, `BoxFuture` for the fetch future, a `matches!` filter, a useless `.into()` removed; `src/services/ontology_mutation_service.rs`: `split(..).last()` becomes `next_back()`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/services/file_service.rs`: deletes the uncalled `should_process_file`.
- `src/services/github_sync_service.rs`: deletes two uncalled private filter methods.
- `src/services/ontology_mutation_service.rs`: drops the never-read `whelk` field and its constructor parameter (callers updated).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/services/file_service.rs`: `initialize_local_storage` (`:307`) now returns `LocalStorageSync::SkippedLocalCorpus` for `CORPUS_SOURCE=local` (ADR-2114) without mirroring. This cannot route a page past the inclusion gate. Corpus pages reach the KG through `GitHubSyncService` for every `CorpusSource`, gated at `src/services/github_sync_service.rs:1662` (`process_fetched_file`) and `:1839` (`process_plain_vault_file`), both via `vault::parse(..).is_kg_included()` (`:2069`). The skipped mirror was a second, gated copy (`file_service.rs:383`), and the fallback scan still gates at `:684`. Skipping it narrows input and widens nothing; a GitHub corpus takes the unchanged path. Decision holds. Test: `the_markdown_mirror_is_skipped_for_a_local_corpus`.

## Amendment — 2026-10-19

Re-verified at b4a175412. The record is superseded by ADR-2112; this amendment states where its text no longer matches the code, so it is not read as current. Governing doc `docs/VAULT-corpus-format.md` already carries the current state (§V1 layout and identity, §V4 gate, V6) and needed no further edit.

- **Decision 3 (bounded Logseq tolerance) is gone.** `crates/visionclaw-domain/src/vault/mod.rs:22-26` records that the leading `key:: value` block reader reached its `review_trigger` and was deleted; a `key:: value` line anywhere is body text and a page without frontmatter is private. The `Legacy` carrier and the `legacy-*.md` fixtures' behaviour described above no longer apply.
- **Decision 5 (identity under `pages/`) drifted.** The vaults are flat (owner decision 2026-10-16, `VAULT-corpus-format.md` §V1). `page_name_from_repo_path` (`vault/mod.rs:391`) now returns `Option<String>`: identity is the path relative to the configured base path (`vault_base_of`, `:342`), and `None` for a path under no base or under vault furniture (`VAULT_FURNITURE_DIRS` `:329`, `is_vault_furniture` `:363`: `templates`, `bases`, `assets`, `journals`, any dot-folder). `VaultContext::identity_of` returns the same `Option` (`vault/link.rs:212`). The `___`/`%2F` decoding survives in `page_name_from_path` (`:416`).
- **Decision 6 (listing skips) holds in `github/content_enhanced.rs:130-131` and `:248-249` (`/.obsidian/`, `/.trash/`, plus `/bak/`, `/.recycle/`, `/journals/`)**, now superseded in effect by the furniture rule above for the sync path.
- **Still true:** the gate is `public: true` or a valid `owl-class` (`vault/mod.rs:162-164`, `is_kg_included`), fail-closed; every ingest path calls it (`github_sync_service.rs:1682`, `:1864`, helper `:2098`; `file_service.rs:684`, `:776`); `PageMeta` is the single parse entry (`vault/mod.rs:49`, `:278`); writers emit frontmatter through `render_page` (`decision_elevation.rs:361`, `ontology_mutation_service.rs:1216`). `elevatedFrom` survives (`vault/mod.rs:230`, `:475`; `github_sync_service.rs:1748`).
- Test counts and the shadow-sync figures above are historical and were not re-run.

## Re-checked at 8e380aad3 (2026-10-20)

Governed change since 2107637d6: `docs/VAULT-corpus-format.md` 2.4.0 adds Invariant 12 (derivation certificates, ADR-2147) and two readers/writers rows; the inclusion gate and frontmatter rules this record governed are untouched. Superseded status unchanged.

Re-verified 2026-10-30 at c75004696: `src/services/github_sync_service.rs` gains the opt-in Jev ingest suggestion, which runs only after the inclusion gate: it is called inside `if page_is_kg_included(content)` (`:1675`) and `jev_ingest::page_facts` states the caller must already have applied the gate. The gate call sites are now `:1698`, `:1880` with the helper at `:2114`. No page is admitted by it. The record remains superseded by ADR-2112.

## Re-verified 2026-10-31 at 8775359e3

`github_sync_service.rs` changed only in how the domain-root `owl_class_iri` and test-fixture edge IRIs are minted (ADR-2021, byte-identical output); the frontmatter gate is untouched. Decision holds; no re-run of this record's own tests.

## Scoped re-verification — 2026-11-01, ADR-2168

This superseded record remains historical. The governing document adds ADR-2168 filesystem checks and a scoped verification field; it does not restore the old inclusion gate, legacy tolerance or page naming rules.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

Governed-path changes since `974daf5d2`:
- **D6 is now one exclusion rule** (`cc0652092`). `visionclaw_domain::vault::is_excluded_from_ingest` (`crates/visionclaw-domain/src/vault/mod.rs:446-452`) excludes three kinds of path: vault furniture at the first component (`VAULT_FURNITURE_DIRS` = `templates`, `bases`, `assets`, `journals`, `:394`), any dot component (so `.obsidian/`, `.trash/`, `.recycle/`), and `bak/` at any depth (`INGEST_EXCLUDED_DIRS`, `:434`). Every source prunes with it. `docs/VAULT-corpus-format.md` records the rule and that `_misc/` is ingested, with its visibility set by `public:`. **Drift:** D6 also lists `/logseq/`, and no reader excludes a `logseq/` folder, either now or at `974daf5d2` (the old local `SKIP_DIRS` did not name it). `journals/` is excluded only at the vault root, not at any depth.
- **Inclusion gate unchanged.** `PageMeta` still includes a page on `public || owl_class.is_some()` (`vault/mod.rs:169`), and the single entry point is still `vault::parse` (`:338`). `d74b25143` adds lossless frontmatter rendering (`raw` mapping, typed-key table) and accepts the v2 JSON-LD context. No reader gains a line scanner: the `content_enhanced.rs` and `github_sync_service.rs` additions are commit-history GraphQL and corpus history.
- `src/services/file_service.rs` (`d58bd29d3`): page nodes carry the temporal keys (`last_modified`, `last_commit`, `change_count`).
- `docs/VAULT-corpus-format.md` (`dcf38bf50`, `9fa159971`, `cc0652092`): grouped `vault propose` is single-page only for event construction, `RESOURCE_IMMUTABLE` is the blocker name, and the exclusion rule above is recorded.

**Decision holds, with D6's folder list superseded by the one rule.** Re-run: `git diff 974daf5d2..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/services/github_sync_service.rs` (ADR-2192 sync switches). The frontmatter gate is untouched. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`github_sync_service.rs`: `forget_inference` (ADR-2192). The frontmatter gate is untouched. **Decision unaffected.**

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397 -- src/services/github_sync_service.rs src/services/file_service.rs src/services/parsers/knowledge_graph_parser.rs`). The gate still holds, **but the line anchors in the "Still true" bullet no longer land.** The sync rewrite (ADR-2204 S2, about 60 lines of predicate constants removed from the top of the file) moved everything down. Current anchors: `page_is_kg_included` helper `github_sync_service.rs:2455` (cited `:2098`) and its three call sites at `:1978`, `:2001` and `:2203` (`process_plain_vault_file`; cited two, `:1682` and `:1864`); `file_service.rs` helper `:776-777` and call sites `:384` and `:685` (cited `:684`, `:776`). Each of the two earlier call sites still calls the gate; the third is the plain-vault path. The added code in these files only sets the wikilink edge weight and label from the relation schema (`Producer::Wikilink`) and records `provenance: Asserted`. Decision holds.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff b188b0397..7da4c1798` over the governed paths). Governed changes: `visionclaw-domain/src/vault/mod.rs`, `docs/VAULT-corpus-format.md`, the writers (`decision_elevation.rs`, `ontology_mutation_service.rs`), `file_service.rs`, `github_sync_service.rs`, `knowledge_graph_parser.rs`. **Two claims of this record changed in form, not in effect.** (1) `parse(content)` is now `parse(content, rules)` and `split(content, rules)`: "public" has no context-free reading, because `visibility` publishes a working page under vocabulary 3 (ADR-2221). (2) The gate is still `PageMeta.public || owl_class.is_some()` (`vault/mod.rs`, `is_kg_included`), fail-closed, and every ingest path calls it, but `public` is the answer under the page's `Rules`: `public: true` for every knowledge page and under vocabulary 2, `visibility: public` for a working page under vocabulary 3. The flat fallback (`file_service.rs`) and the writers pass `Rules::PublicFlag`; the sync passes the page's own rules. This record is superseded by ADR-2112 and its Logseq-tolerance text is history. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/visionclaw-domain/src/vault/mod.rs`: a doc comment only (`public_declared_false`: it feeds only `inclusion_reason`, never the gate; under `Rules::Visibility` a `visibility: shared|private` counts as the explicit "no"). The ADR-2014 class-marker semantics this record pins hold for a migrated page too (test `a_migrated_page_with_a_class_marker_keeps_the_adr_2014_semantics`). `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-20 (`940397126`)

Governed change in `37a08cf11..940397126` (branch `fix/golden-thread-2026-12-20`, ADR-2221 amendment of 2026-12-20): `crates/visionclaw-domain/src/vault/mod.rs` and `src/services/file_service.rs` changed in doc comments only. Through `vault_core::visibility` (`14ec1ad77`) the §V4 gate now fails closed on every vocabulary: a `visibility` that is not `public` vetoes `public: true` under vocabulary 2 and on knowledge pages, and a page in a `misc`/`_misc` folder at any depth is never public. The gate is still "public, or a valid `owl-class`"; a class marker still admits a page to the graph without making it publishable, and `visibility: shared|private` now counts as the explicit "no" of the ADR-2014 label under vocabulary 2 too. `cargo test -p vault-core -p vault -p visionclaw-domain` passes. The decision holds, narrowed as ADR-2221's amendment records.

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `docs/VAULT-corpus-format.md` (`edeb918ea`): one sentence corrected; it said `working/` is never published, beside the vocabulary-3 rule that publishes a working page with `visibility: public`. The text now states that rule. (`82b82f2bb` also moved `vault_core::frontmatter::split` onto ontomark-parse's identical fence rule.)

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/services/ontology_mutation_service.rs` (`b7b9efd49`): only the pull-request call changed (a branch per proposal, independent review, H2). The vault markdown it commits, and the frontmatter gate before it, are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `7f7a147de..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `docs/VAULT-corpus-format.md` 3.1.2 names `vault apply` and `vault verify` among the readers and writers; the format did not change.

The frontmatter gate is untouched. The decision holds.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): the inclusion gate (`public` or a valid `owl-class`) is unchanged; what counts as `public` is stricter (ADR-2221 note of the same date), and three places that served more than it allows are corrected.

- `src/services/parsers/knowledge_graph_parser.rs` stamped `public: true` on every plain page the gate admitted, including one admitted only by its class marker. It now stamps the page's own answer.
- `src/services/file_service.rs`: the flat GitHub mirror, read by `GET /api/files/get_content`, took a public page from a held-back folder (its path is lost there) and kept a page withdrawn later. It now applies the vault rule before writing and removes a refused page. A page deleted upstream still stays in the mirror.
- `src/services/github_sync_service.rs`: an incremental sync left the node and class of a page that was edited to be held back, or deleted, until the next full sync. It now removes them; a public page of the same name under the other base path takes the node over. The class goes with the node because the ontology routes hide a class through its hidden node. A changed publication rule (`PUBLICATION_RULE`) or vocabulary version re-reads every page without clearing the store, since a clear also drops governed classes and agent nodes.

**Not checked clause by clause** (corrected 2026-12-26). `cargo test --test sync_withdraws_held_back_pages`: 7 passed (6 failed before the change). Not run: a sync of the real corpus, or against GitHub.

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `src/services/github/content_enhanced.rs`: the request for a page's content carried the GitHub token to whatever address `download_url` named. The address must now be https on `api.github.com` or `raw.githubusercontent.com` (default port, no user information), or nothing is sent; a redirect is an error and is not followed. **The decision holds**: which pages are read and published is unchanged.

## Note — 2026-12-22: which inclusion rule runs

**Superseded on paper, still running in code.** Decision 2 (`public: true` or a non-empty `owl-class`) was replaced by ADR-2112 decision 8, but the code was not changed to match, so this record is not archived.

At `2eceab354` `PageMeta::is_kg_included()` (`crates/visionclaw-domain/src/vault/mod.rs`) still returns `public || owl_class.is_some()`: a page with a valid `owl-class` enters the graph whatever its publication flag says. Branch `feat/visibility-conformance-2026-12-21` did not change that. It changed what is shown: such a page's node is no longer marked public, so an anonymous reader does not see it.

For publication the class marker has no effect, as ontomark requires; `a_node_is_public_exactly_when_ontomarks_table_publishes_its_page` checks ontomark's 38 cases with and without an `owl-class`. Archive this record and ADR-2014 when `is_kg_included()` no longer reads `owl_class`.

**Who decided.** This is a recommendation, applied under the owner's general instruction; the owner did not choose it in their own words and may reverse it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `6cca64519` (ADR-2221, vocabulary 3 only) changes `crates/visionclaw-domain/src/vault/mod.rs` and `src/services/file_service.rs` in comments and one test fixture, `github_sync_service.rs` in the argument to `Rules::for_path`, and rewrites section V10 of `docs/VAULT-corpus-format.md`. The gate (public, or a non-empty `owl-class`) is unchanged for a source with no vocabulary and for the vocabulary 3 corpus. This record's earlier notes on vocabulary 2 no longer apply: such a vocabulary is refused.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/visionclaw-domain/src/vault/mod.rs`: a page is public only when its text and its parsed header both say so, and the rules no longer describe vocabulary 2.
- `docs/VAULT-corpus-format.md`: version 4.0.0: vocabulary 3 only; and `vault apply` named among the writers.
- `src/services/file_service.rs`: the markdown mirror judges a page at its real path, removes a copy that may no longer be there, and holds a working page to `visibility: public`.
- `src/services/github/content_enhanced.rs`: a request to GitHub goes only to its two hosts, so the token cannot leave them.
- `src/services/github_sync_service.rs`: a page now held back or gone is withdrawn from the stores, a changed publication rule re-reads every page, and the rule takes the vocabulary itself. Both branches' changes were read together after the merge.
- `src/services/parsers/knowledge_graph_parser.rs`: the parser takes the rules for the page's path instead of assuming the flat reading.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`098625ff5`)

`docs/VAULT-corpus-format.md`: one row of the version history was reworded. No rule changed. **The decision holds.**

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `098625ff5..fc5075037`:

- `crates/visionclaw-domain/src/vault/link.rs`: example names only: one folder and one page now have invented names.
- `crates/visionclaw-domain/src/vault/mod.rs`: example names only: one folder and one page now have invented names.
- `docs/VAULT-corpus-format.md`: example names only: one folder and one page now have invented names.
- `src/services/github_sync_service.rs`: example names only: one folder and one page now have invented names.
- `src/services/parsers/knowledge_graph_parser.rs`: formatting only; example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/github_sync_service.rs`: the sync statistics also list the pages stored (`processed_pages`), so the older reload routes can keep their reply shapes. Otherwise the inclusion gate is unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/services/github_sync_service.rs`: `processed_pages` now names only published pages, and only once their batch is stored. The inclusion gate is unchanged, and the list now follows it. The decision holds. Checked by reading the diff.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

The file service asks whether the graph is empty instead of loading it. The inclusion gate and the parser are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A first ordinary sync adds the corpus classes the store lacks and clears nothing (ADR-2017). The inclusion gate and the parser are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`40ec52979`, second review)

An ordinary sync adds the corpus classes the store was never given, each recorded, and removes nothing (ADR-2252). The inclusion gate and the parser are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

When a page leaves the corpus, its class now goes together with the record that it was given, so the class returns with the page (ADR-2252). Which pages are admitted is decided as before.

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

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

The markdown mirror was filled once and did not follow the corpus afterwards. The notes above that say a refused page is removed from it describe code that no running server called. The rule now:

- **The route.** `GET /api/files/get_content/{filename}` serves a copy only while the loaded graph shows the caller a node for exactly that page, under the visibility rule of the graph's own answer, and only if the copy is the page's present text: its git blob id is the change marker the last sync recorded. Everything else, a graph that is not loaded and a sync record that cannot be read included, is answered like an unknown page. A local corpus fills no mirror, so there the route serves nothing.
- **Pages with one flat name.** The blob id says which page a copy is. When pages share an identity, a copy of the `knowledge/` page may be served, since that page holds the node, and a copy of another is not.
- **The mirror.** A sync that read its source completely deletes the copies of pages that are withdrawn, gone or changed, and takes them off `metadata.json`. A failed listing, one GitHub cut short, the fallback listing or a page that could not be read deletes nothing. Only a regular file directly in the folder, listed with a GitHub marker and still holding the text the mirror wrote, is deleted; links are left alone.

A page edited after it was mirrored was therefore not served until the mirror was emptied and filled again. The amendment below changes that: the sync that reads it writes its new text. The gate itself is unchanged.

The independent review found three limits. The amendment "the mirror follows each sync" below lifts the first two: a copy listed for the other page of its name was not deleted, and one page that could not be read stopped all deletion silently. The third remains:

- Until a sync has seen a change at the source, the server serves what it last knew.

**The gate holds, now for the mirror too.** Tests: `tests/mirror_follows_the_corpus.rs`, each failing without the change. The independent review ran real servers against a faked GitHub: pages made private, deleted, edited and renamed answered as unknown ones after the sync, after a restart and after a full sync, for every role and signed out.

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

## Amended 2026-12-24 (a page that is not listed is not always gone)

A sync took every recorded page that the listing lacked as deleted. GitHub cuts a long listing short, and the fallback listing skips a folder it cannot read, so pages that still existed left the graph. The rule now:

- **An incomplete listing removes nothing.** A page it leaves out keeps its node, its links, its ontology class and its sync record. Links to it and a page that shares its node are judged as if it had been listed. A full sync then reads every listed page but clears neither the graph nor the ontology. If the corpus source itself has changed, the store is still replaced: it holds another corpus.
- **A listed page is judged as always.** If it is no longer public, it is withdrawn. If it shared its node with a page that is not listed, that page is read by its path and takes the node over if it is public. If it cannot be read, the node goes, because it may show the refused page; the other page returns when it is listed again.
- **A changed publication rule** also reaches the pages that are not listed: they are read by their path. One that cannot be read stays as it was until it is listed.
- **The answer and the log say so**, with the number of known pages that were not listed.

Tests: `tests/an_incomplete_listing_removes_nothing.rs`.

## Amended 2026-12-24 (one sync at a time)

Two syncs over one database take turns; the second waits for the first. At once, the older could store a page again after the newer had withdrawn it, and the sync record would then call that page settled.

A changed corpus source, or a changed set of base paths, counts as taken over only when a sync of it has been recorded. Before, it was noted at the start: if that first sync failed, the next one was an ordinary one and left the pages of the old source in the graph. The old sync records are now also cleared if the store has no ontology graph yet.

Tests: `an_older_sync_does_not_bring_a_withdrawn_page_back` and `a_changed_base_path_takes_its_pages_out_of_the_mirror` in `tests/mirror_follows_the_corpus.rs`.

## Amended 2026-12-24 (the mirror follows each sync)

This replaces the rule "The mirror" in the note on `21c4d32b0`. Which copies are served is unchanged.

- **A copy is judged by its own text**, not by what the list says of it. Two pages with one flat name can leave the text of one and the list entry of the other; the entry is then put right, and the copy goes when neither page has that text any more.
- **A sync writes what it read.** A published page that a sync reads goes into the mirror with its present text, so an edited page is served again after that sync, and so is one that was withdrawn and returns. If two pages have one flat name, the text is that of the page that holds the node. A sync puts nothing into an empty mirror: the next start fills that, and would not if one page were in it.
- **One page that cannot be read holds up no other.** After every recorded sync, copies of pages known to be gone, withdrawn or changed go. A copy stays, and is not served, if its page could not be read, if its page was never recorded and the listing was incomplete, or if its text is not one the mirror is known to have written. The log then gives the number; names and reasons are at level DEBUG.

A page that failed when the mirror was first filled is not tried again by a start. It comes with the next sync that reads it: after an edit, or a full sync.

Copies whose page was withdrawn before this change, and whose text is not that of their list entry, stay. They are not served, and the log counts them.

Tests: `tests/mirror_follows_the_corpus.rs`, `src/services/markdown_mirror.rs`.

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

This commit holds the four amendments of 2026-12-24 above and main as it is after #128.

**The gate holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**The gate holds.** Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/services/github_sync_service.rs` and `src/services/parsers/knowledge_graph_parser.rs` put the aliases of a page on its node, from the frontmatter. The recorded rule has a new name, so the next sync reads every page once; the gate itself is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Limits noted 2026-12-24 (independent review)

- A page that was made private stays public for as long as each listing is incomplete and leaves it out: the sync cannot tell it from a page that it failed to list. The next complete listing, or an incomplete one that names the page, withdraws it.
- Syncs run one after another, and nothing limits how many wait. Several requests from an operator are all worked off, although one waiting sync would do.

## Re-verified 2026-12-24 (`0a2e6d2ec`, one file per node)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Amended 2026-12-25 (the names of pages that are not published)

A page the gate refuses is not in the store. The visibility filter therefore could not tell a link to it from a link to a page nobody has written yet, and left the link in the text of public pages. The rule now:

- **The sync keeps a record of every page that is not public**: path, file name, title, aliases and IRIs, in the table `withheld_pages` of the settings database. A page whose frontmatter is broken counts as not public. Of the files the sync does not read (journals, templates, files outside the base paths) the path is recorded, as far as the source gives it. The names stay in the server; the log gives numbers only.
- **A link to a name on record goes**, like a link to a hidden page in the graph. If a page the reader sees has the same name, the link stays; the other names of the page on record stay hidden.
- **Without a complete record only links to visible pages stay.** The record is complete once every page has been read for it, the listing was complete, and no page is left that was never read. A page that was read before and cannot be read now keeps its names and does not count.
- **A page that is published leaves the record.** The names of a deleted one count only for shares and exports, which may be older than its deletion.
- `PUBLICATION_RULE` has a new name and an empty record also makes the sync read every page, so the first sync after the update fills it.

One file that can never be read keeps the record incomplete, so links to pages that do not exist yet are missing from every view until it is repaired or removed. The answer of `POST /api/admin/sync` gives the number of such pages (`unread_pages`), and the log warns.

Limits: a tag or parent that has the name of a page on record goes too, because the graph hides those by name (ADR-060). A folder that no source lists stays unknown. With the fallback listing of GitHub the record does not become complete.

Tests: `tests/links_to_private_notes.rs`, `tests/an_incomplete_listing_removes_nothing.rs`, `src/services/withheld_pages.rs`, `crates/visionclaw-domain/src/utils/visibility_filter.rs`.

## Amended 2026-12-25 (text that does not come from the graph)

The rule for links holds for every text of a page the server gives to a reader, with that reader's sight:

- The ontology reads (`read`, `discover`, `traverse`, class lists, a class, the derived graphs): page text, description, properties and summaries. A search does not find a page by a link the reader may not see.
- The markdown mirror: links as an anonymous reader may see them, whoever asks. The copy itself keeps its text, because the sync compares it with the page.
- The broker inbox: the excerpt of the source page. The proposed content stays, because it is what the reader decides on. Through the agentbox bridge the reader is the bridge's own identity; the server does not know the person behind it.
- History (`state-at`, `provenance`): a class whose page was withdrawn or deleted is left out, as in shares.

Left as they are: what agents write (their messages, proposals and reasons). It is their own text and not that of a page.

Tests: `tests/links_to_hidden_pages_at_each_door.rs`, `tests/mirror_follows_the_corpus.rs`, `src/handlers/broker_inbox_handler.rs`.

## Amended 2026-12-25 (every field, and names in IRIs)

- **The rule covers every text by default.** A view goes through each text of a node, of its metadata row and of its class, whatever the key. Exempt is a short list of what is no text of the page (`NOT_PAGE_TEXT` in `visibility_filter.rs`: type, owner, file and token). A new frontmatter key needs no line of its own, and a new field of the structs does not compile until it is on one side or the other. Lists and maps are cut text by text. What is worked out from the fields (legends, schema, community names) is worked out from the view. Values are checked like text; only what can be read as a JSON list or map is taken apart first.

- **What VisionClaw proposes itself has the sight of everybody.** The elevation actor makes its cases and drafts only of what a reader without a key may see (`src/actors/elevation_sight.rs`), whatever the filter of the server is set to.
- **The rule covers every text by default.** A view goes through each text of a node, of its metadata row and of its class, whatever the key. Exempt is a short list of what is no text of the page (`NOT_PAGE_TEXT` in `visibility_filter.rs`: type, owner, file and token). A new frontmatter key needs no line of its own, and a new field of the structs does not compile until it is on one side or the other. Lists and maps are cut text by text. What is worked out from the fields (legends, schema, community names) is worked out from the view.
- **An alias written as a link is not a name of the page.**
- **What is made of a title goes with it.** A page without a slug of its own has one made of its title as written. If the title loses a link, that slug is left out of the view. It is not replaced by one of the shorter title, which can be another page's. The client then takes the page's address from its path, as for a page without a slug.
- **An IRI made of a hidden page's name is hidden.** A relation to a page without a class is stored as `urn:ngm:class:<slug>` if the ontology was loaded with `load_ontology`. The reads leave it out, with the axioms and edges that point to it, if the slug is that of a hidden page and of no visible one. With an incomplete record every such IRI goes that no visible page can have given. A class of its own in the store stays, with or without a page: one that was declared, not one that an axiom only names.
- **An IRI made of a link to a part of a page** (`[[Page#Heading]]`, `[[Page^block]]`, `[[Page.md]]`) is judged by the page. The projection now makes the IRI of the page alone. In a store from before, the part stands behind the page's slug, and any words can be a heading, so a page's name at the beginning of the slug decides, up to the end of a word: the longest one, and at the same length that of a page the reader sees. The price: a relation to a page nobody wrote, `ai-safety`, goes too if there is a private page `AI`. Another run of `load_ontology` adds no such IRIs and removes none. A full sync with a complete listing removes them, because it clears the ontology graph and builds it from the corpus; classes and axioms added at run time go with it, and `load_ontology` has to run again afterwards if its axioms are wanted. The price for unwritten pages stays after that, because a store does not say with which rule it was filled.
- **A name is the same name however a link spells it.** An IRI is made of the link as it was written, so the slugs that a hidden page's name takes in other spellings hide an IRI as well. A name that is part of a longer name of a page the reader sees does not count. `load_ontology` makes the IRI of a link that names no class page from the link as it was written, as `vault build` does, whether or not a private page is meant. Which one is meant the slug does not always tell: `TCP/IP` can lead to a page `IP`, and `tcp-ip` does not say so. The command therefore puts the links it made IRIs of into the private record, and an IRI is hidden from a reader if the rule for text would cut one of its links for that reader, unless a page the reader sees has the slug. A sync keeps the links, and they are judged by the pages of the day. The price: links to nobody's page are hidden with it if they have the same slug, as a plain `[[tcp-ip]]` has. Where a link is on record, it decides alone: a relation to `Secret Plan B` stays although `Secret Plan` is private. Only the slug of a hidden page itself hides the IRI in any case, because the same IRI can be of both.

  An IRI without a link on record has only its slug. A hidden name counts at the beginning of it (see the point before), and behind words that are the path of a folder, or of some folders in a row, in any spelling a link can give them. Other words before a name are of another name. Folders are those of all pages, of the graph and of the private record: a folder that only private pages are in counts like any other, because its notes would be named otherwise. Which folders are known is in no answer and no log. The price: a relation to a page nobody wrote goes if its name is a folder's name and a private page's name behind it. No part longer than the longest name is looked up, so a long IRI costs little; the answers are the same.

  Limits: a store filled by an earlier version has no record of its links, and slugs alone do not tell of every link where it leads, for example if it names a folder that no page is in. `load_ontology` has to run once with this version for that. What is recorded of a page did not change, so nothing has to be read again.
- **The reads keep nothing of what the store said about such IRIs.** Many parts of the server write to it. Its classes are read at each request and every IRI is judged when it goes out.
- **A sync opens the record before it writes the first page and closes it at the end.** While it is open, also after a sync that was cut off, it counts as incomplete. That is almost the whole sync (31 s with 3,000 changed pages), and links to pages nobody has written yet are missing from what is read in that time. This is accepted.
- **Views are kept.** What the texts of a graph lose is kept while no text, no reader's sight and no name on record changes, and a view while its graph does not; the eight asked for last. This changes no answer.

- **An IRI made of a hidden page's name is hidden.** A relation to a page without a class is stored as `urn:ngm:class:<slug>` if the ontology was loaded with `load_ontology`. The reads leave it out, with the axioms and edges that point to it, if the slug is that of a hidden page and of no visible one. With an incomplete record every such IRI goes that no visible page can have given. A class of its own in the store follows the next point.
- **A class whose page is not loaded is hidden.** The store records which classes the corpus gave it
  (`corpusClassGiven`), in the transaction that writes them (`rebuild_from_corpus`). During a sync, and
  after a stop in one, it has classes of pages that the running graph lacks, and nobody can say whose
  they are. So a class on that record is shown only if a loaded page that the caller sees gives it. A
  class written at runtime has no page and stays (`HiddenClasses::with_unknown`, for every route that
  asks `caller_hidden_classes` and for `report_reader`). The record is kept in memory by its revision,
  which every change to it replaces.
- **A read that a sync overtakes is withheld.** What is hidden is worked out before the classes are
  read. If the store was given classes before the answer is ready, the caller gets the 503 of a graph
  that is not loaded, and on the socket no report (`middleware::classes_of_one_moment`). A sync adds
  its classes in one transaction, so this can happen at one moment of it; the classes it withdraws
  do not count.
- **A class deleted by hand keeps its place on the record.** Written again at runtime, it is hidden
  until its page is loaded. That hides too much and never too little.
- **A sync opens the record before it writes the first page and closes it at the end.** While it is open, also after a sync that was cut off, it counts as incomplete.
- **Views are kept.** What the texts of a graph lose is kept while no text, no reader's sight and no name on record changes, and a view while its graph does not. This changes no answer.
- The log gives the number of pages that could not be read; their names are in the answer of `POST /api/admin/sync` and at debug level.

Limits: whoever can publish a page can write a link to a guessed name and see from the cut link that a private page has that name. This is accepted: they write to the same corpus. A page that takes the name of a private one as its own title or slug has that name in its IRI; so has a class whose title links to one, if it has no `resource` of its own. An IRI is an identity and is not cut. Plain words without a link stay, as before.

Tests: `tests/links_in_every_field.rs`, `tests/names_in_every_spelling.rs`, `tests/links_to_hidden_pages_at_each_door.rs`, `tests/a_sync_that_was_cut_off.rs`, `tests/the_past_of_a_withdrawn_page.rs`, `crates/visionclaw-domain/src/utils/visibility_filter.rs`.

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

The two amendments of 2026-12-25 above. The gate itself is as before. The third amendment (every field, and names in IRIs) is covered too.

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

## Re-verified 2026-12-25 (`52907d530`, class IRIs made of a page's name)

The amendment on names in IRIs was extended: links to a part of a page, what the reads keep, and how long the record is open during a sync. The gate itself is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7e56bc533`, The fifth candidate)

Merged branches; the decisions are those of their records.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`73cf094e5`, ADR-2267)

Governed changes (ADR-2267):

- `src/services/file_service.rs`: only the filling of the GitHub mirror is left, and it still applies the vault rule before it writes (`mirror_admits`). The seed that built the graph from the mirror, the scan behind it and an uncalled second fetch loop are gone.
- That loop held older code that removed a page from the mirror, and nothing called it. A withdrawn page leaves the mirror by the rule above, in the note on `21c4d32b0`.
- `src/services/github_sync_service.rs`: reports each page's approval state; the gate is unchanged.
- `src/services/ontology_mutation_service.rs` is removed, so `DecisionElevation` is the writer that remains of item 7.

**The gate holds** on the one path that builds the graph. Checked by reading the diff.

`docs/VAULT-corpus-format.md` names the corpus sync among the readers of the decision stamp. The format does not change.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/services/github_sync_service.rs` this branch adds the approval states, and the roster as a part of the publication rule, so that a changed roster has every page read again without a cleared graph. The gate and the rule for the mirror are main's, unchanged.

**The gate holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**The gate holds.** Checked by comparing the changes of each side.

## Amended 2026-12-24 (`b29d9c6ac`, a full sync that was stopped)

A full sync empties the graph but keeps the recorded page markers. If the server stopped before the end, the next sync took the pages as unchanged and left the graph empty or with holes until another full sync. Now the sync records `corpus_full_sync_unfinished` before it empties the store, and does not empty it if that fails. The note goes when the outcome of a sync is recorded; as long as it stands, every sync is a full one. A full sync over an incomplete listing does not empty the store. If it follows one that was stopped, it also reads the known pages the listing left out, by their path; one that cannot be read then is read again when it is listed.

Tests: `an_ordinary_sync_finishes_a_full_one_that_was_stopped` in `tests/corpus_local_sync.rs`, `an_unlisted_page_comes_back_after_a_full_sync_that_was_stopped` in `tests/an_incomplete_listing_removes_nothing.rs`.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`github_sync_service.rs`: a sync reports each published page's approval state (ADR-2267), the roster is part of the publication rule, and a full sync that was stopped is done again. `file_service.rs` only fills the mirror, by the same rule. `ontology_mutation_service.rs` is deleted and off the governed paths. The gate itself is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`a05f10001`, Keep a page's written domain)

A page's written domain stands and a guess needs a whole word (ADR-2255). What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`7562b79ae`, A domain has at most 64 characters)

A longer value counts as not written. The record says what a page without a domain costs in the layout.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

`github_sync_service.rs`: a sync also reads every page if the graph store has none of the published pages, although the settings database knows them. A page counts as published if it was read and is not on the record of the unpublished ones, so a corpus without a public page is not read again at every start. Every page passes the same gate. Test: `tests/a_store_that_was_emptied.rs`.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0304c371c`, a refill that was stopped goes on)

`github_sync_service.rs`: a sync that fills an emptied store notes it first and goes on after a stop or an error. The note never empties the store. Every page passes the same gate, also one that was made private meanwhile. A store that lost only a part of its pages is not noticed; the deployment guide says what to do then.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 14 clauses hold, 2 differ, 0 cannot be shown from the source, 5 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

33 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Names of unreadable pages still reach the log above debug level (`github_sync_service.rs:2366`, `:2392`, `:995`; `file_service.rs:179`). (VC-SYNC-LOG-NAMES)
- `https://` alone counts as a class marker (`vault/mod.rs:732`). (VC-SYNC-LOG-NAMES)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- D6 as amended 2026-11-07: one exclusion rule (templates/bases/assets/journals at the first component, any dot component, bak at any depth), used by every source (`vault/mod.rs:465`, `src/services/corpus_source/local.rs:228`)
- D7: writers emit frontmatter pages only (only DecisionElevation remains after ADR-2267) (`src/services/decision_elevation.rs:318`, `decision_service.rs:924`)
- Mirror route (2026-12-24): get_content serves a copy only if the loaded graph shows the caller that page and the copy's git blob id is the recorded marker; no graph, no sync record or a local corpus … (`src/handlers/api_handler/files/mod.rs:46-80`, `src/services/markdown_mirror.rs:76-105`)
- Mirror follows each sync (2026-12-24): judged by its own text, entry put right, present text written, empty mirror left empty, one unreadable page blocks no other, held copies counted with names at … (`src/services/markdown_mirror.rs:145-275`, `github_sync_service.rs:3197-3240`)
- An incomplete listing removes nothing; a full sync over one clears nothing unless the corpus source changed; unlisted pages are read by path under a changed rule; the answer and log say how many were … (`github_sync_service.rs`, `tests/an_incomplete_listing_removes_nothing.rs`)
- One sync at a time over one database; a changed corpus source counts as taken over only when a sync of it is recorded (`github_sync_service.rs:457`, `tests/mirror_follows_the_corpus.rs:531`)
- A stopped full sync is finished by the next (corpus_full_sync_unfinished); a store is not emptied if noting it fails; an emptied store is refilled without emptying (`github_sync_service.rs:81-84`, `tests/corpus_local_sync.rs:1289`)
- Record of unpublished pages (2026-12-25): withheld_pages holds path, title, aliases and IRIs; broken frontmatter counts as not public; opened before the first write and closed at the end; without a … (`src/adapters/sqlite_settings_repository.rs:126`, `src/services/withheld_pages.rs`)
- Link rule holds for every text by default; exempt keys are the short NOT_PAGE_TEXT list; a new struct field does not compile until classified; a title-made slug goes with a cut title; an alias … (`crates/visionclaw-domain/src/utils/visibility_filter.rs:1075-1137`, `tests/links_in_every_field.rs`)
- The rule applies at each door: ontology reads, mirror as an anonymous reader, broker excerpt, history (`ontology_handler.rs`, `ontology_agent_handler.rs`)
- IRIs made from a hidden page's name are hidden, in every spelling and by recorded written links; load_ontology mints the IRI of the page alone and records the links (`visibility_filter.rs:471-511`, `src/services/page_parser.rs:193`)
- A corpus-given class is shown only if a loaded page the caller sees gives it; a class deleted by hand keeps its place on the record (`crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs:585`, `src/services/ontology_visibility.rs:68-83`)
- A read overtaken by a sync that adds classes is withheld with 503, and on the socket no report (`src/middleware/classes_of_one_moment.rs:75-93`, `src/api_routes.rs:34`)
- Views are kept, the eight asked for last, and change no answer (`visibility_filter.rs`)

## Who is answerable for a draft, 2026-12-26 at `9182739f8`

`GeneratedStamp` in `crates/visionclaw-domain/src/vault/mod.rs` reads and writes one more optional key, `via` (clauses 1 and 4: it is in the format's table of trust keys, and the parser is still the only one). `src/services/decision_elevation.rs` writes it, in frontmatter (clause 7). The gate of clause 2 is untouched: a page is let in by the same two keys. The clauses hold.
