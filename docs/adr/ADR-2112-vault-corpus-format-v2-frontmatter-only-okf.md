---
id: ADR-2112
title: "The corpus is frontmatter-only OKF governed by a versioned `ontology/vocabulary.yaml`; the json-ld fences and every Logseq construct are deleted, not tolerated"
date: 2026-09-22
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: [ADR-2040]
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [crates/vault/src/validate.rs, crates/vault-core/src/vocabulary.rs, crates/vault/tests/golden_parity.rs]
owner: jjohare
review_trigger: "Activation (staged → live): PRD acceptance 2, one class count across Loom, VisionClaw and `vault build --stats` for the same generation; or the first Schema-level proposal against ontology/vocabulary.yaml, whichever is earlier"
repo: visionclaw
domain: VAULT-corpus-format
lineage: "ADR-2040 (Obsidian vault, `public`/`owl-class` gate, bounded Logseq tolerance), ADR-2041 (settings rename), ADR-2042 (`vault-migrate` converter), ADR-2014 (the original `public:: true` gate)"
---

# ADR-2112 — The corpus is frontmatter-only OKF governed by a versioned `ontology/vocabulary.yaml`

## Context

One corpus, four doors, four class counts (8,433 / 8,433 / 8,146 / 4,167) and no
way to say which is right. The ontology does not live where `VAULT-corpus-format.md`
v1.4.2 says it lives: it is in two `json-ld` fences per page, so the spec's
`owl-class`, `source-domain`, `maturity` and `quality` keys occur **zero** times in
frontmatter, and ADR-2040's bounded Logseq tolerance never expired.

A pipeline-independent census of all 8,671 knowledge pages and 574 working pages
(`visionGraph/docs/fence-census-2026-09-22.md`) found the format is also losing
data: 955 classes declaring `maturity: mature` are coerced to `draft` by the
Turtle emitter's five-value enum; 744 classes carry a `qualityScore` the parser
never reads and publish `quality 0.0`; 75 relation edges across 34 predicates are
dropped because `rel_map` has twelve entries; 3,580 `sameAs` values are never
emitted at all; and a third, undocumented fence type (3,712 `LinkResolutionsAnnotation`
blocks) stores derived data in the pages. The `key:: value` lines that v1.4.2
called "content, not metadata" carry 36,632 relation edges absent from the fences,
18,006 of which resolve to real pages.

The owner's governing principle for this work: *"we have git tracking and should
carefully fully migrate to the cleanest outcome."* No shims, no one-more-release
tolerances.

## Decision

**1. Frontmatter is the entire metadata surface.** The `Page` and `Class` fences
fold into typed Obsidian Properties on all 8,454 pages. The
`LinkResolutionsAnnotation` fences are deleted as derived data. `definition`
becomes the page's leading body paragraph — for 5,053 of 8,446 classes the fence
is the only place that prose exists, and it is too long to be a property.

**2. `visionGraph/ontology/vocabulary.yaml` is the normative key set**, versioned,
and `visionGraph/vault.toml` is the manifest. `VAULT-corpus-format.md` governs the
*shape*; the vocabulary governs the *content*. `vault validate` reads the
vocabulary, not the document, so the two cannot drift.

**3. The emitted OWL surface does not change.** Every relation with
`emitted: true` keeps the exact `vc:` property `pipeline/jsonld_to_turtle.py`
wrote. Only the authoring syntax changes. The corpus's 57 predicate keys resolve
to 15 core relations, 11 alias spellings folded by the migration, and 35
provisional relations that are valid frontmatter but `emitted: false` — visible in
the page API and the graph, absent from `ontology.ttl`, so golden-build parity
against the Python output holds. Promoting one is a signed Schema change.

**4. Five deltas against the current build are deliberate and enumerated** in
`vocabulary.migration.intentional_deltas`: `mature` stops collapsing to `draft`
(one new named individual); 744 classes publish their real quality; relations gain
the union of the `key::` edges; the 35 provisional predicates and the 3,580
`same-as` values become visible in the page API. Everything else must be
byte-identical.

**5. No legacy tolerance.** `vault validate` **rejects** — with no flag and no
window — a `json-ld` fence, a `key:: value` line, a `{{embed}}`, a
`((block-ref))`, an `a___b.md` filename, a Logseq journal, a `TODO`/`DONE` marker
and a `#[[multi word]]` tag. ADR-2040's tolerance is not extended; it is deleted
along with the constructs it tolerated.

**6. Migration is lossless by construction.** `vault migrate
--fences-to-properties` fails on any fence field or `key::` key not covered by
`vocabulary.migration` rather than guessing or dropping. Leading-block `key::`
lines take a mapped frontmatter destination; in-bullet ones are union-merged when
they are relations and rendered into prose otherwise; relation values are the
**union** of fence and `key::` targets. A `--dry-run` diff is committed before the
real run. Git is the rollback; there is no reverse converter.

**7. `resource` is immutable.** It is minted once as `namespace + slug(title)` and
copied verbatim thereafter — never recomputed. 412 existing IRIs come from a
case/digit-boundary slugifier (`3D Asset.md` → `urn:ngm:class:3-d-asset`); they
are the subject of 104,731 edges and of every published URL. `vault validate`
checks presence, uniqueness and immutability, not cosmetic agreement with the
filename.

**8. The `owl-class` gate bypass is removed.** v1.4.2's `is_kg_included()`
disjunction let a page be private and published simultaneously. `type` and
`resource` make a page a class; `public` decides only publication, fail-closed.

**9. Two vault roles with distinct contracts** (PRD Q9): `knowledge/` admits
`Class`/`Property`/`Individual`, requires `type`/`title`/`resource`/`public`/
`status`/`generated`, and **fails** on an unknown key; `working/` admits
`Note`/`Episode`/`Transcript`/`Draft Concept`/`Journal`/`Canvas` and tolerates
unknown keys per OKF v0.2 §4.1, with its episodic keys documented as extensions.

**10. `okf.actors` is extended additively with `did:<method>:<id>`**, because that
is what 6,697 classes actually carry (`did:nostr:ontology-mesh` 3,819,
`did:nostr:jjohare` 1,077, …). A DID is a stronger actor identifier than
`agent:<producer>/<version>` and is the identity the forum signing loop matches.

**11. Assets are not copied per vault.** In the corpus the shared tree is the top-level
`assets/`, `working/assets` is a symlink to it, and `knowledge/assets` is a directory of
its own (corpus `2ca362545`). The per-vault-copy alternative produced two divergent
multi-hundred-megabyte trees.

**12. `inverse:` is a build hint, not an axiom.** Inverse object properties are
outside OWL 2 EL, so `vault build` materialises the reverse edge in the graph,
page API and scaffold index and emits no `owl:inverseOf`, exactly as the Python
emitter chose. The corpus uses one inverse pair in both directions
(`has-part`/`part-of`).

## Consequences

**Becomes true.** One parser (`vault-core`) reads the corpus for VisionClaw, the
CLI and CI, so the four class counts collapse to one. The corpus is legible in
Obsidian and Quartz without a plugin, because the metadata is Properties and the
prose is prose. The vocabulary is a single reviewable file, so "what predicates
exist?" has an answer and unknown keys fail the build. Three silent data losses
stop.

**Becomes easier.** Bases views over frontmatter give the curator a review queue
and a stale list with core plugins only. `vault edit --expect` makes agent
mutation auditable. A Schema change is a diff against one YAML file, which is what
makes it signable.

**Becomes harder — deliberately.** Authoring a relation the vocabulary does not
know now fails the build instead of being silently dropped at Turtle time. Adding
a predicate is a tier-High signed decision. Editing a page by hand means editing
YAML, not a fence.

**Becomes forbidden.** A second corpus parser. Storing derived data (inferred
closure, backlinks, link resolutions) in a page. The curated outbound set, `links`, is
authored data that pages do carry and the build prefers over a body scan (ADR-2113). Recomputing
`resource`. Emitting a `key::` line. Approving past a blocker.

**Costs and follow-on work.** The 8,454-page rewrite is one irreversible commit
whose only rollback is git — hence the committed dry-run diff and the migration's
fail-on-uncovered-field posture. `vault-core`, the CLI and the golden-parity test
(ADR-2113) must land before the migration runs; the VisionClaw ingest rewrite
(ADR-2114/2115) and the governance wiring (ADR-2116) follow. The `ai` versus
`artificial-intelligence` domain split (513 pages) is deliberately **not** fixed
here: it is a content decision and goes through the governance loop, not the
migration. The 18,626 dangling `key::` targets are dropped and reported; deciding
their fate is separate content work.

**Supersession.** ADR-2040's inclusion gate, its bounded tolerance, and the
v1.4.x closeout qualifications against ADR-2040/2041/2042 are closed by
supersession rather than remediation: the gate is replaced (§8), the settings
alias is deleted (ADR-2114), and `crates/vault-migrate` is deleted in favour of
`vault migrate` (ADR-2113).

## Verification

`implementation_status: partial` — the contract and its evidence exist; the code
and the migration run do not yet.

Established at this ADR's date, before any `verified_commit`:

- **The vocabulary is derived from the corpus, not from the old spec.** Census at
  `visionGraph/docs/fence-census-2026-09-22.md`, produced by three throwaway
  parsers sharing no code with `pipeline/`: 8,454 fenced pages, 8,446 `Class`
  fences, 57 relation predicates, 104,731 edges, 100,675 `key::` lines over 643
  keys, 8,446 `domain` / 8,446 `maturity` / 7,651 `quality` values, four
  `provenance` shapes.
- **The OWL surface is unchanged.** `ontology/vocabulary.yaml` declares exactly 14
  `emitted: true` relations — `rdfs:subClassOf` plus the thirteen `vc:` object
  properties `pipeline/jsonld_to_turtle.py` declares (`hasPart`, `isPartOf`,
  `requires`, `enables`, `enabledBy`, `dependsOn`, `implements`, `uses`,
  `supports`, `standardizedBy`, `contrastsWith`, `bridgesTo`, `relatedTo`) with
  the same transitivity, sub-property and existential-restriction choices, plus
  the `vc:utilises` super-property. Checked by loading the YAML and diffing the
  emitted set against the emitter's declarations.
- **The migration table is total — against a named extent.** Every json-ld fence
  key and every `key::` key in the corpus has a destination or an explicit `drop`
  in `vocabulary.migration`, and `vault migrate` exits 2 without writing if one is
  missing. `vault migrate --fences-to-properties --dry-run` over the live corpus
  reports 8,635 pages examined, 8,635 converted, 20,596 fences, 100,203 Logseq
  lines, 33 block references inlined, 4,748 aliases added, and 0 uncovered fence
  keys / 0 uncovered Logseq keys / 0 unconvertible embeds. An independently
  written checker (`.tmp/verify_total.py`), sharing no code with the crate,
  agrees.

  **Totality is a property of a pairing — a map and an extent — never of the map
  alone**, so the extent is stated: 8,635 pages on disk plus the 11 under
  `pages/_misc/` that exist at HEAD but not on disk. That distinction is
  load-bearing and was established the hard way. Two defects were found in
  precisely the gap between `git ls-tree HEAD` and `find`: ten Logseq keys that
  occur only on the 189 pages carrying no fence (16,145 `key::` lines, invisible
  to an enumerator that skipped fence-less pages), and `OntologyClass.vc:bridgesTo`,
  which occurs zero times on disk and ten times in the deleted-but-unstaged files.
  Both maps had been described as total when they were total only against what
  their enumerator could see. The standing guard is that the checker and the
  artefact under test must have independently derived extents and be asserted to
  agree.

  The YAML parses and its internal references resolve: every relation alias
  targets a declared relation, every `inverse:` names a declared relation, and
  every migration destination names a declared relation, scalar or reserved key
  (enforced by `vault-core`, which rejects the vocabulary otherwise).
- **`vault.toml` parses** and its build-artefact list matches contract C3
  one-for-one (13 artefacts).
- **Deltas are enumerated, not discovered.** `vocabulary.migration.intentional_deltas`
  lists the five; EXP-V07 in `docs/VAULT-corpus-format.md` requires the golden
  build to differ by those and nothing else.

Outstanding before `implementation_status: complete`: `vault validate` and
`vault migrate` implemented (ADR-2113), the dry-run diff committed, the real run
green on both vaults, and the golden-parity test passing with the five deltas
accounted for. Outstanding before `activation_status: live`: PRD acceptance 2
(one class count across Loom, VisionClaw and `vault build --stats`).

## Close-out 2026-10-30

`implementation_status: partial → complete`; activation stays `staged`. Verified at `772039bd172027af034d64befacca1ebcf0bbc04`.

The Verification section's outstanding list, item by item:
- **`vault validate` implemented, and run on both vaults.** The validator built from this commit
  (`cargo test -p vault -p vault-core --no-default-features`: 544 passed, 0 failed, 5 ignored) was run
  over visionGraph `7b0875f2c26b9e69dc5c97e9c88166acc14c47dc`. `vault validate --repo . --vault all`
  exited 0 and reported `[knowledge] 9609 pages, 9609 with ontology, 9595 public — 0 errors` and
  `[working] 766 pages, 764 with ontology, 171 public — 0 errors`. The warnings are content findings, not
  format failures (`--json` tally): `DANGLING_LINK` 20,441, `UNVERIFIED_STABLE` 9,085,
  `MISSING_DOMAIN` 752, `JOURNAL_NOT_DATED` 125, `INVALID_ENUM` 38, `UNTERMINATED_FENCE` 2,
  `PUBLIC_LINKS_PRIVATE` 2, plus 2,379 `MULTI_PARENT` at info level.
- **The corpus is frontmatter-only.** `grep -rlE '^[a-z][a-z-]*:: '` over `knowledge/` and `working/`
  finds 0 files, and `grep -rl '```json-ld'` finds 0 files, in 9,610 `knowledge/` pages.
- **`vault migrate` and the dry-run diff.** The migration ran, and ADR-2117 then retired the converter
  (`crates/vault/src/main.rs:895` asserts that `migrate --fences-to-properties` is rejected). That
  discharges this item. The committed dry-run diff was not re-checked.
- **Golden parity.** `cargo test -p vault --test golden_parity`: 15 passed.

Still open, for `live`: PRD acceptance 2 (see `review_trigger`).

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `crates/vault-core/src/vocabulary.rs` reads `validation.blockers` through `vault_core::promotion::canonical_blocker_code`, so the corpus's `RESOURCE_MUTATED` reads as the emitted `RESOURCE_IMMUTABLE`. Frontmatter and vocabulary parsing are otherwise unchanged. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Note — 2026-12-22: which inclusion rule runs

`implementation_status: complete → partial`: decision 8 is not fully implemented.

At `2eceab354` `PageMeta::is_kg_included()` (`crates/visionclaw-domain/src/vault/mod.rs`) still returns `public || owl_class.is_some()`: a page with a valid `owl-class` enters the graph whatever its publication flag says. Branch `feat/visibility-conformance-2026-12-21` did not change that. It changed what is shown: such a page's node is no longer marked public, so an anonymous reader does not see it.

- **Publication: this record is right, and the code now follows it.** ontomark publishes a page by its publication key alone, and a class marker never publishes. `a_node_is_public_exactly_when_ontomarks_table_publishes_its_page` checks ontomark's 38 cases with and without an `owl-class`.
- **Graph inclusion: the code still follows ADR-2014 and ADR-2040.** ontomark's publication rule does not settle this half, since it says nothing about which private pages a graph may hold.

**For the owner.** Removing the `owl-class` half of the test is not enough to match the format document. `docs/VAULT-corpus-format.md` V4 says every valid page in `knowledge/` is a graph node and `public` decides only publication, while the code leaves out a page that is neither public nor carries `owl-class`. Either the gate goes and private pages are held in the graph but hidden, or the graph holds public pages only and V4 is corrected. Until one is chosen, ADR-2014 and ADR-2040 stay unarchived, because they describe what runs.

**Who decided.** This is a recommendation, applied under the owner's general instruction; the owner did not choose it in their own words and may reverse it.

## Note — 2026-12-28: the unenforced format rules now warn

`vault validate` now reports, as warnings and only as warnings, namespaced `ns:key::` lines, `TODO`/`DONE` markers, `#[[several words]]` tags, `a___b.md` file names, and every key the vocabulary requires that a knowledge page's header lacks (`MISSING_REQUIRED_KEY`, which includes a missing `resource`, `title` or `public`). They warn because a corpus may hold them today; raising any of them to an error is a later decision, taken against a count over the corpus.

Still not enforced: the immutability of `resource` outside `propose` (validate has no earlier version to compare with), the reverse links of `inverse:`, and provisional predicates and `same-as` values in the page API. The last two change published artefacts, which `ontomark build` produces; a change here alone would make the two builds disagree.

## Proposed amendment — 2026-12-28 (not accepted): graph inclusion

**The owner has not chosen this.** Decision 8 stands as accepted and the code does not meet it for graph inclusion.

What runs today: a page enters the knowledge graph if it is published or carries a valid `owl-class` marker (`PageMeta::is_kg_included`, ADR-2014 and ADR-2040). The marker never publishes, and the node of an unpublished page is hidden from readers who may not see it. `VAULT-corpus-format.md` V4 rule 1 describes this behaviour (version 5.0.0).

The proposal is to withdraw decision 8 for graph inclusion and keep it for publication. The other two ways out named in the note of 2026-12-22 are to hold every `knowledge/` page in the graph and hide the private ones, or to hold published pages only. Both change what the store holds. The choice is the owner's.

## Note — 2026-12-28: the published validation report

`api/validation-report.json` counts findings on published pages only and lists no skipped file. `vault validate` over the same corpus reports everything. Its page totals still count every page.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 12 clauses hold, 12 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The vault build does not carry provisional predicates or `same-as` values. (VC-VAULT-RULES-NOT-ENFORCED)
- `maturity: mature` still becomes `draft` in the OWL output (`turtle.rs:65`). (VC-VAULT-RULES-NOT-ENFORCED) **Corrected on 2026-12-27** (`6791e1e6e`).
- `validate` does not look for `a___b.md` names, journals of Logseq, task markers or tags of several words. (VC-VAULT-RULES-NOT-ENFORCED) **Warned since `eef75b933`**, not refused; see "Read since".
- `validate` accepts keys with a namespace, such as `owl:class::`, which it should reject like other `key::` lines. (VC-VAULT-RULES-NOT-ENFORCED) **Warned since `eef75b933`**, not refused.
- That `resource` does not change is checked by `propose` only. (VC-VAULT-RULES-NOT-ENFORCED)
- A missing `resource` is not noticed: an address is made up for it first (`page.rs:264`). (VC-VAULT-RULES-NOT-ENFORCED) **Settled at `eef75b933`**: it is noticed, as a warning.
- A page with a class still enters the graph without `public`. The note of 2026-12-22 says so. (VC-VAULT-RULES-NOT-ENFORCED)
- A missing `public`, `title` or `resource` is not refused, and a missing `generated` is a warning. (VC-VAULT-RULES-NOT-ENFORCED) **Warned since `eef75b933`**, not refused.
- The build does not write the reverse links of `inverse:`. (VC-VAULT-RULES-NOT-ENFORCED)
- A second reader of page headers exists, in `visionclaw-domain`. (VC-VAULT-RULES-NOT-ENFORCED)
- Pages do store their outgoing links, in `links`, and the build prefers them. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- In the corpus the place of the assets differs from what is written here. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D2b: visionGraph/vault.toml is the manifest

**Holds**

- D1a: vault validate errors on any json-ld fence, except an inline-code mention (`crates/vault/src/validate.rs:255-298`)
- D1b: the leading body paragraph is the definition, unless a frontmatter `definition` key is set, which wins (`crates/vault/src/model.rs:392-399`, `crates/vault-core/src/page.rs:332`)
- D1c: all corpus pages have been folded to frontmatter-only, with no fences left (by search)
- D2a: vault validate takes its key set from ontology/vocabulary.yaml, which must be version 3 or later (`crates/vault/src/main.rs:428-456`, `vault-core/src/vocabulary.rs:425`)
- D3a: relations map to the vc: property the vocabulary names; the golden test compares the Turtle to the Python output (`crates/vault/src/build/turtle.rs:346-351`, `crates/vault/tests/golden_parity.rs:287`)
- D3b: provisional (`emitted: false`) relations are absent from ontology.ttl (`turtle.rs:346`, `model.rs:36`)
- D4b: a page's own `quality` value is published (`crates/vault/src/model.rs:404`, `turtle.rs:328-332`)
- D7a: a declared `resource` is used verbatim and is minted from namespace + slug only when absent (`crates/vault-core/src/page.rs:264-269`)
- D8b: publication follows the page's own publication key, fail-closed; a class marker never publishes (`crates/visionclaw-domain/src/vault/mod.rs:226-228`, `crates/vault-core/src/page.rs:281-285`)
- D9a: an unknown key fails in knowledge/ and is tolerated in working/ (`crates/vault-core/src/page.rs:157-159`, `validate.rs:305-316`)
- D12a: `inverse:` never becomes an owl:inverseOf axiom (`crates/vault-core/src/vocabulary.rs`)
- Consequence: crates/vault-migrate and the server's `logseq` serde alias are deleted; the client still maps old saved settings (`client/src/api/settings/schemaMappings.ts:197`, `client/src/store/settingsStore.ts:53`)

Change of 2026-12-26 (`b4ebfd738`): the credential loop of `validate.rs` now asks the page for its credentials, header included. Read against the clauses above that rest on this file (D1a and D9a among those that hold, D5a, D5b, D7b, D7c and D9b among those that differ): none of their lines changed.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-15.** Frontmatter-only parsing and the OKF header remain the format contract. The golden scaffold comparison now allows only the explicit provenance fields added by VisionFlow ADR-2024, and still compares every legacy payload field. All 15 golden tests pass; the complete vault/core test run passes 520 tests with 5 existing diagnostics ignored. No legacy fence reader was reintroduced.
- **2026-12-22, `a12e720ee`.** Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `crates/vault-core/src/vocabulary.rs` and `crates/vault/src/validate.rs` (`6cca64519`): `Vocabulary::from_yaml_str` refuses a version below 3, the list form of `working_types` is gone, and `INVALID_STAMP` and `INVALID_SOURCE` are always errors (they were warnings under vocabulary 2). The corpus is still frontmatter-only and governed by the versioned `ontology/vocabulary.yaml`; this makes that version binding.

**Earlier wording.** This entry replaced 6 sections on 2026-12-26; 1 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2112-vault-corpus-format-v2-frontmatter-only-okf.md`; a pointer elsewhere in this record to a re-verification means that text.

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`6791e1e6e`, `mature` stays `mature` (read on 2026-12-27).** The vault build writes the maturity `mature` as its own level, as this record decided; the list had never been given it. The comparison with the old reference names the difference and pins it: three triples that declare the level and seven pages of the fixture.
- **`adda41d9d`, after review (read on 2026-12-27).** The comparison with the old reference takes the `mature` pages from their own headers and reads the three declaring triples as text.
- **`7e3f4b48e`, warnings for the unenforced rules; the published report (`eef75b933`, `2ecfc222e`; 2026-12-28).** `validate.rs` now warns on namespaced `key::` lines, task markers, tags of several words, `a___b.md` names and required header keys, as the note of 2026-12-28 says; decision 5 asks for rejection, so those points under **Differs** stand in part. The check `MISSING_LABEL` is gone from the validator. The build's validation report now counts published pages only. `vocabulary.rs` only names its default namespace. The errors the clauses under **Holds** rest on did not change. Decision 8 is still not met for graph inclusion: the amendment that would change it is proposed, not accepted.
