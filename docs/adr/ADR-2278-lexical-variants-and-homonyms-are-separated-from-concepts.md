---
id: ADR-2278
title: Lexical variants and homonyms are separated from concepts before analysis
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2112, ADR-2113, ADR-2116, ADR-2128, ADR-2204, ADR-2275, ADR-2276, ADR-2277]
owner: jjohare
review_trigger: "The census of ADR-2276 reports lexical collision counts, or a new vault vocabulary version adds SKOS label fields."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2278 — Lexical variants and homonyms are separated from concepts before analysis

## Context
VisionClaw maintains a formal OWL 2 EL conceptual model (classes, properties, subsumptions and restrictions),
while surface names in the corpus vary across plurals, hyphens, casing, legacy namespaces (`Ns/Page.md` vs
`Ns___Page.md`) and homonyms (`docs/IDENTIFIER-taxonomy.md`, `vault conflicts`). When lexical forms are treated
directly as conceptual identity, two failure modes follow: near-duplicate names split evidence across separate
nodes, and missing-link or conflict detectors (ADR-2275, ADR-2276) waste human review budget rediscovering
synonyms or confusing homonyms.

## Decision
1. **Concepts and surface forms are distinct layers.** OWL classes and properties (`urn:visionclaw:concept:*`)
   remain the conceptual model. Preferred labels, alternate labels (synonyms), hidden or retired spellings and
   disambiguating scope notes form a separate lexical layer (mapped to SKOS `prefLabel`, `altLabel`,
   `hiddenLabel` and `scopeNote` on RDF export) rather than creating duplicate classes or relying on ad-hoc
   string matching.
2. **One lexical table per corpus generation.** An offline pass inside the one corpus parser (ADR-2113) builds
   a deterministic lexical table from vault frontmatter (`title`, `aliases` and declared scope notes) plus a
   versioned, human-reviewed collision register for known near-duplicates and homonyms. No second normaliser
   lives in discovery scripts or sync code.
3. **Merging and disambiguation stay explicit and human-governed.**
   - Two surface forms that refer to the same concept resolve to one canonical concept IRI; any retired form
     stays recorded as a `hiddenLabel` / redirect rather than being deleted, so older links and references keep
     resolving.
   - Two concepts that share a surface form (homonyms) keep distinct IRIs and require explicit scope notes;
     automated pipelines never merge homonyms.
   - Any change to canonical mappings or the collision register enters the corpus only through `vault propose`
     and a human-signed decision (ADR-2116).
4. **Pre-filter for census and co-analysis.** The corpus census (ADR-2276 D1) reports unresolved aliases,
   plural/hyphen/case variant groups and homonym collisions as its own lexical-hygiene section. Discovery runs
   (ADR-2275) normalise surface mentions against the generation's lexical table before scoring candidates,
   routing likely duplicate-concept pairs to `vault conflicts` rather than to missing-link or conflict-evidence
   review queues.
5. **No unreviewed write-back from text matching.** Matching body text against the lexical layer may surface
   candidate annotations or evidence passages outside the graph (ADR-2275), and never writes triples into
   `:ontology:assert` or `:knowledge`.

## Consequences
- Discovery evaluations (ADR-2276) and human reviewers (ADR-2275, ADR-2277) spend effort on conceptual gaps
  rather than lexical duplicates and spelling drift.
- Exported RDF gains standard SKOS lexical labels beside OWL axioms, improving interoperability without
  changing Whelk's OWL 2 EL reasoning closure or `oo-cert/1` derivation certificates (ADR-2147).
- Maintaining a reviewed collision register adds light curation work; if the ADR-2276 census shows lexical
  noise is negligible on the live corpus, this record may be narrowed or rejected before implementation.

## Verification
Nothing is built. Grounded in existing stored-node-id collision behaviour (`docs/IDENTIFIER-taxonomy.md`),
single-parser ownership (ADR-2113), the vault frontmatter contract (`docs/VAULT-corpus-format.md`) and the
co-analysis gating rules (ADR-2275, ADR-2276).
