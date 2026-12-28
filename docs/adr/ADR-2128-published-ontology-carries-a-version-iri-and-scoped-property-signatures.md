---
id: ADR-2128
title: The published ontology carries an owl:versionIRI per generation, and property domain/range are scoped per property instead of owl:Thing
date: 2026-10-05
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [crates/vault/src/build/turtle.rs, crates/vault/src/build/generation.rs, crates/vault/src/build/mod.rs, crates/vault-core/src/vocabulary.rs, crates/vault/tests/golden_parity.rs, crates/vault/tests/golden/README.md]
owner: jjohare
review_trigger: the first consumer pinning a versionIRI (agentbox ADR-2129); the first property given a non-Thing domain or range; any change to the ontology IRI itself
repo: visionclaw
domain: VAULT-corpus-format
---

# ADR-2128 — Published ontology carries a version IRI and scoped property signatures

## Context

`vault build` already stamps every generation — `.generation.json` carries the id, a content digest and the vocabulary version, and Loom promotes against it (`crates/vault/src/build/generation.rs:1-17,47-72`). The ontology itself does not carry that identity: its header has a hard-coded `owl:versionInfo "3.1.0"` and no `owl:versionIRI` (`crates/vault/src/build/turtle.rs:235-246`). Once `data/ontology.ttl` is separated from its bundle — loaded into a store, cached by an agent, attached to a result — nothing in the graph says which generation it is. Every object property is declared with `rdfs:domain owl:Thing` and `rdfs:range owl:Thing` (`turtle.rs:510-535`). That is harmless but carries no meaning. A scoped domain is not a check either: under OWL semantics it *types* any subject that uses the property, so a careless domain silently reclassifies pages (PRD-029 §5).

## Decision

1. **Version IRI per emitted ontology.** The header gains `owl:versionIRI <…/ontology/{ontology_digest}>`. `ontology_digest` is a sha256-12 (ADR-2023) over the emitted graph *excluding the header's own triples*. `Generation.content_digest` will not do: it hashes source pages only (`crates/vault/src/build/mod.rs:477-485`), so a change to `vocabulary.yaml` or to the emitter would produce different Turtle under the same IRI. `.generation.json` records `ontology_digest` beside `content_digest`, so the two stay joinable. `owl:versionInfo` keeps a semver string; it is not replaced by the integer `vocabulary_version`.
2. **Consumers report it.** The Loom and the VisionClaw ontology status endpoint report the version IRI they loaded (EXP-V08 gains "same version IRI", not only "same class count").
3. **Domain and range are opt-in, per property.** A vocabulary entry may declare `domain:`/`range:` as slugs; absent means the property emits *no* `rdfs:domain`/`rdfs:range` triple rather than `owl:Thing`. Declaring one is a signed Schema change, and the build reports the classes it newly entails into the domain or range before the change is accepted.
4. **Domain/range is never used as validation.** A rule that a property *must* point at a class lives in `vault validate` (ADR-2126).

## Consequences

- Consumers can pin, cache and diff by generation, and agents can cite the generation an answer came from (ADR-2127, agentbox ADR-2129).
- Dropping the `owl:Thing` triples changes the emitted Turtle; the golden-parity reference (EXP-V07) is regenerated with the difference documented.
- Each scoped domain adds inferences, so it gets the same reviewed-closure-diff discipline as a defined class (ADR-2124).

## Verification

Not implemented. Evidence of the current state at `c4570c081`: `turtle.rs:246` (`versionInfo` literal), no `versionIRI` anywhere in `crates/vault/src/build/turtle.rs`, `turtle.rs:525-534` (`owl:Thing` domain/range), `build/mod.rs:477-485` (page-only digest). Complete when a page change and a vocabulary-only change each alter the version IRI, an identical rebuild does not, and the Loom `/health` reports it.

### Implementation evidence (decisions 1 and 3, emitter side)

- Decision 1 done: `turtle::build_graph` adds the header last, with `owl:versionIRI <https://narrativegoldmine.com/ontology/{ontology_digest}>`, where `turtle::ontology_digest` is `generation::sha256_12` (`sha256-12-<12 hex>`, ADR-2023) over one N-Triples-shaped line per non-header triple, taken in the graph's sorted order. `owl:versionInfo` stays `"3.1.0"` (`turtle::VERSION_INFO`). `.generation.json` and `data/.generation.json` carry `ontology_digest` beside `content_digest`.
- Decision 3, emitter side, done: `declare_property` no longer emits `owl:Thing` domain/range. `RelationDef` gains optional `domain:`/`range:` (a class slug or IRI). `property_signature` emits `rdfs:domain`/`rdfs:range` only for a declared, non-`owl:Thing` value; `super_properties` entries are honoured the same way. No vocabulary entry declares one today, so the real build emits none.
- Not done here: decision 2 (Loom and VisionClaw status endpoint report the IRI; EXP-V08), and decision 3's "the build reports newly entailed classes before the change is accepted".
- Golden parity (EXP-V07): the `python/` reference is immutable by the README's rule, so it was not regenerated. `golden_parity.rs` records **documented divergence 4**: the reference's 28 `vc:P rdfs:domain|range owl:Thing` triples (14 properties) are removed by rule. The count is pinned at 28, and the produced Turtle is asserted to contain none. `tests/golden/README.md` row updated.

Commands (`CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029`), 2026-10-05:

- `cargo test -p vault --lib` → 302 passed, 0 failed (291 baseline + 11 new: 8 in `build::turtle::tests` — version IRI shape, identical rebuild, page change, vocabulary-only change, header excluded from digest, semver versionInfo, no `owl:Thing` signature, declared domain/range emitted; 2 in `build::generation::tests`; 1 in `build::tests::the_generation_records_the_ontology_version_iri_digest`). Before the implementation the same command failed to compile (`cannot find value ONTOLOGY_IRI`, `no field ontology_digest`, `cannot find function sha256_12`).
- `cargo test -p vault --test golden_parity` → 15 passed. Before the divergence was documented: `the_asserted_turtle_has_the_same_triples` failed with `28 missing … 0 extra`, all `owl:Thing` domain/range.
- `cargo test -p vault` (all targets) → all green. `cargo test -p vault-core` → green. `cargo clippy -p vault -p vault-core --all-targets` → no warnings. `cargo doc -p vault -p vault-core --no-deps` → no warnings.
- Real corpus: `vault build --repo /home/devuser/workspace/visionGraph` run twice. Both builds produced `owl:versionIRI <https://narrativegoldmine.com/ontology/sha256-12-f1366a5adcc8>` and the same `ontology_digest` in both markers. They had zero `vc:` domain/range triples; the only remaining signature is `vc:hasMaturity rdfs:range ngm:MaturityLevel`.

- Defect fix 6 (2026-10-05): `declare_object_properties` previously emitted a `domain:`/`range:` only for the 14 hard-coded `vc:` properties, and silently dropped one on any other emitted relation. It now emits `rdfs:domain`/`rdfs:range` for every emitted, non-logical relation that declares one. Unemitted relations emit nothing. `build::turtle::tests::a_signature_on_any_emitted_relation_is_emitted` was red first (`left: {}`), then green. `golden_parity` is 15 passed. The real-corpus build still carries only `vc:hasMaturity rdfs:range ngm:MaturityLevel`.

## Note — 2026-12-21 (the Loom reports the version IRI)

The Loom's half of decision 2 is written. Loom commit "Serve ontomark's adversarial bundle in
a test, and report the ontology version on /health" (20 December 2026, `629610d`, branch
`fix/estate-audit-2026-12-20`, not on its default branch or deployed as far as this repository
can show) adds two fields to `/health`: `graph.version_iri`, the `owl:versionIRI` read from the
loaded ontology's header (absent when several headers disagree), and
`generation.ontology_digest`, read from the build marker. The digest is asserted
through `/health` against a built fixture
(`crates/loom-facade/tests/ontomark_adversarial_bundle.rs`). The version IRI is asserted only on
the graph store's status (`crates/loom-graph-oxigraph/src/lib.rs`): the matching `/health` test
is ignored in that commit, because the ontomark release the Loom pins (0.16.0) writes Turtle
that the store refuses for that fixture. A later commit on the same branch ("graph: leave out a
statement with an invalid IRI, not the whole graph", 21 December 2026, `96d6786`) runs that test.

`implementation_status` stays `partial`. Still open: this repository reports the generation in
its ontology answers (`AnswerScope.generation`), not on a status endpoint; no check compares
the two services' version IRIs (EXP-V08); and the build does not report the classes a new
domain or range entails (decision 3). Checked by reading the commit; the Loom's tests were not
run here.

## Note — 2026-12-28: the status endpoint names the generation

`GET /api/ontology-agent/status` now carries `scope.generation`, the same value the answers carry, to a signed-in caller only, because the generation changes with private pages too. Still open: nothing compares it with the Loom's `graph.version_iri`; that needs the two running services (EXP-V08).


## Note — 2026-12-28: the generation is for signed-in readers

The generation changes when hidden data does. `/discover`, `/read`, `/validate`, `/query`, `/traverse` and `/check` answer a caller who is not signed in with `scope.generation: null`, and the status route leaves `scope` out. No reader in this repository used it anonymously.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 8 clauses hold, 3 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The status route of the ontology does not name the version loaded; answers to queries do. (VC-ONTOLOGY-VERSION-NOT-COMPARED) **Settled at `3aac39d86`**, for signed-in callers.
- Nothing compares the version of the Loom with VisionClaw's. (VC-ONTOLOGY-VERSION-NOT-COMPARED)
- The build does not report what a new domain or range entails. The record says so. (VC-ONTOLOGY-VERSION-NOT-COMPARED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- The Loom reports the version IRI it loaded
- Declaring a domain or range is a signed Schema change

**Holds**

- The ontology header carries owl:versionIRI ending in the ontology digest (`crates/vault/src/build/turtle.rs:493-515`)
- The digest is a sha256-12 over the emitted graph without the header's own triples (`crates/vault/src/build/turtle.rs:615-645`)
- A page or vocabulary change alters the version IRI and an identical rebuild does not (`turtle.rs:615-645`, `turtle.rs`)
- .generation.json records ontology_digest beside content_digest (`crates/vault/src/build/generation.rs:60-65`, `build/mod.rs:557-567`)
- owl:versionInfo stays a semver string, not the integer vocabulary version (`crates/vault/src/build/turtle.rs:55`)
- A vocabulary entry may declare domain and range as a slug or IRI; logical relations may not (`crates/vault-core/src/vocabulary.rs:213-222`, `crates/vault/src/build/turtle.rs:714-724`)
- With none declared, a vc: property emits no domain or range, except the built-in range of vc:hasMaturity (`crates/vault/src/build/turtle.rs:757-784`)
- Published rdfs:domain/range is never used to validate; fixed lists for example.org and mv: edges are separate (`crates/vault/src/validate.rs`, `crates/visionclaw-ontology/src/services/owl_validator.rs:765-787`)

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** **D2, VisionClaw half, now partly landed:** `AnswerScope.generation` reports the bundle's `owl:versionIRI` (`crates/visionclaw-ontology/src/types/ontology_tools.rs:75`; `open_world.rs:451` `version_iri_from_turtle`, `:777` `generation_from_location`; wired at `src/services/ontology_query_service.rs:190-206`). That is the ADR-2127 answer surface, not a status endpoint; the Loom side and the EXP-V08 "same version IRI" check remain open, so decision 2 stays not done, as the Implementation evidence says. **Still not done:** D3's "report newly entailed classes before the change is accepted".

**Earlier wording.** This entry replaced 9 sections on 2026-12-26; 2 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2128-published-ontology-carries-a-version-iri-and-scoped-property-signatures.md`; a pointer elsewhere in this record to a re-verification means that text.

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`6791e1e6e`, `mature` stays `mature` (read on 2026-12-27).** `turtle.rs` writes one more maturity level, so the ontology digest, the tail of `owl:versionIRI`, changes at the next build of every vault, with `mature` pages or not, because the level is always declared. The digest over the pages does not change. How the digest is made and which properties are signed did not change.
- **`adda41d9d`, after review (read on 2026-12-27).** The golden README names the difference, and the comparison reads it by page and by text.
- **`7e3f4b48e`, the status route names the generation (`3aac39d86`, `ddc0d4c83`; 2026-12-28).** `GET /api/ontology-agent/status` and the scoped answers give the generation to signed-in readers only (notes of 2026-12-28); it is the bundle's version where a bundle is configured, else an address of the store's content. `build/mod.rs` changed in the closure and the validation report, not in the header, the digest or `.generation.json`; `vocabulary.rs` only names its default namespace. The clauses hold; the other two points under **Differs** stand.
