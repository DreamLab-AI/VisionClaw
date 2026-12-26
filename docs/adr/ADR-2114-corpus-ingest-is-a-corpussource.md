---
id: ADR-2114
title: "Corpus ingest is a `CorpusSource`; the local vault directory is the default source"
date: 2026-09-22
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: [ADR-2096]
superseded_by: []
verified_commit: f14d41e594419578feb7563ecc32cf228dac3e1b
verified_paths: [src/services/page_parser.rs, src/services/corpus_source/mod.rs, src/services/corpus_source/local.rs, crates/visionclaw-domain/src/vault/mod.rs]
owner: jjohare
review_trigger: "a second CorpusSource becoming the default; any change to services::page_parser::parse_page delegating to vault_core::page::parse_page; a request to read `key:: value` metadata again"
repo: visionclaw
domain: VAULT-corpus-format
lineage: "ADR-2040 (vault layout and the inclusion gate), ADR-2112 (frontmatter-only OKF corpus), PRD-sovereign-corpus Q2"
---

# ADR-2114 — Corpus ingest is a `CorpusSource`; the local vault directory is the default source

> **Current state, 2026-12-21.** **Do not create the volume `multi-agent-docker_workspace` to get past a failed start.** It was Agentbox's workspace volume; Agentbox was retired on 19 December 2026, and a new one is an empty corpus. Use the operator's deployment repository, `visionclaw/dev-overlay.yml`, which mounts the host's visionGraph checkout at `/vault/visionGraph` read-only. The rest of the decision holds. This is a recommendation, applied under the owner's general instruction; the owner may reverse it.

## Context

Ingest was spelled "GitHub". `GitHubSyncService` reached into the GitHub content
API for three things — the page listing, a per-page change marker (the blob SHA)
and the page body — and everything downstream of that was already source-agnostic.
The corpus is now a local vault (`visionGraph/`, PRD-sovereign-corpus Q1) that the
estate holds on disk in the agent workspace volume, so pulling it over the network
from a mirror is a round trip that can disagree with the vault the curator edits.
A second ingest path, `LocalFileSyncService`, existed as a local-baseline/GitHub-delta
hybrid; it was wired to one binary, duplicated the parse and never ran in the server.

## Decision

The three needs above are a port, `services::corpus_source::CorpusSource`:
`describe()`, `base_paths()`, `list_pages()`, `list_pages_under(prefix)` and
`fetch_page(page)`, over a `CorpusPage { name, path, change_marker, size, fetch_ref }`.

Two implementations ship. `LocalDirectorySource { root, base_paths }` walks
`VAULT_ROOT` over `VAULT_BASE_PATHS` (default `knowledge/pages,working/pages`),
skipping `.obsidian/`, `.trash/`, `_misc`, `journals/`, `bak/`, dot-files and
non-`.md`, with `mtime:size` as the change marker. `GitHubSource` is the previous
behaviour unchanged. Selection is `CORPUS_SOURCE=local|github`, defaulting to
`local` when `VAULT_ROOT` is set.

`sync_graphs()` is unchanged: parse → dual graph → post-sync Whelk reasoning →
inferred-edge materialisation → `ReloadGraphFromDatabase`. The per-page parse has
one seam, `services::page_parser::parse_page`, which delegates to the current
JSON-LD parser today and to `vault_core::parse_page` after the migration.

The dead Logseq-syntax parsers go with it: `visionclaw-ontology`'s
`ontology::parser` module (`parse_logseq_file`, `LogseqPage`, the `key:: value`
`PROPERTY_RE`, `logseq_properties_to_owl`, `OntologyAssembler`), the never-handled
`ProcessOntologyData` message that was its only reference, the
`ontology_content_analyzer` `key::` regex bank and the `ontology_file_cache` and
`OntologyFileMetadata`/`OntologyPriority` types orphaned by the deletion below.
The `ParsedMarkdown` contract's docs and its ts-rs binding are frontmatter-only.

`LocalFileSyncService` and its `sync_local` binary are deleted; `sync_github` is
renamed `sync_corpus`; `load_ontology` walks the corpus through the same port.
The sync database records the source identity under `corpus_source_identity`, and
a change of source forces a full re-sync rather than an incremental top-up.

## Consequences

The server ingests the vault the curator edits, with no network hop and no
credentials. One parse seam means the migrated corpus is adopted by editing one
function. The GitHub path stays exercisable but unused.

Costs: a store built before this ADR carries no `corpus_source_identity`, so the
first local sync after the upgrade needs an explicit `FORCE_FULL_SYNC=1` (documented
in `docs/how-to/operations/corpus-source-local.md`). The compose mount is an
external named volume — the stack refuses to start if the agent workspace volume is
absent, which is the intended loud failure. `GitHubSyncService` keeps its historical
name; a repo-wide rename of the type is deliberately not part of this change.

The remaining `key:: value` readers are the *live* ADR-2040 D3 tolerance in
`visionclaw_domain::vault::parse` (the publish gate), `KnowledgeGraphParser` and
`services::parsers::ontology_parser`. They stay until WS-D's migration run has
removed the 23,900 `key::` lines from the vault — dropping them earlier would
gate out every page whose only publish marker is `public:: true`. The `json-ld`
fence parser likewise stays until `vault_core::parse_page` replaces
`services::page_parser::parse_page`, at which point both go in that single edit.

## Verification

`cargo test --test corpus_local_sync` (3 tests) runs `sync_graphs()` over a
twenty-page vault fixture on disk: 20 pages listed, 19 nodes ingested (the
`public: false` working page is gated out), 27 edges, an unchanged second sync
skipping every page, a rewritten page re-processing alone, and a full sync
rebuilding the assert graph and persisting a Whelk closure.
`cargo test --lib corpus_source` (14 tests) covers the walk, the skip rules, the
change marker's stability, the descriptor identity and source selection.
`cargo test --lib page_parser` (3 tests) pins the parse seam: a fenced page yields
a canonical entity, and a `key:: value` line is body text that yields none and
never overrides a fence.

## Close-out 2026-10-30

`partial / staged → complete / live`. Verified at `772039bd172027af034d64befacca1ebcf0bbc04`.

**Implementation: both named gaps are closed in code.**
- `services::page_parser::parse_page` now delegates to `vault_core::page::parse_page`
  (`src/services/page_parser.rs:73`, `:87`).
- The remaining `key:: value` readers are gone. `services::parsers::ontology_parser` no longer exists.
- `visionclaw_domain::vault` treats a `key:: value` line as body text, `public:: true` included
  (`crates/visionclaw-domain/src/vault/mod.rs:20-27`; test at `:723-725`).
- A `json-ld` fence is body text too (`page_parser.rs:372-376`).

**Activation.** The record's own trigger was the first boot ingesting the frontmatter-only corpus. Runtime provenance: `visionclaw_container` runs `/app/target/dev-runtime/visionclaw-server` (build stamp `features=gpu,ontology,dev-auth`, i.e. the dev profile with the dev-auth bypass compiled in); its wrapper log (`/app/logs/rust.log`) reads `[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, so the responses below come from this commit.
- The container's environment has `CORPUS_SOURCE=local` and `VAULT_ROOT=/vault/visionGraph`.
- The 19:03 boot logged `Corpus source: local corpus at /vault/visionGraph (sources: knowledge, working)`
  and `Processing 0 changed files (10375 unchanged)`.
- That boot loaded 9,244 classes into Whelk. `GET /api/graph/data` serves 9,688 nodes.
- The corpus carries no `key::` lines (ADR-2112 close-out).

## Scoped re-verification — 2026-11-01, ADR-2168

ADR-2168 amends local ingestion: default-enabled shared root checks refuse aliases, overlap and escapes; prefixes/fetches are bounded and child links skipped. The port, source selection, page markers, downstream parser and GitHub source are unchanged. The current flat defaults remain knowledge,working. Thirteen actual-module tests and the server compile check pass; this is not a fresh live-sync or deployment receipt.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Amendment 2026-11-06 — one ingest-exclusion rule

The listing exclusions were written four times and disagreed: the local walk's
`SKIP_DIRS` (any depth, any case, `_misc` included), two GitHub substring filters
(`/bak`, `/journals`, `/.obsidian`, `/.trash`, `/.recycle`; `/bak` also matched
`/bakery`), and the sync's identity check (`is_vault_furniture`, first component
only). A `_misc/` page was skipped locally and ingested from GitHub.

Every source now prunes with `visionclaw_domain::vault::is_excluded_from_ingest`, and
`page_name_from_repo_path` applies the same rule: furniture at the first component
(equal to `vault_core::page::FURNITURE_DIRS`), any dot component, and `bak/` at any
depth, matched exactly. The Decision paragraph's skip list above is replaced by it.

`_misc/` is ingested on every source. This follows the production (GitHub) behaviour
and the owner decision recorded at `vault_core::page::UNPUBLISHED_DIRS` (2026-09-02:
`_misc` pages "are ingested by VisionClaw — only the publish scope ignores them") and
ADR-2113. A local vault therefore gains its `_misc/` pages as nodes, visible or
private by `public:`. Furniture names below the first component (`Ns/assets/`) are
pages on every source; nested `journals/` is no longer skipped from GitHub.
Row-by-row table: `crates/visionclaw-domain/src/vault/mod.rs`
`the_ingest_exclusion_table`; local walk: `the_walk_uses_the_shared_exclusion_rule`.
**Decision unaffected:** the port, the two sources and their selection are unchanged.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 809a859aa..7da4c1798` over the governed paths). `page_parser.rs`: the canonical entity's `public` is read with `Rules::PublicFlag` (only a `knowledge/` page reaches it) and `vault/mod.rs` gains the `Rules` argument on `parse`/`split`. The `CorpusSource` port, `local.rs` and `corpus_source/mod.rs` are unchanged, and the vocabulary the port supplies is now also what chooses a page's publication key. Decision unaffected. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/visionclaw-domain/src/vault/mod.rs`: a doc comment only; the `CorpusSource` port is untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-20 (`940397126`)

Governed change in `37a08cf11..940397126` (branch `fix/golden-thread-2026-12-20`): `crates/visionclaw-domain/src/vault/mod.rs` and `src/services/page_parser.rs` changed in doc comments only (the publication rule they describe moved in `vault_core::visibility`, ADR-2221 amendment of 2026-12-20). The `CorpusSource` port and the ingest-exclusion rule are untouched: a `misc`/`_misc` page is still ingested, and is never public. The decision holds.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `crates/visionclaw-domain/src/vault/mod.rs`: a page is public only if its own text says so as well as its mapping (`source_is_public`). `src/services/github_sync_service.rs`: an incremental sync now removes the node, edges and ontology class of a page that is held back or gone, reads every page again when the publication rule or vocabulary version changes (without clearing the store), and records a page as synced only if it was read and stored. The `CorpusSource` boundary is unchanged; a base path that lists no pages is treated as not mounted, so nothing is withdrawn for it. **The decision holds.**

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `crates/visionclaw-domain/src/vault/mod.rs` changed in comments and one test fixture, `src/services/page_parser.rs` in one test's vocabulary version (`6cca64519`). The `CorpusSource` port and its default are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `9f92ab6b5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/visionclaw-domain/src/vault/mod.rs`: a page is public only when its text and its parsed header both say so, and the rules no longer describe vocabulary 2.
- `src/services/page_parser.rs`: fixtures and comments written in vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `crates/visionclaw-domain/src/vault/mod.rs`: example names only: one folder and one page now have invented names.
- `src/services/corpus_source/local.rs`: example names only: one folder and one page now have invented names.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/services/corpus_source/mod.rs`: the port can say that a listing may lack pages (`incomplete_listings`, none by default); the GitHub source says so for a tree GitHub cut short and for its fallback listing. Which pages are listed is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

The port gains `page_at(path)`, by which a sync reads a known page that an incomplete listing left out. Its default is `None`; the GitHub source implements it, the local source does not, and a base path it cannot read is still taken as not mounted. The sync still reads the corpus only through the port.

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

The `CorpusSource` port gains `roster()`, with a default of none; `LocalDirectorySource` reads `ontology/attribution.yaml`. The start-up path that built the graph beside the port, from the markdown mirror, is removed, so the port is now the only corpus ingest.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. The source port has the roster and the vocabulary of this branch; the corpus is read only through it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0223abd74`, links in every text a reader gets)

The port has one more method, `files_left_out`: the markdown files a source knows of and does not offer as pages, by path only. `list_pages` and `fetch_page` are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52907d530`, class IRIs made of a page's name)

`page_parser.rs` still has one seam, `parse_page`, and it did not change. The projection of `load_ontology` names the page where a relation is written with a heading, a block or `.md`.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

The port gains `roster()`, which the local source reads from the vault and GitHub does not supply. It is still the one way into the corpus.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4761828d6`, names in every spelling)

The projection for `load_ontology` gives a private page its own name in an IRI, however a link spells it (ADR-2040). Pages are read through the same source and parser as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1fadba4fe`, both readings of a title)

A relation that may lead to a private page gets an IRI of its own if other folders stand before the name (ADR-2040). Pages are read through the same source and parser as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`a343fa5ea`, links on record)

The projection returns the link targets it made IRIs of. What a corpus source is did not change.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`ce2be27ac`, names in every spelling with main)

The merge joins the page domains of main with the link targets the projection returns. They touch different places of the parser.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 14 clauses hold, 0 differ, 1 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

14 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- Current-state note 2026-12-21: do not create the volume multi-agent-docker_workspace; use the deployment repository's visionclaw/dev-overlay.yml, which mounts the vault …

**Holds**

- The port CorpusSource has describe, base_paths, list_pages, list_pages_under and fetch_page over CorpusPage {name, path, change_marker, size, fetch_ref}. (`src/services/corpus_source/mod.rs:38-56`)
- LocalDirectorySource walks VAULT_ROOT over VAULT_BASE_PATHS, with mtime:size as change marker, non-.md files and dot-files skipped. (`src/services/corpus_source/local.rs`)
- One ingest-exclusion rule for every source and for page identity: furniture at the first component, any dot component, bak/ at any depth, exact match; _misc/ is ingested. (`crates/visionclaw-domain/src/vault/mod.rs:465`, `crates/vault-core/src/page.rs:60`)
- GitHubSource is the second implementation. (`src/services/corpus_source/github.rs:50`)
- Selection is CORPUS_SOURCE=local|github, defaulting to local when VAULT_ROOT is set. (`corpus_source/mod.rs`, `src/main.rs:511`)
- Local checks of ADR-2168: roots may not alias, overlap or escape; prefixes and fetches bounded; child links skipped. (`local.rs`)
- sync_graphs keeps the order: parse, dual graph, post-sync Whelk reasoning, inferred-edge materialisation, ReloadGraphFromDatabase. (`src/services/github_sync_service.rs:512`, `src/settings/models.rs:78-95`)
- One per-page parse seam, page_parser::parse_page, delegating to vault_core's parse_page after the migration. (`src/services/page_parser.rs:74-88`, `src/services/jev_ingest.rs:11`)
- The dead Logseq parsers, ProcessOntologyData, ontology_content_analyzer, ontology_file_cache and their types are deleted. (by search)
- ParsedMarkdown's docs and ts-rs binding are frontmatter-only. (`crates/visionclaw-contracts/src/github_adapter.rs:45-80`, `sdk/visionflow-contracts/bindings/ParsedMarkdown.ts`)
- LocalFileSyncService and sync_local are deleted; sync_github is renamed sync_corpus; load_ontology uses the port. (`Cargo.toml:333-335`, `src/bin/load_ontology.rs:55-85`)
- The source identity is stored as corpus_source_identity and a change of source forces a full re-sync. (`github_sync_service.rs:70`)
- Close-out 2026-10-30: key:: value lines and json-ld fences are body text everywhere. (`crates/visionclaw-domain/src/vault/mod.rs:27-32`, `page_parser.rs:447-467`)
- Compose defaults to the local source, with the vault mounted read-only from an external volume. (`docker-compose.unified.yml:131-133`)

## Who is answerable for a draft, 2026-12-26 at `f14d41e59`

`crates/visionclaw-domain/src/vault/mod.rs`: the stamp of a page gains the optional key `via`. The port, both sources, their selection and the change markers do not touch it. The clauses hold.
